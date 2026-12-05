// The undo tools: `list_deleted` and `undo_delete`, after the leaf deletes.

mod common;

use common::{add_vehicle, assert_unknown_field_rejected, connect, id};
use serde_json::json;

// Each leaf delete replies with an undo id, the listing shows every one, and
// `undo_delete` puts a need back with its options and its choice.
#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one story through every leaf delete and its undo"
)]
async fn every_leaf_delete_can_be_listed_and_undone() {
    let t = connect().await;
    let v = add_vehicle(&t, "GTI").await;
    let todo = id(&t
        .call(
            "add_todo",
            json!({ "vehicle_id": v, "title": "Bring the receipt" }),
        )
        .await);
    let reading = id(&t
        .call(
            "log_mileage",
            json!({ "vehicle_id": v, "mileage": 41_250, "recorded_at": "2026-11-02" }),
        )
        .await);
    let job = id(&t
        .call(
            "plan_work",
            json!({ "vehicle_id": v, "title": "Rear brakes" }),
        )
        .await);
    let need = id(&t
        .call(
            "add_need",
            json!({ "vehicle_id": v, "work_item_id": job, "name": "Rear pads" }),
        )
        .await);
    let option = id(&t
        .call(
            "add_need_option",
            json!({ "vehicle_id": v, "need_id": need, "description": "Akebono ceramic" }),
        )
        .await);
    t.call(
        "update_need",
        json!({ "vehicle_id": v, "need_id": need, "chosen_option_id": option,
                "decision_reason": "Low dust" }),
    )
    .await;

    let todo_undo = t
        .call("delete_todo", json!({ "vehicle_id": v, "todo_id": todo }))
        .await;
    assert_eq!(todo_undo["deleted"], "to-do");
    let reading_undo = t
        .call(
            "delete_mileage",
            json!({ "vehicle_id": v, "mileage_id": reading }),
        )
        .await;
    let need_undo = t
        .call("delete_need", json!({ "vehicle_id": v, "need_id": need }))
        .await;

    let listed = t.call("list_deleted", json!({ "vehicle_id": v })).await;
    let kinds: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["need", "mileage", "todo"]);
    assert_eq!(listed[0]["undo_id"], need_undo["undo_id"]);
    assert_eq!(listed[0]["record_id"], need);
    assert_eq!(listed[0]["label"], "Rear pads");
    assert!(listed[0]["deleted_at"].as_str().unwrap().ends_with('Z'));

    let back = t
        .call(
            "undo_delete",
            json!({ "vehicle_id": v, "undo_id": need_undo["undo_id"] }),
        )
        .await;
    assert_eq!(back["kind"], "need");
    assert_eq!(back["record"]["need"]["id"], need);
    assert_eq!(back["record"]["need"]["chosen_option_id"], option);
    assert_eq!(back["record"]["need"]["decision_reason"], "Low dust");
    assert_eq!(back["record"]["options"][0]["id"], option);
    assert!(back.get("notes").is_none(), "{back}");

    let back = t
        .call(
            "undo_delete",
            json!({ "vehicle_id": v, "undo_id": todo_undo["undo_id"] }),
        )
        .await;
    assert_eq!(back["record"]["id"], todo);
    assert_eq!(back["record"]["title"], "Bring the receipt");
    t.call(
        "undo_delete",
        json!({ "vehicle_id": v, "undo_id": reading_undo["undo_id"] }),
    )
    .await;
    let readings = t.call("list_mileage", json!({ "vehicle_id": v })).await;
    assert_eq!(readings[0]["id"], reading);

    assert_eq!(
        t.call("list_deleted", json!({ "vehicle_id": v })).await,
        json!([])
    );
    let err = t
        .call_err(
            "undo_delete",
            json!({ "vehicle_id": v, "undo_id": need_undo["undo_id"] }),
        )
        .await;
    assert_eq!(err, format!("Undo {} not found", need_undo["undo_id"]));
}

// An undo of another vehicle reads exactly like one that does not exist.
#[tokio::test]
async fn an_undo_of_another_vehicle_reads_as_missing() {
    let t = connect().await;
    let v = add_vehicle(&t, "GTI").await;
    let other = add_vehicle(&t, "Alltrack").await;
    let todo = id(&t
        .call(
            "add_todo",
            json!({ "vehicle_id": v, "title": "Bring the receipt" }),
        )
        .await);
    let undo_id = t
        .call("delete_todo", json!({ "vehicle_id": v, "todo_id": todo }))
        .await["undo_id"]
        .clone();

    let wrong = t
        .call_err(
            "undo_delete",
            json!({ "vehicle_id": other, "undo_id": undo_id }),
        )
        .await;
    let missing = t
        .call_err("undo_delete", json!({ "vehicle_id": v, "undo_id": 99_999 }))
        .await;
    assert_eq!(wrong, format!("Undo {undo_id} not found"));
    assert_eq!(missing, "Undo 99999 not found");
}

#[tokio::test]
async fn undo_tools_reject_unknown_arguments() {
    let t = connect().await;
    assert_unknown_field_rejected(
        &t,
        "undo_delete",
        json!({ "vehicle_id": 1, "undo_id": 1, "kind": "todo" }),
        "kind",
    )
    .await;
    assert_unknown_field_rejected(
        &t,
        "list_deleted",
        json!({ "vehicle_id": 1, "limit": 5 }),
        "limit",
    )
    .await;
}
