//! Undo for the deletes of records nothing else refers to: a to-do, an
//! odometer reading, a wear reading, an incident followup, a need option and a
//! need with its options. Each of those deletes keeps the rows it removed in
//! `deleted_records` for [`KEEP_DAYS`] days, and [`restore`] puts them back at
//! their own ids.

use chrono::{DateTime, Utc};
use sea_orm::*;
use serde::{Deserialize, Serialize};

use crate::{
    entities::{
        deleted_record::{self, DeletedKind},
        incident_followup, job_need, mileage_log, need_option, todo, wear_reading,
    },
    error::{DomainError, DomainResult},
};

/// How many days a delete can be undone for.
pub const KEEP_DAYS: i64 = 30;

/// The rows one delete removed.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Snapshot {
    Todo {
        todo: todo::Model,
    },
    Mileage {
        reading: mileage_log::Model,
    },
    WearReading {
        reading: wear_reading::Model,
        // The day and mileage of the reading's service when it was deleted.
        service_was: Option<(chrono::NaiveDate, Option<i32>)>,
    },
    IncidentFollowup {
        followup: incident_followup::Model,
    },
    NeedOption {
        option: need_option::Model,
        // The decision of the need that had chosen this option.
        chosen: Option<super::need::KeptChoice>,
    },
    Need {
        need: job_need::Model,
        options: Vec<need_option::Model>,
        // The returned parts whose `returned_from_need_id` the delete cleared.
        returned_part_ids: Vec<i32>,
    },
}

impl Snapshot {
    fn kind(&self) -> DeletedKind {
        match self {
            Self::Todo { .. } => DeletedKind::Todo,
            Self::Mileage { .. } => DeletedKind::Mileage,
            Self::WearReading { .. } => DeletedKind::WearReading,
            Self::IncidentFollowup { .. } => DeletedKind::IncidentFollowup,
            Self::NeedOption { .. } => DeletedKind::NeedOption,
            Self::Need { .. } => DeletedKind::Need,
        }
    }

    fn record_id(&self) -> i32 {
        match self {
            Self::Todo { todo } => todo.id,
            Self::Mileage { reading } => reading.id,
            Self::WearReading { reading, .. } => reading.id,
            Self::IncidentFollowup { followup } => followup.id,
            Self::NeedOption { option, .. } => option.id,
            Self::Need { need, .. } => need.id,
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Todo { todo } => todo.title.clone(),
            Self::Mileage { reading } => {
                format!("{} miles on {}", reading.mileage, reading.recorded_at)
            }
            Self::WearReading { reading, .. } => format!(
                "{} {} {} on {}",
                reading.axle,
                reading.component.as_str().replace('_', " "),
                reading.reading().text(),
                reading.measured_on
            ),
            Self::IncidentFollowup { followup } => followup.summary.clone(),
            Self::NeedOption { option, .. } => option.description.clone(),
            Self::Need { need, .. } => need.name.clone(),
        }
    }
}

/// A delete that can still be undone.
#[derive(Clone, Debug, Serialize)]
pub struct DeletedRecord {
    pub undo_id: i32,
    pub kind: DeletedKind,
    pub record_id: i32,
    /// The record's title, name, summary or reading. `None` when the record
    /// can no longer be read back.
    pub label: Option<String>,
    pub deleted_at: DateTime<Utc>,
}

/// The record an undo put back.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum RestoredRecord {
    Todo(todo::Model),
    Mileage(mileage_log::Model),
    WearReading(super::wear::WearReading),
    IncidentFollowup(incident_followup::Model),
    NeedOption(need_option::Model),
    Need {
        need: job_need::Model,
        options: Vec<need_option::Model>,
    },
}

/// What an undo put back, with a sentence for each part of the record that
/// could not come back as it was.
#[derive(Clone, Debug, Serialize)]
pub struct Restored {
    pub kind: DeletedKind,
    pub record: RestoredRecord,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn cutoff(now: DateTime<Utc>) -> DateTime<Utc> {
    now - chrono::Duration::days(KEEP_DAYS)
}

/// Keeps `snapshot` for undo and returns its undo id. Deletes older than
/// [`KEEP_DAYS`] are dropped first. Runs inside the delete's transaction.
pub(crate) async fn record(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    snapshot: &Snapshot,
) -> DomainResult<i32> {
    let now = super::now();
    deleted_record::Entity::delete_many()
        .filter(deleted_record::Column::DeletedAt.lt(cutoff(now)))
        .exec(db)
        .await?;
    let payload = serde_json::to_string(snapshot).map_err(|err| {
        DomainError::Internal(format!(
            "could not keep the deleted {}: {err}",
            snapshot.kind()
        ))
    })?;
    let row = deleted_record::ActiveModel {
        vehicle_id: Set(vehicle_id),
        kind: Set(snapshot.kind()),
        record_id: Set(snapshot.record_id()),
        payload: Set(payload),
        deleted_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await?;
    Ok(row.id)
}

/// Drops the kept delete that holds exactly `todo`, for a to-do the page put
/// back from its own copy. A later delete of the same to-do keeps its row.
pub(crate) async fn forget_todo(db: &impl ConnectionTrait, todo: &todo::Model) -> DomainResult<()> {
    let kept = deleted_record::Entity::find()
        .filter(deleted_record::Column::Kind.eq(DeletedKind::Todo))
        .filter(deleted_record::Column::RecordId.eq(todo.id))
        .all(db)
        .await?;
    let same: Vec<i32> = kept
        .into_iter()
        .filter(|row| {
            matches!(
                serde_json::from_str::<Snapshot>(&row.payload),
                Ok(Snapshot::Todo { todo: ref held }) if held == todo
            )
        })
        .map(|row| row.id)
        .collect();
    if !same.is_empty() {
        deleted_record::Entity::delete_many()
            .filter(deleted_record::Column::Id.is_in(same))
            .exec(db)
            .await?;
    }
    Ok(())
}

/// The vehicle's deletes that can still be undone, newest first.
///
/// # Errors
/// `NotFound` for a vehicle that does not exist.
pub async fn list(db: &impl ConnectionTrait, vehicle_id: i32) -> DomainResult<Vec<DeletedRecord>> {
    super::vehicle::require(db, vehicle_id).await?;
    let rows = deleted_record::Entity::find()
        .filter(deleted_record::Column::VehicleId.eq(vehicle_id))
        .filter(deleted_record::Column::DeletedAt.gte(cutoff(super::now())))
        .order_by_desc(deleted_record::Column::DeletedAt)
        .order_by_desc(deleted_record::Column::Id)
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| DeletedRecord {
            undo_id: row.id,
            kind: row.kind,
            record_id: row.record_id,
            label: serde_json::from_str::<Snapshot>(&row.payload)
                .ok()
                .map(|s| s.label()),
            deleted_at: row.deleted_at,
        })
        .collect())
}

