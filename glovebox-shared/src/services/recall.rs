//! Recalls: research findings with category `recall`, seen with a status that
//! says whether the work that addresses them is planned or done.
//!
//! A recall reads `done` when a service is linked to it, when the owner marked
//! it done, or when a job from it is done with none planned. It reads
//! `not_applicable` when the owner marked it so, `planned` when neither the
//! owner nor a service has settled it and a planned job addresses it, and
//! `open` otherwise.

use std::collections::HashMap;

use sea_orm::*;
use serde::Serialize;

use crate::{
    entities::{
        research_finding::{self, FindingCategory, FindingStatus},
        research_report, service_recall_link, service_record,
        work_item::{self, JobStatus},
    },
    error::{DomainError, DomainResult},
    services::incident::ServiceRef,
};

crate::vocab::vocabulary! {
    /// The statuses a caller can set with [`set_status`].
    // A recall also reads `planned`, which comes from a planned job and is
    // never set. No column stores these texts, so a filter on a finding's
    // status takes `stored()`, never the variant.
    pub enum RecallStatus {
        Open => "open",
        Done => "done",
        NotApplicable => "not_applicable",
    }
}

impl RecallStatus {
    /// The stored finding status that makes a recall with no service read as
    /// this status.
    fn stored(self) -> FindingStatus {
        match self {
            RecallStatus::Open => FindingStatus::New,
            RecallStatus::Done => FindingStatus::Completed,
            RecallStatus::NotApplicable => FindingStatus::Dismissed,
        }
    }

    /// The status a recall with no service reads from a stored finding
    /// status.
    fn from_stored(status: FindingStatus) -> Self {
        match status {
            FindingStatus::New => RecallStatus::Open,
            FindingStatus::Completed => RecallStatus::Done,
            FindingStatus::Dismissed => RecallStatus::NotApplicable,
        }
    }
}

crate::vocab::vocabulary! {
    /// The status a recall reads.
    // `planned` comes from a planned job while nothing has marked the recall
    // done or not applicable, and no caller can set it. No column stores
    // these texts either, and the finding's stored status uses others, so a
    // filter on it takes `RecallStatus::stored()`, never a variant of this.
    pub enum ShownRecallStatus {
        Open => "open",
        Planned => "planned",
        Done => "done",
        NotApplicable => "not_applicable",
    }
}

impl From<RecallStatus> for ShownRecallStatus {
    fn from(status: RecallStatus) -> Self {
        match status {
            RecallStatus::Open => Self::Open,
            RecallStatus::Done => Self::Done,
            RecallStatus::NotApplicable => Self::NotApplicable,
        }
    }
}

// What makes a recall read `done`. A service holds it whatever mark is
// stored, and a done job holds it only while no mark is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    ByService,
    ByDoneJob,
}

// The settable status a recall reads from its stored status and its links,
// with what holds it there when that is not the stored status. Both the
// lists and `set_status` go through this one rule.
fn settle(
    stored: RecallStatus,
    has_service: bool,
    done_job_only: bool,
) -> (RecallStatus, Option<Held>) {
    if has_service {
        (RecallStatus::Done, Some(Held::ByService))
    } else if stored == RecallStatus::Open && done_job_only {
        (RecallStatus::Done, Some(Held::ByDoneJob))
    } else {
        (stored, None)
    }
}

/// A recall as the owner sees it.
#[derive(Debug, Serialize)]
pub struct RecallWithStatus {
    pub finding_id: i32,
    /// The NHTSA campaign number, when the recall's source URL carries one.
    pub campaign_number: Option<String>,
    pub title: String,
    /// The NHTSA model line the recall was found under when it is not the
    /// vehicle's own model, such as `Golf` for a Golf GTI. A recall of the
    /// line may not apply to this car.
    pub searched_model: Option<String>,
    pub description: Option<String>,
    pub source_url: Option<String>,
    pub status: ShownRecallStatus,
    /// The work item that addresses or addressed this recall: the planned
    /// one when there is one, otherwise the latest completed one. Only a
    /// planned item makes `status` read `planned`.
    pub work_item_id: Option<i32>,
    /// The latest service linked to this recall, if any.
    pub done_service: Option<ServiceRef>,
    #[serde(skip)]
    settled: RecallStatus,
    #[serde(skip)]
    held: Option<Held>,
}

/// A recall as seen from a service that performed it.
#[derive(Clone, Debug, Serialize)]
pub struct RecallRef {
    pub finding_id: i32,
    pub campaign_number: Option<String>,
    pub title: String,
    /// The NHTSA model line the recall was found under, as
    /// [`RecallWithStatus::searched_model`] describes.
    pub searched_model: Option<String>,
}

