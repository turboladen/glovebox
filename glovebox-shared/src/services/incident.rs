//! Incidents: anything noticed about a vehicle, from a noise or a shop
//! observation to an accident, as one vehicle-scoped record with a
//! constrained category, dated followups, links to the services that noticed
//! and fixed it, and recurrence chains.

use sea_orm::*;
use serde::Serialize;

use super::service_record::CompletedWork;

use crate::{
    entities::{
        incident, incident_followup, incident_service_link, incident_service_link::LinkRole,
        service_record, work_item, work_item_incident,
    },
    error::{DomainError, DomainResult},
    inputs::incident::{IncidentFilter, NewFollowup, NewIncident, UpdateFollowup, UpdateIncident},
};

/// Fetch an incident scoped to its owning vehicle. A wrong-vehicle lookup is
/// indistinguishable from a nonexistent incident.
pub(crate) async fn require_incident(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    id: i32,
) -> DomainResult<incident::Model> {
    incident::Entity::find_by_id(id)
        .filter(incident::Column::VehicleId.eq(vehicle_id))
        .one(db)
        .await?
        .ok_or_else(|| DomainError::NotFound(format!("Incident {id} not found")))
}

/// A service record as seen from an incident: enough to name it without a
/// second lookup.
#[derive(Clone, Debug, Serialize)]
pub struct ServiceRef {
    pub id: i32,
    pub service_date: chrono::NaiveDate,
    pub description: Option<String>,
}

