use super::*;
use crate::{
    entities::{
        incident::{self, IncidentCategory},
        part::{self, PartStatus},
        wear_reading::{Axle, LengthUnit, WearComponent},
    },
    inputs::{
        appointment::NewAppointment,
        incident::NewFollowup,
        mileage::NewMileageEntry,
        need::{NewNeed, NewOption, OrderDetails, ReturnInput},
        todo::NewTodo,
        wear::NewWearReading,
    },
    services::{
        appointment, incident as incident_svc, mileage, need, service_record, todo as todo_svc,
        wear,
    },
    test_support::{
        add_job, date, race, race_pools, row_count, seed_service, seed_vehicle, test_db,
    },
    units::Measure,
};

async fn add_todo(db: &DatabaseConnection, v: i32, appointment_id: Option<i32>) -> todo::Model {
    todo_svc::add(
        db,
        v,
        NewTodo {
            title: "Bring the receipt".into(),
            appointment_id,
            ..Default::default()
        },
    )
    .await
    .unwrap()
}

async fn add_need(db: &DatabaseConnection, v: i32, job: i32) -> job_need::Model {
    need::add(
        db,
        v,
        job,
        NewNeed {
            name: "Rear pads".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
}

async fn add_option(
    db: &DatabaseConnection,
    v: i32,
    need_id: i32,
    what: &str,
) -> need_option::Model {
    need::add_option(
        db,
        v,
        need_id,
        NewOption {
            description: what.into(),
            price_cents: Some(9_000),
            ..Default::default()
        },
    )
    .await
    .unwrap()
}

fn wear_input(service_id: Option<i32>) -> NewWearReading {
    NewWearReading {
        component: WearComponent::BrakePads,
        axle: Axle::Front,
        reading: Measure::new(6.0, LengthUnit::Millimeter),
        limit: None,
        measured_on: Some(date("2026-11-01")),
        odometer: Some(41_000),
        service_id,
        notes: None,
    }
}

async fn add_incident(db: &DatabaseConnection, v: i32) -> i32 {
    incident::ActiveModel {
        vehicle_id: Set(v),
        category: Set(IncidentCategory::Noise),
        title: Set("Squeak from the front".into()),
        occurred_at: Set(Some(date("2026-11-01"))),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap()
    .id
}

fn record_of(restored: &Restored) -> serde_json::Value {
    serde_json::to_value(&restored.record).unwrap()
}

#[tokio::test]
async fn a_deleted_todo_comes_back_on_its_open_appointment() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let a = appointment::create(
        &db,
        v,
        NewAppointment {
            purpose: "Brakes".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let t = add_todo(&db, v, Some(a.id)).await;

    let deleted = todo_svc::delete(&db, v, t.id).await.unwrap();
    let listed = list(&db, v).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].undo_id, deleted.undo_id);
    assert_eq!(listed[0].kind, DeletedKind::Todo);
    assert_eq!(listed[0].label.as_deref(), Some("Bring the receipt"));

    let back = restore(&db, v, deleted.undo_id).await.unwrap();
    assert_empty(&back.notes);
    let stored = todo_svc::require(&db, v, t.id).await.unwrap();
    assert_eq!(stored.appointment_id, Some(a.id));
    assert_eq!(stored.created_at, t.created_at);
    assert_empty(&list(&db, v).await.unwrap());

    let again = restore(&db, v, deleted.undo_id).await.unwrap_err();
    assert_eq!(
        again.to_string(),
        format!("Undo {} not found", deleted.undo_id)
    );
}

#[tokio::test]
async fn a_todo_whose_appointment_is_gone_comes_back_on_none_and_says_so() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let a = appointment::create(
        &db,
        v,
        NewAppointment {
            purpose: "Brakes".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let t = add_todo(&db, v, Some(a)).await;
    let deleted = todo_svc::delete(&db, v, t.id).await.unwrap();
    appointment::delete(&db, v, a).await.unwrap();

    let back = restore(&db, v, deleted.undo_id).await.unwrap();
    assert_eq!(
        back.notes,
        [format!(
            "To-do {} went back on no appointment, because appointment {a} is closed, cancelled \
             or deleted.",
            t.id
        )]
    );
    assert_eq!(record_of(&back)["appointment_id"], serde_json::Value::Null);
}

#[tokio::test]
async fn the_web_undo_of_a_todo_drops_its_kept_delete() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let t = add_todo(&db, v, None).await;
    let deleted = todo_svc::delete(&db, v, t.id).await.unwrap();

    todo_svc::restore(&db, v, t.id, Some(deleted.todo))
        .await
        .unwrap();

    assert_empty(&list(&db, v).await.unwrap());
    assert!(matches!(
        restore(&db, v, deleted.undo_id).await,
        Err(DomainError::NotFound(_))
    ));
}

// The page holds the row of its own delete. Desktop undoes that delete, edits
// the to-do and deletes it again; the page's undo then keeps the second
// delete's row.
#[tokio::test]
async fn the_web_undo_keeps_the_kept_row_of_a_later_delete() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let t = add_todo(&db, v, None).await;
    let held = todo_svc::delete(&db, v, t.id).await.unwrap();
    restore(&db, v, held.undo_id).await.unwrap();
    todo_svc::update_with_done(
        &db,
        v,
        t.id,
        crate::inputs::todo::UpdateTodo {
            title: Some("Bring both receipts".into()),
            ..Default::default()
        },
        None,
    )
    .await
    .unwrap();
    let later = todo_svc::delete(&db, v, t.id).await.unwrap();

    todo_svc::restore(&db, v, t.id, Some(held.todo))
        .await
        .unwrap();

    let kept: Vec<i32> = list(&db, v)
        .await
        .unwrap()
        .iter()
        .map(|d| d.undo_id)
        .collect();
    assert_eq!(kept, [later.undo_id]);
}

#[tokio::test]
async fn an_undo_of_another_vehicle_reads_as_missing() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let other = seed_vehicle(&db).await;
    let t = add_todo(&db, v, None).await;
    let deleted = todo_svc::delete(&db, v, t.id).await.unwrap();

    let wrong = restore(&db, other, deleted.undo_id).await.unwrap_err();
    let missing = restore(&db, v, 99_999).await.unwrap_err();
    assert_eq!(
        wrong.to_string(),
        format!("Undo {} not found", deleted.undo_id)
    );
    assert_eq!(missing.to_string(), "Undo 99999 not found");
    assert_empty(&list(&db, other).await.unwrap());
}

