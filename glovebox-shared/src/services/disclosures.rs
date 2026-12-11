//! What a buyer of a vehicle should be told: its accidents, its open
//! incidents and its open recalls, as the printable disclosures page lists
//! them.

use std::collections::HashMap;

use chrono::NaiveDate;
use sea_orm::*;

use crate::{
    dates::{self, EventDate},
    entities::{
        incident::{self, IncidentCategory},
        service_record,
    },
    error::DomainResult,
    services::{
        incident as incident_svc, recall, shop, trim_to_none, upcoming, vehicle as vehicle_svc,
    },
};

/// The repair that resolved an accident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repair {
    pub service_date: NaiveDate,
    /// The shop's name, or none for a service that names no shop.
    pub shop_name: Option<String>,
}

/// Where an incident stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    NotResolved,
    /// Resolved, and no service is named as the repair.
    Resolved,
    /// Resolved by a service, the latest one when several did.
    Repaired(Repair),
}

/// One incident as the disclosures page prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisclosedIncident {
    /// When it happened as stored, or none when the date is unknown.
    pub occurred_at: Option<EventDate>,
    pub title: String,
    pub description: Option<String>,
    pub standing: Standing,
}

// The type holds only the fields the page prints, so a field it must never
// print (notes, the other party, the insurer, a claim number, a cost) cannot
// reach a template.
impl DisclosedIncident {
    /// The line that says how the incident stands: `Not resolved.`,
    /// `Resolved.`, or `Resolved by a service on 2025-04-01 at Body Works.`
    #[must_use]
    pub fn status_line(&self) -> String {
        match &self.standing {
            Standing::NotResolved => "Not resolved.".to_owned(),
            Standing::Resolved => "Resolved.".to_owned(),
            Standing::Repaired(repair) => {
                let day = super::date_label(repair.service_date);
                match &repair.shop_name {
                    Some(shop) => format!("Resolved by a service on {day} at {shop}."),
                    None => format!("Resolved by a service on {day}."),
                }
            }
        }
    }
}

/// An open recall as the disclosures page prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisclosedRecall {
    pub campaign_number: Option<String>,
    pub title: String,
    /// Says that NHTSA listed the recall for a broader model line, when it
    /// did.
    pub line_note: Option<String>,
}

/// One of the three lists of a [`Disclosures`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Accidents,
    OpenIncidents,
    OpenRecalls,
}

/// The disclosures of one vehicle.
#[derive(Debug)]
pub struct Disclosures {
    /// The vehicle's name.
    pub name: String,
    /// The year, make, model and trim, as [`vehicle_svc::description`] writes
    /// them.
    pub description: Option<String>,
    pub vin: Option<String>,
    /// The day the lists were read.
    pub as_of: NaiveDate,
    /// Every incident of the category `accident`, resolved or not, oldest
    /// first, with an unknown date last.
    pub accidents: Vec<DisclosedIncident>,
    /// Every unresolved incident that is neither a note nor an accident, in
    /// the same order. An open accident is in `accidents` only.
    pub open_incidents: Vec<DisclosedIncident>,
    /// Every recall that reads `open` or `planned`, oldest first.
    pub open_recalls: Vec<DisclosedRecall>,
}

impl Disclosures {
    /// The sentence that says what the page lists and when.
    #[must_use]
    pub fn statement(&self) -> String {
        format!(
            "This page lists what the owner's records hold about this car on {}.",
            super::date_label(self.as_of)
        )
    }

    /// The sentence that stands for `section` when it has no item, or none
    /// when it has one.
    #[must_use]
    pub fn empty_sentence(&self, section: Section) -> Option<&'static str> {
        let (empty, sentence) = match section {
            Section::Accidents => (self.accidents.is_empty(), "No accident is on record."),
            Section::OpenIncidents => (
                self.open_incidents.is_empty(),
                "No open incident is on record.",
            ),
            Section::OpenRecalls => (self.open_recalls.is_empty(), "No open recall is on record."),
        };
        empty.then_some(sentence)
    }
}