impl From<service_record::Model> for ServiceRef {
    fn from(s: service_record::Model) -> Self {
        Self {
            id: s.id,
            service_date: s.service_date,
            description: s.description,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct IncidentWithDetails {
    #[serde(flatten)]
    pub incident: incident::Model,
    pub followups: Vec<incident_followup::Model>,
    /// The service during which the incident was noticed, if recorded.
    pub noticed_during: Option<ServiceRef>,
    /// The services that fixed the incident, oldest first.
    pub resolved_by: Vec<ServiceRef>,
}

/// Builds the detail shape for each incident with five batched queries
/// (followups, noticing links, resolving links, resolving jobs, services)
/// regardless of how many incidents there are.
async fn with_details(
    db: &impl ConnectionTrait,
    incidents: Vec<incident::Model>,
) -> DomainResult<Vec<IncidentWithDetails>> {
    if incidents.is_empty() {
        return Ok(vec![]);
    }
    let incident_ids: Vec<i32> = incidents.iter().map(|i| i.id).collect();

    let followups = incident_followup::Entity::find()
        .filter(incident_followup::Column::IncidentId.is_in(incident_ids.clone()))
        .order_by_asc(incident_followup::Column::OccurredAt)
        .all(db)
        .await?;
    let noticed = incident_service_link::Entity::find()
        .filter(incident_service_link::Column::IncidentId.is_in(incident_ids.clone()))
        .filter(incident_service_link::Column::Role.eq(LinkRole::Noticed))
        .all(db)
        .await?;
    let resolvers = resolvers_of_incidents(db, &incident_ids).await?;
    let service_ids: Vec<i32> = noticed
        .iter()
        .map(|l| l.service_record_id)
        .chain(resolvers.iter().map(|(_, service_id)| *service_id))
        .collect();
    let services: std::collections::HashMap<i32, service_record::Model> = if service_ids.is_empty()
    {
        std::collections::HashMap::new()
    } else {
        service_record::Entity::find()
            .filter(service_record::Column::Id.is_in(service_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|s| (s.id, s))
            .collect()
    };

    Ok(incidents
        .into_iter()
        .map(|inc| {
            let service = |id: &i32| services.get(id).cloned().map(ServiceRef::from);
            let noticed_during = noticed
                .iter()
                .filter(|l| l.incident_id == inc.id)
                .find_map(|l| service(&l.service_record_id));
            let mut resolved_by: Vec<ServiceRef> = resolvers
                .iter()
                .filter(|(incident_id, _)| *incident_id == inc.id)
                .filter_map(|(_, service_id)| service(service_id))
                .collect();
            resolved_by.sort_by(|a, b| (&a.service_date, a.id).cmp(&(&b.service_date, b.id)));
            IncidentWithDetails {
                followups: followups
                    .iter()
                    .filter(|f| f.incident_id == inc.id)
                    .cloned()
                    .collect(),
                incident: inc,
                noticed_during,
                resolved_by,
            }
        })
        .collect())
}

/// Links an incident to a service record in the given role, inside the
/// caller's transaction when there is one. Both ids must belong to the
/// vehicle; a wrong-vehicle id reads as nonexistent.
///
/// The `resolved` role also marks the incident resolved, and linking the same
/// service twice is a no-op. An incident can be noticed during only one
/// service, so a second `noticed` link is a `BadRequest`.
pub(crate) async fn link_service(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    incident_id: i32,
    service_record_id: i32,
    role: LinkRole,
) -> DomainResult<()> {
    let inc = require_incident(db, vehicle_id, incident_id).await?;
    super::service_record::require(db, vehicle_id, service_record_id).await?;

    let existing = incident_service_link::Entity::find()
        .filter(incident_service_link::Column::IncidentId.eq(incident_id))
        .filter(incident_service_link::Column::Role.eq(role))
        .all(db)
        .await?;
    if existing
        .iter()
        .any(|l| l.service_record_id == service_record_id)
    {
        return Ok(());
    }
    if role == LinkRole::Noticed && !existing.is_empty() {
        return Err(DomainError::BadRequest(format!(
            "Incident {incident_id} was already noticed during another service"
        )));
    }

    incident_service_link::ActiveModel {
        incident_id: Set(incident_id),
        service_record_id: Set(service_record_id),
        role: Set(role),
    }
    .insert(db)
    .await?;

    if role == LinkRole::Resolved && !inc.resolved {
        let mut active: incident::ActiveModel = inc.into();
        set_resolution(&mut active, Resolution::ByService);
        active.updated_at = Set(super::now());
        active.update(db).await?;
    }
    Ok(())
}

/// Each `(incident_id, service_id)` pair in which the service resolved one of
/// `incident_ids`: the stored `resolved` links and the jobs addressing the
/// incident that a service completes. The pairs are sorted and each appears
/// once.
pub(crate) async fn resolvers_of_incidents(
    db: &impl ConnectionTrait,
    incident_ids: &[i32],
) -> DomainResult<Vec<(i32, i32)>> {
    if incident_ids.is_empty() {
        return Ok(Vec::new());
    }
    let stored = incident_service_link::Entity::find()
        .filter(incident_service_link::Column::IncidentId.is_in(incident_ids.to_vec()));
    let jobs = work_item_incident::Column::IncidentId.is_in(incident_ids.to_vec());
    resolvers(db, stored, jobs).await
}

/// Each `(incident_id, service_id)` pair in which one of `service_ids`
/// resolved an incident: the stored `resolved` links and every incident of
/// each job the service completes. The pairs are sorted and each appears once.
pub(crate) async fn resolvers_of_services(
    db: &impl ConnectionTrait,
    service_ids: &[i32],
) -> DomainResult<Vec<(i32, i32)>> {
    if service_ids.is_empty() {
        return Ok(Vec::new());
    }
    let stored = incident_service_link::Entity::find()
        .filter(incident_service_link::Column::ServiceRecordId.is_in(service_ids.to_vec()));
    let jobs = work_item::Column::CompletedServiceId.is_in(service_ids.to_vec());
    resolvers(db, stored, jobs).await
}

/// Each `(incident_id, service_id)` pair in which a completed job that
/// `jobs` keeps addresses the incident and names the service.
async fn completed_job_pairs(
    db: &impl ConnectionTrait,
    jobs: impl sea_query::IntoCondition,
) -> DomainResult<Vec<(i32, i32)>> {
    Ok(work_item_incident::Entity::find()
        .select_only()
        .column(work_item_incident::Column::IncidentId)
        .column(work_item::Column::CompletedServiceId)
        .inner_join(work_item::Entity)
        .filter(work_item::Column::CompletedServiceId.is_not_null())
        .filter(jobs)
        .into_tuple()
        .all(db)
        .await?)
}

// A job's incidents are read from the job and never stored as links to the
// service, so a stored `resolved` link always means the invoice named the
// incident, and taking the job off the service leaves that link alone.
async fn resolvers(
    db: &impl ConnectionTrait,
    stored: Select<incident_service_link::Entity>,
    jobs: impl sea_query::IntoCondition,
) -> DomainResult<Vec<(i32, i32)>> {
    let mut pairs: Vec<(i32, i32)> = stored
        .filter(incident_service_link::Column::Role.eq(LinkRole::Resolved))
        .all(db)
        .await?
        .into_iter()
        .map(|l| (l.incident_id, l.service_record_id))
        .collect();
    pairs.extend(completed_job_pairs(db, jobs).await?);
    pairs.sort_unstable();
    pairs.dedup();
    Ok(pairs)
}

/// Marks each of the vehicle's incidents in `incident_ids` resolved and
/// stores no link. A wrong-vehicle id reads as nonexistent.
pub(crate) async fn mark_resolved(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    incident_ids: &[i32],
) -> DomainResult<()> {
    for &id in incident_ids {
        let inc = require_incident(db, vehicle_id, id).await?;
        if !inc.resolved {
            let mut active: incident::ActiveModel = inc.into();
            set_resolution(&mut active, Resolution::ByService);
            active.updated_at = Set(super::now());
            active.update(db).await?;
        }
    }
    Ok(())
}

/// Stores a `resolved` link between the incident and the service unless one
/// is stored already. The incident's `resolved` flag is left as it is.
pub(crate) async fn keep_resolver(
    db: &impl ConnectionTrait,
    incident_id: i32,
    service_id: i32,
) -> DomainResult<()> {
    let key = (incident_id, service_id, LinkRole::Resolved);
    if incident_service_link::Entity::find_by_id(key)
        .one(db)
        .await?
        .is_none()
    {
        incident_service_link::ActiveModel {
            incident_id: Set(incident_id),
            service_record_id: Set(service_id),
            role: Set(LinkRole::Resolved),
        }
        .insert(db)
        .await?;
    }
    Ok(())
}

/// Lists a vehicle's incidents newest first, keeping those the filter names
/// and at most `filter.limit` of them. An incident dated only to the day
/// counts as the end of that day, and the later-logged of two at the same
/// moment comes first.
///
/// # Errors
/// `NotFound` for a missing vehicle and `Invalid` for a limit of zero.
pub async fn list_filtered(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    filter: IncidentFilter,
) -> DomainResult<Vec<IncidentWithDetails>> {
    super::vehicle::require(db, vehicle_id).await?;
    super::validate_limit(filter.limit)?;
    let incidents = rows(db, vehicle_id, &filter).await?;
    with_details(db, incidents).await
}

/// The incident rows behind [`list_filtered`], without their followups and
/// service links, for a caller that reads only the incidents themselves. The
/// vehicle is not checked; an unknown one has no incidents.
pub(crate) async fn list_rows(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    resolved: Option<bool>,
) -> DomainResult<Vec<incident::Model>> {
    let filter = IncidentFilter {
        resolved,
        ..Default::default()
    };
    rows(db, vehicle_id, &filter).await
}

async fn rows(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    filter: &IncidentFilter,
) -> DomainResult<Vec<incident::Model>> {
    let mut query = incident::Entity::find().filter(incident::Column::VehicleId.eq(vehicle_id));
    if let Some(resolved) = filter.resolved {
        query = query.filter(incident::Column::Resolved.eq(resolved));
    }
    if let Some(category) = filter.category {
        query = query.filter(incident::Column::Category.eq(category));
    }
    let mut incidents = query.all(db).await?;
    // The stored text of a bare day sorts below every time on that day, and
    // a month's text below that month's days, so the rows are ordered and cut
    // in memory, the id breaking a tie.
    incidents
        .sort_by_key(|i| std::cmp::Reverse((crate::dates::newest_first_key(i.occurred_at), i.id)));
    if let Some(limit) = filter.limit {
        incidents.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    }
    Ok(incidents)
}

pub async fn get(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    id: i32,
) -> DomainResult<IncidentWithDetails> {
    let inc = require_incident(db, vehicle_id, id).await?;
    Ok(with_details(db, vec![inc])
        .await?
        .pop()
        .expect("one incident in, one detail out"))
}

/// Guard the cross-record links a create/update may carry: the same-vehicle
/// recurrence target. Wrong-vehicle references must be
/// indistinguishable from nonexistent ones.
async fn require_links_owned(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    recurrence_of_id: Option<i32>,
) -> DomainResult<()> {
    if let Some(recurrence_of_id) = recurrence_of_id {
        require_incident(db, vehicle_id, recurrence_of_id).await?;
    }
    Ok(())
}

/// How an incident came to read resolved. It is the only value behind the
/// `resolved` and `resolved_by_hand` columns, which `set_resolution` writes
/// together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resolution {
    Open,
    // The owner said so: `resolved: true`, or work taken off a service as
    // done another way. Undoing a service's work leaves the incident resolved.
    ByHand,
    // A service resolved it, by an invoice link or a completed job.
    ByService,
}

impl Resolution {
    // The table's CHECK refuses an open incident marked resolved by hand, so
    // reading one means the row did not come through this module.
    fn of(incident: &incident::Model) -> DomainResult<Self> {
        match (incident.resolved, incident.resolved_by_hand) {
            (false, false) => Ok(Self::Open),
            (true, true) => Ok(Self::ByHand),
            (true, false) => Ok(Self::ByService),
            (false, true) => Err(DomainError::Internal(format!(
                "incident {} is open and marked resolved by hand",
                incident.id
            ))),
        }
    }
}

fn set_resolution(active: &mut incident::ActiveModel, resolution: Resolution) {
    active.resolved = Set(resolution != Resolution::Open);
    active.resolved_by_hand = Set(resolution == Resolution::ByHand);
}

pub async fn create<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    input: NewIncident,
) -> DomainResult<IncidentWithDetails> {
    let txn = super::begin_write(db).await?;
    let db = &txn;
    super::vehicle::require(db, vehicle_id).await?;
    require_links_owned(db, vehicle_id, input.recurrence_of_id).await?;

    let model = incident::ActiveModel {
        vehicle_id: Set(vehicle_id),
        category: Set(input.category),
        title: Set(input.title),
        description: Set(input.description),
        odometer: Set(input.odometer),
        obd_codes: Set(input.obd_codes),
        notes: Set(input.notes),
        fault: Set(input.fault),
        other_party_name: Set(input.other_party_name),
        other_party_phone: Set(input.other_party_phone),
        other_party_email: Set(input.other_party_email),
        other_party_insurance: Set(input.other_party_insurance),
        other_party_policy_number: Set(input.other_party_policy_number),
        insurance_claim_number: Set(input.insurance_claim_number),
        insurance_adjuster: Set(input.insurance_adjuster),
        insurance_adjuster_phone: Set(input.insurance_adjuster_phone),
        recurrence_of_id: Set(input.recurrence_of_id),
        occurred_at: Set(input.occurred_at.resolve()),
        ..Default::default()
    };
    let inc = model.insert(&txn).await?;

    if let Some(sid) = input.noticed_during_service_id {
        link_service(&txn, vehicle_id, inc.id, sid, LinkRole::Noticed).await?;
    }
    for sid in super::dedup_ids(&input.resolved_by_service_ids.unwrap_or_default()) {
        link_service(&txn, vehicle_id, inc.id, sid, LinkRole::Resolved).await?;
    }

    let inc = require_incident(&txn, vehicle_id, inc.id).await?;
    let mut created = with_details(&txn, vec![inc]).await?;
    txn.commit().await?;

    Ok(created.pop().expect("one incident in, one detail out"))
}

/// Refuses a recurrence target that is the incident itself or that reaches it
/// through its own chain of recurrences.
async fn refuse_recurrence_cycle(
    db: &impl ConnectionTrait,
    id: i32,
    target: Option<i32>,
) -> DomainResult<()> {
    // An incident cannot be a recurrence of itself — directly or through a
    // chain. Walk the proposed target's ancestors; if `id` appears, linking
    // would close a cycle and the first feature that traverses recurrence
    // chains would loop forever. Chains are short (bounded walk, one query
    // per hop), and the walk runs under the write lock so two updates at once
    // cannot close a cycle between them.
    if let Some(target) = target {
        if target == id {
            return Err(DomainError::BadRequest(
                "An incident cannot be a recurrence of itself".into(),
            ));
        }
        let mut cursor = Some(target);
        let mut hops = 0;
        while let Some(current) = cursor {
            if current == id {
                return Err(DomainError::BadRequest(
                    "Recurrence link would create a cycle".into(),
                ));
            }
            hops += 1;
            if hops > 100 {
                // Defensive bound: no legitimate chain is this long, and a
                // pre-existing cycle must not hang the guard itself.
                return Err(DomainError::BadRequest(
                    "Recurrence chain is too deep to link against".into(),
                ));
            }
            cursor = incident::Entity::find_by_id(current)
                .one(db)
                .await?
                .and_then(|i| i.recurrence_of_id);
        }
    }
    Ok(())
}

/// Sets on `active` each of the incident's own columns that `input` carries.
/// The resolution and the service links are not columns it sets.
fn apply_fields(active: &mut incident::ActiveModel, input: UpdateIncident) {
    if let Some(v) = input.category {
        active.category = Set(v);
    }
    if let Some(v) = input.title {
        active.title = Set(v);
    }
    if let Some(v) = input.description {
        active.description = Set(v);
    }
    if let Some(v) = input.odometer {
        active.odometer = Set(v);
    }
    if let Some(v) = input.occurred_at {
        active.occurred_at = Set(v);
    }
    if let Some(v) = input.obd_codes {
        active.obd_codes = Set(v);
    }
    if let Some(v) = input.notes {
        active.notes = Set(v);
    }
    if let Some(v) = input.fault {
        active.fault = Set(v);
    }
    if let Some(v) = input.other_party_name {
        active.other_party_name = Set(v);
    }
    if let Some(v) = input.other_party_phone {
        active.other_party_phone = Set(v);
    }
    if let Some(v) = input.other_party_email {
        active.other_party_email = Set(v);
    }
    if let Some(v) = input.other_party_insurance {
        active.other_party_insurance = Set(v);
    }
    if let Some(v) = input.other_party_policy_number {
        active.other_party_policy_number = Set(v);
    }
    if let Some(v) = input.insurance_claim_number {
        active.insurance_claim_number = Set(v);
    }
    if let Some(v) = input.insurance_adjuster {
        active.insurance_adjuster = Set(v);
    }
    if let Some(v) = input.insurance_adjuster_phone {
        active.insurance_adjuster_phone = Set(v);
    }
    if let Some(v) = input.total_repair_cost_cents {
        active.total_repair_cost_cents = Set(v);
    }
    if let Some(v) = input.deductible_cents {
        active.deductible_cents = Set(v);
    }
    if let Some(v) = input.insurance_payout_cents {
        active.insurance_payout_cents = Set(v);
    }
    if let Some(v) = input.recurrence_of_id {
        active.recurrence_of_id = Set(v);
    }
}

/// Replaces the incident's stored `resolved` links with one per service in
/// `sids`, and returns whether no service resolves the incident afterwards.
/// A service that completes a job addressing the incident is left as it is:
/// its stored link stays, and none is stored for it. The caller holds the
/// write transaction.
async fn replace_resolvers(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    incident_id: i32,
    sids: &[i32],
) -> DomainResult<bool> {
    let from_jobs: Vec<i32> =
        completed_job_pairs(db, work_item_incident::Column::IncidentId.eq(incident_id))
            .await?
            .into_iter()
            .map(|(_, sid)| sid)
            .collect();
    let cleared_all_resolvers = sids.is_empty() && from_jobs.is_empty();
    // The list cannot take off a service a job brings, so that service's
    // links stay as they are: a stored one keeps saying the invoice named
    // the incident, and none is stored for a list sent back from a read,
    // which names the service because the job does.
    let replaced: Vec<i32> = incident_service_link::Entity::find()
        .filter(incident_service_link::Column::IncidentId.eq(incident_id))
        .filter(incident_service_link::Column::Role.eq(LinkRole::Resolved))
        .all(db)
        .await?
        .into_iter()
        .map(|l| l.service_record_id)
        .filter(|sid| !from_jobs.contains(sid))
        .collect();
    if !replaced.is_empty() {
        incident_service_link::Entity::delete_many()
            .filter(incident_service_link::Column::IncidentId.eq(incident_id))
            .filter(incident_service_link::Column::Role.eq(LinkRole::Resolved))
            .filter(incident_service_link::Column::ServiceRecordId.is_in(replaced))
            .exec(db)
            .await?;
    }
    for sid in super::dedup_ids(sids) {
        if !from_jobs.contains(&sid) {
            link_service(db, vehicle_id, incident_id, sid, LinkRole::Resolved).await?;
        }
    }
    Ok(cleared_all_resolvers)
}

/// The resolution an update writes to the incident, or `None` when the stored
/// one stands.
async fn decide_resolution(
    db: &impl ConnectionTrait,
    inc: &incident::Model,
    resolved: Option<bool>,
    names_a_service: bool,
    cleared_all_resolvers: bool,
) -> DomainResult<Option<Resolution>> {
    // An explicit `resolved` wins over the flag the links just set. Closing
    // an open incident is the owner's word unless the call names the service
    // that fixed it, even while a completed job still names a service, since
    // the owner reopened the incident after that job. On a resolved incident
    // it is the owner's word only when no service resolves it, so a read
    // sent back marks nothing. Reopening does not read the stored pair, so
    // it also repairs a row that breaks the pair's rule.
    let resolution = match (resolved, Resolution::of(inc)) {
        (Some(false), _) => Some(Resolution::Open),
        (_, Err(broken)) => return Err(broken),
        (Some(true), Ok(Resolution::Open)) if names_a_service => Some(Resolution::ByService),
        (Some(true), Ok(Resolution::Open)) => Some(Resolution::ByHand),
        (Some(true), Ok(Resolution::ByService))
            if resolvers_of_incidents(db, &[inc.id]).await?.is_empty() =>
        {
            Some(Resolution::ByHand)
        }
        // Clearing the list takes the services away, and the owner's word
        // still stands.
        (None, Ok(Resolution::ByService)) if cleared_all_resolvers => Some(Resolution::Open),
        _ => None,
    };
    Ok(resolution)
}

pub async fn update<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    id: i32,
    mut input: UpdateIncident,
) -> DomainResult<IncidentWithDetails> {
    let txn = super::begin_write(db).await?;
    let db = &txn;
    let existing = require_incident(db, vehicle_id, id).await?;

    require_links_owned(db, vehicle_id, input.recurrence_of_id.flatten()).await?;
    refuse_recurrence_cycle(db, id, input.recurrence_of_id.flatten()).await?;

    let resolved = input.resolved;
    let noticed_during_service_id = input.noticed_during_service_id;
    let resolved_by_service_ids = input.resolved_by_service_ids.take();

    let mut active: incident::ActiveModel = existing.into();
    apply_fields(&mut active, input);
    active.updated_at = Set(super::now());

    let inc = active.update(&txn).await?;

    // Replacing the resolving services with none leaves nothing that resolved
    // the incident, so it reads as unresolved unless the caller says
    // otherwise, a completed job still resolves it or the owner resolved it
    // by hand.
    let names_a_service = resolved_by_service_ids
        .as_ref()
        .is_some_and(|sids| !sids.is_empty());
    let cleared_all_resolvers = match resolved_by_service_ids {
        Some(sids) => replace_resolvers(&txn, vehicle_id, inc.id, &sids).await?,
        None => false,
    };

    if let Some(noticed) = noticed_during_service_id {
        incident_service_link::Entity::delete_many()
            .filter(incident_service_link::Column::IncidentId.eq(inc.id))
            .filter(incident_service_link::Column::Role.eq(LinkRole::Noticed))
            .exec(&txn)
            .await?;
        if let Some(sid) = noticed {
            link_service(&txn, vehicle_id, inc.id, sid, LinkRole::Noticed).await?;
        }
    }

    let inc = require_incident(&txn, vehicle_id, inc.id).await?;
    let resolution =
        decide_resolution(&txn, &inc, resolved, names_a_service, cleared_all_resolvers).await?;
    let inc = if let Some(resolution) = resolution {
        let mut active: incident::ActiveModel = inc.into();
        set_resolution(&mut active, resolution);
        active.update(&txn).await?
    } else {
        inc
    };
    let mut updated = with_details(&txn, vec![inc]).await?;
    txn.commit().await?;

    Ok(updated.pop().expect("one incident in, one detail out"))
}

/// Delete an incident and its owned rows (followups, service links). An
/// incident that recurs from this one is kept and stops naming it. A job
/// planned for the incident is kept and stops naming it, without a change to
/// its `updated_at`.
pub async fn delete<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    id: i32,
) -> DomainResult<()> {
    let txn = super::begin_write(db).await?;
    let existing = require_incident(&txn, vehicle_id, id).await?;

    incident_followup::Entity::delete_many()
        .filter(incident_followup::Column::IncidentId.eq(existing.id))
        .exec(&txn)
        .await?;
    incident_service_link::Entity::delete_many()
        .filter(incident_service_link::Column::IncidentId.eq(existing.id))
        .exec(&txn)
        .await?;
    // The foreign key of `recurrence_of_id` would clear the column as well.
    // This update also moves the recurrence's `updated_at`.
    let stamp = super::now();
    incident::Entity::update_many()
        .set(incident::ActiveModel {
            recurrence_of_id: Set(None),
            updated_at: Set(stamp),
            ..Default::default()
        })
        .filter(incident::Column::RecurrenceOfId.eq(existing.id))
        .exec(&txn)
        .await?;
    // The foreign key of `work_item_incidents.incident_id` removes the
    // incident from every job that addresses it and leaves the jobs. Every
    // connection enforces foreign keys (`db::connect_options`).
    existing.delete(&txn).await?;

    txn.commit().await?;

    Ok(())
}