/// Says that NHTSA listed a recall for a model line rather than the car's own
/// model: `Listed for the Golf line, so it may not apply to this car.`
#[must_use]
pub fn line_note(searched_model: &str) -> String {
    format!("Listed for the {searched_model} line, so it may not apply to this car.")
}

/// The value of the `nhtsaId` query parameter in a recall's source URL.
pub(crate) fn campaign_number(source_url: Option<&str>) -> Option<String> {
    let query = source_url?.split_once('?')?.1;
    let query = query.split('#').next().unwrap_or(query);
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("nhtsaId="))
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

fn not_found(finding_id: i32) -> DomainError {
    DomainError::NotFound(format!("Recall {finding_id} not found"))
}

/// Loads the findings behind `finding_ids` that are recalls on this vehicle.
/// A finding that does not exist, belongs to another vehicle or is not a
/// recall produces the same `NotFound`.
pub(crate) async fn require_recalls(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    finding_ids: &[i32],
) -> DomainResult<Vec<research_finding::Model>> {
    let report_ids: Vec<i32> = research_report::Entity::find()
        .filter(research_report::Column::VehicleId.eq(vehicle_id))
        .all(db)
        .await?
        .into_iter()
        .map(|r| r.id)
        .collect();
    let found: HashMap<i32, research_finding::Model> = research_finding::Entity::find()
        .filter(research_finding::Column::Id.is_in(finding_ids.to_vec()))
        .filter(research_finding::Column::ReportId.is_in(report_ids))
        .filter(research_finding::Column::Category.eq(FindingCategory::Recall))
        .all(db)
        .await?
        .into_iter()
        .map(|f| (f.id, f))
        .collect();
    finding_ids
        .iter()
        .map(|id| found.get(id).cloned().ok_or_else(|| not_found(*id)))
        .collect()
}

/// Attaches a status to each finding with a fixed number of queries.
async fn with_status(
    db: &impl ConnectionTrait,
    findings: Vec<research_finding::Model>,
) -> DomainResult<Vec<RecallWithStatus>> {
    if findings.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i32> = findings.iter().map(|f| f.id).collect();

    let links = service_recall_link::Entity::find()
        .filter(service_recall_link::Column::ResearchFindingId.is_in(ids.clone()))
        .all(db)
        .await?;
    let services: HashMap<i32, service_record::Model> = service_record::Entity::find()
        .filter(service_record::Column::Id.is_in(links.iter().map(|l| l.service_record_id)))
        .all(db)
        .await?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    let mut latest_service: HashMap<i32, &service_record::Model> = HashMap::new();
    for link in &links {
        let Some(service) = services.get(&link.service_record_id) else {
            continue;
        };
        let slot = latest_service
            .entry(link.research_finding_id)
            .or_insert(service);
        if (&service.service_date, service.id) > (&slot.service_date, slot.id) {
            *slot = service;
        }
    }

    // The planned item wins; otherwise the most recently completed one.
    let mut planned: HashMap<i32, i32> = HashMap::new();
    let mut completed: HashMap<i32, i32> = HashMap::new();
    for item in work_item::Entity::find()
        .filter(work_item::Column::ResearchFindingId.is_in(ids))
        .filter(work_item::Column::Status.is_in([JobStatus::Planned, JobStatus::Done]))
        .order_by_asc(work_item::Column::Id)
        .all(db)
        .await?
    {
        let Some(finding_id) = item.research_finding_id else {
            continue;
        };
        if item.status == JobStatus::Planned {
            planned.entry(finding_id).or_insert(item.id);
        } else {
            let slot = completed.entry(finding_id).or_insert(item.id);
            *slot = item.id;
        }
    }

    Ok(findings
        .into_iter()
        .map(|f| {
            let done_service = latest_service
                .get(&f.id)
                .map(|s| ServiceRef::from((*s).clone()));
            let planned_work_item_id = planned.get(&f.id).copied();
            let work_item_id = planned_work_item_id.or_else(|| completed.get(&f.id).copied());
            // A job set to done by hand has no service to link, so it settles
            // an open recall unless another job from it is planned.
            let done_job_only = planned_work_item_id.is_none() && completed.contains_key(&f.id);
            let (settled, held) = settle(
                RecallStatus::from_stored(f.status),
                done_service.is_some(),
                done_job_only,
            );
            let status = if settled == RecallStatus::Open && planned_work_item_id.is_some() {
                ShownRecallStatus::Planned
            } else {
                settled.into()
            };
            RecallWithStatus {
                finding_id: f.id,
                campaign_number: campaign_number(f.source_url.as_deref()),
                title: f.title,
                searched_model: f.searched_model,
                description: f.description,
                source_url: f.source_url,
                status,
                work_item_id,
                done_service,
                settled,
                held,
            }
        })
        .collect())
}

