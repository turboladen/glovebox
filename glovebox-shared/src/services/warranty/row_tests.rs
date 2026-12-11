use chrono::NaiveDate;
use sea_orm::DatabaseConnection;

use super::*;
use crate::{
    inputs::{mileage::NewMileageEntry, vehicle::VehicleSale},
    services::{mileage, vehicle as vehicle_svc},
    test_support::{date, seed_vehicle, test_db},
};

fn today() -> NaiveDate {
    date("2026-11-24")
}

fn bounded(covers: &str, expires_on: Option<&str>, expires_miles: Option<i32>) -> NewWarranty {
    NewWarranty {
        covers: covers.into(),
        expires_on: expires_on.map(date),
        expires_miles,
        ..NewWarranty::default()
    }
}

async fn add(db: &DatabaseConnection, v: i32, input: NewWarranty) -> vehicle_warranty::Model {
    create(db, v, input).await.unwrap()
}

async fn log_miles(db: &DatabaseConnection, v: i32, miles: i32, on: &str) {
    let entry = NewMileageEntry {
        mileage: miles,
        recorded_at: Some(date(on)),
        source: None,
        notes: None,
    };
    mileage::create(db, v, entry).await.unwrap();
}

fn covers(listed: &[ListedWarranty]) -> Vec<&str> {
    listed.iter().map(|w| w.row.covers.as_str()).collect()
}

fn invalid_field(err: DomainError) -> String {
    match err {
        DomainError::Invalid { field, .. } => field,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[tokio::test]
async fn create_stores_trimmed_text_and_absent_blanks() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let w = add(
        &db,
        v,
        NewWarranty {
            covers: "  Turbocharger ".into(),
            granted_by: Some("   ".into()),
            starts_on: Some(date("2020-01-01")),
            expires_on: Some(date("2030-01-01")),
            expires_miles: Some(100_000),
            conditions: Some(" 10 years or 100,000 mi from the in-service date ".into()),
            notes: Some(String::new()),
        },
    )
    .await;
    assert_eq!(w.vehicle_id, v);
    assert_eq!(w.covers, "Turbocharger");
    assert_eq!(w.granted_by, None);
    assert_eq!(
        w.conditions.as_deref(),
        Some("10 years or 100,000 mi from the in-service date")
    );
    assert_eq!(w.notes, None);
    assert_eq!(w.created_at, w.updated_at);
}

#[tokio::test]
async fn create_refuses_a_warranty_that_breaks_a_rule() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let cases = [
        ("covers", bounded(" ", Some("2030-01-01"), None)),
        ("expires_on", bounded("Turbo", None, None)),
        ("expires_miles", bounded("Turbo", None, Some(0))),
        ("expires_miles", bounded("Turbo", None, Some(-1))),
        (
            "starts_on",
            NewWarranty {
                starts_on: Some(date("2030-01-02")),
                ..bounded("Turbo", Some("2030-01-01"), None)
            },
        ),
    ];
    for (field, input) in cases {
        let err = create(&db, v, input).await.unwrap_err();
        assert_eq!(invalid_field(err), field);
    }
    assert!(list_on(&db, v, today()).await.unwrap().is_empty());
}

#[tokio::test]
async fn create_on_a_missing_vehicle_is_not_found() {
    let db = test_db().await;
    let err = create(&db, 999, bounded("Vehicle", Some("2030-01-01"), None))
        .await
        .unwrap_err();
    assert!(matches!(err, DomainError::NotFound(m) if m == "Vehicle 999 not found"));
}

#[tokio::test]
async fn update_changes_only_the_fields_sent_and_clears_with_none() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let w = add(
        &db,
        v,
        NewWarranty {
            granted_by: Some("Volkswagen".into()),
            notes: Some("Letter on file".into()),
            ..bounded("Water pump", Some("2030-01-01"), Some(90_000))
        },
    )
    .await;
    let out = update(
        &db,
        v,
        w.id,
        UpdateWarranty {
            expires_on: Some(None),
            notes: Some(None),
            conditions: Some(Some("Dealer repair only".into())),
            ..UpdateWarranty::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(out.covers, "Water pump");
    assert_eq!(out.granted_by.as_deref(), Some("Volkswagen"));
    assert_eq!(out.expires_on, None);
    assert_eq!(out.expires_miles, Some(90_000));
    assert_eq!(out.notes, None);
    assert_eq!(out.conditions.as_deref(), Some("Dealer repair only"));
}

#[tokio::test]
async fn update_refuses_to_leave_a_warranty_without_a_bound() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let w = add(&db, v, bounded("Water pump", None, Some(90_000))).await;
    let err = update(
        &db,
        v,
        w.id,
        UpdateWarranty {
            expires_miles: Some(None),
            ..UpdateWarranty::default()
        },
    )
    .await
    .unwrap_err();
    assert_eq!(invalid_field(err), "expires_on");
    // A start after the stored expiry date is judged on the merged fields.
    let dated = add(&db, v, bounded("Turbo", Some("2030-01-01"), None)).await;
    let err = update(
        &db,
        v,
        dated.id,
        UpdateWarranty {
            starts_on: Some(Some(date("2031-01-01"))),
            ..UpdateWarranty::default()
        },
    )
    .await
    .unwrap_err();
    assert_eq!(invalid_field(err), "starts_on");
    let stored = list_on(&db, v, today()).await.unwrap();
    assert_eq!(stored[0].row, dated);
    assert_eq!(stored[1].row, w);
}