/// An optional text without its surrounding whitespace, where blank text
/// reads as absent.
fn blank_to_none(text: Option<&str>) -> Option<String> {
    text.and_then(super::trim_to_none)
}

/// Add a dated followup to the vehicle's incident. A blank `contact_method`,
/// `contact_with` or `notes` is stored as absent.
///
/// # Errors
/// `Invalid` for a blank summary, and `NotFound` for an incident that is
/// missing or belongs to another vehicle.
pub async fn create_followup<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    incident_id: i32,
    input: NewFollowup,
) -> DomainResult<incident_followup::Model> {
    super::validate_not_blank("summary", &input.summary)?;
    let txn = super::begin_write(db).await?;
    let db = &txn;
    // Verify the incident belongs to this vehicle before attaching a followup.
    require_incident(db, vehicle_id, incident_id).await?;

    let model = incident_followup::ActiveModel {
        incident_id: Set(incident_id),
        occurred_at: Set(input.occurred_at),
        contact_method: Set(blank_to_none(input.contact_method.as_deref())),
        contact_with: Set(blank_to_none(input.contact_with.as_deref())),
        summary: Set(input.summary),
        notes: Set(blank_to_none(input.notes.as_deref())),
        ..Default::default()
    };
    let out = model.insert(db).await?;
    txn.commit().await?;
    Ok(out)
}

/// Fetch a followup scoped to its incident and that incident's vehicle. A
/// followup of another incident or another vehicle is indistinguishable from
/// a nonexistent one.
async fn require_followup(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    incident_id: i32,
    id: i32,
) -> DomainResult<incident_followup::Model> {
    incident_followup::Entity::find_by_id(id)
        .filter(incident_followup::Column::IncidentId.eq(incident_id))
        .inner_join(incident::Entity)
        .filter(incident::Column::VehicleId.eq(vehicle_id))
        .one(db)
        .await?
        .ok_or_else(|| DomainError::NotFound(format!("Followup {id} not found")))
}