#[tokio::test]
async fn an_odometer_reading_comes_back_as_it_was() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let reading = mileage::create(
        &db,
        v,
        NewMileageEntry {
            mileage: 41_250,
            recorded_at: Some(date("2026-11-02")),
            source: None,
            notes: Some("Mistyped?".into()),
        },
    )
    .await
    .unwrap();
    let undo_id = mileage::delete(&db, v, reading.id).await.unwrap();
    assert_eq!(
        list(&db, v).await.unwrap()[0].label.as_deref(),
        Some("41250 miles on 2026-11-02")
    );

    restore(&db, v, undo_id).await.unwrap();

    let stored = mileage::list(&db, v).await.unwrap();
    assert_eq!(stored, [reading]);
}

#[tokio::test]
async fn a_wear_reading_whose_service_is_gone_comes_back_with_none() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let kept = wear::create(&db, v, wear_input(None)).await.unwrap();
    let service = seed_service(&db, v).await;
    let orphan = wear::create(&db, v, wear_input(Some(service)))
        .await
        .unwrap();
    let kept_undo = wear::delete(&db, v, kept.id).await.unwrap();
    let orphan_undo = wear::delete(&db, v, orphan.id).await.unwrap();
    service_record::delete(&db, v, service, None).await.unwrap();

    let back = restore(&db, v, kept_undo).await.unwrap();
    assert_empty(&back.notes);
    assert_eq!(
        list(&db, v).await.unwrap()[0].label.as_deref(),
        Some("front brake pads 6 mm on 2026-11-01")
    );
    let back = restore(&db, v, orphan_undo).await.unwrap();
    assert_eq!(
        back.notes,
        [format!(
            "Service {service} is gone, so wear reading {} came back with no service.",
            orphan.id
        )]
    );
    assert_eq!(record_of(&back)["service_id"], serde_json::Value::Null);
    assert_eq!(row_count::<wear_reading::Entity>(&db).await, 2);
}