/// Reads the disclosures of vehicle `vehicle_id` as they stand on `today`. An
/// archived vehicle reads like any other.
///
/// # Errors
/// `NotFound` for a vehicle that does not exist.
pub async fn for_vehicle(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    today: NaiveDate,
) -> DomainResult<Disclosures> {
    let vehicle = vehicle_svc::require(db, vehicle_id).await?;
    let mut rows = incident_svc::list_rows(db, vehicle_id, None).await?;
    // A coarse date counts as the end of its span, as the incident lists
    // order it, and an unknown date comes after every dated incident.
    rows.sort_by_key(|i| {
        (
            i.occurred_at.is_none(),
            dates::newest_first_key(i.occurred_at),
            i.id,
        )
    });
    let accident_rows: Vec<&incident::Model> = rows
        .iter()
        .filter(|i| i.category == IncidentCategory::Accident)
        .collect();
    let mut repairs = repairs_of(db, &accident_rows).await?;
    let accidents = accident_rows
        .into_iter()
        .map(|i| {
            let standing = match (i.resolved, i.resolved_by_hand) {
                (false, _) => Standing::NotResolved,
                // The owner said so, whatever a service once resolved.
                (true, true) => Standing::Resolved,
                (true, false) => repairs
                    .remove(&i.id)
                    .map_or(Standing::Resolved, Standing::Repaired),
            };
            disclosed(i, standing)
        })
        .collect();
    let open_incidents = rows
        .iter()
        .filter(|i| i.category != IncidentCategory::Accident && upcoming::is_open_incident(i))
        .map(|i| disclosed(i, Standing::NotResolved))
        .collect();
    let open_recalls = upcoming::open_recalls(db, vehicle_id)
        .await?
        .into_iter()
        .map(|r| DisclosedRecall {
            line_note: r.searched_model.as_deref().map(recall::line_note),
            campaign_number: r.campaign_number,
            title: r.title,
        })
        .collect();
    Ok(Disclosures {
        name: vehicle.name.clone(),
        description: vehicle_svc::description(&vehicle),
        vin: vehicle.vin.as_deref().and_then(trim_to_none),
        as_of: today,
        accidents,
        open_incidents,
        open_recalls,
    })
}

fn disclosed(i: &incident::Model, standing: Standing) -> DisclosedIncident {
    DisclosedIncident {
        occurred_at: i.occurred_at,
        title: i.title.clone(),
        description: i.description.as_deref().and_then(trim_to_none),
        standing,
    }
}