/// Every recall on the vehicle with its status, oldest first.
pub async fn list(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
) -> DomainResult<Vec<RecallWithStatus>> {
    let report_ids: Vec<i32> = research_report::Entity::find()
        .filter(research_report::Column::VehicleId.eq(vehicle_id))
        .all(db)
        .await?
        .into_iter()
        .map(|r| r.id)
        .collect();
    let findings = research_finding::Entity::find()
        .filter(research_finding::Column::ReportId.is_in(report_ids))
        .filter(research_finding::Column::Category.eq(FindingCategory::Recall))
        .order_by_asc(research_finding::Column::Id)
        .all(db)
        .await?;
    with_status(db, findings).await
}

/// [`list`] for a vehicle that must exist: a missing vehicle is a `NotFound`
/// rather than an empty list.
pub async fn list_for_vehicle(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
) -> DomainResult<Vec<RecallWithStatus>> {
    super::vehicle::require(db, vehicle_id).await?;
    list(db, vehicle_id).await
}

/// Sets a recall to `open`, `done` or `not_applicable` without a service.
/// A status the recall already reads stores nothing. `open` clears a mark of
/// `done` or `not_applicable`, and the recall then reads what its jobs say.
///
/// # Errors
/// `NotFound` for a finding that is not a recall on this vehicle. A recall
/// linked to a service reads `done` for as long as the link exists, so asking
/// it for another status is a `BadRequest`. So is asking a recall nobody
/// marked to read `open` while its job is done with none planned, because it
/// would go on reading `done`.
pub async fn set_status<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    finding_id: i32,
    status: RecallStatus,
) -> DomainResult<RecallWithStatus> {
    let txn = super::begin_write(db).await?;
    let finding = require_recalls(&txn, vehicle_id, &[finding_id])
        .await?
        .remove(0);

    // A caller that sends back the status it read must not turn a status a
    // job or a service decides into a stored one, which would outlast them.
    let current = with_status(&txn, vec![finding.clone()]).await?.remove(0);
    if current.settled == status {
        txn.commit().await?;
        return Ok(current);
    }

    match current.held {
        Some(Held::ByService) => {
            return Err(DomainError::BadRequest(format!(
                "Recall {finding_id} is linked to a service, so it stays done until that service \
                 is deleted"
            )));
        }
        // A done job holds only a recall with no mark, so `open` has no mark
        // to clear and nothing would change. Any other recall takes `open`,
        // which hands it back to its jobs.
        Some(Held::ByDoneJob) if status == RecallStatus::Open => {
            return Err(DomainError::BadRequest(format!(
                "Recall {finding_id} has a job marked done, so it stays done until that job is \
                 planned again or dropped"
            )));
        }
        Some(Held::ByDoneJob) | None => {}
    }

    let mut active: research_finding::ActiveModel = finding.into();
    active.status = Set(status.stored());
    active.updated_at = Set(super::now());
    let updated = active.update(&txn).await?;
    let read = with_status(&txn, vec![updated]).await?.remove(0);
    txn.commit().await?;
    Ok(read)
}

/// The ids among `finding_ids` whose findings are recalls, in one query.
/// Ownership is not checked; callers pass ids that are already vehicle-scoped.
pub(crate) async fn recall_ids_among(
    db: &impl ConnectionTrait,
    finding_ids: &[i32],
) -> DomainResult<Vec<i32>> {
    if finding_ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(research_finding::Entity::find()
        .filter(research_finding::Column::Id.is_in(finding_ids.to_vec()))
        .filter(research_finding::Column::Category.eq(FindingCategory::Recall))
        .all(db)
        .await?
        .into_iter()
        .map(|f| f.id)
        .collect())
}

/// Links a service to the recalls it performed, inside the caller's
/// transaction when there is one. Every id must be a recall on the vehicle,
/// and linking the same recall twice is a no-op.
pub(crate) async fn link_service(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    finding_ids: &[i32],
    service_record_id: i32,
) -> DomainResult<()> {
    let unique = super::dedup_ids(finding_ids);
    if unique.is_empty() {
        return Ok(());
    }
    require_recalls(db, vehicle_id, &unique).await?;
    for finding_id in unique {
        let exists = service_recall_link::Entity::find_by_id((service_record_id, finding_id))
            .one(db)
            .await?
            .is_some();
        if !exists {
            service_recall_link::ActiveModel {
                service_record_id: Set(service_record_id),
                research_finding_id: Set(finding_id),
            }
            .insert(db)
            .await?;
        }
    }
    Ok(())
}

