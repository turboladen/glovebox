//! What is waiting for a shop trip: the maintenance that is due, the planned
//! jobs on no appointment, and the open recalls and incidents.

use std::collections::HashMap;

use chrono::NaiveDate;
use sea_orm::*;
use serde::Serialize;

use crate::{
    dates::EventDate,
    entities::incident::IncidentCategory,
    error::DomainResult,
    services::{
        checklist,
        reminders::{self, DueStatus, RemindersResponse},
        upcoming,
        work_item::PlannedItem,
    },
};

/// Everything on one vehicle that is not yet on an appointment.
///
/// A maintenance item, recall or incident that a planned job covers names
/// that job in `job_id`. One whose job is on an appointment is left out,
/// because the appointment already lists the job.
#[derive(Debug, Serialize)]
pub struct Waiting {
    /// The odometer reading the maintenance was judged against.
    pub estimated_mileage: i32,
    /// True when that reading is projected from older readings.
    pub mileage_is_estimate: bool,
    /// The date of the newest reading behind it.
    pub mileage_as_of: NaiveDate,
    /// Schedule items that are overdue or due soon, overdue first.
    pub maintenance: Vec<WaitingMaintenance>,
    /// Counts the due schedule items left out because their job is on an
    /// appointment.
    pub maintenance_booked: usize,
    /// Planned jobs on no appointment, most urgent revisit first.
    pub jobs: Vec<WaitingJob>,
    /// Recalls that are `open` or `planned`.
    pub recalls: Vec<WaitingRecall>,
    /// Counts the open recalls left out because their job is on an appointment.
    pub recalls_booked: usize,
    /// Unresolved incidents, newest first, excluding notes.
    pub incidents: Vec<WaitingIncident>,
    /// Counts the open incidents left out because their job is on an
    /// appointment.
    pub incidents_booked: usize,
}

impl Waiting {
    /// Counts the `maintenance` rows that are overdue.
    #[must_use]
    pub fn overdue_count(&self) -> usize {
        self.count_with(DueStatus::Overdue)
    }

    /// Counts the `maintenance` rows that are due soon. With
    /// [`Self::overdue_count`] it adds up to the length of `maintenance`.
    #[must_use]
    pub fn due_soon_count(&self) -> usize {
        self.count_with(DueStatus::DueSoon)
    }

    fn count_with(&self, status: DueStatus) -> usize {
        self.maintenance
            .iter()
            .filter(|m| m.status == status)
            .count()
    }
}

/// Says how many items a list leaves out because their job is on an
/// appointment, such as `plus 2 on an appointment`, or `None` when it leaves
/// out none.
#[must_use]
pub fn booked_note(booked: usize) -> Option<String> {
    (booked > 0).then(|| format!("plus {booked} on an appointment"))
}

/// A schedule item that is overdue or due soon.
#[derive(Debug, Serialize)]
pub struct WaitingMaintenance {
    pub schedule_item_id: i32,
    pub name: String,
    /// The item is overdue or due soon; an ok item is not listed.
    pub status: DueStatus,
    pub due_at_miles: Option<i32>,
    pub due_at_date: Option<NaiveDate>,
    /// How far past or short of due the item is, as
    /// [`reminders::how_far`] words it.
    pub how_far: String,
    /// The date of the last service that did this item, when one is recorded.
    pub last_done: Option<NaiveDate>,
    /// The planned job that covers this item.
    pub job_id: Option<i32>,
}

/// A planned job that is on no appointment.
#[derive(Debug, Serialize)]
pub struct WaitingJob {
    pub id: i32,
    pub title: String,
    /// How close the job's revisit-by is. It is `None` when the job has no
    /// revisit date or mileage.
    pub revisit_status: Option<DueStatus>,
    pub est_cost_cents: Option<i32>,
    /// Counts the job's needs that are still open.
    pub needs_open: usize,
}

