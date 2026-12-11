//! The one-call answer to "what is coming for this car": scheduled
//! maintenance, the warranties, how worn the brakes and tires are, the to-do
//! list, open recalls, the findings still waiting and unresolved incidents.

use sea_orm::*;
use serde::Serialize;

use crate::{
    entities::{
        incident::{self, IncidentCategory},
        work_item::JobStatus,
    },
    error::DomainResult,
    services::{
        appointment::{self, AppointmentSummary},
        budget::{self, BudgetForecast},
        finding::{self, FindingView, OpenFindings},
        incident as incident_svc,
        milestone::{self, Milestone},
        recall::{self, RecallWithStatus},
        reminders::{self, DueStatus, RemindersResponse},
        warranty::{self, ListedWarranty},
        wear::{self, WearOutlook},
        work_item::{self, PlannedItem},
    },
};

/// Everything the owner should know is coming for one vehicle.
#[derive(Debug, Serialize)]
pub struct Upcoming {
    /// Scheduled maintenance with each item's status and the estimated
    /// mileage.
    #[serde(flatten)]
    pub reminders: RemindersResponse,
    /// Every warranty the vehicle holds with how it reads today, in
    /// [`warranty::list_on`] order. It is empty for a car with none.
    pub warranties: Vec<ListedWarranty>,
    /// The 12-month cost forecast.
    pub budget: BudgetForecast,
    /// The next mileage milestone (`70k service`) with the tracked items due
    /// by it, or `None` when nothing is due by it and nothing was done
    /// recently.
    pub milestone: Option<Milestone>,
    /// Each series of wear readings with its projection, most urgent first.
    pub wear: Vec<WearOutlook>,
    /// Open to-do items, most urgent revisit first. Items sharing a revisit
    /// status keep creation order, and items with no revisit status come last.
    pub planned_work: Vec<PlannedItem>,
    /// Recalls that are still `open` or `planned`.
    pub recalls: Vec<RecallWithStatus>,
    /// Findings that are not recalls and still wait for the owner: each reads
    /// `open`, or `planned` with its job on no appointment. The most severe
    /// come first, then the newest, and the list holds at most
    /// [`finding::OPEN_FINDINGS_SHOWN`].
    pub open_findings: Vec<FindingView>,
    /// How many findings wait, the ones `open_findings` leaves out included.
    pub open_findings_total: usize,
    /// Unresolved incidents, excluding notes.
    pub open_incidents: Vec<incident::Model>,
    /// Appointments still being prepared, soonest first, each with its open
    /// counts.
    pub appointments: Vec<AppointmentSummary>,
}

/// Answers "what is coming" for a vehicle in one read.
///
/// A vehicle with thin data still gets an answer: with no mileage readings
/// the mileage estimate falls back to the purchase mileage, with no schedule
/// template the reminders are empty, and a work item is judged on whichever
/// of its revisit date and revisit mileage it can be judged on.
///
/// The forecast in the answer looks `horizon` ahead.
///
/// Returns `NotFound` when the vehicle does not exist.
pub async fn upcoming(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    horizon: budget::Horizon,
) -> DomainResult<Upcoming> {
    // One date judges both the reminders and the planned work.
    let today = crate::services::today();
    let vehicle = super::vehicle::require(db, vehicle_id).await?;
    let reminders = reminders::calculate_reminders_for(db, &vehicle, today).await?;
    let planned_work = planned_work(db, vehicle_id, today).await?;
    let appointments = appointment::list(db, vehicle_id, false, today).await?;
    let budget = budget::forecast_from(&reminders, &planned_work, &appointments, today, horizon);
    let milestone = milestone::from_reminders(&reminders, today);
    let wear = wear::outlook(db, vehicle_id, &reminders, today).await?;
    let recalls = open_recalls(db, vehicle_id).await?;
    let OpenFindings {
        findings: open_findings,
        total: open_findings_total,
    } = finding::open(db, vehicle_id).await?;
    let open_incidents = open_incidents(db, vehicle_id).await?;
    let estimate = (reminders.estimated_mileage, reminders.avg_daily_miles);
    let warranties = warranty::list_for(db, &vehicle, Some(estimate), today).await?;

    Ok(Upcoming {
        reminders,
        warranties,
        budget,
        milestone,
        wear,
        planned_work,
        recalls,
        open_findings,
        open_findings_total,
        open_incidents,
        appointments,
    })
}

/// The vehicle's planned jobs, most urgent revisit first. Jobs sharing a
/// revisit status keep creation order, and jobs with no revisit status come
/// last.
pub(crate) async fn planned_work(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    today: chrono::NaiveDate,
) -> DomainResult<Vec<PlannedItem>> {
    let mut planned: Vec<PlannedItem> = work_item::list_with_status(db, vehicle_id, false, today)
        .await?
        .into_iter()
        .filter(|p| p.item.status == JobStatus::Planned)
        .collect();
    planned.sort_by_key(|p| {
        (
            p.revisit_status.map_or(u8::MAX, DueStatus::urgency_rank),
            p.item.id,
        )
    });
    Ok(planned)
}

