use sea_orm::*;

use crate::{
    entities::mileage_log,
    error::{DomainError, DomainResult},
    inputs::mileage::NewMileageEntry,
};

/// The vehicle's odometer readings, newest first. A reading a service logged
/// carries that service's `service_record_id`.
pub async fn list(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
) -> DomainResult<Vec<mileage_log::Model>> {
    crate::services::vehicle::require(db, vehicle_id).await?;
    Ok(mileage_log::Entity::find()
        .filter(mileage_log::Column::VehicleId.eq(vehicle_id))
        .order_by_desc(mileage_log::Column::RecordedAt)
        .all(db)
        .await?)
}

/// Logs an odometer reading by hand, with `source` `manual` unless the caller
/// names another.
///
/// # Errors
/// `NotFound` for a vehicle that does not exist; `Invalid` on `source` for
/// `service`, which names only the reading a service logs, on `mileage` for
/// a reading below zero, and on `recorded_at` for a day after today.
pub async fn create<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    input: NewMileageEntry,
) -> DomainResult<mileage_log::Model> {
    if input
        .source
        .as_deref()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case(mileage_log::SERVICE_SOURCE))
    {
        return Err(DomainError::invalid(
            "source",
            "a reading from a service is recorded with the service",
        ));
    }
    if input.mileage < 0 {
        return Err(DomainError::invalid("mileage", "must not be negative"));
    }
    // A reading dated ahead would be the newest one, and every estimate
    // would start from it.
    if let Some(at) = input.recorded_at {
        super::refuse_after_today("recorded_at", at.day())?;
    }
    let txn = super::begin_write(db).await?;
    let db = &txn;
    super::vehicle::require(db, vehicle_id).await?;
    let now = crate::dates::local_now();
    let model = mileage_log::ActiveModel {
        vehicle_id: Set(vehicle_id),
        mileage: Set(input.mileage),
        recorded_at: Set(input.recorded_at.unwrap_or(now)),
        source: Set(input.source.or_else(|| Some("manual".to_string()))),
        notes: Set(input.notes),
        ..Default::default()
    };
    let out = model.insert(db).await?;
    txn.commit().await?;
    Ok(out)
}

/// Deletes one odometer reading and returns the id
/// [`super::undo::restore`] puts it back by. A reading another vehicle owns
/// reads as nonexistent. A reading a service logged follows that service's
/// mileage, so deleting it is a `BadRequest`; correct the service instead.
pub async fn delete<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    id: i32,
) -> DomainResult<i32> {
    let txn = super::begin_write(db).await?;
    let db = &txn;
    let reading = mileage_log::Entity::find_by_id(id)
        .filter(mileage_log::Column::VehicleId.eq(vehicle_id))
        .one(db)
        .await?
        .ok_or_else(|| DomainError::NotFound(format!("Mileage reading {id} not found")))?;
    if let Some(service_id) = reading.service_record_id {
        return Err(DomainError::BadRequest(format!(
            "Mileage reading {id} was logged by service {service_id}. Change or clear that \
             service's mileage with correct_service instead."
        )));
    }
    reading.clone().delete(db).await?;
    let undo_id =
        super::undo::record(db, vehicle_id, &super::undo::Snapshot::Mileage { reading }).await?;
    txn.commit().await?;
    Ok(undo_id)
}

/// Inserts a deleted reading again at its own id. Runs inside the caller's
/// transaction.
pub(crate) async fn put_back(
    txn: &impl ConnectionTrait,
    reading: mileage_log::Model,
) -> DomainResult<mileage_log::Model> {
    let id = reading.id;
    let row: mileage_log::ActiveModel = reading.clone().into();
    super::undo::insert_back(txn, row, || {
        format!("Mileage reading {id} is already back.")
    })
    .await?;
    Ok(reading)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{assert_empty, date, test_db};

    use crate::test_support::seed_vehicle;

    #[tokio::test]
    async fn create_then_list_round_trips() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let created = create(
            &db,
            vid,
            NewMileageEntry {
                mileage: 42000,
                recorded_at: None,
                source: None,
                notes: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(created.mileage, 42000);
        // default source applied
        assert_eq!(created.source.as_deref(), Some("manual"));

        let entries = list(&db, vid).await.unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].mileage, 42000);
    }

    #[tokio::test]
    async fn a_negative_reading_is_refused() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let err = create(&db, vid, reading(-1)).await.unwrap_err();
        assert_eq!(err.to_string(), "mileage: must not be negative");
        assert_empty(&list(&db, vid).await.unwrap());
    }

    #[tokio::test]
    async fn a_reading_dated_after_today_is_refused() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let err = create(&db, vid, dated(date("2999-01-01")))
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "recorded_at: must not be after today");
        assert_empty(&list(&db, vid).await.unwrap());
        create(&db, vid, dated(crate::services::today()))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn list_scoped_to_vehicle() {
        let db = test_db().await;
        let v1 = seed_vehicle(&db).await;
        let v2 = seed_vehicle(&db).await;
        create(
            &db,
            v1,
            NewMileageEntry {
                mileage: 100,
                recorded_at: Some(date("2024-01-01 00:00:00")),
                source: Some("import".into()),
                notes: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(list(&db, v1).await.unwrap().len(), 1);
        assert_eq!(list(&db, v2).await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn delete_removes_a_manual_reading_and_refuses_a_service_one() {
        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let other = seed_vehicle(&db).await;
        let manual = create(
            &db,
            vid,
            NewMileageEntry {
                mileage: 480_000,
                recorded_at: None,
                source: None,
                notes: None,
            },
        )
        .await
        .unwrap();
        let service = crate::services::service_record::create(
            &db,
            vid,
            crate::inputs::service_record::NewServiceRecord {
                service_date: date("2026-05-02"),
                mileage: Some(48_100),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let logged = list(&db, vid)
            .await
            .unwrap()
            .into_iter()
            .find(|r| r.service_record_id == Some(service.record.id))
            .unwrap();

        assert!(matches!(
            delete(&db, vid, logged.id).await.unwrap_err(),
            DomainError::BadRequest(_)
        ));
        let foreign = delete(&db, other, manual.id).await.unwrap_err();
        let missing = delete(&db, other, 99_999).await.unwrap_err();
        assert_eq!(
            foreign.to_string().replace(&manual.id.to_string(), "N"),
            missing.to_string().replace("99999", "N")
        );

        delete(&db, vid, manual.id).await.unwrap();
        let left = list(&db, vid).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, logged.id);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn racing_logs_and_deletes_all_succeed() {
        let (_dir, pools) = crate::test_support::race_pools().await;
        let first = &pools[0];
        let v = seed_vehicle(first).await;
        let mut readings = Vec::new();
        for i in 0..pools.len() * 2 {
            readings.push(
                create(first, v, reading(60_000 + i32::try_from(i).unwrap()))
                    .await
                    .unwrap()
                    .id,
            );
        }
        let results = crate::test_support::race(&pools, |i, db| {
            let id = readings[i];
            async move {
                if i % 2 == 0 {
                    create(&db, v, reading(70_000)).await.map(|_| ())
                } else {
                    delete(&db, v, id).await.map(|_| ())
                }
            }
        })
        .await;
        assert!(results.iter().all(Result::is_ok), "{results:?}");
    }

    fn dated(day: chrono::NaiveDate) -> NewMileageEntry {
        NewMileageEntry {
            recorded_at: Some(day.into()),
            ..reading(42_000)
        }
    }

    fn reading(mileage: i32) -> NewMileageEntry {
        NewMileageEntry {
            mileage,
            recorded_at: None,
            source: None,
            notes: None,
        }
    }
}