/// An open recall.
#[derive(Debug, Serialize)]
pub struct WaitingRecall {
    pub finding_id: i32,
    pub title: String,
    pub campaign_number: Option<String>,
    /// The NHTSA model line the recall was found under, as
    /// [`super::recall::RecallWithStatus::searched_model`] describes.
    pub searched_model: Option<String>,
    /// The planned job that covers this recall.
    pub job_id: Option<i32>,
}

/// An unresolved incident.
#[derive(Debug, Serialize)]
pub struct WaitingIncident {
    pub id: i32,
    pub title: String,
    pub category: IncidentCategory,
    /// The incident's date as stored, or `None` when it is unknown.
    pub occurred_at: Option<EventDate>,
    /// The planned job that covers this incident.
    pub job_id: Option<i32>,
}

// Whether a planned job covers something, and whether that job is booked.
enum Cover {
    None,
    Planned(i32),
    Booked,
}

impl Cover {
    // Judges the planned jobs that point at one thing. A job on an
    // appointment wins, because a planned job is only ever on an open one.
    fn of<'a>(jobs: impl Iterator<Item = &'a PlannedItem>) -> Self {
        let mut cover = Self::None;
        for job in jobs {
            if job.item.appointment_id.is_some() {
                return Self::Booked;
            }
            if matches!(cover, Self::None) {
                cover = Self::Planned(job.item.id);
            }
        }
        cover
    }

    // The row's `job_id`, or `None` for a row that is left out.
    fn job_id(self) -> Option<Option<i32>> {
        match self {
            Self::None => Some(None),
            Self::Planned(id) => Some(Some(id)),
            Self::Booked => None,
        }
    }
}

/// What is waiting on one vehicle as of `today`.
///
/// # Errors
/// `NotFound` for a vehicle that does not exist.
pub async fn waiting(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    today: chrono::NaiveDate,
) -> DomainResult<Waiting> {
    let reminders = reminders::calculate_reminders_on(db, vehicle_id, today).await?;
    let planned = upcoming::planned_work(db, vehicle_id, today).await?;
    from_parts(db, vehicle_id, &reminders, &planned).await
}