/// Correct a followup of the vehicle's incident and return the stored row.
/// Only the fields the input carries change, and a blank `contact_method`,
/// `contact_with` or `notes` clears that field.
///
/// # Errors
/// `Invalid` for a blank summary, and `NotFound` for a followup that is
/// missing or belongs to another incident or vehicle.
pub async fn update_followup<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    incident_id: i32,
    id: i32,
    input: UpdateFollowup,
) -> DomainResult<incident_followup::Model> {
    if let Some(summary) = &input.summary {
        super::validate_not_blank("summary", summary)?;
    }
    let txn = super::begin_write(db).await?;
    let existing = require_followup(&txn, vehicle_id, incident_id, id).await?;

    let mut active: incident_followup::ActiveModel = existing.clone().into();
    if let Some(v) = input.occurred_at {
        active.occurred_at = Set(v);
    }
    if let Some(v) = input.summary {
        active.summary = Set(v);
    }
    if let Some(v) = input.contact_method {
        active.contact_method = Set(blank_to_none(v.as_deref()));
    }
    if let Some(v) = input.contact_with {
        active.contact_with = Set(blank_to_none(v.as_deref()));
    }
    if let Some(v) = input.notes {
        active.notes = Set(blank_to_none(v.as_deref()));
    }
    // SeaORM refuses an update that sets no column, so a call that changes
    // nothing answers with the stored row.
    let out = if active.is_changed() {
        active.update(&txn).await?
    } else {
        existing
    };
    txn.commit().await?;
    Ok(out)
}

/// Delete one followup of the vehicle's incident, and return the id
/// [`super::undo::restore`] puts it back by. The incident and its other
/// followups are kept.
pub async fn delete_followup<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    incident_id: i32,
    id: i32,
) -> DomainResult<i32> {
    let txn = super::begin_write(db).await?;
    let followup = require_followup(&txn, vehicle_id, incident_id, id).await?;
    followup.clone().delete(&txn).await?;
    let snapshot = super::undo::Snapshot::IncidentFollowup { followup };
    let undo_id = super::undo::record(&txn, vehicle_id, &snapshot).await?;
    txn.commit().await?;
    Ok(undo_id)
}

/// Inserts a deleted followup again at its own id, while its incident is the
/// vehicle's. Runs inside the caller's transaction.
pub(crate) async fn put_back_followup(
    txn: &impl ConnectionTrait,
    vehicle_id: i32,
    followup: incident_followup::Model,
) -> DomainResult<incident_followup::Model> {
    let id = followup.id;
    let incident_id = followup.incident_id;
    require_incident(txn, vehicle_id, incident_id)
        .await
        .map_err(|err| {
            super::undo::parent_gone(err, || {
                format!("Incident {incident_id} is gone, so followup {id} cannot come back.")
            })
        })?;
    let row: incident_followup::ActiveModel = followup.clone().into();
    super::undo::insert_back(txn, row, || format!("Followup {id} is already back.")).await?;
    Ok(followup)
}

/// The incidents only this service resolves that still read resolved, oldest
/// first. An incident the owner marked resolved by hand is left out.
pub(crate) async fn resolved_by_service(
    txn: &impl ConnectionTrait,
    service_id: i32,
) -> DomainResult<Vec<incident::Model>> {
    let mut ids: Vec<i32> = resolvers_of_services(txn, &[service_id])
        .await?
        .into_iter()
        .map(|(incident_id, _)| incident_id)
        .collect();
    // Taking this service away changes neither an incident another service
    // also resolves nor one resolved by hand, so the owner is not asked
    // about either.
    let resolved_elsewhere: Vec<i32> = resolvers_of_incidents(txn, &ids)
        .await?
        .into_iter()
        .filter(|(_, by)| *by != service_id)
        .map(|(incident_id, _)| incident_id)
        .collect();
    ids.retain(|id| !resolved_elsewhere.contains(id));
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(incident::Entity::find()
        .filter(incident::Column::Id.is_in(ids))
        .filter(incident::Column::Resolved.eq(true))
        .filter(incident::Column::ResolvedByHand.eq(false))
        .order_by_asc(incident::Column::Id)
        .all(txn)
        .await?)
}

/// Each `(incident_id, service_id)` pair in which the invoice of one of
/// `service_ids` named the incident as fixed, which is to say each stored
/// `resolved` link of those services.
pub(crate) async fn named_resolved_by(
    db: &impl ConnectionTrait,
    service_ids: &[i32],
) -> DomainResult<Vec<(i32, i32)>> {
    if service_ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(incident_service_link::Entity::find()
        .filter(incident_service_link::Column::ServiceRecordId.is_in(service_ids.to_vec()))
        .filter(incident_service_link::Column::Role.eq(LinkRole::Resolved))
        .all(db)
        .await?
        .into_iter()
        .map(|l| (l.incident_id, l.service_record_id))
        .collect())
}

/// Replaces the incidents the invoice of `service_id` names as fixed with
/// `incident_ids`. Each one the list adds is marked resolved, one the
/// invoice already names keeps its flag, and so does one taken off the list,
/// which the caller settles. A wrong-vehicle id reads as nonexistent.
pub(crate) async fn replace_named(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    service_id: i32,
    incident_ids: &[i32],
) -> DomainResult<()> {
    incident_service_link::Entity::delete_many()
        .filter(incident_service_link::Column::ServiceRecordId.eq(service_id))
        .filter(incident_service_link::Column::Role.eq(LinkRole::Resolved))
        .filter(incident_service_link::Column::IncidentId.is_not_in(incident_ids.to_vec()))
        .exec(db)
        .await?;
    for id in super::dedup_ids(incident_ids) {
        link_service(db, vehicle_id, id, service_id, LinkRole::Resolved).await?;
    }
    Ok(())
}