#[tokio::test]
async fn a_wear_reading_follows_its_service_corrected_since_the_delete() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let service = seed_service(&db, v).await;
    let took = wear::create(
        &db,
        v,
        NewWearReading {
            measured_on: None,
            odometer: None,
            ..wear_input(Some(service))
        },
    )
    .await
    .unwrap();
    let own = wear::create(&db, v, wear_input(Some(service)))
        .await
        .unwrap();
    let took_undo = wear::delete(&db, v, took.id).await.unwrap();
    let own_undo = wear::delete(&db, v, own.id).await.unwrap();
    crate::entities::service_record::ActiveModel {
        id: Set(service),
        service_date: Set(date("2024-01-03")),
        mileage: Set(Some(30_100)),
        ..Default::default()
    }
    .update(&db)
    .await
    .unwrap();

    let back = record_of(&restore(&db, v, took_undo).await.unwrap());
    assert_eq!(
        (
            &back["measured_on"],
            &back["odometer"],
            &back["reading"]["text"]
        ),
        (&json!("2024-01-03"), &json!(30_100), &json!("6 mm"))
    );
    let back = record_of(&restore(&db, v, own_undo).await.unwrap());
    assert_eq!(
        (&back["measured_on"], &back["odometer"]),
        (&json!("2026-11-01"), &json!(41_000))
    );
}

#[tokio::test]
async fn a_followup_comes_back_only_while_its_incident_is_there() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let incident_id = add_incident(&db, v).await;
    let followup = |summary: &str| NewFollowup {
        occurred_at: date("2026-11-03"),
        contact_method: None,
        contact_with: None,
        summary: summary.into(),
        notes: None,
    };
    let one = incident_svc::create_followup(&db, v, incident_id, followup("Called the dealer"))
        .await
        .unwrap();
    let two = incident_svc::create_followup(&db, v, incident_id, followup("Dealer called back"))
        .await
        .unwrap();
    let one_undo = incident_svc::delete_followup(&db, v, incident_id, one.id)
        .await
        .unwrap();
    let two_undo = incident_svc::delete_followup(&db, v, incident_id, two.id)
        .await
        .unwrap();

    let back = restore(&db, v, one_undo).await.unwrap();
    assert_eq!(record_of(&back), serde_json::to_value(&one).unwrap());

    incident_svc::delete(&db, v, incident_id).await.unwrap();
    let err = restore(&db, v, two_undo).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        format!(
            "Incident {incident_id} is gone, so followup {} cannot come back.",
            two.id
        )
    );
    // The refused undo is still kept.
    assert_eq!(list(&db, v).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_chosen_option_comes_back_chosen_with_its_date_and_reason() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let job = add_job(&db, v, "Rear brakes", None).await;
    let n = add_need(&db, v, job).await;
    let o = add_option(&db, v, n.id, "Akebono ceramic").await;
    need::decide(&db, v, n.id, Some(o.id), Some("Low dust".into()))
        .await
        .unwrap();
    crate::test_support::set_decided_on(&db, n.id, "2026-10-01").await;

    let undo_id = need::delete_option(&db, v, o.id).await.unwrap();
    assert_eq!(
        need::require(&db, v, n.id).await.unwrap().chosen_option_id,
        None
    );

    let back = restore(&db, v, undo_id).await.unwrap();
    assert_empty(&back.notes);
    let stored = need::require(&db, v, n.id).await.unwrap();
    assert_eq!(
        (
            stored.chosen_option_id,
            stored.decided_on,
            stored.decision_reason
        ),
        (
            Some(o.id),
            Some(date("2026-10-01")),
            Some("Low dust".into())
        )
    );
}

#[tokio::test]
async fn an_option_comes_back_unchosen_when_its_need_chose_another() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let job = add_job(&db, v, "Rear brakes", None).await;
    let n = add_need(&db, v, job).await;
    let first = add_option(&db, v, n.id, "Akebono ceramic").await;
    let second = add_option(&db, v, n.id, "Textar").await;
    need::decide(&db, v, n.id, Some(first.id), None)
        .await
        .unwrap();
    let undo_id = need::delete_option(&db, v, first.id).await.unwrap();
    need::decide(&db, v, n.id, Some(second.id), None)
        .await
        .unwrap();

    let back = restore(&db, v, undo_id).await.unwrap();
    assert_eq!(
        back.notes,
        [format!(
            "Need {} has chosen option {} since, so option {} came back unchosen.",
            n.id, second.id, first.id
        )]
    );
    assert_eq!(
        need::require(&db, v, n.id).await.unwrap().chosen_option_id,
        Some(second.id)
    );
}