/// [`waiting`] from the vehicle's reminders and its planned jobs, for a
/// caller that has read both and uses them for something else as well.
/// `planned` is what [`upcoming::planned_work`] lists.
pub(crate) async fn from_parts(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    reminders: &RemindersResponse,
    planned: &[PlannedItem],
) -> DomainResult<Waiting> {
    let covering = |covers: fn(&PlannedItem, i32) -> bool, id: i32| {
        Cover::of(planned.iter().filter(move |job| covers(job, id))).job_id()
    };

    let due: Vec<_> = reminders
        .reminders
        .iter()
        .filter(|r| r.status.is_due())
        .collect();
    let maintenance: Vec<WaitingMaintenance> = due
        .iter()
        .filter_map(|r| {
            let job_id = covering(
                |job, id| job.item.schedule_item_id == Some(id),
                r.schedule_item.id,
            )?;
            Some(WaitingMaintenance {
                schedule_item_id: r.schedule_item.id,
                name: r.schedule_item.name.clone(),
                status: r.status,
                due_at_miles: r.due_at_miles,
                due_at_date: r.due_at_date,
                how_far: reminders::how_far(r.miles_remaining, r.days_remaining),
                last_done: r.last_service.as_ref().map(|s| s.date),
                job_id,
            })
        })
        .collect();

    let open_recalls = upcoming::open_recalls(db, vehicle_id).await?;
    let recalls_open = open_recalls.len();
    let recalls: Vec<WaitingRecall> = open_recalls
        .into_iter()
        .filter_map(|r| {
            let job_id = covering(
                |job, id| job.item.research_finding_id == Some(id),
                r.finding_id,
            )?;
            Some(WaitingRecall {
                finding_id: r.finding_id,
                title: r.title,
                campaign_number: r.campaign_number,
                searched_model: r.searched_model,
                job_id,
            })
        })
        .collect();

    let open_incidents = upcoming::open_incidents(db, vehicle_id).await?;
    let incidents_open = open_incidents.len();
    let incidents: Vec<WaitingIncident> = open_incidents
        .into_iter()
        .filter_map(|i| {
            // A job that addresses several incidents covers each of them.
            let job_id = covering(|job, id| job.item.incident_ids.contains(&id), i.id)?;
            Some(WaitingIncident {
                id: i.id,
                title: i.title,
                category: i.category,
                occurred_at: i.occurred_at,
                job_id,
            })
        })
        .collect();

    let unbooked: Vec<&PlannedItem> = planned
        .iter()
        .filter(|p| p.item.appointment_id.is_none())
        .collect();
    let needs_open: HashMap<i32, usize> =
        checklist::open_needs_by_job(db, unbooked.iter().map(|p| p.item.job.clone()).collect())
            .await?;
    let jobs = unbooked
        .into_iter()
        .map(|p| WaitingJob {
            needs_open: needs_open.get(&p.item.id).copied().unwrap_or(0),
            id: p.item.id,
            title: p.item.title.clone(),
            revisit_status: p.revisit_status,
            est_cost_cents: p.item.est_cost_cents,
        })
        .collect();

    Ok(Waiting {
        estimated_mileage: reminders.estimated_mileage,
        mileage_is_estimate: reminders.mileage_is_estimate,
        mileage_as_of: reminders.mileage_as_of,
        maintenance_booked: due.len() - maintenance.len(),
        maintenance,
        jobs,
        recalls_booked: recalls_open - recalls.len(),
        recalls,
        incidents_booked: incidents_open - incidents.len(),
        incidents,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entities::{model_template, work_item::JobStatus},
        error::DomainError,
        inputs::{
            appointment::NewAppointment,
            incident::{NewIncident, When},
            mileage::NewMileageEntry,
            need::NewNeed,
            work_item::{NewWorkItem, UpdateWorkItem},
        },
        services::{
            appointment, incident as incident_svc, mileage, need, nhtsa::RecallInfo, recall,
            research, work_item as work_item_svc,
        },
        test_support::{VehicleFixture, test_db},
    };

    fn work(title: &str) -> NewWorkItem {
        NewWorkItem {
            title: title.into(),
            ..Default::default()
        }
    }

    fn recall_info(campaign: &str) -> RecallInfo {
        RecallInfo {
            campaign_number: campaign.into(),
            manufacturer: None,
            title: format!("Recall {campaign}"),
            summary: None,
            consequence: None,
            remedy: None,
            report_date: None,
            component: None,
            action_number: None,
        }
    }

    // A GTI on the seeded schedule at 64,000 miles, where the 60k spark plugs
    // are overdue.
    async fn gti_at_64k(db: &DatabaseConnection) -> i32 {
        let template_id = model_template::Entity::find()
            .filter(model_template::Column::Model.eq("Golf GTI"))
            .one(db)
            .await
            .unwrap()
            .expect("seeded GTI template")
            .id;
        let v = VehicleFixture::new()
            .model_template_id(template_id)
            .purchase_date("2017-03-05")
            .purchase_mileage(40)
            .insert_id(db)
            .await;
        mileage::create(
            db,
            v,
            NewMileageEntry {
                mileage: 64000,
                recorded_at: Some(crate::services::today().into()),
                source: None,
                notes: None,
            },
        )
        .await
        .unwrap();
        v
    }

    // A job planned against a platform item that the model template shadows
    // by name covers the template's reminder, and leaves it once booked.
    #[tokio::test]
    async fn a_job_on_a_shadowed_platform_item_covers_the_template_reminder() {
        use crate::entities::maintenance_schedule_item as item;

        let db = test_db().await;
        let v = gti_at_64k(&db).await;
        let platform_plugs = item::Entity::find()
            .filter(item::Column::Name.eq("Spark Plugs"))
            .filter(item::Column::PlatformId.is_not_null())
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let template_id = crate::services::vehicle::require(&db, v)
            .await
            .unwrap()
            .model_template_id
            .unwrap();
        let template_plugs = item::ActiveModel {
            model_template_id: Set(Some(template_id)),
            name: Set("Spark Plugs".into()),
            interval_miles: Set(Some(60_000)),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap()
        .id;

        let planned = job(
            &db,
            v,
            NewWorkItem {
                schedule_item_id: Some(platform_plugs.id),
                ..work("Plugs")
            },
        )
        .await;
        let w = waiting(&db, v, crate::services::today()).await.unwrap();
        let plugs = w
            .maintenance
            .iter()
            .find(|m| m.name == "Spark Plugs")
            .expect("the plugs are due");
        assert_eq!(
            (plugs.schedule_item_id, plugs.job_id),
            (template_plugs, Some(planned))
        );

        let a = open_appointment(&db, v).await;
        work_item_svc::update(
            &db,
            v,
            planned,
            UpdateWorkItem {
                appointment_id: Some(Some(a)),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let w = waiting(&db, v, crate::services::today()).await.unwrap();
        assert!(w.maintenance.iter().all(|m| m.name != "Spark Plugs"));
    }

    async fn job(db: &DatabaseConnection, v: i32, input: NewWorkItem) -> i32 {
        work_item_svc::create(db, v, input).await.unwrap().id
    }

    async fn open_appointment(db: &DatabaseConnection, v: i32) -> i32 {
        appointment::create(
            db,
            v,
            NewAppointment {
                purpose: "Shop trip".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id
    }

    async fn incident(
        db: &DatabaseConnection,
        v: i32,
        category: IncidentCategory,
        title: &str,
    ) -> i32 {
        incident_svc::create(
            db,
            v,
            NewIncident {
                category,
                title: title.into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .incident
        .id
    }

    // The waiting list keeps an incident's date as stored, newest first with
    // a month as its end, and puts one with no date last.
    #[tokio::test]
    async fn incidents_keep_a_coarse_or_unknown_date_and_list_the_unknown_last() {
        let db = test_db().await;
        let v = gti_at_64k(&db).await;
        for (title, when) in [
            ("Hum", When::Unknown),
            ("Rattle", When::At(crate::test_support::date("2025-10"))),
            ("Drip", When::At(crate::test_support::date("2025-10-31"))),
        ] {
            let input = NewIncident {
                category: IncidentCategory::Noise,
                title: title.into(),
                occurred_at: when,
                ..Default::default()
            };
            incident_svc::create(&db, v, input).await.unwrap();
        }
        let w = waiting(&db, v, crate::services::today()).await.unwrap();
        let listed: Vec<(&str, Option<String>)> = w
            .incidents
            .iter()
            .map(|i| (i.title.as_str(), i.occurred_at.map(|at| at.to_string())))
            .collect();
        assert_eq!(
            listed,
            [
                ("Drip", Some("2025-10-31".into())),
                ("Rattle", Some("2025-10".into())),
                ("Hum", None)
            ]
        );
    }

    fn plugs(w: &Waiting) -> Option<&WaitingMaintenance> {
        w.maintenance.iter().find(|m| m.name == "Spark Plugs")
    }

    #[tokio::test]
    async fn maintenance_lists_only_items_that_are_overdue_or_due_soon() {
        let db = test_db().await;
        let v = gti_at_64k(&db).await;

        let w = waiting(&db, v, crate::services::today()).await.unwrap();

        assert!(!w.maintenance.is_empty());
        assert!(w.maintenance.iter().all(|m| m.status.is_due()));
        let all = reminders::calculate_reminders(&db, v).await.unwrap();
        let due = all.reminders.iter().filter(|r| r.status.is_due()).count();
        assert!(
            due < all.reminders.len(),
            "the fixture has items not yet due"
        );
        assert_eq!(w.maintenance.len(), due);

        let plugs = plugs(&w).expect("spark plugs are overdue");
        assert_eq!(plugs.status, DueStatus::Overdue);
        assert_eq!(plugs.due_at_miles, Some(60040));
        assert!(
            plugs.how_far.starts_with("3,960 mi over"),
            "{}",
            plugs.how_far
        );
        assert_eq!((plugs.last_done, plugs.job_id), (None, None));
        assert_eq!((w.estimated_mileage, w.mileage_is_estimate), (64000, false));
        assert_eq!(w.mileage_as_of, crate::services::today());
    }

    #[tokio::test]
    async fn jobs_lists_every_planned_job_on_no_appointment_most_urgent_first() {
        let db = test_db().await;
        let v = gti_at_64k(&db).await;
        let appt = open_appointment(&db, v).await;
        let wiper = job(
            &db,
            v,
            NewWorkItem {
                est_cost_cents: Some(2500),
                ..work("Rear wiper")
            },
        )
        .await;
        job(
            &db,
            v,
            NewWorkItem {
                revisit_by_miles: Some(63000),
                ..work("Replace N80 valve")
            },
        )
        .await;
        job(
            &db,
            v,
            NewWorkItem {
                appointment_id: Some(appt),
                ..work("Booked brakes")
            },
        )
        .await;
        let finished = job(&db, v, work("Already done")).await;
        work_item_svc::update(
            &db,
            v,
            finished,
            UpdateWorkItem {
                status: Some(JobStatus::Done),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        need::add(
            &db,
            v,
            wiper,
            NewNeed {
                name: "Blade".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let w = waiting(&db, v, crate::services::today()).await.unwrap();

        let rows: Vec<_> = w
            .jobs
            .iter()
            .map(|j| (j.title.as_str(), j.revisit_status, j.needs_open))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("Replace N80 valve", Some(DueStatus::Overdue), 0),
                ("Rear wiper", None, 1),
            ]
        );
        assert_eq!(w.jobs[1].est_cost_cents, Some(2500));
    }

    #[tokio::test]
    async fn a_covered_item_names_its_job_and_a_booked_one_is_left_out() {
        let db = test_db().await;
        let v = gti_at_64k(&db).await;
        let plugs_id = plugs(&waiting(&db, v, crate::services::today()).await.unwrap())
            .unwrap()
            .schedule_item_id;
        let recalls = research::record_recalls(&db, v, &[recall_info("A1"), recall_info("B2")])
            .await
            .unwrap()
            .recalls;
        recall::set_status(&db, v, recalls[1].finding_id, recall::RecallStatus::Done)
            .await
            .unwrap();
        let leak = incident(
            &db,
            v,
            IncidentCategory::ShopObservation,
            "Seeping valve cover",
        )
        .await;
        incident(&db, v, IncidentCategory::Note, "Fact").await;
        // One job addresses the leak and the smell it may cause.
        let smell = incident(&db, v, IncidentCategory::Noise, "Oil smell").await;

        let plug_job = job(
            &db,
            v,
            NewWorkItem {
                schedule_item_id: Some(plugs_id),
                ..work("Do the plugs")
            },
        )
        .await;
        let recall_job = job(
            &db,
            v,
            NewWorkItem {
                research_finding_id: Some(recalls[0].finding_id),
                ..work("Recall A1")
            },
        )
        .await;
        let leak_job = job(
            &db,
            v,
            NewWorkItem {
                incident_ids: vec![leak, smell],
                ..work("Fix the leak")
            },
        )
        .await;

        let w = waiting(&db, v, crate::services::today()).await.unwrap();
        assert_eq!(plugs(&w).unwrap().job_id, Some(plug_job));
        assert_eq!(w.recalls.len(), 1, "the done recall is not waiting");
        assert_eq!(
            (w.recalls[0].title.as_str(), w.recalls[0].job_id),
            ("Recall A1", Some(recall_job))
        );
        assert_eq!(w.recalls[0].campaign_number.as_deref(), Some("A1"));
        // A note is not waiting, and the job covers both incidents.
        let mut incidents: Vec<(&str, Option<i32>)> = w
            .incidents
            .iter()
            .map(|i| (i.title.as_str(), i.job_id))
            .collect();
        incidents.sort_unstable();
        assert_eq!(
            incidents,
            [
                ("Oil smell", Some(leak_job)),
                ("Seeping valve cover", Some(leak_job))
            ]
        );
        assert_eq!(w.jobs.len(), 3);
        assert_eq!(
            (w.maintenance_booked, w.recalls_booked, w.incidents_booked),
            (0, 0, 0)
        );

        let appt = open_appointment(&db, v).await;
        for id in [plug_job, recall_job, leak_job] {
            work_item_svc::update(
                &db,
                v,
                id,
                UpdateWorkItem {
                    appointment_id: Some(Some(appt)),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }

        let w = waiting(&db, v, crate::services::today()).await.unwrap();
        assert!(plugs(&w).is_none());
        assert!(!w.maintenance.is_empty(), "other due items still wait");
        assert!(w.recalls.is_empty() && w.incidents.is_empty() && w.jobs.is_empty());
        assert_eq!(
            (w.maintenance_booked, w.recalls_booked, w.incidents_booked),
            (1, 1, 2)
        );
    }

    #[tokio::test]
    async fn the_overdue_and_due_soon_counts_add_up_to_the_maintenance_rows() {
        let db = test_db().await;
        let v = gti_at_64k(&db).await;

        // At 64,000 miles the eight items with an interval of 60,000 miles
        // or less, or of two years or less, are overdue. At 79,500 the four
        // items due at 80,000 are due soon as well.
        for (miles, counts) in [(64_000, (8, 0)), (79_500, (8, 4))] {
            if miles > 64_000 {
                mileage::create(
                    &db,
                    v,
                    NewMileageEntry {
                        mileage: miles,
                        recorded_at: Some(crate::services::today().into()),
                        source: None,
                        notes: None,
                    },
                )
                .await
                .unwrap();
            }

            let w = waiting(&db, v, crate::services::today()).await.unwrap();

            assert_eq!(
                (w.overdue_count(), w.due_soon_count()),
                counts,
                "{:?}",
                w.maintenance
            );
            assert_eq!(
                w.overdue_count() + w.due_soon_count(),
                w.maintenance.len(),
                "{:?}",
                w.maintenance
            );
        }
    }

    #[tokio::test]
    async fn a_vehicle_with_nothing_due_counts_none_overdue_and_none_due_soon() {
        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;

        let w = waiting(&db, v, crate::services::today()).await.unwrap();

        assert_eq!((w.overdue_count(), w.due_soon_count()), (0, 0));
    }

    #[test]
    fn booked_note_counts_what_a_list_leaves_out() {
        assert_eq!(booked_note(0), None);
        assert_eq!(booked_note(2).as_deref(), Some("plus 2 on an appointment"));
    }

    #[tokio::test]
    async fn a_vehicle_with_no_schedule_and_no_records_has_nothing_waiting() {
        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;

        let w = waiting(&db, v, crate::services::today()).await.unwrap();

        assert!(w.maintenance.is_empty() && w.jobs.is_empty());
        assert!(w.recalls.is_empty() && w.incidents.is_empty());
    }

    #[tokio::test]
    async fn a_missing_vehicle_is_not_found() {
        let db = test_db().await;
        assert!(matches!(
            waiting(&db, 999, crate::services::today())
                .await
                .unwrap_err(),
            DomainError::NotFound(_)
        ));
    }
}