/// Removes the links between a service and the recalls it performed: every
/// link when `only` is `None`, otherwise the links to the named recalls.
pub(crate) async fn unlink_from_service(
    db: &impl ConnectionTrait,
    service_record_id: i32,
    only: Option<&[i32]>,
) -> DomainResult<()> {
    let mut unlink = service_recall_link::Entity::delete_many()
        .filter(service_recall_link::Column::ServiceRecordId.eq(service_record_id));
    if let Some(finding_ids) = only {
        if finding_ids.is_empty() {
            return Ok(());
        }
        unlink = unlink
            .filter(service_recall_link::Column::ResearchFindingId.is_in(finding_ids.to_vec()));
    }
    unlink.exec(db).await?;
    Ok(())
}

/// The recalls a service stopped performing, by what became of them.
#[derive(Debug, Default)]
pub(crate) struct ReleasedRecalls {
    pub reopened: Vec<i32>,
    pub kept_done: Vec<i32>,
    /// Recalls that still read `done` because another service performs them.
    pub still_done_elsewhere: Vec<i32>,
    /// Recalls that still read `done` because a job filed from the recall is
    /// done and none is planned.
    pub still_done_by_job: Vec<i32>,
    /// Recalls the owner marked `not_applicable` that read so again.
    pub kept_not_applicable: Vec<i32>,
}

/// Applies the owner's choice to recalls a service no longer performs,
/// because it was deleted or corrected, on the caller's transaction. Call it
/// after [`unlink_from_service`] has removed the service's links to them (and
/// after any relink): a reopened recall that still reads `done` is one
/// another service, or this one again, performed, or one a done job filed
/// from it holds.
///
/// `DidNotHappen` resets a stored `done` mark to open and leaves a stored
/// `not_applicable` mark alone. `DoneAnotherWay` stores `done` over any mark.
pub(crate) async fn release_from_service(
    db: &impl ConnectionTrait,
    finding_ids: Vec<i32>,
    choice: super::service_record::CompletedWork,
) -> DomainResult<ReleasedRecalls> {
    let mut out = ReleasedRecalls::default();
    if finding_ids.is_empty() {
        return Ok(out);
    }
    let (shown, keeps_not_applicable) = match choice {
        super::service_record::CompletedWork::DidNotHappen => (RecallStatus::Open, true),
        super::service_record::CompletedWork::DoneAnotherWay => (RecallStatus::Done, false),
    };
    let mut rewrite = research_finding::Entity::update_many()
        .set(research_finding::ActiveModel {
            status: Set(shown.stored()),
            updated_at: Set(super::now()),
            ..Default::default()
        })
        .filter(research_finding::Column::Id.is_in(finding_ids.clone()));
    if keeps_not_applicable {
        // The owner's ruling that a recall does not apply to the car does
        // not depend on the invoice, so undoing the invoice leaves it.
        rewrite = rewrite
            .filter(research_finding::Column::Status.ne(RecallStatus::NotApplicable.stored()));
    }
    rewrite.exec(db).await?;
    if shown == RecallStatus::Done {
        out.kept_done = finding_ids;
        return Ok(out);
    }
    let findings = research_finding::Entity::find()
        .filter(research_finding::Column::Id.is_in(finding_ids))
        .order_by_asc(research_finding::Column::Id)
        .all(db)
        .await?;
    for recall in with_status(db, findings).await? {
        let bucket = match recall.status {
            ShownRecallStatus::Done if recall.held == Some(Held::ByDoneJob) => {
                &mut out.still_done_by_job
            }
            ShownRecallStatus::Done => &mut out.still_done_elsewhere,
            ShownRecallStatus::NotApplicable => &mut out.kept_not_applicable,
            ShownRecallStatus::Open | ShownRecallStatus::Planned => &mut out.reopened,
        };
        bucket.push(recall.finding_id);
    }
    Ok(out)
}