// A warranty of another vehicle gives the message a missing id gives, so a
// caller cannot learn that the id exists.
#[tokio::test]
async fn a_warranty_of_another_vehicle_is_not_found() {
    let db = test_db().await;
    let mine = seed_vehicle(&db).await;
    let theirs = seed_vehicle(&db).await;
    let w = add(&db, theirs, bounded("Vehicle", Some("2030-01-01"), None)).await;
    let missing = w.id + 100;

    let message = |err: DomainError| match err {
        DomainError::NotFound(m) => m.replace(&missing.to_string(), "ID"),
        other => panic!("expected NotFound, got {other:?}"),
    };
    let change = || UpdateWarranty {
        covers: Some("Engine".into()),
        ..UpdateWarranty::default()
    };
    let wrong = message(update(&db, mine, w.id, change()).await.unwrap_err());
    let absent = message(update(&db, mine, missing, change()).await.unwrap_err());
    assert_eq!(wrong.replace(&w.id.to_string(), "ID"), absent);
    let wrong = message(delete(&db, mine, w.id).await.unwrap_err());
    let absent = message(delete(&db, mine, missing).await.unwrap_err());
    assert_eq!(wrong.replace(&w.id.to_string(), "ID"), absent);
    // The other vehicle's warranty is untouched.
    let theirs_listed = list_on(&db, theirs, today()).await.unwrap();
    assert_eq!(theirs_listed[0].row, w);
}

#[tokio::test]
async fn delete_removes_the_warranty() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let w = add(&db, v, bounded("Vehicle", Some("2030-01-01"), None)).await;
    delete(&db, v, w.id).await.unwrap();
    assert!(list_on(&db, v, today()).await.unwrap().is_empty());
    assert!(matches!(
        delete(&db, v, w.id).await.unwrap_err(),
        DomainError::NotFound(_)
    ));
}

#[tokio::test]
async fn list_on_a_missing_vehicle_is_not_found() {
    let db = test_db().await;
    assert!(matches!(
        list_on(&db, 999, today()).await.unwrap_err(),
        DomainError::NotFound(_)
    ));
}

// The car drives 10 miles a day from 50,000 mi, so a mileage bound 1,000 mi
// ahead ends in 100 days.
#[tokio::test]
async fn list_on_puts_the_warranties_in_force_first_by_their_nearer_end() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    log_miles(&db, v, 49_000, "2026-08-16").await;
    log_miles(&db, v, 50_000, "2026-11-24").await;
    for input in [
        bounded("Ended by mileage", None, Some(40_000)),
        bounded("Ends in a year", Some("2027-11-24"), None),
        bounded("Ended in 2025", Some("2025-06-01"), None),
        bounded(
            "Ends in 100 days by mileage",
            Some("2030-01-01"),
            Some(51_000),
        ),
        bounded("Ended in 2026", Some("2026-01-01"), None),
        bounded("Ends in 30 days", Some("2026-12-24"), Some(80_000)),
    ] {
        add(&db, v, input).await;
    }
    let listed = list_on(&db, v, today()).await.unwrap();
    assert_eq!(
        covers(&listed),
        [
            "Ends in 30 days",
            "Ends in 100 days by mileage",
            "Ends in a year",
            "Ended in 2026",
            "Ended in 2025",
            "Ended by mileage",
        ]
    );
    let by_miles = &listed[1].warranty;
    assert!(by_miles.in_force);
    assert_eq!(by_miles.miles_left, Some(1_000));
    assert_eq!(by_miles.judged_at_miles, Some(50_000));
}

// With no daily rate a mileage bound alone gives no end day, so it follows
// the warranties whose end is known.
#[tokio::test]
async fn a_mileage_bound_with_no_rate_comes_after_a_known_end() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    add(&db, v, bounded("Miles only", None, Some(60_000))).await;
    add(&db, v, bounded("Dated", Some("2031-01-01"), None)).await;
    add(&db, v, bounded("Miles too", None, Some(70_000))).await;
    let listed = list_on(&db, v, today()).await.unwrap();
    assert_eq!(covers(&listed), ["Dated", "Miles only", "Miles too"]);
    assert!(listed.iter().all(|w| w.warranty.in_force));
}