/// The vehicle's recalls that are still `open` or `planned`.
pub(crate) async fn open_recalls(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
) -> DomainResult<Vec<RecallWithStatus>> {
    Ok(recall::list(db, vehicle_id)
        .await?
        .into_iter()
        .filter(|r| {
            matches!(
                r.status,
                recall::ShownRecallStatus::Open | recall::ShownRecallStatus::Planned
            )
        })
        .collect())
}

/// Whether the incident is unresolved and is not a note: the incidents that
/// are open for the Open work page, `whats_coming` and the disclosures.
pub(crate) fn is_open_incident(i: &incident::Model) -> bool {
    !i.resolved && i.category != IncidentCategory::Note
}

/// The vehicle's unresolved incidents, newest first, excluding notes.
pub(crate) async fn open_incidents(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
) -> DomainResult<Vec<incident::Model>> {
    Ok(incident_svc::list_rows(db, vehicle_id, Some(false))
        .await?
        .into_iter()
        .filter(is_open_incident)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entities::model_template,
        error::DomainError,
        inputs::{
            appointment::NewAppointment, incident::NewIncident, mileage::NewMileageEntry,
            need::NewNeed, todo::NewTodo, work_item::NewWorkItem,
        },
        services::{
            appointment, incident as incident_svc, mileage, need, nhtsa::RecallInfo, recall,
            research, todo, work_item as work_item_svc,
        },
        test_support::{VehicleFixture, date, test_db},
    };

    fn titles(items: &[PlannedItem]) -> Vec<&str> {
        items.iter().map(|p| p.item.title.as_str()).collect()
    }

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

    async fn gti_template_id(db: &sea_orm::DatabaseConnection) -> i32 {
        model_template::Entity::find()
            .filter(model_template::Column::Model.eq("Golf GTI"))
            .one(db)
            .await
            .unwrap()
            .expect("seeded GTI template")
            .id
    }

    #[tokio::test]
    async fn whats_coming_lists_open_appointments_with_counts() {
        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;
        let open = appointment::create(
            &db,
            v,
            NewAppointment {
                purpose: "60k service".into(),
                planned_date: Some(date("2026-12-01")),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let cancelled = appointment::create(
            &db,
            v,
            NewAppointment {
                purpose: "Detailing".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        appointment::cancel(&db, v, cancelled.id).await.unwrap();
        let job = work_item_svc::create(
            &db,
            v,
            NewWorkItem {
                appointment_id: Some(open.id),
                ..work("Brakes")
            },
        )
        .await
        .unwrap();
        need::add(
            &db,
            v,
            job.id,
            NewNeed {
                name: "Rear pads".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        todo::add(
            &db,
            v,
            NewTodo {
                title: "Bring wheel locks".into(),
                appointment_id: Some(open.id),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let got = upcoming(&db, v, budget::Horizon::default()).await.unwrap();
        assert_eq!(got.appointments.len(), 1);
        let a = &got.appointments[0];
        assert_eq!(a.appointment.id, open.id);
        assert_eq!(a.appointment.purpose, "60k service");
        assert_eq!(a.appointment.planned_date, Some(date("2026-12-01")));
        assert_eq!((a.jobs, a.needs_open, a.todos_open), (1, 1, 1));
        assert_eq!(
            serde_json::to_value(&got).unwrap()["appointments"][0]["needs_open"],
            1
        );
    }

    #[tokio::test]
    async fn upcoming_merges_schedule_planned_work_recalls_and_open_incidents() {
        let db = test_db().await;
        let template_id = gti_template_id(&db).await;
        let v = VehicleFixture::new()
            .model_template_id(template_id)
            .purchase_date("2017-03-05")
            .purchase_mileage(40)
            .insert_id(&db)
            .await;
        let today = crate::services::today();
        mileage::create(
            &db,
            v,
            NewMileageEntry {
                mileage: 64000,
                recorded_at: Some(today.into()),
                source: None,
                notes: None,
            },
        )
        .await
        .unwrap();

        // Created in this order so creation order is the tiebreak within a group.
        work_item_svc::create(
            &db,
            v,
            NewWorkItem {
                est_cost_cents: Some(2500),
                ..work("Rear wiper")
            },
        )
        .await
        .unwrap();
        work_item_svc::create(
            &db,
            v,
            NewWorkItem {
                est_cost_cents: Some(18000),
                revisit_by_miles: Some(63000),
                ..work("Replace N80 valve")
            },
        )
        .await
        .unwrap();
        let finished = work_item_svc::create(&db, v, work("Already done"))
            .await
            .unwrap();
        work_item_svc::update(
            &db,
            v,
            finished.id,
            crate::inputs::work_item::UpdateWorkItem {
                status: Some(JobStatus::Done),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let recalls = research::record_recalls(&db, v, &[recall_info("A1"), recall_info("B2")])
            .await
            .unwrap()
            .recalls;
        recall::set_status(&db, v, recalls[1].finding_id, recall::RecallStatus::Done)
            .await
            .unwrap();

        for (category, title) in [
            (IncidentCategory::ShopObservation, "Seeping valve cover"),
            (IncidentCategory::Note, "Fact"),
        ] {
            incident_svc::create(
                &db,
                v,
                NewIncident {
                    category,
                    title: title.into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }

        let u = upcoming(&db, v, budget::Horizon::default()).await.unwrap();
        assert!(
            u.reminders
                .reminders
                .iter()
                .any(|r| r.schedule_item.name == "Spark Plugs" && r.status == DueStatus::Overdue)
        );
        assert_eq!(
            titles(&u.planned_work),
            vec!["Replace N80 valve", "Rear wiper"]
        );
        assert_eq!(u.planned_work[0].revisit_status, Some(DueStatus::Overdue));
        assert_eq!(u.planned_work[1].revisit_status, None);
        assert_eq!(u.budget.planned_work_cents, 20500);
        assert_eq!(u.recalls.len(), 1);
        assert_eq!(u.recalls[0].status, super::recall::ShownRecallStatus::Open);
        assert_eq!(u.open_incidents.len(), 1);
        assert_eq!(u.open_incidents[0].title, "Seeping valve cover");
    }

    #[tokio::test]
    async fn planned_work_sorts_by_urgency_then_creation_order() {
        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;
        let far = crate::services::today() + chrono::Duration::days(400);
        let soon = crate::services::today() + chrono::Duration::days(10);
        for (title, date) in [
            ("no revisit", None),
            ("ok", Some(far)),
            ("soon", Some(soon)),
            ("late", Some(date("2020-01-01"))),
            ("also no revisit", None),
        ] {
            work_item_svc::create(
                &db,
                v,
                NewWorkItem {
                    revisit_by_date: date,
                    ..work(title)
                },
            )
            .await
            .unwrap();
        }
        let u = upcoming(&db, v, budget::Horizon::default()).await.unwrap();
        assert_eq!(
            titles(&u.planned_work),
            vec!["late", "soon", "ok", "no revisit", "also no revisit"]
        );
    }

    // A finding shows beside the recalls, never among them, and leaves once
    // it is dismissed.
    #[tokio::test]
    async fn upcoming_lists_a_waiting_finding_apart_from_the_recalls() {
        use crate::{
            entities::research_finding::FindingCategory,
            inputs::finding::{NewFinding, UpdateFinding},
            services::finding::{FiledFindingStatus, ShownFindingStatus},
        };

        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;
        research::record_recalls(&db, v, &[recall_info("24V110000")])
            .await
            .unwrap();
        let filed = finding::file(
            &db,
            v,
            NewFinding {
                category: FindingCategory::KnownIssue,
                title: "Water pump fails near 60k".into(),
                description: None,
                source_url: None,
                severity: None,
            },
        )
        .await
        .unwrap();

        let u = upcoming(&db, v, budget::Horizon::default()).await.unwrap();
        assert_eq!(u.recalls.len(), 1);
        assert_eq!(u.open_findings_total, 1);
        assert_eq!(u.open_findings[0].id, filed.id);
        assert_eq!(u.open_findings[0].status, ShownFindingStatus::Open);
        let json = serde_json::to_value(&u).unwrap();
        assert_eq!(
            json["open_findings"][0]["title"],
            "Water pump fails near 60k"
        );
        assert_eq!(json["open_findings_total"], 1);

        finding::update(
            &db,
            v,
            filed.id,
            UpdateFinding {
                status: Some(FiledFindingStatus::Dismissed),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let u = upcoming(&db, v, budget::Horizon::default()).await.unwrap();
        crate::test_support::assert_empty(&u.open_findings);
        assert_eq!((u.open_findings_total, u.recalls.len()), (0, 1));
    }

    #[tokio::test]
    async fn upcoming_works_for_a_bare_vehicle() {
        // No model template, no mileage readings, no purchase date, no records.
        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;
        let u = upcoming(&db, v, budget::Horizon::default()).await.unwrap();
        assert!(u.reminders.reminders.is_empty());
        assert!(u.planned_work.is_empty() && u.recalls.is_empty() && u.open_incidents.is_empty());
        crate::test_support::assert_empty(&u.open_findings);
        assert_eq!(u.open_findings_total, 0);
        assert_eq!(u.budget.planned_work_cents, 0);
    }

    #[tokio::test]
    async fn a_dated_revisit_is_judged_without_any_mileage() {
        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;
        work_item_svc::create(
            &db,
            v,
            NewWorkItem {
                revisit_by_date: Some(date("2020-01-01")),
                revisit_by_miles: Some(50000),
                ..work("Check mount")
            },
        )
        .await
        .unwrap();
        let u = upcoming(&db, v, budget::Horizon::default()).await.unwrap();
        assert_eq!(u.planned_work[0].revisit_status, Some(DueStatus::Overdue));
    }

    #[tokio::test]
    async fn upcoming_for_an_unknown_vehicle_is_not_found() {
        let db = test_db().await;
        let err = upcoming(&db, 9999, budget::Horizon::default())
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::NotFound(_)), "got {err:?}");
    }
}