/// The recalls each of the given services performed, keyed by service id.
pub(crate) async fn load_performed(
    db: &impl ConnectionTrait,
    service_ids: &[i32],
) -> DomainResult<HashMap<i32, Vec<RecallRef>>> {
    let mut out: HashMap<i32, Vec<RecallRef>> = HashMap::new();
    if service_ids.is_empty() {
        return Ok(out);
    }
    let links = service_recall_link::Entity::find()
        .filter(service_recall_link::Column::ServiceRecordId.is_in(service_ids.to_vec()))
        .all(db)
        .await?;
    let findings: HashMap<i32, research_finding::Model> = research_finding::Entity::find()
        .filter(research_finding::Column::Id.is_in(links.iter().map(|l| l.research_finding_id)))
        .all(db)
        .await?
        .into_iter()
        .map(|f| (f.id, f))
        .collect();
    for link in links {
        if let Some(f) = findings.get(&link.research_finding_id) {
            out.entry(link.service_record_id)
                .or_default()
                .push(RecallRef {
                    finding_id: f.id,
                    campaign_number: campaign_number(f.source_url.as_deref()),
                    title: f.title.clone(),
                    searched_model: f.searched_model.clone(),
                });
        }
    }
    for refs in out.values_mut() {
        refs.sort_by_key(|r| r.finding_id);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entities::{
            mileage_log, part, service_record_line_item, service_record_line_item::WorkKind,
        },
        inputs::{
            finding::NewFinding,
            part::NewPart,
            service_record::{NewLineItem, NewServiceRecord},
            work_item::NewWorkItem,
        },
        services::{
            finding,
            nhtsa::RecallInfo,
            research,
            service_record::{self as service_svc, ServiceRecordWithLinks},
            work_item as work_item_svc,
        },
        test_support::{set_job_status, test_db},
        vocab::Vocabulary,
    };

    #[test]
    fn a_line_note_names_the_line() {
        assert_eq!(
            line_note("Golf"),
            "Listed for the Golf line, so it may not apply to this car."
        );
    }

    fn recall_info(campaign: &str, subject: &str) -> RecallInfo {
        RecallInfo {
            campaign_number: campaign.into(),
            manufacturer: None,
            title: subject.into(),
            summary: Some("Summary".into()),
            consequence: None,
            remedy: None,
            report_date: None,
            component: None,
            action_number: None,
        }
    }

    use crate::test_support::seed_vehicle;

    async fn plan_work_for_recall(
        db: &DatabaseConnection,
        vehicle_id: i32,
        finding_id: i32,
    ) -> work_item::Model {
        work_item_svc::create(
            db,
            vehicle_id,
            NewWorkItem {
                title: "Fix recall".into(),
                research_finding_id: Some(finding_id),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .job
    }

    fn service(date: &str) -> NewServiceRecord {
        NewServiceRecord {
            service_date: crate::test_support::date(date),
            ..Default::default()
        }
    }

    async fn record_service_with_recalls(
        db: &DatabaseConnection,
        vehicle_id: i32,
        date: &str,
        recall_finding_ids: Vec<i32>,
    ) -> ServiceRecordWithLinks {
        service_svc::create(
            db,
            vehicle_id,
            NewServiceRecord {
                recall_finding_ids: Some(recall_finding_ids),
                ..service(date)
            },
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn unlinking_removes_every_link_or_only_the_named_ones() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let a = seed_recall(&db, v, "24V001").await;
        let b = seed_recall(&db, v, "24V002").await;
        let svc = record_service_with_recalls(&db, v, "2026-11-01", vec![a, b])
            .await
            .record
            .id;
        let linked = || async {
            let mut ids: Vec<i32> = service_recall_link::Entity::find()
                .filter(service_recall_link::Column::ServiceRecordId.eq(svc))
                .all(&db)
                .await
                .unwrap()
                .into_iter()
                .map(|l| l.research_finding_id)
                .collect();
            ids.sort_unstable();
            ids
        };

        // An empty list names no recall, so it removes nothing.
        unlink_from_service(&db, svc, Some(&[])).await.unwrap();
        assert_eq!(linked().await, vec![a, b]);

        unlink_from_service(&db, svc, Some(&[a])).await.unwrap();
        assert_eq!(linked().await, vec![b]);

        unlink_from_service(&db, svc, None).await.unwrap();
        crate::test_support::assert_empty(&linked().await);
    }

    async fn seed_recall(db: &DatabaseConnection, vehicle_id: i32, campaign: &str) -> i32 {
        crate::test_support::seed_recall(db, vehicle_id, campaign, "Pump").await
    }

    async fn seed_non_recall(db: &DatabaseConnection, vehicle_id: i32) -> i32 {
        finding::file(
            db,
            vehicle_id,
            NewFinding {
                category: FindingCategory::SuggestedMaintenance,
                title: "Community fix".into(),
                description: None,
                source_url: None,
                severity: None,
            },
        )
        .await
        .unwrap()
        .id
    }

    #[tokio::test]
    async fn a_recall_moves_from_open_to_planned_to_done() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let found = [recall_info("24V110000", "Suction Jet Pump")];
        let check = research::record_recalls(&db, v, &found).await.unwrap();
        assert_eq!(
            (check.newly_found, check.recalls[0].status),
            (1, ShownRecallStatus::Open)
        );
        assert_eq!(
            check.recalls[0].campaign_number.as_deref(),
            Some("24V110000")
        );

        let item = plan_work_for_recall(&db, v, check.recalls[0].finding_id).await;
        let r = &list(&db, v).await.unwrap()[0];
        assert_eq!(
            (r.status, r.work_item_id),
            (ShownRecallStatus::Planned, Some(item.id))
        );

        let svc = record_service_with_recalls(&db, v, "2025-03-25", vec![r.finding_id]).await;
        let r = &list(&db, v).await.unwrap()[0];
        assert_eq!(r.status, ShownRecallStatus::Done);
        assert_eq!(
            r.done_service.as_ref().unwrap().service_date,
            crate::test_support::date("2025-03-25")
        );
        assert_eq!(r.done_service.as_ref().unwrap().id, svc.record.id);
        assert_eq!(svc.performed_recalls.len(), 1);
        assert_eq!(
            svc.performed_recalls[0].campaign_number.as_deref(),
            Some("24V110000")
        );
        let read = service_svc::get(&db, v, svc.record.id).await.unwrap();
        assert_eq!(read.performed_recalls[0].finding_id, r.finding_id);
    }

    #[tokio::test]
    async fn checking_again_reports_known_recalls_with_their_status_and_zero_new() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let found = [recall_info("24V110000", "Pump")];
        let first = research::record_recalls(&db, v, &found).await.unwrap();
        set_status(&db, v, first.recalls[0].finding_id, RecallStatus::Done)
            .await
            .unwrap();

        let second = research::record_recalls(&db, v, &found).await.unwrap();
        assert_eq!(second.newly_found, 0);
        assert_eq!(second.recalls.len(), 1);
        assert_eq!(second.recalls[0].status, ShownRecallStatus::Done);
    }

    #[tokio::test]
    async fn a_recall_can_be_marked_done_or_not_applicable_without_a_service() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let id = seed_recall(&db, v, "24V110000").await;
        assert_eq!(
            set_status(&db, v, id, RecallStatus::NotApplicable)
                .await
                .unwrap()
                .status,
            ShownRecallStatus::NotApplicable
        );
        assert_eq!(
            set_status(&db, v, id, RecallStatus::Done)
                .await
                .unwrap()
                .status,
            ShownRecallStatus::Done
        );
        assert_eq!(
            set_status(&db, v, id, RecallStatus::Open)
                .await
                .unwrap()
                .status,
            ShownRecallStatus::Open
        );
    }

    #[tokio::test]
    async fn a_recall_linked_to_a_service_cannot_be_reopened() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let id = seed_recall(&db, v, "24V110000").await;
        record_service_with_recalls(&db, v, "2025-03-25", vec![id]).await;
        for status in [RecallStatus::Open, RecallStatus::NotApplicable] {
            let err = set_status(&db, v, id, status).await.unwrap_err();
            assert!(
                matches!(&err, DomainError::BadRequest(m) if m.contains("linked to a service")),
                "got {err:?}"
            );
        }
        assert_eq!(
            list(&db, v).await.unwrap()[0].status,
            ShownRecallStatus::Done
        );
    }

    #[tokio::test]
    async fn a_recall_from_another_vehicle_or_a_non_recall_finding_is_not_found() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let other = seed_vehicle(&db).await;
        let foreign = seed_recall(&db, other, "24V999000").await;
        let note = seed_non_recall(&db, v).await;

        let missing = set_status(&db, v, 9999, RecallStatus::Done)
            .await
            .unwrap_err();
        for id in [foreign, note] {
            let err = set_status(&db, v, id, RecallStatus::Done)
                .await
                .unwrap_err();
            assert!(matches!(err, DomainError::NotFound(_)));
            assert_eq!(
                err.to_string().replace(&id.to_string(), "N"),
                missing.to_string().replace("9999", "N")
            );
        }
        assert_eq!(
            list(&db, other).await.unwrap()[0].status,
            ShownRecallStatus::Open
        );

        let sched = crate::entities::maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(v)),
            name: Set("Oil".into()),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap()
        .id;
        for id in [foreign, note, 9999] {
            let full = NewServiceRecord {
                mileage: Some(50_000),
                line_items: Some(vec![NewLineItem {
                    paid_by: None,
                    description: "Oil".into(),
                    work_kind: WorkKind::Maintenance,
                    quantity: None,
                    unit_cost_cents: None,
                    cost_cents: None,
                }]),
                parts: Some(vec![NewPart {
                    name: "Filter".into(),
                    ..Default::default()
                }]),
                schedule_item_ids: Some(vec![sched]),
                recall_finding_ids: Some(vec![id]),
                ..service("2026-11-12")
            };
            let err = service_svc::create(&db, v, full).await.unwrap_err();
            assert!(matches!(err, DomainError::NotFound(_)), "got {err:?}");
            assert_eq!(
                err.to_string().replace(&id.to_string(), "N"),
                missing.to_string().replace("9999", "N")
            );
            assert_eq!(service_record::Entity::find().count(&db).await.unwrap(), 0);
            assert_eq!(
                service_record_line_item::Entity::find()
                    .count(&db)
                    .await
                    .unwrap(),
                0
            );
            assert_eq!(part::Entity::find().count(&db).await.unwrap(), 0);
            assert_eq!(mileage_log::Entity::find().count(&db).await.unwrap(), 0);
            assert_eq!(
                service_recall_link::Entity::find()
                    .count(&db)
                    .await
                    .unwrap(),
                0
            );
        }
    }

    async fn shown(db: &DatabaseConnection, v: i32) -> (ShownRecallStatus, Option<i32>, bool) {
        let r = &list(db, v).await.unwrap()[0];
        (r.status, r.work_item_id, r.done_service.is_some())
    }

    // Status changes racing on one file from several pools all succeed: each
    // opens with the write lock, which a write to an FTS-indexed table needs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_status_changes_on_one_recall_all_succeed() {
        let (_dir, pools) = crate::test_support::race_pools().await;
        let first = &pools[0];
        let v = seed_vehicle(first).await;
        let id = seed_recall(first, v, "24V110000").await;

        let results = crate::test_support::race(&pools, |i, db| async move {
            let status = if i % 2 == 0 {
                RecallStatus::Done
            } else {
                RecallStatus::NotApplicable
            };
            set_status(&db, v, id, status).await.map(|_| ())
        })
        .await;

        assert!(results.iter().all(Result::is_ok), "{results:?}");
    }

    #[tokio::test]
    async fn a_recall_job_set_to_done_by_hand_reads_done_until_it_is_planned_again() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let id = seed_recall(&db, v, "24V110000").await;
        let item = plan_work_for_recall(&db, v, id).await;

        set_job_status(&db, v, item.id, JobStatus::Done).await;
        assert_eq!(
            shown(&db, v).await,
            (ShownRecallStatus::Done, Some(item.id), false)
        );

        set_job_status(&db, v, item.id, JobStatus::Planned).await;
        assert_eq!(
            shown(&db, v).await,
            (ShownRecallStatus::Planned, Some(item.id), false)
        );

        set_job_status(&db, v, item.id, JobStatus::Dropped).await;
        assert_eq!(shown(&db, v).await, (ShownRecallStatus::Open, None, false));
    }

    // A client that sends back the `done` it read must not pin the recall:
    // the status came from the job, and it follows the job back to planned.
    #[tokio::test]
    async fn a_status_sent_back_as_read_stores_nothing_and_follows_the_job() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let id = seed_recall(&db, v, "24V110000").await;
        let item = plan_work_for_recall(&db, v, id).await;
        set_job_status(&db, v, item.id, JobStatus::Done).await;

        let read = set_status(&db, v, id, RecallStatus::Done).await.unwrap();
        assert_eq!(read.status, ShownRecallStatus::Done);
        let stored = research_finding::Entity::find_by_id(id).one(&db).await;
        assert_eq!(stored.unwrap().unwrap().status, FindingStatus::New);

        set_job_status(&db, v, item.id, JobStatus::Planned).await;
        assert_eq!(
            shown(&db, v).await,
            (ShownRecallStatus::Planned, Some(item.id), false)
        );
    }

    #[tokio::test]
    async fn a_done_recall_job_does_not_override_a_recall_marked_not_applicable() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let id = seed_recall(&db, v, "24V110000").await;
        let item = plan_work_for_recall(&db, v, id).await;
        set_status(&db, v, id, RecallStatus::NotApplicable)
            .await
            .unwrap();

        set_job_status(&db, v, item.id, JobStatus::Done).await;
        assert_eq!(
            list(&db, v).await.unwrap()[0].status,
            ShownRecallStatus::NotApplicable
        );
    }

    #[tokio::test]
    async fn open_clears_a_mark_and_the_recall_reads_what_its_done_job_says() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let id = seed_recall(&db, v, "24V110000").await;
        let item = plan_work_for_recall(&db, v, id).await;
        set_job_status(&db, v, item.id, JobStatus::Done).await;

        // The job already makes the recall read `done`, so a `done` mark is
        // stored only when it replaces another mark.
        let not_applicable = &[RecallStatus::NotApplicable][..];
        let done = &[RecallStatus::NotApplicable, RecallStatus::Done][..];
        for marks in [not_applicable, done] {
            for mark in marks {
                set_status(&db, v, id, *mark).await.unwrap();
            }

            let read = set_status(&db, v, id, RecallStatus::Open).await.unwrap();
            assert_eq!(read.status, ShownRecallStatus::Done, "after {marks:?}");
            let stored = research_finding::Entity::find_by_id(id).one(&db).await;
            assert_eq!(
                stored.unwrap().unwrap().status,
                RecallStatus::Open.stored(),
                "after {marks:?}"
            );
        }

        // With no mark left to clear, the done job alone holds the recall.
        let err = set_status(&db, v, id, RecallStatus::Open)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("has a job marked done"), "{err}");
    }

    #[tokio::test]
    async fn open_clears_a_mark_and_the_recall_reads_planned_from_its_planned_job() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let id = seed_recall(&db, v, "24V110000").await;
        let item = plan_work_for_recall(&db, v, id).await;

        for mark in [RecallStatus::NotApplicable, RecallStatus::Done] {
            set_status(&db, v, id, mark).await.unwrap();
            let read = set_status(&db, v, id, RecallStatus::Open).await.unwrap();
            assert_eq!(
                (read.status, read.work_item_id),
                (ShownRecallStatus::Planned, Some(item.id)),
                "after {mark:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_recall_settled_by_a_done_job_cannot_be_set_back_to_open() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let id = seed_recall(&db, v, "24V110000").await;
        let item = plan_work_for_recall(&db, v, id).await;
        set_job_status(&db, v, item.id, JobStatus::Done).await;

        let err = set_status(&db, v, id, RecallStatus::Open)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("has a job marked done"), "{err}");
        set_status(&db, v, id, RecallStatus::NotApplicable)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn completing_a_recall_work_item_links_its_recall_once() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let id = seed_recall(&db, v, "24V110000").await;
        let item = plan_work_for_recall(&db, v, id).await;

        // The recall is named explicitly and also comes from the work item.
        let svc = service_svc::create(
            &db,
            v,
            NewServiceRecord {
                work_item_ids: Some(vec![item.id]),
                recall_finding_ids: Some(vec![id]),
                ..service("2025-03-25")
            },
        )
        .await
        .unwrap();
        assert_eq!(svc.performed_recalls.len(), 1);
        let r = &list(&db, v).await.unwrap()[0];
        assert_eq!(
            (r.status, r.work_item_id),
            (ShownRecallStatus::Done, Some(item.id))
        );
        assert_eq!(r.done_service.as_ref().unwrap().id, svc.record.id);
    }

    #[tokio::test]
    async fn completing_work_from_a_non_recall_finding_links_no_recall() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let tip = seed_non_recall(&db, v).await;
        let item = plan_work_for_recall(&db, v, tip).await;

        let svc = service_svc::create(
            &db,
            v,
            NewServiceRecord {
                work_item_ids: Some(vec![item.id]),
                ..service("2025-03-25")
            },
        )
        .await
        .unwrap();
        assert!(svc.performed_recalls.is_empty());
        assert_eq!(
            work_item_svc::get(&db, v, item.id).await.unwrap().status,
            JobStatus::Done
        );
        assert_eq!(
            service_recall_link::Entity::find()
                .count(&db)
                .await
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn a_mixed_batch_of_work_items_links_only_the_recall() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let recall_id = seed_recall(&db, v, "24V110000").await;
        let tip = seed_non_recall(&db, v).await;
        let from_recall = plan_work_for_recall(&db, v, recall_id).await;
        let from_tip = plan_work_for_recall(&db, v, tip).await;

        let svc = service_svc::create(
            &db,
            v,
            NewServiceRecord {
                work_item_ids: Some(vec![from_recall.id, from_tip.id]),
                ..service("2025-03-25")
            },
        )
        .await
        .unwrap();
        let linked: Vec<i32> = svc.performed_recalls.iter().map(|r| r.finding_id).collect();
        assert_eq!(linked, vec![recall_id]);
        assert_eq!(
            service_recall_link::Entity::find()
                .count(&db)
                .await
                .unwrap(),
            1
        );
    }

    #[test]
    fn a_stored_status_reads_back_as_the_status_that_wrote_it() {
        for status in RecallStatus::ALL.iter().copied() {
            assert_eq!(RecallStatus::from_stored(status.stored()), status);
        }
    }

    #[test]
    fn the_campaign_number_is_the_nhtsa_id_query_value() {
        assert_eq!(
            campaign_number(Some("https://www.nhtsa.gov/recalls?nhtsaId=20V123&x=1")),
            Some("20V123".into())
        );
        assert_eq!(campaign_number(Some("https://example.com/x")), None);
        assert_eq!(campaign_number(None), None);
    }
}