/// Puts back the record delete `undo_id` removed, at its own id, and stops
/// keeping the delete. A to-do goes back on its appointment only while that
/// appointment is open. A wear reading whose service is gone comes back with
/// no service, and one that took its day or odometer from its service follows
/// the service as it stands now. A need comes back with its options and its decision, and with
/// its part and its returned parts while they are free to link. A need option
/// is chosen again only while its need is still undecided.
///
/// # Errors
/// `NotFound` for an undo id that is not the vehicle's; `BadRequest` for a
/// delete older than [`KEEP_DAYS`] days or one that can no longer be read,
/// and when the job, need or incident the record belongs to is gone.
pub async fn restore<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    undo_id: i32,
) -> DomainResult<Restored> {
    let txn = super::begin_write(db).await?;
    let row = deleted_record::Entity::find_by_id(undo_id)
        .filter(deleted_record::Column::VehicleId.eq(vehicle_id))
        .one(&txn)
        .await?
        .ok_or_else(|| DomainError::NotFound(format!("Undo {undo_id} not found")))?;
    if row.deleted_at < cutoff(super::now()) {
        return Err(DomainError::BadRequest(format!(
            "Undo {undo_id} has expired: a delete can be undone for {KEEP_DAYS} days."
        )));
    }
    let snapshot: Snapshot = serde_json::from_str(&row.payload).map_err(|_| {
        DomainError::BadRequest(format!(
            "Undo {undo_id} can no longer be undone: the {} was deleted by an older version.",
            row.kind
        ))
    })?;
    let kind = snapshot.kind();
    let (record, notes) = put_back(&txn, vehicle_id, snapshot).await?;
    row.delete(&txn).await?;
    txn.commit().await?;
    Ok(Restored {
        kind,
        record,
        notes,
    })
}

async fn put_back(
    txn: &impl ConnectionTrait,
    vehicle_id: i32,
    snapshot: Snapshot,
) -> DomainResult<(RestoredRecord, Vec<String>)> {
    Ok(match snapshot {
        Snapshot::Todo { todo } => {
            let (back, notes) = super::todo::put_back(txn, vehicle_id, todo).await?;
            (RestoredRecord::Todo(back), notes)
        }
        Snapshot::Mileage { reading } => {
            let back = super::mileage::put_back(txn, reading).await?;
            (RestoredRecord::Mileage(back), Vec::new())
        }
        Snapshot::WearReading {
            reading,
            service_was,
        } => {
            let (back, notes) =
                super::wear::put_back(txn, vehicle_id, reading, service_was).await?;
            (RestoredRecord::WearReading(back), notes)
        }
        Snapshot::IncidentFollowup { followup } => {
            let back = super::incident::put_back_followup(txn, vehicle_id, followup).await?;
            (RestoredRecord::IncidentFollowup(back), Vec::new())
        }
        Snapshot::NeedOption { option, chosen } => {
            let (back, notes) =
                super::need::put_back_option(txn, vehicle_id, option, chosen).await?;
            (RestoredRecord::NeedOption(back), notes)
        }
        Snapshot::Need {
            need,
            options,
            returned_part_ids,
        } => {
            let (need, options, notes) =
                super::need::put_back(txn, vehicle_id, need, options, &returned_part_ids).await?;
            (RestoredRecord::Need { need, options }, notes)
        }
    })
}

/// Inserts `row` at the id it carries, and refuses with `already_back` when a
/// row holds that id.
pub(crate) async fn insert_back<A>(
    db: &impl ConnectionTrait,
    row: A,
    already_back: impl FnOnce() -> String,
) -> DomainResult<()>
where
    A: ActiveModelTrait + Send,
{
    let inserted = <A::Entity as EntityTrait>::insert(row.reset_all())
        .on_conflict_do_nothing()
        .exec_without_returning(db)
        .await?;
    if matches!(inserted, TryInsertResult::Inserted(n) if n > 0) {
        Ok(())
    } else {
        Err(DomainError::BadRequest(already_back()))
    }
}

/// Turns the `NotFound` of the record a restored row belongs to into a
/// `BadRequest` that says the row cannot come back without it.
pub(crate) fn parent_gone(err: DomainError, message: impl FnOnce() -> String) -> DomainError {
    match err {
        DomainError::NotFound(_) => DomainError::BadRequest(message()),
        other => other,
    }
}

#[cfg(test)]
mod tests;