#[tokio::test]
async fn an_option_comes_back_unchosen_when_the_shop_supplies_its_need_since() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let job = add_job(&db, v, "Rear brakes", None).await;
    let n = add_need(&db, v, job).await;
    let o = add_option(&db, v, n.id, "Akebono ceramic").await;
    need::decide(&db, v, n.id, Some(o.id), None).await.unwrap();
    let undo_id = need::delete_option(&db, v, o.id).await.unwrap();
    need::update(
        &db,
        v,
        n.id,
        crate::inputs::need::UpdateNeed {
            supplied_by: Some(Some(crate::entities::part::Supplier::Shop)),
            decision_reason: Some(Some("Shop has OEM stock".into())),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let back = restore(&db, v, undo_id).await.unwrap();
    assert_eq!(
        back.notes,
        [format!(
            "The shop supplies need {} since, so option {} came back unchosen.",
            n.id, o.id
        )]
    );
    let stored = need::require(&db, v, n.id).await.unwrap();
    assert_eq!(
        (stored.chosen_option_id, stored.decision_reason.as_deref()),
        (None, Some("Shop has OEM stock"))
    );
}

#[tokio::test]
async fn an_option_whose_need_is_gone_stays_deleted() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let job = add_job(&db, v, "Rear brakes", None).await;
    let n = add_need(&db, v, job).await;
    let o = add_option(&db, v, n.id, "Akebono ceramic").await;
    let undo_id = need::delete_option(&db, v, o.id).await.unwrap();
    need::delete(&db, v, n.id).await.unwrap();

    let err = restore(&db, v, undo_id).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        format!(
            "Need {} is gone, so option {} cannot come back.",
            n.id, o.id
        )
    );
}

#[tokio::test]
async fn a_need_comes_back_with_its_options_its_choice_and_its_part() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let job = add_job(&db, v, "Rear brakes", None).await;
    let n = add_need(&db, v, job).await;
    let o = add_option(&db, v, n.id, "Akebono ceramic").await;
    let other = add_option(&db, v, n.id, "Textar").await;
    need::decide(&db, v, n.id, Some(o.id), Some("Low dust".into()))
        .await
        .unwrap();
    let bought = need::mark_ordered(
        &db,
        v,
        n.id,
        OrderDetails {
            purchase_date: Some(date("2026-11-01")),
            ..OrderDetails::default()
        },
    )
    .await
    .unwrap();
    let before = need::require(&db, v, n.id).await.unwrap();

    let undo_id = need::delete(&db, v, n.id).await.unwrap();
    assert_eq!(row_count::<need_option::Entity>(&db).await, 0);
    assert_eq!(
        list(&db, v).await.unwrap()[0].label.as_deref(),
        Some("Rear pads")
    );

    let back = restore(&db, v, undo_id).await.unwrap();
    assert_empty(&back.notes);
    let stored = need::require(&db, v, n.id).await.unwrap();
    assert_eq!(
        (
            stored.chosen_option_id,
            stored.decided_on,
            stored.decision_reason.as_deref()
        ),
        (Some(o.id), before.decided_on, Some("Low dust"))
    );
    assert_eq!(stored.part_id, Some(bought.part.part.id));
    assert_eq!(stored.created_at, before.created_at);
    let options: Vec<i32> = need_option::Entity::find()
        .order_by_asc(need_option::Column::Id)
        .all(&db)
        .await
        .unwrap()
        .into_iter()
        .map(|o| o.id)
        .collect();
    assert_eq!(options, [o.id, other.id]);
}

