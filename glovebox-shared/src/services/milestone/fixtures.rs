//! Records the milestone tests build their cars from.

use chrono::NaiveDate;
use sea_orm::DatabaseConnection;

use crate::{
    entities::service_record::Performer,
    inputs::{
        mileage::NewMileageEntry, schedule::NewScheduleItem, service_record::NewServiceRecord,
    },
    services::{mileage, schedule, service_record},
    test_support::{VehicleFixture, date},
};

pub(super) fn today() -> NaiveDate {
    date("2026-11-13")
}

pub(super) async fn log(db: &DatabaseConnection, v: i32, miles: i32, on: &str) {
    let entry = NewMileageEntry {
        mileage: miles,
        recorded_at: Some(date(on)),
        source: None,
        notes: None,
    };
    mileage::create(db, v, entry).await.unwrap();
}

// The car's records start at 40,000 mi, and it reads 72,000 mi now. It
// has no purchase mileage, so the purchase is no record point.
pub(super) async fn car(db: &DatabaseConnection) -> i32 {
    let v = VehicleFixture::new()
        .purchase_date("2023-01-01")
        .insert_id(db)
        .await;
    log(db, v, 40_000, "2024-01-01").await;
    log(db, v, 72_000, "2026-11-01").await;
    v
}

pub(super) async fn item(db: &DatabaseConnection, v: i32, name: &str, miles: Option<i32>) -> i32 {
    let input = NewScheduleItem {
        name: name.into(),
        interval_miles: miles,
        interval_months: Some(12),
        is_factory_recommended: Some(true),
        ..Default::default()
    };
    schedule::create_for_vehicle(db, v, input).await.unwrap().id
}

pub(super) async fn service(
    db: &DatabaseConnection,
    v: i32,
    on: &str,
    mileage: Option<i32>,
    items: &[i32],
) -> i32 {
    let input = NewServiceRecord {
        service_date: date(on),
        performed_by: Some(Performer::Owner),
        mileage,
        schedule_item_ids: Some(items.to_vec()),
        ..Default::default()
    };
    service_record::create(db, v, input)
        .await
        .unwrap()
        .record
        .id
}

// The car's only oil changes are at 40,000 mi and 70,000 mi, so the marks
// between them have none on file.
pub(super) async fn car_with_an_oil_gap(db: &DatabaseConnection) -> i32 {
    let v = car(db).await;
    let oil = item(db, v, "Oil", Some(10_000)).await;
    service(db, v, "2024-01-01", Some(40_000), &[oil]).await;
    service(db, v, "2026-06-01", Some(70_000), &[oil]).await;
    v
}