// A contract that starts after today is not in force yet, whatever its
// bounds say. It follows the warranties in force by start day and comes
// before the ones that have ended.
#[tokio::test]
async fn a_warranty_that_has_not_started_is_not_in_force() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    log_miles(&db, v, 50_000, "2026-11-24").await;
    let starting = |covers: &str, starts: &str| NewWarranty {
        starts_on: Some(date(starts)),
        ..bounded(covers, Some("2031-01-01"), Some(120_000))
    };
    add(&db, v, bounded("Ended", Some("2026-01-01"), None)).await;
    add(&db, v, starting("Starts in 2028", "2028-01-01")).await;
    add(&db, v, starting("Started today", "2026-11-24")).await;
    add(&db, v, starting("Starts in 2027", "2027-06-01")).await;
    let listed = list_on(&db, v, today()).await.unwrap();
    assert_eq!(
        covers(&listed),
        ["Started today", "Starts in 2027", "Starts in 2028", "Ended"]
    );
    let read: Vec<(bool, bool, String)> = listed
        .iter()
        .map(|w| (w.warranty.in_force, w.not_started, w.reading_text()))
        .collect();
    assert_eq!(
        read,
        [
            (
                true,
                false,
                "In force until 120,000 mi or 2031-01-01".to_owned()
            ),
            (false, true, "Starts 2027-06-01".to_owned()),
            (false, true, "Starts 2028-01-01".to_owned()),
            (false, false, "Ended at 2026-01-01".to_owned()),
        ]
    );
    let json = serde_json::to_value(&listed[2]).unwrap();
    assert_eq!(json["not_started"], serde_json::json!(true));
    assert_eq!(json["warranty"]["in_force"], serde_json::json!(false));
    let started = serde_json::to_value(&listed[0]).unwrap();
    assert!(started.get("not_started").is_none(), "{started}");
}

// A sold car is driven by someone else, so its warranties are judged at the
// highest reading its records hold and not at a projection.
#[tokio::test]
async fn a_sold_cars_warranty_is_judged_at_its_records() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    log_miles(&db, v, 60_000, "2026-01-01").await;
    log_miles(&db, v, 70_000, "2026-06-01").await;
    add(&db, v, bounded("Vehicle", None, Some(75_000))).await;
    let reading = async || list_on(&db, v, today()).await.unwrap()[0].warranty.clone();
    assert!(!reading().await.in_force);

    let sale = VehicleSale {
        sold_mileage: Some(72_000),
        ..Default::default()
    };
    vehicle_svc::archive(&db, v, sale).await.unwrap();
    let sold = reading().await;
    assert!(sold.in_force);
    assert_eq!(sold.miles_left, Some(3_000));
    assert_eq!(sold.judged_at_miles, Some(72_000));
}

#[tokio::test]
async fn a_listed_warranty_says_its_bounds_and_how_it_reads() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    log_miles(&db, v, 50_000, "2026-11-24").await;
    add(
        &db,
        v,
        bounded("Water pump", Some("2030-12-01"), Some(61_000)),
    )
    .await;
    add(&db, v, bounded("Vehicle", Some("2030-12-01"), Some(40_000))).await;
    let listed = list_on(&db, v, today()).await.unwrap();
    let said: Vec<(String, String)> = listed
        .iter()
        .map(|w| (w.bounds_text(), w.reading_text()))
        .collect();
    assert_eq!(
        said,
        [
            (
                "61,000 mi or 2030-12-01".to_owned(),
                "In force until 61,000 mi or 2030-12-01".to_owned()
            ),
            (
                "40,000 mi or 2030-12-01".to_owned(),
                "Ended at 40,000 mi".to_owned()
            ),
        ]
    );
}

#[tokio::test]
async fn a_listed_warranty_serializes_its_fields_beside_its_reading() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let w = add(
        &db,
        v,
        NewWarranty {
            granted_by: Some("Volkswagen".into()),
            ..bounded("Vehicle", Some("2026-12-24"), None)
        },
    )
    .await;
    let listed = list_on(&db, v, today()).await.unwrap();
    let mut json = serde_json::to_value(&listed[0]).unwrap();
    for stamp in ["created_at", "updated_at"] {
        json.as_object_mut().unwrap().remove(stamp);
    }
    assert_eq!(
        json,
        serde_json::json!({
            "id": w.id,
            "vehicle_id": v,
            "covers": "Vehicle",
            "granted_by": "Volkswagen",
            "starts_on": null,
            "expires_on": "2026-12-24",
            "expires_miles": null,
            "conditions": null,
            "notes": null,
            "warranty": {
                "in_force": true,
                "date_passed": false,
                "mileage_passed": null,
                "days_left": 30,
                "miles_left": null,
                "judged_at_miles": null
            }
        })
    );
}