#[tokio::test]
async fn a_need_relinks_its_returned_part_and_says_which_part_it_could_not_link() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let job = add_job(&db, v, "Rear brakes", None).await;
    let n = add_need(&db, v, job).await;
    let o = add_option(&db, v, n.id, "Akebono ceramic").await;
    need::decide(&db, v, n.id, Some(o.id), None).await.unwrap();
    let details = || OrderDetails {
        purchase_date: Some(date("2026-11-01")),
        ..OrderDetails::default()
    };
    let first = need::mark_ordered(&db, v, n.id, details()).await.unwrap();
    need::return_part(
        &db,
        v,
        n.id,
        ReturnInput {
            reason: "Wrong size".into(),
            option_was_wrong: false,
        },
    )
    .await
    .unwrap();
    let second = need::mark_ordered(&db, v, n.id, details()).await.unwrap();
    let returned_id = first.part.part.id;
    let linked_id = second.part.part.id;

    let undo_id = need::delete(&db, v, n.id).await.unwrap();
    // Another need takes the part the deleted need held.
    let taker = add_need(&db, v, job).await;
    need::link_part(&db, v, taker.id, linked_id, None)
        .await
        .unwrap();

    let back = restore(&db, v, undo_id).await.unwrap();
    assert_eq!(
        back.notes,
        [format!(
            "Part {linked_id} is gone or linked to another need, so need {} came back with no \
             part and reads as not yet ordered.",
            n.id
        )]
    );
    let returned = part::Entity::find_by_id(returned_id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(returned.status, PartStatus::Returned);
    assert_eq!(returned.returned_from_need_id, Some(n.id));
    assert_eq!(need::require(&db, v, n.id).await.unwrap().part_id, None);
}

#[tokio::test]
async fn a_need_whose_job_is_gone_stays_deleted() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let job = add_job(&db, v, "Rear brakes", None).await;
    let n = add_need(&db, v, job).await;
    let undo_id = need::delete(&db, v, n.id).await.unwrap();
    crate::services::work_item::delete(&db, v, job)
        .await
        .unwrap();

    let err = restore(&db, v, undo_id).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        format!("Job {job} is gone, so need {} cannot come back.", n.id)
    );
}

#[tokio::test]
async fn a_delete_older_than_the_keep_window_expires_and_is_dropped_by_the_next_delete() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let old = add_todo(&db, v, None).await;
    let old_undo = todo_svc::delete(&db, v, old.id).await.unwrap().undo_id;
    let stale = super::super::now() - chrono::Duration::days(KEEP_DAYS + 1);
    deleted_record::Entity::update_many()
        .col_expr(deleted_record::Column::DeletedAt, Expr::value(stale))
        .exec(&db)
        .await
        .unwrap();

    assert_empty(&list(&db, v).await.unwrap());
    let err = restore(&db, v, old_undo).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        format!("Undo {old_undo} has expired: a delete can be undone for 30 days.")
    );

    let fresh = add_todo(&db, v, None).await;
    todo_svc::delete(&db, v, fresh.id).await.unwrap();
    assert_eq!(row_count::<deleted_record::Entity>(&db).await, 1);
}

#[tokio::test]
async fn a_delete_an_older_version_kept_can_no_longer_be_undone() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let t = add_todo(&db, v, None).await;
    let undo_id = todo_svc::delete(&db, v, t.id).await.unwrap().undo_id;
    deleted_record::Entity::update_many()
        .col_expr(
            deleted_record::Column::Payload,
            Expr::value("{\"kind\":\"todo\"}"),
        )
        .exec(&db)
        .await
        .unwrap();

    assert_eq!(list(&db, v).await.unwrap()[0].label, None);
    let err = restore(&db, v, undo_id).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        format!(
            "Undo {undo_id} can no longer be undone: the todo was deleted by an older version."
        )
    );
}

#[tokio::test]
async fn two_undos_at_once_put_the_record_back_once() {
    let (_dir, pools) = race_pools().await;
    let db = &pools[0];
    let v = seed_vehicle(db).await;
    let t = add_todo(db, v, None).await;
    let undo_id = todo_svc::delete(db, v, t.id).await.unwrap().undo_id;

    let results = race(
        &pools,
        |_, db| async move { restore(&db, v, undo_id).await },
    )
    .await;

    assert_eq!(
        results.iter().filter(|r| r.is_ok()).count(),
        1,
        "{results:?}"
    );
    assert!(
        results
            .iter()
            .filter_map(|r| r.as_ref().err())
            .all(|e| matches!(e, DomainError::NotFound(_))),
        "{results:?}"
    );
}

use crate::test_support::assert_empty;
use sea_orm::sea_query::Expr;
use serde_json::json;