/// Settles each incident in `alone`, which a service stops resolving and no
/// other service resolves, as [`resolved_by_service`] lists them. When the
/// work did not happen the incident reads unresolved, except one the owner
/// marked resolved by hand. When the work was done another way the incident
/// stays resolved on the owner's word and is marked resolved by hand.
pub(crate) async fn release_resolved(
    txn: &impl ConnectionTrait,
    alone: Vec<i32>,
    choice: CompletedWork,
) -> DomainResult<()> {
    if alone.is_empty() {
        return Ok(());
    }
    let mut settled = incident::ActiveModel {
        updated_at: Set(super::now()),
        ..Default::default()
    };
    // A marked incident already rests on the owner's word, so neither answer
    // changes it, and an unresolved one gains no marker.
    let unmarked = incident::Entity::update_many()
        .filter(incident::Column::Id.is_in(alone))
        .filter(incident::Column::Resolved.eq(true))
        .filter(incident::Column::ResolvedByHand.eq(false));
    set_resolution(
        &mut settled,
        match choice {
            CompletedWork::DidNotHappen => Resolution::Open,
            CompletedWork::DoneAnotherWay => Resolution::ByHand,
        },
    );
    unmarked.set(settled).exec(txn).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        dates::{DayOrTime, EventDate},
        entities::{incident::IncidentCategory, work_item, work_item::JobStatus},
        inputs::incident::When,
        test_support::{date, test_db},
        vocab::Vocabulary,
    };

    use crate::test_support::seed_vehicle;

    use crate::test_support::seed_service;

    fn new_incident(title: &str, category: IncidentCategory) -> NewIncident {
        NewIncident {
            category,
            title: title.into(),
            ..Default::default()
        }
    }

    // --- create/get/list -------------------------------------------------

    #[tokio::test]
    async fn create_then_get_round_trips() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let created = create(
            &db,
            vid,
            NewIncident {
                description: Some("front left".into()),
                odometer: Some(50_000),
                ..new_incident("Squeaky brakes", IncidentCategory::Noise)
            },
        )
        .await
        .unwrap();
        let fetched = get(&db, vid, created.incident.id).await.unwrap();
        assert_eq!(fetched.incident.title, "Squeaky brakes");
        assert_eq!(fetched.incident.category, IncidentCategory::Noise);
        assert!(!fetched.incident.resolved);
        crate::test_support::assert_empty(&fetched.followups);
        assert!(fetched.resolved_by.is_empty() && fetched.noticed_during.is_none());
    }

    #[tokio::test]
    async fn create_accident_category_carries_insurance_fields() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let created = create(
            &db,
            vid,
            NewIncident {
                fault: Some("other".into()),
                other_party_name: Some("J. Doe".into()),
                insurance_claim_number: Some("CLM-1".into()),
                ..new_incident("Rear-ended at a stoplight", IncidentCategory::Accident)
            },
        )
        .await
        .unwrap();
        let fetched = get(&db, vid, created.incident.id).await.unwrap();
        assert_eq!(fetched.incident.category, IncidentCategory::Accident);
        assert_eq!(fetched.incident.fault.as_deref(), Some("other"));
        assert_eq!(fetched.incident.other_party_name.as_deref(), Some("J. Doe"));
        assert_eq!(
            fetched.incident.insurance_claim_number.as_deref(),
            Some("CLM-1")
        );
    }

    #[tokio::test]
    async fn list_orders_by_occurred_at_desc() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        for (title, at) in [("older", "2026-01-01"), ("newer", "2026-06-01")] {
            create(
                &db,
                vid,
                NewIncident {
                    occurred_at: When::At(date(at)),
                    ..new_incident(title, IncidentCategory::Note)
                },
            )
            .await
            .unwrap();
        }
        let listed = list_filtered(&db, vid, IncidentFilter::default())
            .await
            .unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].incident.title, "newer");
        assert_eq!(listed[1].incident.title, "older");
    }

    #[tokio::test]
    async fn an_incident_keeps_a_month_a_year_or_no_date_as_given() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        for (when, stored) in [
            (When::At(date("2025-10")), Some("2025-10")),
            (When::At(date("2025")), Some("2025")),
            (When::Unknown, None),
        ] {
            let created = create(
                &db,
                vid,
                NewIncident {
                    occurred_at: when,
                    ..new_incident("Rattle", IncidentCategory::Noise)
                },
            )
            .await
            .unwrap();
            let fetched = get(&db, vid, created.incident.id).await.unwrap();
            assert_eq!(
                fetched
                    .incident
                    .occurred_at
                    .map(|at| at.to_string())
                    .as_deref(),
                stored
            );
            let json = serde_json::to_value(&fetched).unwrap();
            assert_eq!(json["occurred_at"], serde_json::json!(stored));
        }
    }

    // A date nobody gave is the current time, as `save_note` relies on.
    #[tokio::test]
    async fn an_incident_given_no_date_is_dated_now() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let created = create(&db, vid, new_incident("Note", IncidentCategory::Note))
            .await
            .unwrap();
        let at = created.incident.occurred_at.expect("a date");
        assert!(matches!(at, EventDate::Exact(DayOrTime::Time(_))), "{at}");
        assert_eq!(at.first_day(), crate::services::today());
    }

    // A month or a year counts as the end of its span, an unknown date comes
    // after every known one, and the limit cuts after that order.
    #[tokio::test]
    async fn a_list_orders_a_coarse_date_by_its_end_and_an_unknown_one_last() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        for (title, when) in [
            ("unknown", When::Unknown),
            ("day", When::At(date("2025-10-20 08:00:00"))),
            ("month", When::At(date("2025-10"))),
            ("year", When::At(date("2025"))),
            ("later unknown", When::Unknown),
            ("november", When::At(date("2025-11-01"))),
        ] {
            create(
                &db,
                vid,
                NewIncident {
                    occurred_at: when,
                    ..new_incident(title, IncidentCategory::Noise)
                },
            )
            .await
            .unwrap();
        }
        let titles = |listed: Vec<IncidentWithDetails>| -> Vec<String> {
            listed.into_iter().map(|i| i.incident.title).collect()
        };
        let all = list_filtered(&db, vid, IncidentFilter::default())
            .await
            .unwrap();
        assert_eq!(
            titles(all),
            [
                "year",
                "november",
                "month",
                "day",
                "later unknown",
                "unknown"
            ]
        );
        let first = IncidentFilter {
            limit: Some(3),
            ..Default::default()
        };
        assert_eq!(
            titles(list_filtered(&db, vid, first).await.unwrap()),
            ["year", "november", "month"]
        );
    }

    #[tokio::test]
    async fn an_update_sets_a_month_or_marks_the_date_unknown() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let inc = create(&db, vid, new_incident("Rattle", IncidentCategory::Noise))
            .await
            .unwrap()
            .incident
            .id;
        let month = UpdateIncident {
            occurred_at: Some(Some(date("2025-10"))),
            ..Default::default()
        };
        let updated = update(&db, vid, inc, month).await.unwrap();
        assert_eq!(updated.incident.occurred_at, Some(date("2025-10")));

        let untouched = UpdateIncident {
            title: Some("Rattle over bumps".into()),
            ..Default::default()
        };
        let updated = update(&db, vid, inc, untouched).await.unwrap();
        assert_eq!(updated.incident.occurred_at, Some(date("2025-10")));

        let unknown = UpdateIncident {
            occurred_at: Some(None),
            ..Default::default()
        };
        let updated = update(&db, vid, inc, unknown).await.unwrap();
        assert_eq!(updated.incident.occurred_at, None);
        assert_eq!(get(&db, vid, inc).await.unwrap().incident.occurred_at, None);
    }

    #[tokio::test]
    async fn get_missing_is_not_found() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        assert!(matches!(
            get(&db, vid, 999).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn get_wrong_vehicle_is_not_found() {
        let db = test_db().await;
        let v1 = seed_vehicle(&db).await;
        let v2 = seed_vehicle(&db).await;
        let inc = create(&db, v1, new_incident("t", IncidentCategory::General))
            .await
            .unwrap();
        assert!(matches!(
            get(&db, v2, inc.incident.id).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn every_category_is_stored_and_read_back() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        for category in IncidentCategory::ALL {
            let made = create(&db, vid, new_incident("t", *category))
                .await
                .unwrap();
            assert_eq!(made.incident.category, *category);
        }
        assert_eq!(
            list_filtered(&db, vid, IncidentFilter::default())
                .await
                .unwrap()
                .len(),
            IncidentCategory::ALL.len()
        );
    }

    // --- update ------------------------------------------------------------

    #[tokio::test]
    async fn update_toggles_resolved_and_clears_description() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let inc = create(
            &db,
            vid,
            NewIncident {
                description: Some("d".into()),
                ..new_incident("T", IncidentCategory::Noise)
            },
        )
        .await
        .unwrap();
        let updated = update(
            &db,
            vid,
            inc.incident.id,
            UpdateIncident {
                resolved: Some(true),
                description: Some(None),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(updated.incident.resolved);
        assert_eq!(updated.incident.description, None);

        let reopened = update(
            &db,
            vid,
            inc.incident.id,
            UpdateIncident {
                resolved: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(!reopened.incident.resolved);
    }

    #[tokio::test]
    async fn update_sets_insurance_costs() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let inc = create(&db, vid, new_incident("crash", IncidentCategory::Accident))
            .await
            .unwrap();
        let updated = update(
            &db,
            vid,
            inc.incident.id,
            UpdateIncident {
                total_repair_cost_cents: Some(Some(123_450)),
                deductible_cents: Some(Some(50_000)),
                insurance_payout_cents: Some(Some(73_450)),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(updated.incident.total_repair_cost_cents, Some(123_450));
        assert_eq!(updated.incident.deductible_cents, Some(50_000));
        assert_eq!(updated.incident.insurance_payout_cents, Some(73_450));
    }

    // --- service links (M2M + wrong-parent) --------------------------------

    #[tokio::test]
    async fn create_links_services_and_get_round_trips() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let svc_id = seed_service(&db, vid).await;

        let created = create(
            &db,
            vid,
            NewIncident {
                resolved_by_service_ids: Some(vec![svc_id]),
                ..new_incident("Rear-ended", IncidentCategory::Accident)
            },
        )
        .await
        .unwrap();
        assert_eq!(
            created.resolved_by.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![svc_id]
        );

        let fetched = get(&db, vid, created.incident.id).await.unwrap();
        assert_eq!(
            fetched.resolved_by.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![svc_id]
        );
    }

    #[tokio::test]
    async fn create_rejects_other_vehicles_service_records() {
        let db = test_db().await;
        let owner = seed_vehicle(&db).await;
        let other = seed_vehicle(&db).await;
        let foreign_svc = seed_service(&db, other).await;

        // Linking another vehicle's service record must 404 and create nothing.
        assert!(matches!(
            create(
                &db,
                owner,
                NewIncident {
                    resolved_by_service_ids: Some(vec![foreign_svc]),
                    ..new_incident("t", IncidentCategory::General)
                },
            )
            .await
            .unwrap_err(),
            DomainError::NotFound(_)
        ));
        crate::test_support::assert_empty(
            &list_filtered(&db, owner, IncidentFilter::default())
                .await
                .unwrap(),
        );
    }

    #[tokio::test]
    async fn update_rejects_other_vehicles_service_records() {
        let db = test_db().await;
        let owner = seed_vehicle(&db).await;
        let other = seed_vehicle(&db).await;
        let own_svc = seed_service(&db, owner).await;
        let foreign_svc = seed_service(&db, other).await;
        let inc = create(
            &db,
            owner,
            NewIncident {
                resolved_by_service_ids: Some(vec![own_svc]),
                ..new_incident("t", IncidentCategory::General)
            },
        )
        .await
        .unwrap();

        assert!(matches!(
            update(
                &db,
                owner,
                inc.incident.id,
                UpdateIncident {
                    resolved_by_service_ids: Some(vec![foreign_svc]),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err(),
            DomainError::NotFound(_)
        ));
        // Existing links survive the rejected update (transaction rolled back).
        let fetched = get(&db, owner, inc.incident.id).await.unwrap();
        assert_eq!(
            fetched.resolved_by.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![own_svc]
        );
    }

    async fn marker(db: &impl ConnectionTrait, vid: i32, id: i32) -> bool {
        get(db, vid, id).await.unwrap().incident.resolved_by_hand
    }

    fn resolved_flag(resolved: bool) -> UpdateIncident {
        UpdateIncident {
            resolved: Some(resolved),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn resolving_by_hand_sets_the_marker_and_reopening_clears_it() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let inc = create(&db, vid, new_incident("t", IncidentCategory::General))
            .await
            .unwrap()
            .incident
            .id;
        assert!(!marker(&db, vid, inc).await);

        let out = update(&db, vid, inc, resolved_flag(true)).await.unwrap();
        assert!(out.incident.resolved && out.incident.resolved_by_hand);

        let out = update(&db, vid, inc, resolved_flag(false)).await.unwrap();
        assert!(!out.incident.resolved && !out.incident.resolved_by_hand);
    }

    #[tokio::test]
    async fn resolved_true_beside_a_service_or_on_a_resolved_incident_sets_no_marker() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let svc = seed_service(&db, vid).await;
        let inc = create(&db, vid, new_incident("t", IncidentCategory::General))
            .await
            .unwrap()
            .incident
            .id;
        let with_service = UpdateIncident {
            resolved: Some(true),
            resolved_by_service_ids: Some(vec![svc]),
            ..Default::default()
        };
        let out = update(&db, vid, inc, with_service).await.unwrap();
        assert!(out.incident.resolved && !out.incident.resolved_by_hand);

        let out = update(&db, vid, inc, resolved_flag(true)).await.unwrap();
        assert!(out.incident.resolved && !out.incident.resolved_by_hand);
    }

    #[tokio::test]
    async fn a_service_link_leaves_a_hand_marker_alone() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let svc = seed_service(&db, vid).await;
        let inc = create(&db, vid, new_incident("t", IncidentCategory::General))
            .await
            .unwrap()
            .incident
            .id;
        update(&db, vid, inc, resolved_flag(true)).await.unwrap();
        link_service(&db, vid, inc, svc, LinkRole::Resolved)
            .await
            .unwrap();
        assert!(marker(&db, vid, inc).await);
    }

    #[tokio::test]
    async fn clearing_the_resolver_list_keeps_an_incident_the_owner_resolved() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let svc = seed_service(&db, vid).await;
        let inc = create(&db, vid, new_incident("t", IncidentCategory::General))
            .await
            .unwrap()
            .incident
            .id;
        let resolved_by = |ids: Vec<i32>, resolved| UpdateIncident {
            resolved,
            resolved_by_service_ids: Some(ids),
            ..Default::default()
        };
        update(&db, vid, inc, resolved_flag(true)).await.unwrap();
        let out = update(&db, vid, inc, resolved_by(vec![], None))
            .await
            .unwrap();
        assert!(out.incident.resolved && out.incident.resolved_by_hand);

        // An incident a service resolved reads unresolved once the list is
        // cleared, and the owner's word with a cleared list marks it.
        update(&db, vid, inc, resolved_flag(false)).await.unwrap();
        update(&db, vid, inc, resolved_by(vec![svc], None))
            .await
            .unwrap();
        let out = update(&db, vid, inc, resolved_by(vec![], None))
            .await
            .unwrap();
        assert!(!out.incident.resolved && !out.incident.resolved_by_hand);
        update(&db, vid, inc, resolved_by(vec![svc], None))
            .await
            .unwrap();
        let out = update(&db, vid, inc, resolved_by(vec![], Some(true)))
            .await
            .unwrap();
        assert!(out.incident.resolved && out.incident.resolved_by_hand);
    }

    #[tokio::test]
    async fn a_created_incident_is_marked_by_hand_never() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let svc = seed_service(&db, vid).await;
        let open = create(&db, vid, new_incident("a", IncidentCategory::General))
            .await
            .unwrap();
        assert!(!open.incident.resolved && !open.incident.resolved_by_hand);
        let fixed = create(
            &db,
            vid,
            NewIncident {
                resolved_by_service_ids: Some(vec![svc]),
                ..new_incident("b", IncidentCategory::General)
            },
        )
        .await
        .unwrap();
        assert!(fixed.incident.resolved && !fixed.incident.resolved_by_hand);
    }

    #[tokio::test]
    async fn update_replaces_service_links() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let svc_a = seed_service(&db, vid).await;
        let svc_b = seed_service(&db, vid).await;
        let inc = create(
            &db,
            vid,
            NewIncident {
                resolved_by_service_ids: Some(vec![svc_a]),
                ..new_incident("t", IncidentCategory::General)
            },
        )
        .await
        .unwrap();

        let updated = update(
            &db,
            vid,
            inc.incident.id,
            UpdateIncident {
                resolved: Some(true),
                resolved_by_service_ids: Some(vec![svc_b]),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(updated.incident.resolved);
        assert_eq!(
            updated.resolved_by.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![svc_b]
        );
    }

    #[tokio::test]
    async fn clearing_every_resolving_service_marks_the_incident_unresolved() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let svc = seed_service(&db, vid).await;
        let inc = create(
            &db,
            vid,
            NewIncident {
                resolved_by_service_ids: Some(vec![svc]),
                ..new_incident("t", IncidentCategory::General)
            },
        )
        .await
        .unwrap();
        assert!(inc.incident.resolved);

        let cleared = update(
            &db,
            vid,
            inc.incident.id,
            UpdateIncident {
                resolved_by_service_ids: Some(vec![]),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(cleared.resolved_by.is_empty());
        assert!(!cleared.incident.resolved);

        // An explicit flag in the same call wins over the derived one.
        let relinked = update(
            &db,
            vid,
            inc.incident.id,
            UpdateIncident {
                resolved_by_service_ids: Some(vec![svc]),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(relinked.incident.resolved);
        let explicit = update(
            &db,
            vid,
            inc.incident.id,
            UpdateIncident {
                resolved: Some(true),
                resolved_by_service_ids: Some(vec![]),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(explicit.resolved_by.is_empty());
        assert!(explicit.incident.resolved);
    }

    // --- recurrence ---------------------------------------------------------

    #[tokio::test]
    async fn recurrence_chain_round_trips() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let first = create(&db, vid, new_incident("Squeak", IncidentCategory::Noise))
            .await
            .unwrap();
        let second = create(
            &db,
            vid,
            NewIncident {
                recurrence_of_id: Some(first.incident.id),
                ..new_incident("Squeak is back", IncidentCategory::Noise)
            },
        )
        .await
        .unwrap();
        assert_eq!(second.incident.recurrence_of_id, Some(first.incident.id));

        // Closing the loop (first -> second while second -> first) must be
        // rejected: a 2-cycle would hang any future chain traversal.
        let err = update(
            &db,
            vid,
            first.incident.id,
            UpdateIncident {
                recurrence_of_id: Some(Some(second.incident.id)),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DomainError::BadRequest(_)));
        // The rejected link mutated nothing.
        let unchanged = get(&db, vid, first.incident.id).await.unwrap();
        assert_eq!(unchanged.incident.recurrence_of_id, None);

        // Clearing via double-option works too.
        let cleared = update(
            &db,
            vid,
            second.incident.id,
            UpdateIncident {
                recurrence_of_id: Some(None),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(cleared.incident.recurrence_of_id, None);
    }

    #[tokio::test]
    async fn recurrence_of_other_vehicles_incident_is_not_found_and_nothing_mutated() {
        let db = test_db().await;
        let owner = seed_vehicle(&db).await;
        let other = seed_vehicle(&db).await;
        let foreign = create(&db, other, new_incident("theirs", IncidentCategory::Noise))
            .await
            .unwrap();

        // Create referencing a foreign incident must 404 and create nothing.
        assert!(matches!(
            create(
                &db,
                owner,
                NewIncident {
                    recurrence_of_id: Some(foreign.incident.id),
                    ..new_incident("mine", IncidentCategory::Noise)
                },
            )
            .await
            .unwrap_err(),
            DomainError::NotFound(_)
        ));
        crate::test_support::assert_empty(
            &list_filtered(&db, owner, IncidentFilter::default())
                .await
                .unwrap(),
        );

        // Update referencing a foreign incident must 404 and mutate nothing.
        let mine = create(&db, owner, new_incident("mine", IncidentCategory::Noise))
            .await
            .unwrap();
        assert!(matches!(
            update(
                &db,
                owner,
                mine.incident.id,
                UpdateIncident {
                    recurrence_of_id: Some(Some(foreign.incident.id)),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err(),
            DomainError::NotFound(_)
        ));
        assert_eq!(
            get(&db, owner, mine.incident.id)
                .await
                .unwrap()
                .incident
                .recurrence_of_id,
            None
        );
    }

    #[tokio::test]
    async fn recurrence_of_nonexistent_incident_is_not_found() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        assert!(matches!(
            create(
                &db,
                vid,
                NewIncident {
                    recurrence_of_id: Some(999),
                    ..new_incident("t", IncidentCategory::Noise)
                },
            )
            .await
            .unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn incident_cannot_be_recurrence_of_itself() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let inc = create(&db, vid, new_incident("t", IncidentCategory::Noise))
            .await
            .unwrap();
        assert!(matches!(
            update(
                &db,
                vid,
                inc.incident.id,
                UpdateIncident {
                    recurrence_of_id: Some(Some(inc.incident.id)),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err(),
            DomainError::BadRequest(_)
        ));
        assert_eq!(
            get(&db, vid, inc.incident.id)
                .await
                .unwrap()
                .incident
                .recurrence_of_id,
            None
        );
    }

    #[tokio::test]
    async fn list_filtered_keeps_a_category_and_the_newest_up_to_a_limit() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        for (title, category, occurred_at) in [
            ("Old squeak", IncidentCategory::Noise, "2026-01-05"),
            ("Drip", IncidentCategory::Leak, "2026-03-05"),
            ("New squeak", IncidentCategory::Noise, "2026-05-05"),
            ("Rattle", IncidentCategory::Noise, "2026-04-05"),
        ] {
            let input = NewIncident {
                occurred_at: When::At(date(occurred_at)),
                ..new_incident(title, category)
            };
            create(&db, vid, input).await.unwrap();
        }
        let titles = |filter: IncidentFilter| {
            let db = &db;
            async move {
                list_filtered(db, vid, filter)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|i| i.incident.title)
                    .collect::<Vec<_>>()
            }
        };

        let noises = IncidentFilter {
            category: Some(IncidentCategory::Noise),
            ..Default::default()
        };
        assert_eq!(titles(noises).await, ["New squeak", "Rattle", "Old squeak"]);
        let newest_two = IncidentFilter {
            limit: Some(2),
            ..Default::default()
        };
        assert_eq!(titles(newest_two).await, ["New squeak", "Rattle"]);
        let one_noise = IncidentFilter {
            category: Some(IncidentCategory::Noise),
            resolved: Some(false),
            limit: Some(1),
        };
        assert_eq!(titles(one_noise).await, ["New squeak"]);
        assert_eq!(titles(IncidentFilter::default()).await.len(), 4);
    }

    // The stored text of a bare day sorts below a time on the same day, and
    // the list still reads the bare day as the later of the two.
    #[tokio::test]
    async fn list_filtered_reads_a_bare_day_as_the_end_of_its_day() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        for (title, occurred_at) in [
            ("Day before", "2026-05-04 18:00:00"),
            ("Morning noise", "2026-05-05 08:15:00"),
            ("Same day, no time", "2026-05-05"),
        ] {
            let input = NewIncident {
                occurred_at: When::At(date(occurred_at)),
                ..new_incident(title, IncidentCategory::Noise)
            };
            create(&db, vid, input).await.unwrap();
        }
        let titles = |limit: Option<u32>| {
            let db = &db;
            async move {
                let filter = IncidentFilter {
                    limit,
                    ..Default::default()
                };
                list_filtered(db, vid, filter)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|i| i.incident.title)
                    .collect::<Vec<_>>()
            }
        };
        assert_eq!(
            titles(None).await,
            ["Same day, no time", "Morning noise", "Day before"]
        );
        assert_eq!(titles(Some(1)).await, ["Same day, no time"]);
        assert_eq!(
            titles(Some(2)).await,
            ["Same day, no time", "Morning noise"]
        );
    }

    #[tokio::test]
    async fn list_filtered_refuses_a_limit_of_zero() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let filter = IncidentFilter {
            limit: Some(0),
            ..Default::default()
        };
        let err = list_filtered(&db, vid, filter).await.err().unwrap();
        assert_eq!(err.to_string(), "limit: must be at least 1");
    }

    // --- followups ------------------------------------------------------------

    #[tokio::test]
    async fn a_followup_is_read_with_its_incident() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let inc = create(&db, vid, new_incident("crash", IncidentCategory::Accident))
            .await
            .unwrap();

        let f = create_followup(
            &db,
            vid,
            inc.incident.id,
            NewFollowup {
                occurred_at: date("2024-05-02"),
                contact_method: Some("phone".into()),
                contact_with: Some("Adjuster".into()),
                summary: "Filed claim".into(),
                notes: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(f.incident_id, inc.incident.id);

        let fetched = get(&db, vid, inc.incident.id).await.unwrap();
        assert_eq!(fetched.followups.len(), 1);
        assert_eq!(fetched.followups[0].summary, "Filed claim");
    }

    #[tokio::test]
    async fn followup_on_missing_incident_is_not_found() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        assert!(matches!(
            create_followup(
                &db,
                vid,
                999,
                NewFollowup {
                    occurred_at: date("2024-05-02"),
                    contact_method: None,
                    contact_with: None,
                    summary: "x".into(),
                    notes: None,
                },
            )
            .await
            .unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn create_followup_wrong_vehicle_is_not_found_and_adds_nothing() {
        let db = test_db().await;
        let owner = seed_vehicle(&db).await;
        let other = seed_vehicle(&db).await;
        let inc = create(
            &db,
            owner,
            new_incident("crash", IncidentCategory::Accident),
        )
        .await
        .unwrap();

        assert!(matches!(
            create_followup(
                &db,
                other,
                inc.incident.id,
                NewFollowup {
                    occurred_at: date("2024-05-02"),
                    contact_method: None,
                    contact_with: None,
                    summary: "intruder".into(),
                    notes: None,
                },
            )
            .await
            .unwrap_err(),
            DomainError::NotFound(_)
        ));
        crate::test_support::assert_empty(
            &get(&db, owner, inc.incident.id).await.unwrap().followups,
        );
    }

    fn followup(summary: &str) -> NewFollowup {
        NewFollowup {
            occurred_at: date("2024-05-02"),
            contact_method: Some("phone".into()),
            contact_with: Some("Adjuster".into()),
            summary: summary.into(),
            notes: Some("Left a voicemail".into()),
        }
    }

    async fn search_hits(db: &DatabaseConnection, vehicle_id: i32, query: &str) -> usize {
        let scope = crate::services::search::SearchScope::All;
        crate::services::search::search(db, query, scope, Some(vehicle_id))
            .await
            .unwrap()
            .len()
    }

    #[tokio::test]
    async fn update_followup_changes_only_the_fields_sent_and_search_follows() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let inc = create(&db, vid, new_incident("crash", IncidentCategory::Accident))
            .await
            .unwrap()
            .incident
            .id;
        let f = create_followup(&db, vid, inc, followup("Filed the claim"))
            .await
            .unwrap();
        assert_eq!(search_hits(&db, vid, "claim").await, 1);

        let updated = update_followup(
            &db,
            vid,
            inc,
            f.id,
            UpdateFollowup {
                occurred_at: Some(date("2024-05-03 09:30:00")),
                summary: Some("Adjuster approved the estimate".into()),
                notes: Some(None),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(updated.summary, "Adjuster approved the estimate");
        assert_eq!(updated.occurred_at, date("2024-05-03 09:30:00"));
        assert_eq!(updated.notes, None);
        assert_eq!(updated.contact_method.as_deref(), Some("phone"));
        assert_eq!(updated.contact_with.as_deref(), Some("Adjuster"));
        assert_eq!(updated.created_at, f.created_at);

        let stored = get(&db, vid, inc).await.unwrap().followups;
        assert_eq!(stored, vec![updated]);
        assert_eq!(search_hits(&db, vid, "claim").await, 0);
        assert_eq!(search_hits(&db, vid, "estimate").await, 1);
    }

    #[tokio::test]
    async fn update_followup_with_no_fields_returns_the_stored_row() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let inc = create(&db, vid, new_incident("crash", IncidentCategory::Accident))
            .await
            .unwrap()
            .incident
            .id;
        let f = create_followup(&db, vid, inc, followup("Filed the claim"))
            .await
            .unwrap();
        let same = update_followup(&db, vid, inc, f.id, UpdateFollowup::default())
            .await
            .unwrap();
        assert_eq!(same, f);
    }

    #[tokio::test]
    async fn delete_followup_removes_one_row_and_its_search_entry() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let inc = create(&db, vid, new_incident("crash", IncidentCategory::Accident))
            .await
            .unwrap()
            .incident
            .id;
        let doomed = create_followup(&db, vid, inc, followup("Filed the claim"))
            .await
            .unwrap();
        let kept = create_followup(&db, vid, inc, followup("Booked the bodyshop"))
            .await
            .unwrap();

        delete_followup(&db, vid, inc, doomed.id).await.unwrap();

        assert_eq!(get(&db, vid, inc).await.unwrap().followups, vec![kept]);
        assert_eq!(search_hits(&db, vid, "claim").await, 0);
        assert_eq!(search_hits(&db, vid, "bodyshop").await, 1);
        assert!(matches!(
            delete_followup(&db, vid, inc, doomed.id).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    // A followup named with another vehicle or another incident answers
    // exactly as a followup that does not exist, and nothing is written.
    #[tokio::test]
    async fn a_followup_of_another_parent_is_not_found_and_stays_unchanged() {
        let db = test_db().await;
        let owner = seed_vehicle(&db).await;
        let other = seed_vehicle(&db).await;
        let inc = create(
            &db,
            owner,
            new_incident("crash", IncidentCategory::Accident),
        )
        .await
        .unwrap()
        .incident
        .id;
        let sibling = create(&db, owner, new_incident("rattle", IncidentCategory::Noise))
            .await
            .unwrap()
            .incident
            .id;
        let elsewhere = create(&db, other, new_incident("drip", IncidentCategory::Noise))
            .await
            .unwrap()
            .incident
            .id;
        let f = create_followup(&db, owner, inc, followup("Filed the claim"))
            .await
            .unwrap();
        let missing = format!("Followup {} not found", f.id);

        // The pairs name the wrong vehicle, a sibling incident of the right
        // vehicle, and the other vehicle's own incident.
        for (vehicle_id, incident_id) in [(other, inc), (owner, sibling), (other, elsewhere)] {
            let change = UpdateFollowup {
                summary: Some("intruder".into()),
                ..Default::default()
            };
            let err = update_followup(&db, vehicle_id, incident_id, f.id, change)
                .await
                .unwrap_err();
            assert_eq!(err.to_string(), missing);
            let err = delete_followup(&db, vehicle_id, incident_id, f.id)
                .await
                .unwrap_err();
            assert_eq!(err.to_string(), missing);
        }
        let err = update_followup(&db, owner, inc, f.id + 1000, UpdateFollowup::default())
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("Followup {} not found", f.id + 1000)
        );
        assert_eq!(get(&db, owner, inc).await.unwrap().followups, vec![f]);
    }

    // A delete that reads the followup before it holds the write lock lets
    // every racer see the row and answer `Ok`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn racing_followup_deletes_remove_the_row_once() {
        let (_dir, pools) = crate::test_support::race_pools().await;
        let first = &pools[0];
        let v = seed_vehicle(first).await;
        let incident = create(first, v, new_incident("Rattle", IncidentCategory::Noise))
            .await
            .unwrap()
            .incident
            .id;
        let f = create_followup(first, v, incident, followup("Call"))
            .await
            .unwrap()
            .id;
        let results = crate::test_support::race(&pools, |_, db| async move {
            delete_followup(&db, v, incident, f).await
        })
        .await;
        let deleted = results.iter().filter(|r| r.is_ok()).count();
        assert_eq!(deleted, 1, "{results:?}");
        assert!(
            results
                .iter()
                .filter_map(|r| r.as_ref().err())
                .all(|e| matches!(e, DomainError::NotFound(_))),
            "{results:?}"
        );
    }

    #[tokio::test]
    async fn a_followup_refuses_a_blank_summary_and_stores_blank_text_as_absent() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let inc = create(&db, vid, new_incident("crash", IncidentCategory::Accident))
            .await
            .unwrap()
            .incident
            .id;

        let blank = NewFollowup {
            summary: "  ".into(),
            ..followup("x")
        };
        let err = create_followup(&db, vid, inc, blank).await.unwrap_err();
        assert_eq!(err.to_string(), "summary: must not be blank");
        crate::test_support::assert_empty(&get(&db, vid, inc).await.unwrap().followups);

        let padded = NewFollowup {
            contact_method: Some(" ".into()),
            contact_with: Some(" Adjuster ".into()),
            notes: Some(String::new()),
            ..followup("Filed the claim")
        };
        let f = create_followup(&db, vid, inc, padded).await.unwrap();
        assert_eq!(f.contact_method, None);
        assert_eq!(f.contact_with.as_deref(), Some("Adjuster"));
        assert_eq!(f.notes, None);

        let blank = UpdateFollowup {
            summary: Some("\t".into()),
            contact_with: Some(None),
            ..Default::default()
        };
        let err = update_followup(&db, vid, inc, f.id, blank)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "summary: must not be blank");
        assert_eq!(get(&db, vid, inc).await.unwrap().followups, vec![f.clone()]);

        let change = UpdateFollowup {
            contact_with: Some(Some("  ".into())),
            notes: Some(Some(" Call back Monday ".into())),
            ..Default::default()
        };
        let updated = update_followup(&db, vid, inc, f.id, change).await.unwrap();
        assert_eq!(updated.contact_with, None);
        assert_eq!(updated.notes.as_deref(), Some("Call back Monday"));
        assert_eq!(updated.summary, "Filed the claim");
    }

    // --- queries over accident-category incidents with links -------------------

    #[tokio::test]
    async fn migrated_shape_accident_with_followups_and_links_lists_correctly() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let svc = seed_service(&db, vid).await;
        let inc = create(
            &db,
            vid,
            NewIncident {
                description: Some("Sideswiped while parked".into()),
                fault: Some("other".into()),
                resolved_by_service_ids: Some(vec![svc]),
                ..new_incident("Sideswiped while parked", IncidentCategory::Accident)
            },
        )
        .await
        .unwrap();
        create_followup(
            &db,
            vid,
            inc.incident.id,
            NewFollowup {
                occurred_at: date("2026-03-15"),
                contact_method: Some("phone".into()),
                contact_with: Some("insurance_adjuster".into()),
                summary: "Claim opened".into(),
                notes: None,
            },
        )
        .await
        .unwrap();

        let listed = list_filtered(&db, vid, IncidentFilter::default())
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].followups.len(), 1);
        assert_eq!(listed[0].resolved_by[0].id, svc);
    }

    // --- delete ----------------------------------------------------------

    #[tokio::test]
    async fn delete_removes_followups_links_and_unlinks_recurrences() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let svc = seed_service(&db, vid).await;

        let doomed = create(
            &db,
            vid,
            NewIncident {
                resolved_by_service_ids: Some(vec![svc]),
                ..new_incident("Original rattle", IncidentCategory::Noise)
            },
        )
        .await
        .unwrap();
        create_followup(
            &db,
            vid,
            doomed.incident.id,
            NewFollowup {
                occurred_at: date("2024-02-01"),
                contact_method: None,
                contact_with: None,
                summary: "called shop".into(),
                notes: None,
            },
        )
        .await
        .unwrap();
        let recurrence = create(
            &db,
            vid,
            NewIncident {
                recurrence_of_id: Some(doomed.incident.id),
                ..new_incident("Rattle is back", IncidentCategory::Noise)
            },
        )
        .await
        .unwrap();
        let kept = create(&db, vid, new_incident("Squeak", IncidentCategory::Noise))
            .await
            .unwrap();
        // The job is written directly so that its stamp is a known value.
        let work_item = work_item::ActiveModel {
            vehicle_id: Set(vid),
            title: Set("Chase the rattle".into()),
            status: Set(JobStatus::Planned),
            created_at: Set(date("2024-01-01T00:00:00Z")),
            updated_at: Set(date("2024-01-01T00:00:00Z")),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        for incident_id in [doomed.incident.id, kept.incident.id] {
            crate::entities::work_item_incident::ActiveModel {
                work_item_id: Set(work_item.id),
                incident_id: Set(incident_id),
            }
            .insert(&db)
            .await
            .unwrap();
        }

        delete(&db, vid, doomed.incident.id).await.unwrap();

        assert!(matches!(
            get(&db, vid, doomed.incident.id).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
        let followups = incident_followup::Entity::find()
            .filter(incident_followup::Column::IncidentId.eq(doomed.incident.id))
            .all(&db)
            .await
            .unwrap();
        crate::test_support::assert_empty(&followups);
        let links = incident_service_link::Entity::find()
            .filter(incident_service_link::Column::IncidentId.eq(doomed.incident.id))
            .all(&db)
            .await
            .unwrap();
        crate::test_support::assert_empty(&links);
        // The recurrence survives, unchained.
        let recur = get(&db, vid, recurrence.incident.id).await.unwrap();
        assert_eq!(recur.incident.recurrence_of_id, None);
        // The job planned for the incident survives, stops naming it and
        // still addresses the other incident.
        let wi = work_item::Entity::find_by_id(work_item.id)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            crate::services::work_item::incidents_by_job(&db, &[wi.id])
                .await
                .unwrap()[&wi.id],
            [kept.incident.id]
        );
        assert_eq!(
            wi.updated_at,
            date::<chrono::DateTime<chrono::Utc>>("2024-01-01T00:00:00Z")
        );
    }

    #[tokio::test]
    async fn delete_wrong_vehicle_is_byte_identical_to_nonexistent() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let other_vid = seed_vehicle(&db).await;
        let inc = create(&db, vid, new_incident("Mine", IncidentCategory::Noise))
            .await
            .unwrap();

        let err = delete(&db, other_vid, inc.incident.id).await.unwrap_err();
        let DomainError::NotFound(msg) = err else {
            panic!("expected NotFound");
        };
        // Same message a truly nonexistent id yields: no ownership oracle.
        assert_eq!(msg, format!("Incident {} not found", inc.incident.id));
        assert!(get(&db, vid, inc.incident.id).await.is_ok());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn racing_followups_all_succeed() {
        let (_dir, pools) = crate::test_support::race_pools().await;
        let first = &pools[0];
        let v = seed_vehicle(first).await;
        let incident = create(first, v, new_incident("Rattle", IncidentCategory::Noise))
            .await
            .unwrap()
            .incident
            .id;
        let results = crate::test_support::race(&pools, |i, db| async move {
            let followup = NewFollowup {
                occurred_at: crate::test_support::date("2026-11-01"),
                contact_method: None,
                contact_with: None,
                summary: format!("Call {i}"),
                notes: None,
            };
            create_followup(&db, v, incident, followup).await
        })
        .await;
        assert!(results.iter().all(Result::is_ok), "{results:?}");
    }

    // A delete that reads the incident before it holds the write lock lets
    // every racer see the row and answer `Ok`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn racing_deletes_remove_the_incident_once() {
        let (_dir, pools) = crate::test_support::race_pools().await;
        let first = &pools[0];
        let v = seed_vehicle(first).await;
        let incident = create(first, v, new_incident("Rattle", IncidentCategory::Noise))
            .await
            .unwrap()
            .incident
            .id;
        let results =
            crate::test_support::race(
                &pools,
                |_, db| async move { delete(&db, v, incident).await },
            )
            .await;
        let deleted = results.iter().filter(|r| r.is_ok()).count();
        assert_eq!(deleted, 1, "{results:?}");
        assert!(
            results
                .iter()
                .filter_map(|r| r.as_ref().err())
                .all(|e| matches!(e, DomainError::NotFound(_))),
            "{results:?}"
        );
    }
}