// The latest resolving service of each of `accidents` that one resolved,
// read in at most three queries however many accidents there are.
async fn repairs_of(
    db: &impl ConnectionTrait,
    accidents: &[&incident::Model],
) -> DomainResult<HashMap<i32, Repair>> {
    let ids: Vec<i32> = accidents.iter().map(|i| i.id).collect();
    let pairs = incident_svc::resolvers_of_incidents(db, &ids).await?;
    if pairs.is_empty() {
        return Ok(HashMap::new());
    }
    let services: HashMap<i32, service_record::Model> = service_record::Entity::find()
        .filter(service_record::Column::Id.is_in(pairs.iter().map(|(_, s)| *s)))
        .all(db)
        .await?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    let shops = shop::refs(db, services.values().filter_map(|s| s.shop_id)).await?;
    let mut latest: HashMap<i32, &service_record::Model> = HashMap::new();
    for (incident_id, service_id) in pairs {
        let Some(service) = services.get(&service_id) else {
            continue;
        };
        let key = |s: &service_record::Model| (s.service_date, s.id);
        if latest
            .get(&incident_id)
            .is_none_or(|have| key(have) < key(service))
        {
            latest.insert(incident_id, service);
        }
    }
    Ok(latest
        .into_iter()
        .map(|(incident_id, s)| {
            let repair = Repair {
                service_date: s.service_date,
                shop_name: s
                    .shop_id
                    .and_then(|id| shops.get(&id))
                    .map(|r| r.name.clone()),
            };
            (incident_id, repair)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        error::DomainError,
        inputs::{
            incident::{NewIncident, UpdateIncident, When},
            service_record::NewServiceRecord,
            shop::ShopChoice,
            work_item::NewWorkItem,
        },
        services::{recall::RecallStatus, service_record as service_svc, work_item},
        test_support::{
            add_shop, assert_empty, date, seed_recall, seed_recall_under, seed_vehicle, test_db,
        },
    };

    const TODAY: &str = "2026-12-11";

    async fn read(db: &DatabaseConnection, v: i32) -> Disclosures {
        for_vehicle(db, v, date(TODAY)).await.unwrap()
    }

    async fn add(
        db: &DatabaseConnection,
        v: i32,
        category: IncidentCategory,
        title: &str,
        when: impl Into<When>,
    ) -> i32 {
        let input = NewIncident {
            category,
            title: title.into(),
            occurred_at: when.into(),
            ..Default::default()
        };
        incident_svc::create(db, v, input)
            .await
            .unwrap()
            .incident
            .id
    }

    fn day(literal: &str) -> When {
        When::At(date::<EventDate>(literal))
    }

    fn titles(list: &[DisclosedIncident]) -> Vec<&str> {
        list.iter().map(|i| i.title.as_str()).collect()
    }

    async fn mark_resolved(db: &DatabaseConnection, v: i32, id: i32) {
        let update = UpdateIncident {
            resolved: Some(true),
            ..Default::default()
        };
        incident_svc::update(db, v, id, update).await.unwrap();
    }

    #[tokio::test]
    async fn an_accident_is_listed_open_or_resolved_and_never_among_the_open_incidents() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let acc = IncidentCategory::Accident;
        add(&db, v, acc, "Open accident", day("2026-01-01")).await;
        let fixed = add(&db, v, acc, "Fixed accident", day("2025-01-01")).await;
        mark_resolved(&db, v, fixed).await;
        let d = read(&db, v).await;
        assert_eq!(titles(&d.accidents), ["Fixed accident", "Open accident"]);
        assert_eq!(d.accidents[0].status_line(), "Resolved.");
        assert_eq!(d.accidents[1].status_line(), "Not resolved.");
        assert_empty(&d.open_incidents);
    }

    #[tokio::test]
    async fn an_open_incident_is_listed_unless_it_is_a_note_resolved_or_an_accident() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        add(
            &db,
            v,
            IncidentCategory::Leak,
            "Oil leak",
            day("2026-02-01"),
        )
        .await;
        add(&db, v, IncidentCategory::Note, "A note", day("2026-02-02")).await;
        let done = add(
            &db,
            v,
            IncidentCategory::Noise,
            "Fixed noise",
            day("2026-02-03"),
        )
        .await;
        mark_resolved(&db, v, done).await;
        let d = read(&db, v).await;
        assert_eq!(titles(&d.open_incidents), ["Oil leak"]);
        assert_empty(&d.accidents);
    }

    #[tokio::test]
    async fn incidents_read_oldest_first_with_coarse_dates_at_the_end_of_their_span() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let acc = IncidentCategory::Accident;
        add(&db, v, acc, "Day", day("2025-06-15")).await;
        add(&db, v, acc, "Year", day("2025")).await;
        add(&db, v, acc, "Month", day("2025-06")).await;
        add(&db, v, acc, "Unknown", When::Unknown).await;
        add(&db, v, acc, "Early", day("2024-12-31")).await;
        let d = read(&db, v).await;
        assert_eq!(
            titles(&d.accidents),
            ["Early", "Day", "Month", "Year", "Unknown"]
        );
    }

    #[tokio::test]
    async fn a_resolved_accident_names_its_latest_service_and_that_services_shop() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let shop = add_shop(&db, "Body Works").await;
        let acc = IncidentCategory::Accident;
        let crash = add(&db, v, acc, "Crash", day("2025-01-01")).await;
        let by_hand = add(&db, v, acc, "By hand", day("2025-02-01")).await;
        mark_resolved(&db, v, by_hand).await;
        let mut ids = Vec::new();
        for (on, shop) in [("2025-03-01", None), ("2025-04-01", Some(shop))] {
            let input = NewServiceRecord {
                service_date: date(on),
                shop: shop.map(ShopChoice::Id),
                ..Default::default()
            };
            ids.push(service_svc::create(&db, v, input).await.unwrap().record.id);
        }
        let update = UpdateIncident {
            resolved_by_service_ids: Some(ids),
            ..Default::default()
        };
        incident_svc::update(&db, v, crash, update).await.unwrap();
        let d = read(&db, v).await;
        let repair = Repair {
            service_date: date("2025-04-01"),
            shop_name: Some("Body Works".into()),
        };
        assert_eq!(d.accidents[0].standing, Standing::Repaired(repair.clone()));
        assert_eq!(
            d.accidents[0].status_line(),
            "Resolved by a service on 2025-04-01 at Body Works."
        );
        let no_shop = Repair {
            shop_name: None,
            ..repair
        };
        let line = DisclosedIncident {
            standing: Standing::Repaired(no_shop),
            ..d.accidents[0].clone()
        };
        assert_eq!(line.status_line(), "Resolved by a service on 2025-04-01.");
        // An incident the owner resolved by hand has no service.
        assert_eq!(d.accidents[1].standing, Standing::Resolved);
    }

    #[tokio::test]
    async fn an_accident_closed_by_hand_after_a_service_resolved_it_names_no_service() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let service = crate::test_support::seed_service(&db, v).await;
        let crash = add(
            &db,
            v,
            IncidentCategory::Accident,
            "Crash",
            day("2025-01-01"),
        )
        .await;
        let link = |ids: Vec<i32>| UpdateIncident {
            resolved_by_service_ids: Some(ids),
            ..Default::default()
        };
        incident_svc::update(&db, v, crash, link(vec![service]))
            .await
            .unwrap();
        let d = read(&db, v).await;
        assert!(matches!(d.accidents[0].standing, Standing::Repaired(_)));
        // The owner reopens the incident and later closes it by hand; the
        // stored link to the service stays.
        let reopen = UpdateIncident {
            resolved: Some(false),
            ..Default::default()
        };
        incident_svc::update(&db, v, crash, reopen).await.unwrap();
        mark_resolved(&db, v, crash).await;
        let d = read(&db, v).await;
        assert_eq!(d.accidents[0].standing, Standing::Resolved);
    }

    #[tokio::test]
    async fn an_open_or_planned_recall_is_listed_and_a_done_or_not_applicable_one_is_not() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        seed_recall(&db, v, "A1", "Fuel pump").await;
        seed_recall_under(&db, v, "B2", "Airbag", Some("Golf")).await;
        let done = seed_recall(&db, v, "C3", "Done one").await;
        let na = seed_recall(&db, v, "D4", "Not mine").await;
        let planned = seed_recall(&db, v, "E5", "Planned one").await;
        for (id, status) in [
            (done, RecallStatus::Done),
            (na, RecallStatus::NotApplicable),
        ] {
            recall::set_status(&db, v, id, status).await.unwrap();
        }
        let job = NewWorkItem {
            title: "Fix it".into(),
            research_finding_id: Some(planned),
            ..Default::default()
        };
        work_item::create(&db, v, job).await.unwrap();
        let d = read(&db, v).await;
        let listed: Vec<&str> = d.open_recalls.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(listed, ["Fuel pump", "Airbag", "Planned one"]);
        assert_eq!(d.open_recalls[0].campaign_number.as_deref(), Some("A1"));
        assert_eq!(d.open_recalls[0].line_note, None);
        assert_eq!(
            d.open_recalls[1].line_note.as_deref(),
            Some(recall::line_note("Golf").as_str())
        );
    }

    #[tokio::test]
    async fn an_empty_list_has_its_sentence_and_a_full_one_has_none() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let d = read(&db, v).await;
        let empty = |d: &Disclosures| {
            [
                Section::Accidents,
                Section::OpenIncidents,
                Section::OpenRecalls,
            ]
            .map(|section| d.empty_sentence(section))
        };
        assert_eq!(
            empty(&d),
            [
                Some("No accident is on record."),
                Some("No open incident is on record."),
                Some("No open recall is on record.")
            ]
        );
        assert_eq!(
            d.statement(),
            "This page lists what the owner's records hold about this car on 2026-12-11."
        );
        add(&db, v, IncidentCategory::Accident, "Crash", When::Unknown).await;
        seed_recall(&db, v, "A1", "Fuel pump").await;
        add(&db, v, IncidentCategory::Leak, "Leak", When::Unknown).await;
        let d = read(&db, v).await;
        assert_eq!(empty(&d), [None, None, None]);
    }

    #[tokio::test]
    async fn a_missing_vehicle_is_not_found() {
        let db = test_db().await;
        let err = for_vehicle(&db, 999, date(TODAY)).await.unwrap_err();
        assert!(matches!(err, DomainError::NotFound(_)), "{err:?}");
    }
}
