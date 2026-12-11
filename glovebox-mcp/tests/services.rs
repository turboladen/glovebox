mod common;

use common::{
    connect, minimal_service, new_vehicle, reminder_status, schedule_item_every_12_months,
};
use glovebox_shared::{
    inputs::vehicle::NewVehicle,
    services::{schedule as schedule_svc, service_record as svc_svc, vehicle},
    test_support::days_ago,
};
use serde_json::json;

#[tokio::test]
async fn record_service_then_summarize_recent_activity_round_trip() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();

    let recorded = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-06-01",
                "description": "Oil change + filter",
                "mileage": 48_000,
                "total_cost_cents": 8_999,
                "line_items": [
                    { "description": "5W-30 oil 5qt", "work_kind": "maintenance", "cost_cents": 4_500 }
                ]
            }),
        )
        .await;
    assert!(recorded.to_string().contains("Oil change + filter"));

    let feed = t
        .call("summarize_recent_activity", json!({ "vehicle_id": v.id }))
        .await
        .to_string();
    assert!(
        feed.contains("Oil change + filter") && feed.contains("48000"),
        "activity feed must include the recorded service; got: {feed}"
    );
}

#[tokio::test]
async fn taking_a_job_off_a_service_as_not_done_brings_its_reminder_back() {
    let t = connect().await;
    let v = vehicle::create(
        &t.db,
        NewVehicle {
            purchase_date: Some(glovebox_shared::test_support::date("2020-01-01")),
            ..new_vehicle("Daily")
        },
    )
    .await
    .unwrap();
    let item = schedule_svc::create(
        &t.db,
        schedule_item_every_12_months(v.id, "Brake fluid flush"),
    )
    .await
    .unwrap();
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Flush brake fluid", "schedule_item_id": item.id }),
        )
        .await;

    let service = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": days_ago(0), "work_item_ids": [job["id"]] }),
        )
        .await;
    assert_eq!(service["schedule_item_ids"], json!([item.id]));
    assert_eq!(reminder_status(&t, v.id, "Brake fluid flush").await, "ok");

    let fixed = t
        .call(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": service["id"],
                "work_item_ids": [],
                "completed_work": "did_not_happen"
            }),
        )
        .await;
    assert_eq!(fixed["schedule_item_ids"], json!([]));
    assert_eq!(fixed["released_schedule_item_ids"], json!([item.id]));
    assert_eq!(
        reminder_status(&t, v.id, "Brake fluid flush").await,
        "overdue"
    );

    let again = t
        .call(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "notes": "Checked" }),
        )
        .await;
    assert!(again.get("released_schedule_item_ids").is_none(), "{again}");
}

#[tokio::test]
async fn deleting_a_service_lists_the_schedule_items_that_stopped_counting() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let item = schedule_svc::create(
        &t.db,
        schedule_item_every_12_months(v.id, "Brake fluid flush"),
    )
    .await
    .unwrap();
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Flush brake fluid", "schedule_item_id": item.id }),
        )
        .await;
    let service = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": days_ago(0), "work_item_ids": [job["id"]] }),
        )
        .await;

    let deleted = t
        .call(
            "delete_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "completed_work": "did_not_happen" }),
        )
        .await;
    assert_eq!(deleted["schedule_items_released"], json!([item.id]));
}

#[tokio::test]
async fn record_service_schedule_item_ids_clears_the_overdue_reminder() {
    let t = connect().await;
    let v = vehicle::create(
        &t.db,
        NewVehicle {
            purchase_date: Some(glovebox_shared::test_support::date("2020-01-01")),
            ..new_vehicle("Daily")
        },
    )
    .await
    .unwrap();
    let item = schedule_svc::create(
        &t.db,
        schedule_item_every_12_months(v.id, "Brake fluid flush"),
    )
    .await
    .unwrap();

    // Never serviced since a 2020 purchase, so the 12-month item is overdue.
    assert_eq!(
        reminder_status(&t, v.id, "Brake fluid flush").await,
        "overdue"
    );

    // Dated today, so the 12-month interval has only just restarted on
    // whatever day this runs.
    t.call(
        "record_service",
        json!({
            "vehicle_id": v.id,
            "service_date": days_ago(0),
            "description": "Brake fluid flush",
            "schedule_item_ids": [item.id]
        }),
    )
    .await;
    assert_eq!(reminder_status(&t, v.id, "Brake fluid flush").await, "ok");

    // Linking another vehicle's schedule item is a clean not-found tool
    // error, and nothing is recorded.
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let err = t
        .call_err(
            "record_service",
            json!({
                "vehicle_id": other.id,
                "service_date": "2026-06-20",
                "schedule_item_ids": [item.id]
            }),
        )
        .await;
    assert!(err.contains("not found"), "got: {err}");
    assert!(
        svc_svc::list(&t.db, other.id).await.unwrap().is_empty(),
        "rejected link must not create a record"
    );
}

#[tokio::test]
async fn record_service_payer_flows_into_cost_summary_split() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();

    // A $100 self-paid service (payer omitted, so it defaults to self).
    t.call_full(
        "record_service",
        json!({
            "vehicle_id": v.id,
            "service_date": "2026-06-01",
            "description": "Brakes",
            "total_cost_cents": 10_000
        }),
    )
    .await;

    // A $150 insurance-paid repair.
    let repair = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-06-15",
                "description": "Collision repair",
                "total_cost_cents": 15_000,
                "paid_by": "insurance",
                "payer_note": "Progressive claim #12345"
            }),
        )
        .await
        .to_string();
    assert!(
        repair.contains("insurance") && repair.contains("Progressive claim #12345"),
        "record_service must echo the payer fields; got: {repair}"
    );

    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(summary["out_of_pocket_cents"], 10_000);
    assert_eq!(summary["covered_cents"], 15_000);
    assert_eq!(summary["total_cost_cents"], 25_000);

    // An unknown payer is a tool-level error, not a protocol failure.
    let err = t
        .call_err(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-06-20",
                "description": "Bogus payer",
                "paid_by": "my neighbor"
            }),
        )
        .await;
    assert!(
        err.contains("paid_by: unknown variant") && err.contains("third_party"),
        "the error must name the argument and list the valid payers; got: {err}"
    );
}

// Re-recording the same invoice_ref returns the same record, so a retry loop
// cannot create duplicate service records.
#[tokio::test]
async fn record_service_same_invoice_ref_is_idempotent() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();

    let args = json!({
        "vehicle_id": v.id,
        "service_date": "2026-06-01",
        "description": "Oil change",
        "total_cost_cents": 8_999,
        "invoice_ref": "FCP-2026-06-1234"
    });

    let first = t.call("record_service", args.clone()).await;
    let second = t.call("record_service", args).await;
    assert_eq!(second["id"], first["id"], "same invoice_ref, same record");
    assert_eq!(
        svc_svc::list(&t.db, v.id).await.unwrap().len(),
        1,
        "no duplicate record was created"
    );
}

#[tokio::test]
async fn link_service_to_maintenance_add_defaults_and_replace_overwrites() {
    let t = connect().await;
    let v = vehicle::create(
        &t.db,
        NewVehicle {
            purchase_date: Some(glovebox_shared::test_support::date("2020-01-01")),
            ..new_vehicle("Daily")
        },
    )
    .await
    .unwrap();
    let oil = schedule_svc::create(&t.db, schedule_item_every_12_months(v.id, "Oil change"))
        .await
        .unwrap();
    let brake = schedule_svc::create(&t.db, schedule_item_every_12_months(v.id, "Brake fluid"))
        .await
        .unwrap();

    // An imported record, created without links, leaves the oil reminder
    // overdue. It is dated today so that linking it reads `ok` on whatever
    // day this runs.
    let imported = svc_svc::create(
        &t.db,
        v.id,
        minimal_service(&days_ago(0), "Oil + brake fluid service"),
    )
    .await
    .unwrap();
    assert_eq!(reminder_status(&t, v.id, "Oil change").await, "overdue");

    // Default mode is add: link the oil item.
    t.call(
        "link_service_to_maintenance",
        json!({
            "vehicle_id": v.id,
            "service_record_id": imported.record.id,
            "schedule_item_ids": [oil.id]
        }),
    )
    .await;
    // Then the brake item in a second pass; the first link survives.
    let payload = t
        .call(
            "link_service_to_maintenance",
            json!({
                "vehicle_id": v.id,
                "service_record_id": imported.record.id,
                "schedule_item_ids": [brake.id],
                "mode": "add"
            }),
        )
        .await;
    let mut ids: Vec<i64> = payload["schedule_item_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_i64().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, vec![i64::from(oil.id), i64::from(brake.id)]);

    assert_eq!(reminder_status(&t, v.id, "Oil change").await, "ok");

    // Replace mode overwrites the set.
    let payload = t
        .call(
            "link_service_to_maintenance",
            json!({
                "vehicle_id": v.id,
                "service_record_id": imported.record.id,
                "schedule_item_ids": [brake.id],
                "mode": "replace"
            }),
        )
        .await;
    assert_eq!(
        payload["schedule_item_ids"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(payload["schedule_item_ids"][0], brake.id);

    // An unknown mode is an actionable tool error.
    let err = t
        .call_err(
            "link_service_to_maintenance",
            json!({
                "vehicle_id": v.id,
                "service_record_id": imported.record.id,
                "schedule_item_ids": [oil.id],
                "mode": "merge"
            }),
        )
        .await;
    assert!(
        err.contains("mode: unknown variant `merge`, expected `add` or `replace`"),
        "got: {err}"
    );
}

#[tokio::test]
async fn link_service_to_maintenance_wrong_parent_both_ways() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Mine")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let mine_item = schedule_svc::create(&t.db, schedule_item_every_12_months(v.id, "Oil"))
        .await
        .unwrap();
    let mine_svc = svc_svc::create(&t.db, v.id, minimal_service("2026-06-01", "Mine"))
        .await
        .unwrap();
    let foreign_item = schedule_svc::create(&t.db, schedule_item_every_12_months(other.id, "Oil"))
        .await
        .unwrap();
    let foreign_svc = svc_svc::create(&t.db, other.id, minimal_service("2026-06-01", "Theirs"))
        .await
        .unwrap();

    // Another vehicle's service record reads as missing.
    let err = t
        .call_err(
            "link_service_to_maintenance",
            json!({
                "vehicle_id": v.id,
                "service_record_id": foreign_svc.record.id,
                "schedule_item_ids": [mine_item.id]
            }),
        )
        .await;
    assert!(
        err.contains(&format!(
            "Service record {} not found",
            foreign_svc.record.id
        )),
        "got: {err}"
    );

    // Another vehicle's schedule item reads as missing; nothing was linked.
    let err = t
        .call_err(
            "link_service_to_maintenance",
            json!({
                "vehicle_id": v.id,
                "service_record_id": mine_svc.record.id,
                "schedule_item_ids": [foreign_item.id]
            }),
        )
        .await;
    assert!(
        err.contains(&format!("Schedule item {} not found", foreign_item.id)),
        "got: {err}"
    );
    let fetched = svc_svc::get(&t.db, v.id, mine_svc.record.id).await.unwrap();
    glovebox_shared::test_support::assert_empty(&fetched.schedule_item_ids);
}

#[tokio::test]
async fn record_service_files_a_multi_line_invoice_in_one_call() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    c.call("add_shop", json!({ "name": "Example VW" })).await;
    let out = c
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": "2025-03-24", "end_date": "2025-03-25",
                "performed_by": "shop", "shop_name": "Example VW", "mileage": 53010,
                "invoice_ref": "RO-1182", "total_cost_cents": 48250,
                "line_items": [
                    {"description": "Brake fluid flush", "work_kind": "maintenance", "cost_cents": 14900},
                    {"description": "Install owner-supplied pads", "work_kind": "repair", "cost_cents": 33350}],
                "parts": [{"name": "Front brake pads", "seller": "FCP Euro", "supplied_by": "self",
                           "cost_cents": 8900}]
            }),
        )
        .await;
    assert_eq!(out["performed_by"], "shop");
    assert_eq!(out["end_date"], "2025-03-25");
    assert_eq!(out["parts"][0]["supplied_by"], "self");
    assert_eq!(out["parts"][0]["installed_odometer"], 53010);
    assert_eq!(out["line_items"][1]["work_kind"], "repair");
    assert!(out.get("already_recorded").is_none(), "got: {out}");
    assert!(out.get("message").is_none(), "got: {out}");

    let read = c
        .call(
            "get_service",
            json!({"vehicle_id": v, "service_id": out["id"]}),
        )
        .await;
    assert!(read.get("already_recorded").is_none(), "got: {read}");
    assert!(read.get("message").is_none(), "got: {read}");

    let again = c
        .call_full(
            "record_service",
            json!({"vehicle_id": v, "service_date": "2025-03-24", "invoice_ref": "RO-1182"}),
        )
        .await;
    assert_eq!(again["already_recorded"], true);
    assert_eq!(again["id"], out["id"]);
    let id = out["id"].as_i64().unwrap();
    assert_eq!(
        again["message"],
        format!(
            "This invoice number is already recorded as service {id}; nothing in this call was \
             applied. Use correct_service to change it."
        )
    );

    // Different values sent with the same invoice number are ignored, and the message says so.
    let refiled = c
        .call_full(
            "record_service",
            json!({"vehicle_id": v, "service_date": "2025-03-24", "invoice_ref": "RO-1182",
                   "total_cost_cents": 99_900}),
        )
        .await;
    assert_eq!(refiled["total_cost_cents"], 48_250);
    assert!(
        refiled["message"]
            .as_str()
            .unwrap()
            .contains("nothing in this call")
    );
}

#[tokio::test]
async fn record_service_rejects_a_bad_work_kind_or_performer_with_the_argument_path() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    // A bad value inside a line names the line and the argument.
    let err = c
        .call_err(
            "record_service",
            json!({"vehicle_id": v, "service_date": "2025-03-24",
                   "line_items": [{"description": "Oil", "work_kind": "maintenance"},
                                  {"description": "Tune", "work_kind": "upgrade"}]}),
        )
        .await;
    assert!(
        err.contains("line_items[1].work_kind") && err.contains("`mod`"),
        "got: {err}"
    );
    let err = c
        .call_err(
            "record_service",
            json!({"vehicle_id": v, "service_date": "2025-03-24", "performed_by": "dealer"}),
        )
        .await;
    assert!(
        err.contains("performed_by: unknown variant") && err.contains("`shop`"),
        "got: {err}"
    );
    let listed = c.call("list_services", json!({ "vehicle_id": v })).await;
    assert_eq!(listed, json!([]), "a refused call records nothing");
}

#[tokio::test]
async fn correct_service_refuses_a_value_outside_a_list_and_changes_nothing() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    let recorded = c
        .call(
            "record_service",
            json!({"vehicle_id": v, "service_date": "2025-03-24", "paid_by": "insurance",
                   "line_items": [{"description": "Bodywork", "work_kind": "repair"}]}),
        )
        .await;
    let sid = recorded["id"].clone();

    for (arguments, path) in [
        (json!({"paid_by": "bogus", "notes": "x"}), "paid_by"),
        (
            json!({"performed_by": "dealer", "notes": "x"}),
            "performed_by",
        ),
        (
            json!({"notes": "x",
                   "line_items": [{"description": "Tune", "work_kind": "upgrade"}]}),
            "line_items[0].work_kind",
        ),
    ] {
        let mut arguments = arguments;
        arguments["vehicle_id"] = json!(v);
        arguments["service_id"] = sid.clone();
        let err = c.call_err("correct_service", arguments).await;
        assert!(
            err.contains(&format!("{path}: unknown variant")),
            "got: {err}"
        );
    }

    let read = c
        .call("get_service", json!({"vehicle_id": v, "service_id": sid}))
        .await;
    assert_eq!(read["paid_by"], "insurance");
    assert_eq!(read["performed_by"], "shop");
    assert!(read["notes"].is_null(), "got: {read}");
    assert_eq!(read["line_items"][0]["work_kind"], "repair");
}

#[tokio::test]
async fn correct_service_changes_the_cost_and_replaces_the_lines() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recorded = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-06-01",
                "description": "Brakes",
                "notes": "rotors warped",
                "total_cost_cents": 48_250,
                "line_items": [
                    { "description": "Pads", "work_kind": "maintenance", "cost_cents": 20_000 }
                ]
            }),
        )
        .await;
    let sid = recorded["id"].clone();

    let corrected = t
        .call_full(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": sid,
                "total_cost_cents": 48_520,
                "notes": null,
                "line_items": [
                    { "description": "Pads", "work_kind": "maintenance", "cost_cents": 20_000 },
                    { "description": "Rotors", "work_kind": "repair", "cost_cents": 28_520 }
                ]
            }),
        )
        .await;
    assert_eq!(corrected["total_cost_cents"], 48_520);
    assert!(
        corrected["notes"].is_null(),
        "null clears notes: {corrected}"
    );
    assert_eq!(corrected["description"], "Brakes", "absent keys stay put");
    assert_eq!(corrected["line_items"].as_array().map(Vec::len), Some(2));

    let listed = t
        .call(
            "list_services",
            json!({ "vehicle_id": v.id, "from": "2026-01-01", "to": "2026-12-31" }),
        )
        .await;
    assert_eq!(listed.as_array().map(Vec::len), Some(1));
    let outside = t
        .call(
            "list_services",
            json!({ "vehicle_id": v.id, "from": "2027-01-01" }),
        )
        .await;
    assert_eq!(outside, json!([]));

    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let wrong = t
        .call_err(
            "correct_service",
            json!({ "vehicle_id": other.id, "service_id": sid, "notes": "x" }),
        )
        .await;
    let missing = t
        .call_err(
            "correct_service",
            json!({ "vehicle_id": other.id, "service_id": 99999, "notes": "x" }),
        )
        .await;
    assert_eq!(
        wrong.replace(&sid.to_string(), "N"),
        missing.replace("99999", "N")
    );

    let wrong_delete = t
        .call_err(
            "delete_service",
            json!({ "vehicle_id": other.id, "service_id": sid }),
        )
        .await;
    assert_eq!(
        wrong_delete.replace(&sid.to_string(), "N"),
        t.call_err(
            "delete_service",
            json!({ "vehicle_id": other.id, "service_id": 99999 })
        )
        .await
        .replace("99999", "N")
    );

    t.call(
        "delete_service",
        json!({ "vehicle_id": v.id, "service_id": sid }),
    )
    .await;
    let gone = t
        .call_err(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": sid }),
        )
        .await;
    assert!(gone.contains("not found"), "got: {gone}");
}

#[tokio::test]
async fn delete_service_done_another_way_keeps_the_incident_and_work_done() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": "Squeak", "category": "noise" }),
        )
        .await;
    let work = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Fix squeak" }),
        )
        .await;
    let recorded = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-06-01",
                "resolved_incident_ids": [incident["id"]],
                "work_item_ids": [work["id"]]
            }),
        )
        .await;
    let args = json!({ "vehicle_id": v.id, "service_id": recorded["id"] });
    let refused = t.call_err("delete_service", args.clone()).await;
    assert!(
        refused.contains("\"Fix squeak\"") && refused.contains("\"Squeak\""),
        "got: {refused}"
    );

    t.call(
        "delete_service",
        json!({ "vehicle_id": v.id, "service_id": recorded["id"], "completed_work": "done_another_way" }),
    )
    .await;

    let kept = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": incident["id"] }),
        )
        .await;
    assert_eq!(kept["resolved"], true);
    let work = t
        .call(
            "list_planned_work",
            json!({ "vehicle_id": v.id, "include_done": true }),
        )
        .await;
    assert_eq!(work["items"][0]["status"], "done", "got: {work}");
}

#[tokio::test]
async fn delete_service_reopens_the_incident_and_work_it_closed() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": "Squeak", "category": "noise" }),
        )
        .await;
    let work = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Fix squeak" }),
        )
        .await;
    let recorded = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-06-01",
                "resolved_incident_ids": [incident["id"]],
                "work_item_ids": [work["id"]]
            }),
        )
        .await;
    let fixed = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": incident["id"] }),
        )
        .await;
    assert_eq!(fixed["resolved"], true);

    let deleted = t
        .call(
            "delete_service",
            json!({ "vehicle_id": v.id, "service_id": recorded["id"], "completed_work": "did_not_happen" }),
        )
        .await;
    assert_eq!(deleted["appointments_reopened"], json!([]));
    assert_eq!(deleted["jobs_unassigned"], json!([]));

    let reopened = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": incident["id"] }),
        )
        .await;
    assert_eq!(reopened["resolved"], false);
    let planned = t
        .call("list_planned_work", json!({ "vehicle_id": v.id }))
        .await;
    assert_eq!(planned["items"][0]["status"], "planned");
}

#[tokio::test]
async fn delete_service_names_the_appointments_it_moves() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let mut jobs = Vec::new();
    for (purpose, status) in [("Brakes", "done"), ("Wipers", "cancelled")] {
        let appt = t
            .call(
                "plan_appointment",
                json!({ "vehicle_id": v.id, "purpose": purpose }),
            )
            .await["id"]
            .clone();
        let job = t
            .call(
                "plan_work",
                json!({ "vehicle_id": v.id, "title": purpose, "appointment_id": appt }),
            )
            .await["id"]
            .clone();
        jobs.push((appt, job, status));
    }
    let recorded = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-06-01",
                "work_item_ids": [jobs[0].1, jobs[1].1]
            }),
        )
        .await;
    for (appt, _, status) in &jobs {
        t.call(
            "update_appointment",
            json!({ "vehicle_id": v.id, "appointment_id": appt, "status": status }),
        )
        .await;
    }

    let deleted = t
        .call(
            "delete_service",
            json!({ "vehicle_id": v.id, "service_id": recorded["id"], "completed_work": "did_not_happen" }),
        )
        .await;
    assert_eq!(deleted["appointments_reopened"], json!([jobs[0].0]));
    assert_eq!(deleted["jobs_unassigned"], json!([jobs[1].1]));
}

#[tokio::test]
async fn services_tools_reject_unknown_arguments() {
    let t = connect().await;
    common::assert_unknown_field_rejected(
        &t,
        "correct_service",
        json!({ "vehicle_id": 1, "service_id": 1, "recall_ids": [1] }),
        "recall_ids",
    )
    .await;
    common::assert_unknown_field_rejected(&t, "record_service", json!({ "vehicle_id": 1, "service_date": "2026-11-10", "line_items": [{ "description": "Oil", "work_kind": "maintenance", "category": "x" }] }), "category").await;
    common::assert_unknown_field_rejected(&t, "record_service", json!({ "vehicle_id": 1, "service_date": "2026-11-10", "parts": [{ "name": "Filter", "brand": "Mann" }] }), "brand").await;
    common::assert_unknown_field_rejected(&t, "record_service", json!({ "vehicle_id": 1, "service_date": "2026-11-10", "parts": [{ "name": "Kit", "contents": [{ "name": "Filter", "sku": "x" }] }] }), "sku").await;
}

#[tokio::test]
async fn correct_service_sets_changes_and_clears_the_invoice_ref() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let first = t
        .call_full(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-01-10", "invoice_ref": "RO-1" }),
        )
        .await;
    let second = t
        .call_full(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-02-10" }),
        )
        .await;

    let clash = t
        .call_err(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": second["id"], "invoice_ref": " RO-1 " }),
        )
        .await;
    assert!(
        clash.contains(&format!("service {}", first["id"])) && clash.contains("RO-1"),
        "a clash names the other service; got: {clash}"
    );

    let set = t
        .call_full(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": second["id"], "invoice_ref": "RO-2" }),
        )
        .await;
    assert_eq!(set["invoice_ref"], "RO-2");
    let cleared = t
        .call_full(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": second["id"], "invoice_ref": null }),
        )
        .await;
    assert!(cleared["invoice_ref"].is_null(), "got: {cleared}");
    // Keeping a service's own ref is not a clash.
    t.call_full(
        "correct_service",
        json!({ "vehicle_id": v.id, "service_id": first["id"], "invoice_ref": "RO-1" }),
    )
    .await;
}

#[tokio::test]
async fn correct_service_moves_the_jobs_a_service_completed() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let plan = |title: &'static str| {
        let t = &t;
        async move {
            t.call("plan_work", json!({ "vehicle_id": v.id, "title": title }))
                .await["id"]
                .clone()
        }
    };
    let wrong = plan("Rear wiper").await;
    let right = plan("Front wiper").await;
    let service = t
        .call_full(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-11-01", "work_item_ids": [wrong] }),
        )
        .await;

    let err = t
        .call_err(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "work_item_ids": [right] }),
        )
        .await;
    assert!(
        err.contains("Rear wiper") && err.contains("Nothing was changed"),
        "got: {err}"
    );

    let fixed = t
        .call_full(
            "correct_service",
            json!({
                "vehicle_id": v.id, "service_id": service["id"], "work_item_ids": [right],
                "completed_work": "did_not_happen"
            }),
        )
        .await;
    assert_eq!(
        fixed["completed_work_items"][0]["id"], right,
        "got: {fixed}"
    );
    let planned = t
        .call("list_planned_work", json!({ "vehicle_id": v.id }))
        .await;
    let titles: Vec<&serde_json::Value> = planned["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| &j["title"])
        .collect();
    assert_eq!(titles, [&json!("Rear wiper")], "got: {planned}");
}

#[tokio::test]
async fn correct_service_replaces_the_recalls_it_performed() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let wrong = common::seed_recall(&t.db, v.id, "24V110000").await;
    let right = common::seed_recall(&t.db, v.id, "24V220000").await;
    let service = t
        .call_full(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-03-01", "recall_finding_ids": [wrong] }),
        )
        .await;

    let fixed = t
        .call_full(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "recall_finding_ids": [right], "completed_work": "did_not_happen" }),
        )
        .await;
    let performed: Vec<&serde_json::Value> = fixed["performed_recalls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["finding_id"])
        .collect();
    assert_eq!(performed, [&json!(right)]);
    // The recall no longer named reads as open again.
    let coming = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    let open: Vec<&serde_json::Value> = coming["recalls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["finding_id"])
        .collect();
    assert_eq!(open, [&json!(wrong)], "got: {coming}");

    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let foreign = common::seed_recall(&t.db, other.id, "24V330000").await;
    let wrong_vehicle = t
        .call_err(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "recall_finding_ids": [foreign] }),
        )
        .await;
    let missing = t
        .call_err(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "recall_finding_ids": [99_999] }),
        )
        .await;
    assert_eq!(
        wrong_vehicle.replace(&foreign.to_string(), "N"),
        missing.replace("99999", "N")
    );
}

#[tokio::test]
async fn correct_service_keeps_the_recall_of_a_job_the_service_completed() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recall = common::seed_recall(&t.db, v.id, "24V110000").await;
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Recall", "research_finding_id": recall }),
        )
        .await;
    let service = t
        .call_full(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-03-01", "work_item_ids": [job["id"]] }),
        )
        .await;

    // The service keeps the job it completed, so the call needs no `completed_work`.
    let fixed = t
        .call_full(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "recall_finding_ids": [] }),
        )
        .await;
    assert_eq!(fixed["performed_recalls"][0]["finding_id"], recall);
    let coming = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    assert!(
        coming["recalls"].as_array().unwrap().is_empty(),
        "got: {coming}"
    );
}

#[tokio::test]
async fn correct_service_keeps_the_recall_of_a_job_it_lists() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recall = common::seed_recall(&t.db, v.id, "24V110000").await;
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Recall", "research_finding_id": recall }),
        )
        .await;
    let service = t
        .call_full(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-03-01", "recall_finding_ids": [recall] }),
        )
        .await;

    // The listed job brings the recall back, so the call needs no `completed_work`.
    let fixed = t
        .call_full(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "recall_finding_ids": [], "work_item_ids": [job["id"]] }),
        )
        .await;
    assert_eq!(fixed["performed_recalls"][0]["finding_id"], recall);
    let coming = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    assert!(
        coming["recalls"].as_array().unwrap().is_empty(),
        "got: {coming}"
    );
}

#[tokio::test]
async fn correcting_a_service_moves_its_parts_and_a_shop_part_is_not_charged_twice() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let service = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2024-03-01",
                "mileage": 50_000,
                "total_cost_cents": 20_000,
                "parts": [
                    { "name": "Spark plug set", "supplied_by": "shop", "cost_cents": 6_000 },
                    { "name": "Front pads", "supplied_by": "self", "cost_cents": 9_000 }
                ]
            }),
        )
        .await;

    // The shop's part is inside the invoice total; the owner's pads are not.
    let costs = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(costs["total_cost_cents"], 29_000, "got: {costs}");

    let corrected = t
        .call_full(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": service["id"],
                "service_date": "2024-03-10",
                "mileage": 50_500
            }),
        )
        .await;
    for part in corrected["parts"].as_array().expect("parts") {
        assert_eq!(part["installed_date"], "2024-03-10", "got: {part}");
        assert_eq!(part["installed_odometer"], 50_500, "got: {part}");
    }
}

#[tokio::test]
async fn record_service_installs_parts_recorded_earlier() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let pads = t
        .call(
            "record_part",
            json!({ "vehicle_id": v.id, "name": "Front pads", "seller": "FCP Euro" }),
        )
        .await;
    let service = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-04-01",
                "mileage": 50_000,
                "part_ids": [pads["id"]]
            }),
        )
        .await;
    assert_eq!(service["part_ids"], json!([pads["id"]]));
    assert_eq!(service["parts"][0]["status"], "installed");
    assert_eq!(service["parts"][0]["installed_odometer"], 50_000);

    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let foreign = t
        .call(
            "record_part",
            json!({ "vehicle_id": other.id, "name": "Rotor" }),
        )
        .await;
    let wrong_vehicle = t
        .call_err(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-04-02", "part_ids": [foreign["id"]] }),
        )
        .await;
    let missing = t
        .call_err(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-04-02", "part_ids": [99_999] }),
        )
        .await;
    assert_eq!(
        wrong_vehicle.replace(&foreign["id"].to_string(), "N"),
        missing.replace("99999", "N")
    );

    // Deleting the service keeps the part and says which parts were kept.
    let deleted = t
        .call(
            "delete_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "completed_work": "did_not_happen" }),
        )
        .await;
    assert_eq!(deleted["kept_part_ids"], json!([pads["id"]]));
    let parts = t.call("list_parts", json!({ "vehicle_id": v.id })).await;
    assert_eq!(parts[0]["status"], "purchased", "got: {parts}");
}

#[tokio::test]
#[expect(clippy::too_many_lines, reason = "one case per date field")]
async fn malformed_dates_are_refused_naming_the_field() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let id = v.id;
    let service = t
        .call(
            "record_service",
            json!({ "vehicle_id": id, "service_date": "2026-11-10" }),
        )
        .await;
    let cases = [
        (
            "record_service",
            json!({ "vehicle_id": id, "service_date": "11/10/2026" }),
            "service_date",
        ),
        (
            "record_service",
            json!({ "vehicle_id": id, "service_date": "2026-1-5" }),
            "service_date",
        ),
        (
            "record_service",
            json!({ "vehicle_id": id, "service_date": "2026-11-10", "end_date": "2026-11-31" }),
            "end_date",
        ),
        (
            "correct_service",
            json!({ "vehicle_id": id, "service_id": service["id"], "service_date": "yesterday" }),
            "service_date",
        ),
        (
            "list_services",
            json!({ "vehicle_id": id, "from": "2026" }),
            "from",
        ),
        (
            "record_part",
            json!({ "vehicle_id": id, "name": "Pads", "purchase_date": "2026-13-01" }),
            "purchase_date",
        ),
        (
            "add_warranty",
            json!({ "vehicle_id": id, "covers": "Vehicle", "expires_on": "June 2027" }),
            "expires_on",
        ),
        (
            "log_incident",
            json!({ "vehicle_id": id, "title": "Squeak", "occurred_at": "last week" }),
            "occurred_at",
        ),
        (
            "log_mileage",
            json!({ "vehicle_id": id, "mileage": 1, "recorded_at": "2026-11-10 25:00:00" }),
            "recorded_at",
        ),
        (
            "list_services",
            json!({ "vehicle_id": id, "to": "2026-02-30" }),
            "to",
        ),
        (
            "record_service",
            json!({
                "vehicle_id": id,
                "service_date": "2026-11-10",
                "parts": [{ "name": "Pads", "warranty_expires_on": "2030" }]
            }),
            "warranty_expires_on",
        ),
        (
            "correct_service",
            json!({ "vehicle_id": id, "service_id": service["id"], "end_date": "soon" }),
            "end_date",
        ),
        (
            "add_vehicle",
            json!({ "name": "Other", "purchase_date": "3/4/2020" }),
            "purchase_date",
        ),
        (
            "update_vehicle",
            json!({ "vehicle_id": id, "sold_date": "2026-1-1" }),
            "sold_date",
        ),
        (
            "record_part",
            json!({ "vehicle_id": id, "name": "Pads", "installed_date": "today" }),
            "installed_date",
        ),
        (
            "correct_part",
            json!({ "vehicle_id": id, "part_id": 999, "replaced_date": "2026-11-31" }),
            "replaced_date",
        ),
        (
            "correct_part",
            json!({ "vehicle_id": id, "part_id": 999, "received_on": "yesterday" }),
            "received_on",
        ),
        (
            "update_incident",
            json!({ "vehicle_id": id, "incident_id": 999, "occurred_at": "2026-11-10 8:30" }),
            "occurred_at",
        ),
        (
            "add_incident_followup",
            json!({
                "vehicle_id": id,
                "incident_id": 999,
                "occurred_at": "11/10",
                "summary": "Still squeaks"
            }),
            "occurred_at",
        ),
        (
            "plan_work",
            json!({ "vehicle_id": id, "title": "Brakes", "revisit_by_date": "soon" }),
            "revisit_by_date",
        ),
        (
            "update_planned_work",
            json!({ "vehicle_id": id, "work_item_id": 999, "revisit_by_date": "2027-5-1" }),
            "revisit_by_date",
        ),
        (
            "plan_appointment",
            json!({ "vehicle_id": id, "purpose": "60k", "planned_date": "2026-1-1" }),
            "planned_date",
        ),
        (
            "update_appointment",
            json!({ "vehicle_id": id, "appointment_id": 999, "planned_date": "next week" }),
            "planned_date",
        ),
        (
            "mark_need_ordered",
            json!({ "vehicle_id": id, "need_id": 999, "purchase_date": "11/5" }),
            "purchase_date",
        ),
        (
            "link_part_to_need",
            json!({ "vehicle_id": id, "need_id": 999, "part_id": 999, "received_on": "11/5" }),
            "received_on",
        ),
        (
            "mark_need_received",
            json!({ "vehicle_id": id, "need_id": 999, "received_on": "11/10" }),
            "received_on",
        ),
    ];
    for (tool, args, field) in cases {
        let err = t.call_err(tool, args).await;
        assert!(
            err.starts_with(&format!("{field}: ")) && err.contains("2027-05-01"),
            "{tool} must refuse a bad {field}; got: {err}"
        );
    }

    // A date-time field takes a bare date or a date and time.
    for occurred_at in ["2026-11-10", "2026-11-10 08:30:00"] {
        t.call(
            "log_incident",
            json!({ "vehicle_id": id, "title": "Squeak", "occurred_at": occurred_at }),
        )
        .await;
    }
}

#[tokio::test]
async fn delete_service_asks_what_happened_to_the_recalls_it_performed() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recall = common::seed_recall(&t.db, v.id, "24V110000").await;
    let service = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2025-03-25",
                "recall_finding_ids": [recall]
            }),
        )
        .await;
    let args = json!({ "vehicle_id": v.id, "service_id": service["id"] });

    let refused = t.call_err("delete_service", args.clone()).await;
    assert!(refused.contains("24V110000"), "got: {refused}");
    assert!(refused.contains(&recall.to_string()), "got: {refused}");
    assert!(
        refused.contains("did not happen or was done another way"),
        "got: {refused}"
    );
    t.call("get_service", args.clone()).await;

    let invalid = t
        .call_err(
            "delete_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "completed_work": "ignore" }),
        )
        .await;
    assert!(
        invalid.contains("did_not_happen") && invalid.contains("done_another_way"),
        "got: {invalid}"
    );
    t.call("get_service", args.clone()).await;

    let deleted = t
        .call(
            "delete_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "completed_work": "done_another_way" }),
        )
        .await;
    assert_eq!(deleted["recalls_kept_done"], json!([recall]));
    assert_eq!(deleted["recalls_reopened"], json!([]));
    assert_eq!(deleted["recalls_still_done_elsewhere"], json!([]));
    let read = t
        .call(
            "set_recall_status",
            json!({ "vehicle_id": v.id, "finding_id": recall, "status": "done" }),
        )
        .await;
    assert_eq!(read["status"], "done");
    assert!(read["done_service"].is_null(), "got: {read}");
}

#[tokio::test]
async fn delete_service_names_a_job_done_by_hand_as_what_holds_a_recall_done() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recall = common::seed_recall(&t.db, v.id, "24V110000").await;
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Recall", "research_finding_id": recall }),
        )
        .await;
    t.call(
        "update_planned_work",
        json!({ "vehicle_id": v.id, "work_item_id": job["id"], "status": "done" }),
    )
    .await;
    let service = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2025-03-25",
                "recall_finding_ids": [recall]
            }),
        )
        .await;

    let deleted = t
        .call(
            "delete_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "completed_work": "did_not_happen" }),
        )
        .await;

    assert_eq!(deleted["recalls_done_by_a_job"], json!([recall]));
    assert_eq!(deleted["recalls_still_done_elsewhere"], json!([]));
    assert_eq!(deleted["recalls_reopened"], json!([]));
}

#[tokio::test]
async fn correct_service_names_a_done_job_that_holds_a_dropped_recall_done() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recall = common::seed_recall(&t.db, v.id, "24V110000").await;
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Recall", "research_finding_id": recall }),
        )
        .await;
    t.call(
        "update_planned_work",
        json!({ "vehicle_id": v.id, "work_item_id": job["id"], "status": "done" }),
    )
    .await;
    let service = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2025-03-25",
                "recall_finding_ids": [recall]
            }),
        )
        .await;

    let corrected = t
        .call(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": service["id"],
                "recall_finding_ids": [],
                "completed_work": "did_not_happen"
            }),
        )
        .await;

    assert_eq!(corrected["recalls_done_by_a_job"], json!([recall]));
    // A list with no recall in it is left out of a correction's reply.
    assert!(corrected.get("recalls_still_done_elsewhere").is_none());
}

#[tokio::test]
async fn delete_and_correct_service_keep_a_recall_the_owner_marked_not_applicable() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recall = common::seed_recall(&t.db, v.id, "24V110000").await;
    t.call(
        "set_recall_status",
        json!({ "vehicle_id": v.id, "finding_id": recall, "status": "not_applicable" }),
    )
    .await;
    let first = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2025-03-25", "recall_finding_ids": [recall] }),
        )
        .await;
    let corrected = t
        .call(
            "correct_service",
            json!({
                "vehicle_id": v.id, "service_id": first["id"],
                "recall_finding_ids": [], "completed_work": "did_not_happen"
            }),
        )
        .await;
    assert_eq!(corrected["recalls_kept_not_applicable"], json!([recall]));

    let second = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2025-04-25", "recall_finding_ids": [recall] }),
        )
        .await;
    let deleted = t
        .call(
            "delete_service",
            json!({ "vehicle_id": v.id, "service_id": second["id"], "completed_work": "did_not_happen" }),
        )
        .await;
    assert_eq!(deleted["recalls_kept_not_applicable"], json!([recall]));
    assert_eq!(deleted["recalls_reopened"], json!([]));
    assert_eq!(deleted["recalls_still_done_elsewhere"], json!([]));
    let read = t.call("list_recalls", json!({ "vehicle_id": v.id })).await;
    assert!(read.to_string().contains("not_applicable"), "got: {read}");
}

#[tokio::test]
async fn recall_and_fee_lines_and_a_manufacturer_payer_are_accepted() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    let out = c
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": "2025-03-24", "total_cost_cents": 0,
                "paid_by": "manufacturer",
                "line_items": [
                    {"description": "Fuel pump recall", "work_kind": "recall", "cost_cents": 0},
                    {"description": "Shop supplies", "work_kind": "fee", "cost_cents": 0}]
            }),
        )
        .await;
    assert_eq!(out["paid_by"], "manufacturer");
    assert_eq!(out["line_items"][0]["work_kind"], "recall");
    assert_eq!(out["line_items"][1]["work_kind"], "fee");

    let err = c
        .call_err(
            "record_service",
            json!({"vehicle_id": v, "service_date": "2025-03-25", "paid_by": "dealer"}),
        )
        .await;
    assert!(err.contains("manufacturer"), "got: {err}");
}

#[tokio::test]
async fn a_shop_part_is_not_added_to_the_invoice_total_but_a_self_part_is() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    c.call(
        "record_service",
        json!({
            "vehicle_id": v, "service_date": "2025-03-24", "total_cost_cents": 56_900,
            "parts": [
                {"name": "Brake fluid", "supplied_by": "shop", "cost_cents": 2_200},
                {"name": "Pads", "supplied_by": "self", "cost_cents": 8_900,
                 "purchase_date": "2025-03-01"}]
        }),
    )
    .await;
    let summary = c.call("cost_summary", json!({ "vehicle_id": v })).await;
    assert_eq!(summary["service_totals_cents"], 56_900);
    assert_eq!(summary["self_supplied_parts_cents"], 8_900);
    assert_eq!(summary["total_cost_cents"], 65_800);
}

#[tokio::test]
async fn a_total_that_differs_from_its_lines_carries_a_note_and_a_fee_line_closes_it() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    let out = c
        .call(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": "2025-03-24", "total_cost_cents": 57_500,
                "line_items": [
                    {"description": "Brakes", "work_kind": "repair", "cost_cents": 56_900}]
            }),
        )
        .await;
    assert_eq!(out["lines_total_cents"], 56_900);
    let note = out["note"].as_str().expect("note");
    assert!(
        note.contains("57500")
            && note.contains("56900")
            && note.contains("600")
            && note.contains("fee")
            && !note.contains("discount"),
        "got: {note}"
    );
    assert!(out.get("message").is_none());

    let listed = c.call("list_services", json!({ "vehicle_id": v })).await;
    assert_eq!(listed[0]["lines_total_cents"], 56_900);

    let fixed = c
        .call(
            "correct_service",
            json!({
                "vehicle_id": v, "service_id": out["id"],
                "line_items": [
                    {"description": "Brakes", "work_kind": "repair", "cost_cents": 56_900},
                    {"description": "Shop supplies and tax", "work_kind": "fee", "cost_cents": 600}]
            }),
        )
        .await;
    assert_eq!(fixed["lines_total_cents"], 57_500);
    assert!(fixed.get("note").is_none(), "got: {fixed}");

    let bare = c
        .call(
            "record_service",
            json!({"vehicle_id": v, "service_date": "2025-04-01", "total_cost_cents": 100}),
        )
        .await;
    assert!(bare["lines_total_cents"].is_null());
    assert!(bare.get("note").is_none());
}

#[tokio::test]
async fn a_mixed_invoice_marks_the_warranty_line_and_cost_summary_splits_it() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recorded = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-11-03",
                "description": "Dealer visit",
                "total_cost_cents": 12_000,
                "line_items": [
                    {"description": "Oil change", "work_kind": "maintenance", "cost_cents": 12_000},
                    {"description": "Replace failed water pump under warranty",
                     "work_kind": "repair", "paid_by": "manufacturer"}
                ]
            }),
        )
        .await;
    let service_id = recorded["id"].clone();

    let read = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": service_id }),
        )
        .await;
    assert!(read["line_items"][0]["paid_by"].is_null(), "got: {read}");
    assert_eq!(read["line_items"][1]["paid_by"], "manufacturer");
    assert_eq!(
        read["line_items"][0]["effective_paid_by"], "self",
        "got: {read}"
    );
    assert_eq!(read["line_items"][1]["effective_paid_by"], "manufacturer");

    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(summary["out_of_pocket_cents"], 12_000);
    assert_eq!(summary["covered_cents"], 0);
    assert_eq!(summary["covered_work_count"], 1);
    let work = &summary["covered_work"][0];
    assert_eq!(work["service_id"], service_id);
    assert_eq!(work["lines"][0]["paid_by"], "manufacturer");
    assert!(work["lines"][0]["cost_cents"].is_null());

    let err = t
        .call_err(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-11-04",
                "line_items": [
                    {"description": "x", "work_kind": "repair", "paid_by": "neighbor"}
                ]
            }),
        )
        .await;
    assert!(err.contains("paid_by"), "got: {err}");
}

#[tokio::test]
async fn the_worked_invoice_example_reports_14000_out_of_pocket_and_45000_covered() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recorded = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-11-03",
                "total_cost_cents": 59_000,
                "line_items": [
                    {"description": "Water pump", "work_kind": "repair",
                     "cost_cents": 45_000, "paid_by": "manufacturer"},
                    {"description": "Oil change", "work_kind": "maintenance",
                     "cost_cents": 12_900},
                    {"description": "Shop fees", "work_kind": "fee", "cost_cents": 1_100}
                ]
            }),
        )
        .await;
    assert!(recorded.get("note").is_none(), "got: {recorded}");
    assert_eq!(recorded["lines_total_cents"], 59_000);

    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(summary["out_of_pocket_cents"], 14_000);
    assert_eq!(summary["covered_cents"], 45_000);
    let work = &summary["covered_work"][0];
    assert_eq!(work["out_of_pocket_cents"], 14_000);
    assert_eq!(work["covered_by_others_cents"], 45_000);
    assert!(work.get("total_cost_cents").is_none());
}

#[tokio::test]
async fn a_service_shows_each_installed_kits_contents() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let kit = t
        .call(
            "record_part",
            json!({
                "vehicle_id": v.id,
                "name": "Oil change kit",
                "contents": [{ "name": "Oil filter", "part_number": "HU 7020 z" }]
            }),
        )
        .await;
    let service = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-04-01",
                "part_ids": [kit["id"]]
            }),
        )
        .await;
    assert_eq!(
        service["parts"][0]["contents"][0]["part_number"], "HU 7020 z",
        "got: {service}"
    );

    let got = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"] }),
        )
        .await;
    assert_eq!(got["parts"][0]["contents"][0]["name"], "Oil filter");
    let listed = t.call("list_services", json!({ "vehicle_id": v.id })).await;
    assert_eq!(listed[0]["parts"][0]["contents"][0]["name"], "Oil filter");
}

#[tokio::test]
async fn an_inline_kit_on_an_invoice_records_its_contents() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();

    let service = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-04-01",
                "parts": [{
                    "name": "Oil change kit",
                    "supplied_by": "shop",
                    "contents": [
                        { "name": "Oil filter", "manufacturer": "Mann", "part_number": "HU 7020 z" },
                        { "name": "Engine oil, 1 L", "quantity": 5 }
                    ]
                }]
            }),
        )
        .await;

    let contents = &service["parts"][0]["contents"];
    assert_eq!(contents[0]["part_number"], "HU 7020 z", "got: {service}");
    assert_eq!(contents[1]["quantity"], 5);

    let refused = t
        .call_err(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-04-02",
                "parts": [
                    { "name": "Oil kit", "contents": [{ "name": "Filter" }] },
                    { "name": "Brake kit", "contents": [{ "name": " " }] }
                ]
            }),
        )
        .await;
    assert_eq!(refused, "parts: part 2's item 1 needs a name");
    let listed = t.call("list_services", json!({ "vehicle_id": v.id })).await;
    assert_eq!(
        listed.as_array().unwrap().len(),
        1,
        "a refused invoice records nothing"
    );
}

#[tokio::test]
async fn correct_service_leaves_an_incident_resolved_by_hand_resolved() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": "Leak" }),
        )
        .await;
    t.call(
        "update_incident",
        json!({ "vehicle_id": v.id, "incident_id": incident["id"], "resolved": true }),
    )
    .await;
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Fix leak", "incident_ids": [incident["id"]] }),
        )
        .await;
    let service = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-06-01",
                "work_item_ids": [job["id"]]
            }),
        )
        .await;

    let refused = t
        .call_err(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"], "work_item_ids": [] }),
        )
        .await;
    assert!(!refused.contains("incident"), "got: {refused}");

    t.call(
        "correct_service",
        json!({
            "vehicle_id": v.id,
            "service_id": service["id"],
            "work_item_ids": [],
            "completed_work": "did_not_happen"
        }),
    )
    .await;
    let read = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": incident["id"] }),
        )
        .await;
    assert_eq!(read["resolved"], true, "got: {read}");
    assert_eq!(read["resolved_by_hand"], true, "got: {read}");
}

#[tokio::test]
async fn delete_service_asks_nothing_about_an_incident_another_service_resolves() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "title": "Leak", "occurred_at": "2026-05-01" }),
        )
        .await;
    let mut services = Vec::new();
    for on in ["2026-06-01", "2026-07-01"] {
        let recorded = t
            .call(
                "record_service",
                json!({
                    "vehicle_id": v.id,
                    "service_date": on,
                    "resolved_incident_ids": [incident["id"]]
                }),
            )
            .await;
        services.push(recorded["id"].clone());
    }

    t.call(
        "delete_service",
        json!({ "vehicle_id": v.id, "service_id": services[1] }),
    )
    .await;
    let read = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": incident["id"] }),
        )
        .await;
    assert_eq!(read["resolved"], true, "got: {read}");
    assert_eq!(read["resolved_by_hand"], false, "got: {read}");
    assert_eq!(read["resolved_by"][0]["id"], services[0], "got: {read}");
}

#[tokio::test]
async fn record_service_lists_the_incidents_still_open() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let leak = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "title": "Leak", "occurred_at": "2026-05-01" }),
        )
        .await;
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Fix leak", "incident_ids": [leak["id"]] }),
        )
        .await;
    let rattle = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "title": "Rattle", "occurred_at": "2026-05-02" }),
        )
        .await;

    // The service completes no job, so both incidents stay open and the leak
    // names the job planned for it.
    let service = t
        .call_full(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-06-01" }),
        )
        .await;
    let open = service["open_incidents"].as_array().unwrap();
    assert_eq!(open.len(), 2, "got: {service}");
    let of_leak = open.iter().find(|i| i["id"] == leak["id"]).unwrap();
    assert_eq!(of_leak["title"], "Leak");
    assert_eq!(of_leak["planned_work_item_ids"], json!([job["id"]]));

    // Completing the job resolves the leak, which leaves the rattle open.
    let corrected = t
        .call_full(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": service["id"],
                "work_item_ids": [job["id"]]
            }),
        )
        .await;
    assert_eq!(corrected["resolved_incidents"][0]["id"], leak["id"]);
    let open = corrected["open_incidents"].as_array().unwrap();
    assert_eq!(open.len(), 1, "got: {corrected}");
    assert_eq!(open[0]["id"], rattle["id"]);
    assert_eq!(open[0]["planned_work_item_ids"], json!([]));

    // A read of the service carries no such list.
    let read = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": service["id"] }),
        )
        .await;
    assert!(read.get("open_incidents").is_none(), "got: {read}");

    // An incident that happened after the visit is not one it could fix.
    t.call(
        "log_incident",
        json!({ "vehicle_id": v.id, "title": "Chip", "occurred_at": "2026-07-01" }),
    )
    .await;
    let again = t
        .call_full(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": service["id"],
                "work_item_ids": [job["id"]]
            }),
        )
        .await;
    assert_eq!(again["open_incidents"].as_array().unwrap().len(), 1);
}

// An incident whose date nobody knows could precede any visit, and a month
// that starts by the visit's day could too, so both are offered.
#[tokio::test]
async fn record_service_offers_an_undated_incident_and_a_month_it_could_follow() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let mut logged = Vec::new();
    for (title, occurred_at) in [
        ("Hum", "unknown"),
        ("Rattle", "2026-06"),
        ("Chip", "2026-07"),
    ] {
        let incident = t
            .call(
                "log_incident",
                json!({ "vehicle_id": v.id, "title": title, "occurred_at": occurred_at }),
            )
            .await;
        logged.push(incident["id"].clone());
    }
    let service = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-06-01" }),
        )
        .await;
    let open: Vec<(&serde_json::Value, &serde_json::Value)> = service["open_incidents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (&i["id"], &i["occurred_at"]))
        .collect();
    assert_eq!(
        open,
        [(&logged[1], &json!("2026-06")), (&logged[0], &json!(null))],
        "got: {service}"
    );
}

#[tokio::test]
async fn correct_service_names_the_incidents_its_invoice_resolved() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": "Leak" }),
        )
        .await;
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Fix leak", "incident_ids": [incident["id"]] }),
        )
        .await;
    let service = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-06-01",
                "work_item_ids": [job["id"]]
            }),
        )
        .await;
    assert_eq!(
        service["resolved_incidents"][0]["named_by_invoice"], false,
        "got: {service}"
    );

    let named = t
        .call_full(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": service["id"],
                "resolved_incident_ids": [incident["id"]]
            }),
        )
        .await;
    assert_eq!(
        named["resolved_incidents"][0]["named_by_invoice"], true,
        "got: {named}"
    );

    // The invoice names the incident, so taking the job off as not done
    // leaves it resolved and the reply says so.
    let out = t
        .call_full(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": service["id"],
                "work_item_ids": [],
                "completed_work": "did_not_happen"
            }),
        )
        .await;
    assert_eq!(
        out["incidents_kept_resolved"],
        json!([incident["id"]]),
        "got: {out}"
    );

    // Taking the name off with no job behind it asks what happened.
    let refused = t
        .call_err(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": service["id"],
                "resolved_incident_ids": []
            }),
        )
        .await;
    assert!(
        refused.contains(&format!("incident {}", incident["id"])) && refused.contains("Leak"),
        "got: {refused}"
    );

    // An id that is not an incident of the vehicle is refused by name.
    let missing = t
        .call_err(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": service["id"],
                "resolved_incident_ids": [99_999]
            }),
        )
        .await;
    assert!(missing.contains("99999"), "got: {missing}");
}

#[tokio::test]
async fn correct_service_ignores_a_jobs_incident_sent_with_the_call_that_takes_the_job_off() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": "Leak" }),
        )
        .await;
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Fix leak", "incident_ids": [incident["id"]] }),
        )
        .await;
    let service = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-06-01",
                "work_item_ids": [job["id"]]
            }),
        )
        .await;

    let out = t
        .call_full(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": service["id"],
                "work_item_ids": [],
                "resolved_incident_ids": [incident["id"]],
                "completed_work": "did_not_happen"
            }),
        )
        .await;
    assert_eq!(
        out["incident_names_ignored"],
        json!([incident["id"]]),
        "got: {out}"
    );
    assert_eq!(out["resolved_incidents"], json!([]), "got: {out}");
    let read = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": incident["id"] }),
        )
        .await;
    assert_eq!(read["resolved"], false, "got: {read}");
}

#[tokio::test]
async fn list_services_filters_by_shop_and_work_kind_and_keeps_the_newest() {
    let t = connect().await;
    let v = common::add_vehicle(&t, "Daily").await;
    let shop = |name: &'static str| t.call("add_shop", json!({ "name": name }));
    let dealer = shop("Dealer").await["id"].clone();
    let indie = shop("Indie").await["id"].clone();
    for (day, description, shop_id, kind) in [
        ("2026-01-10", "Oil change", &dealer, "maintenance"),
        ("2026-03-10", "Coil pack", &indie, "repair"),
        ("2026-05-10", "Hose", &dealer, "repair"),
    ] {
        t.call(
            "record_service",
            json!({
                "vehicle_id": v,
                "service_date": day,
                "description": description,
                "performed_by": "shop",
                "shop_id": shop_id,
                "line_items": [{ "description": description, "work_kind": kind }]
            }),
        )
        .await;
    }
    let list = |extra: serde_json::Value| {
        let mut args = json!({ "vehicle_id": v });
        for (k, value) in extra.as_object().unwrap() {
            args[k] = value.clone();
        }
        let t = &t;
        async move {
            let listed = t.call("list_services", args).await;
            listed
                .as_array()
                .expect("list_services answers with a bare array")
                .iter()
                .map(|s| s["description"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        }
    };

    assert_eq!(list(json!({})).await, ["Hose", "Coil pack", "Oil change"]);
    assert_eq!(list(json!({ "limit": 2 })).await, ["Hose", "Coil pack"]);
    assert_eq!(
        list(json!({ "shop_id": dealer })).await,
        ["Hose", "Oil change"]
    );
    assert_eq!(
        list(json!({ "work_kind": "repair" })).await,
        ["Hose", "Coil pack"]
    );
    assert_eq!(
        list(json!({ "work_kind": "repair", "shop_id": indie, "from": "2026-01-01", "limit": 5 }))
            .await,
        ["Coil pack"]
    );

    let err = t
        .call_err("list_services", json!({ "vehicle_id": v, "shop_id": 9999 }))
        .await;
    assert!(err.contains("Shop 9999 not found"), "got: {err}");
    let err = t
        .call_err(
            "list_services",
            json!({ "vehicle_id": v, "work_kind": "tune" }),
        )
        .await;
    assert!(err.contains("work_kind"), "got: {err}");
    let err = t
        .call_err("list_services", json!({ "vehicle_id": v, "limit": -1 }))
        .await;
    assert!(err.contains("limit"), "got: {err}");
    common::assert_unknown_field_rejected(
        &t,
        "list_services",
        json!({ "vehicle_id": v, "shop": "Dealer" }),
        "shop",
    )
    .await;
}

// Records a service that took two wear readings and nothing else, and returns
// its id and the ids of its readings.
async fn service_with_wear_readings(
    t: &common::TestClient,
    vehicle_id: i32,
) -> (i64, Vec<serde_json::Value>) {
    let reading = |component: &str, value: f64| {
        json!({ "component": component, "axle": "front",
                "reading": { "value": value, "unit": "mm" } })
    };
    let recorded = t
        .call(
            "record_service",
            json!({
                "vehicle_id": vehicle_id, "service_date": "2025-10-21", "mileage": 57_151,
                "wear_readings": [reading("brake_pads", 8.0), reading("brake_rotors", 24.0)],
            }),
        )
        .await;
    let ids = recorded["wear_reading_ids"].as_array().unwrap().clone();
    (recorded["id"].as_i64().unwrap(), ids)
}

#[tokio::test]
async fn deleting_a_service_names_the_wear_readings_it_deleted() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let (service_id, ids) = service_with_wear_readings(&t, v.id).await;

    let deleted = t
        .call(
            "delete_service",
            json!({ "vehicle_id": v.id, "service_id": service_id }),
        )
        .await;

    assert_eq!(deleted["wear_readings_deleted"], json!(ids));
    assert_eq!(deleted["wear_readings_kept"], json!([]));
    let left = t
        .call("list_wear_readings", json!({ "vehicle_id": v.id }))
        .await;
    assert_eq!(left.as_array().map(Vec::len), Some(0), "got: {left}");
}

#[tokio::test]
async fn deleting_a_service_names_the_wear_readings_it_kept() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let (service_id, ids) = service_with_wear_readings(&t, v.id).await;

    let deleted = t
        .call(
            "delete_service",
            json!({ "vehicle_id": v.id, "service_id": service_id,
                    "completed_work": "done_another_way" }),
        )
        .await;

    assert_eq!(deleted["wear_readings_deleted"], json!([]));
    assert_eq!(deleted["wear_readings_kept"], json!(ids));
    let left = t
        .call("list_wear_readings", json!({ "vehicle_id": v.id }))
        .await;
    assert_eq!(left.as_array().map(Vec::len), Some(2), "got: {left}");
}

// The repeat-invoice check is per car, so an invoice number another car holds
// is filed, and the reply names that car's service for the client to check.
#[tokio::test]
async fn record_service_names_another_cars_service_with_the_same_invoice_ref() {
    let c = connect().await;
    let hatch = common::add_vehicle(&c, "Hatch").await;
    let wagon = common::add_vehicle(&c, "Wagon").await;
    let file = |vehicle: i64| {
        c.call(
            "record_service",
            json!({"vehicle_id": vehicle, "service_date": "2025-03-24", "invoice_ref": "RO-1182"}),
        )
    };
    let first = file(hatch).await;
    assert!(first.get("invoice_on_other_vehicles").is_none(), "{first}");

    let second = file(wagon).await;
    assert!(second.get("already_recorded").is_none(), "{second}");
    assert_ne!(second["id"], first["id"]);
    assert_eq!(
        second["invoice_on_other_vehicles"],
        json!([{
            "vehicle_id": hatch, "vehicle_name": "Hatch",
            "service_id": first["id"], "service_date": "2025-03-24",
        }])
    );

    // The key reports what the write found, so a read of the record lacks it.
    let read = c
        .call(
            "get_service",
            json!({"vehicle_id": wagon, "service_id": second["id"]}),
        )
        .await;
    assert!(read.get("invoice_on_other_vehicles").is_none(), "{read}");

    // A correction that sends the number reports it again.
    let corrected = c
        .call(
            "correct_service",
            json!({"vehicle_id": wagon, "service_id": second["id"], "invoice_ref": "RO-1182"}),
        )
        .await;
    assert_eq!(
        corrected["invoice_on_other_vehicles"][0]["service_id"],
        first["id"]
    );
}

#[tokio::test]
async fn record_service_lists_parts_already_on_an_inline_parts_order() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    let earlier = c
        .call(
            "record_part",
            json!({ "vehicle_id": v, "name": "Front rotors", "order_ref": "ORD-88" }),
        )
        .await;

    let out = c
        .call(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": "2025-03-24",
                "parts": [
                    { "name": "Pads", "order_ref": "ORD-88" },
                    { "name": "Sensor", "order_ref": "ord-88" }
                ]
            }),
        )
        .await;
    let ids: Vec<_> = out["same_order_parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["part_id"].clone())
        .collect();
    assert_eq!(ids, [earlier["id"].clone()], "got: {out}");

    let alone = c
        .call(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": "2025-04-24",
                "parts": [{ "name": "Wipers", "order_ref": "ORD-NEW" }]
            }),
        )
        .await;
    assert!(alone.get("same_order_parts").is_none(), "got: {alone}");
}

// An insurer paid a $1,000 invoice less a $250 deductible: the invoice's real
// lines are filed and the owner's share is stated on the service.
async fn file_insurer_paid_service(t: &common::TestClient, vehicle_id: i32) -> serde_json::Value {
    t.call(
        "record_service",
        json!({
            "vehicle_id": vehicle_id,
            "service_date": "2026-11-03",
            "total_cost_cents": 100_000,
            "owner_paid_cents": 25_000,
            "paid_by": "insurance",
            "line_items": [
                {"description": "Door skin", "work_kind": "repair", "cost_cents": 80_000},
                {"description": "Paint", "work_kind": "repair", "cost_cents": 20_000}
            ]
        }),
    )
    .await
}

#[tokio::test]
async fn a_stated_share_is_the_owners_part_in_every_cost_reading() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recorded = file_insurer_paid_service(&t, v.id).await;
    assert_eq!(recorded["owner_paid_cents"], 25_000, "got: {recorded}");

    for args in [
        json!({ "vehicle_id": v.id }),
        json!({ "vehicle_id": v.id, "from": "2026-11-01", "to": "2026-11-30" }),
    ] {
        let summary = t.call("cost_summary", args).await;
        assert_eq!(summary["out_of_pocket_cents"], 25_000, "got: {summary}");
        assert_eq!(summary["covered_cents"], 75_000);
        let work = &summary["covered_work"][0];
        assert_eq!(work["owner_paid_cents"], 25_000);
        assert_eq!(work["covered_by_others_cents"], 75_000);
        let repair = &summary["by_work_kind"][0];
        assert_eq!(repair["work_kind"], "repair");
        assert_eq!(repair["cost_cents"], 100_000);
        assert_eq!(repair["unsplit_cents"], 100_000);
        assert_eq!(repair["out_of_pocket_cents"], 0);
        assert_eq!(repair["covered_cents"], 0);
        assert_eq!(
            summary["services_with_owner_share"],
            json!([{
                "service_id": recorded["id"],
                "service_date": "2026-11-03",
                "description": null,
                "owner_paid_cents": 25_000
            }])
        );
    }

    let got = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": recorded["id"] }),
        )
        .await;
    assert_eq!(got["owner_paid_cents"], 25_000, "got: {got}");
    let listed = t.call("list_services", json!({ "vehicle_id": v.id })).await;
    assert_eq!(listed[0]["owner_paid_cents"], 25_000);
}

#[tokio::test]
async fn a_summary_with_no_stated_share_lists_none_and_leaves_the_key_off_covered_work() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    t.call(
        "record_service",
        json!({
            "vehicle_id": v.id, "service_date": "2026-11-03", "total_cost_cents": 10_000,
            "paid_by": "insurance"
        }),
    )
    .await;
    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(summary["services_with_owner_share"], json!([]));
    assert!(summary["covered_work"][0].get("owner_paid_cents").is_none());
}

#[tokio::test]
async fn a_share_the_total_cannot_hold_is_refused_with_the_argument_named() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    for (total, share) in [
        (json!(10_000), -1),
        (json!(10_000), 10_001),
        (json!(null), 100),
    ] {
        let err = t
            .call_err(
                "record_service",
                json!({
                    "vehicle_id": v.id, "service_date": "2026-11-03",
                    "total_cost_cents": total, "owner_paid_cents": share
                }),
            )
            .await;
        assert!(err.contains("owner_paid_cents"), "got: {err}");
    }
    let listed = t.call("list_services", json!({ "vehicle_id": v.id })).await;
    assert_eq!(listed, json!([]));
}

#[tokio::test]
async fn correct_service_states_changes_and_clears_the_share() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recorded = file_insurer_paid_service(&t, v.id).await;
    let id = &recorded["id"];

    let err = t
        .call_err(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": id, "total_cost_cents": 20_000 }),
        )
        .await;
    assert!(err.contains("owner_paid_cents"), "got: {err}");
    let err = t
        .call_err(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": id, "owner_paid_cents": 100_001 }),
        )
        .await;
    assert!(err.contains("owner_paid_cents"), "got: {err}");

    let changed = t
        .call(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": id, "owner_paid_cents": 30_000 }),
        )
        .await;
    assert_eq!(changed["owner_paid_cents"], 30_000);
    // Leaving the key out keeps the share.
    let kept = t
        .call(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": id, "notes": "Claim paid" }),
        )
        .await;
    assert_eq!(kept["owner_paid_cents"], 30_000);

    let cleared = t
        .call(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": id, "owner_paid_cents": null }),
        )
        .await;
    assert!(cleared["owner_paid_cents"].is_null(), "got: {cleared}");
    // The line-by-line reading returns: the insurer paid every line.
    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(summary["out_of_pocket_cents"], 0);
    assert_eq!(summary["covered_cents"], 100_000);
    assert_eq!(summary["services_with_owner_share"], json!([]));
}

#[tokio::test]
async fn a_self_paid_service_with_a_share_below_its_total_is_covered_work() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    t.call(
        "record_service",
        json!({
            "vehicle_id": v.id, "service_date": "2026-11-03", "total_cost_cents": 40_000,
            "owner_paid_cents": 10_000,
            "line_items": [{"description": "Pump", "work_kind": "repair", "cost_cents": 40_000}]
        }),
    )
    .await;
    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(summary["out_of_pocket_cents"], 10_000);
    assert_eq!(summary["covered_cents"], 30_000);
    assert_eq!(summary["covered_work_count"], 1);
    assert_eq!(summary["covered_work"][0]["lines"], json!([]));
}

#[tokio::test]
async fn a_discount_line_is_filed_filtered_summed_on_its_own_and_never_above_zero() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recorded = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-11-03",
                "total_cost_cents": 47_500,
                "line_items": [
                    {"description": "Brake job", "work_kind": "repair", "cost_cents": 50_000},
                    {"description": "Coupon", "work_kind": "discount", "cost_cents": -2_500}
                ]
            }),
        )
        .await;
    assert!(recorded.get("note").is_none(), "got: {recorded}");
    assert_eq!(recorded["lines_total_cents"], 47_500);
    assert_eq!(recorded["line_items"][1]["work_kind"], "discount");

    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    let kinds: Vec<(&str, i64)> = summary["by_work_kind"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| {
            (
                k["work_kind"].as_str().unwrap(),
                k["cost_cents"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(kinds, [("repair", 50_000), ("discount", -2_500)]);

    let found = t
        .call(
            "list_services",
            json!({ "vehicle_id": v.id, "work_kind": "discount" }),
        )
        .await;
    assert_eq!(found.as_array().unwrap().len(), 1);

    let err = t
        .call_err(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-11-04",
                "line_items": [{"description": "Coupon", "work_kind": "discount", "cost_cents": 100}]
            }),
        )
        .await;
    assert!(
        err.contains("Coupon") && err.contains("discount"),
        "got: {err}"
    );
}

#[tokio::test]
async fn correct_service_moves_a_negative_fee_line_to_the_discount_kind() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recorded = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-11-03",
                "line_items": [
                    {"description": "Brake job", "work_kind": "repair", "cost_cents": 50_000},
                    {"description": "Coupon", "work_kind": "fee", "cost_cents": -2_500}
                ]
            }),
        )
        .await;
    let corrected = t
        .call_full(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": recorded["id"],
                "line_items": [
                    {"description": "Brake job", "work_kind": "repair", "cost_cents": 50_000},
                    {"description": "Coupon", "work_kind": "discount", "cost_cents": -2_500}
                ]
            }),
        )
        .await;
    assert_eq!(corrected["line_items"][1]["work_kind"], "discount");
    let err = t
        .call_err(
            "correct_service",
            json!({
                "vehicle_id": v.id,
                "service_id": recorded["id"],
                "line_items": [{"description": "Coupon", "work_kind": "discount", "cost_cents": 2_500}]
            }),
        )
        .await;
    assert!(err.contains("Coupon"), "got: {err}");
}

// An invoice of ten lines and four parts, one of them a kit with contents,
// as `record_service` takes it.
fn big_invoice(vehicle_id: i32) -> serde_json::Value {
    let lines: Vec<_> = (1..=10)
        .map(|n| {
            json!({
                "description": format!("Line {n}: labor and materials for a job of some length"),
                "work_kind": "maintenance",
                "cost_cents": 10_000
            })
        })
        .collect();
    let parts: Vec<_> = (1..=4)
        .map(|n| {
            let mut part = json!({
                "name": format!("Part {n}"), "manufacturer": "Maker", "part_number": format!("P-{n}"),
                "seller": "Parts Shop", "supplied_by": "shop", "cost_cents": 5_000,
                "notes": "Bought with the invoice."
            });
            if n == 4 {
                part["contents"] = json!([
                    { "name": "Oil filter", "part_number": "HU 7020 z" },
                    { "name": "Drain plug washer", "quantity": 2 },
                    { "name": "Air filter" }
                ]);
            }
            part
        })
        .collect();
    json!({
        "vehicle_id": vehicle_id, "service_date": "2026-11-10", "mileage": 60_000,
        "description": "60k service", "total_cost_cents": 100_000,
        "line_items": lines, "parts": parts
    })
}

#[tokio::test]
async fn a_service_write_answers_short_by_default_and_full_on_request() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();

    let short = t.call_text("record_service", big_invoice(v.id)).await;
    let mut full_args = big_invoice(other.id);
    full_args["detail"] = json!("full");
    let full = t.call_text("record_service", full_args).await;

    // The acceptance bound is on the text as the tool result carries it.
    assert!(short.len() < 4_000, "short reply is {} bytes", short.len());
    assert!(
        full.len() > short.len() * 2,
        "full is {} bytes, short is {}",
        full.len(),
        short.len()
    );
    let short: serde_json::Value = serde_json::from_str(&short).unwrap();
    assert_eq!(short["line_item_count"], 10);
    assert_eq!(short["part_ids"].as_array().unwrap().len(), 4);
    assert_eq!(short["lines_total_cents"], 100_000);
    assert!(short.get("line_items").is_none() && short.get("parts").is_none());

    // A correction answers short too, and `get_service` reads the rest.
    let corrected = t
        .call(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": short["id"], "description": "60k" }),
        )
        .await;
    assert_eq!(corrected["description"], "60k");
    assert_eq!(corrected["part_ids"], short["part_ids"]);
    assert!(corrected.get("line_items").is_none());
    let read = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": short["id"] }),
        )
        .await;
    assert_eq!(read["line_items"].as_array().unwrap().len(), 10);
    let err = t
        .call_err(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-11-10", "detail": "medium" }),
        )
        .await;
    assert!(err.contains("detail"), "got: {err}");
}

// The reply keys the guides name for `record_service` and `correct_service`.
// Each must be a key of the short form, because the guides tell the client to
// read it from the reply.
const GUIDE_REPLY_KEYS: &[&str] = &[
    "message",
    "lines_total_cents",
    "note",
    "invoice_on_other_vehicles",
    "same_order_parts",
    "unfitted_needs",
    "open_incidents",
    "quoted_work_items",
    "resolved_incident_ids",
    "unassigned_job_ids",
    "released_schedule_item_ids",
    "recalls_kept_not_applicable",
    "recalls_still_done_elsewhere",
    "recalls_done_by_a_job",
];

#[tokio::test]
async fn every_reply_key_a_guide_names_is_in_the_short_form() {
    use glovebox_shared::services::{detail::Detail, service_record::read_with_every_follow_up};
    let short =
        serde_json::to_value(read_with_every_follow_up().await.into_reply(Detail::Short)).unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("guides");
    let guides: String = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    for key in GUIDE_REPLY_KEYS {
        assert!(
            short.get(key).is_some(),
            "{key} is not a key of the short form"
        );
        assert!(
            guides.contains(&format!("`{key}`")),
            "no guide names {key}: drop it from the list"
        );
    }
}

#[tokio::test]
async fn an_invoice_records_how_each_fitted_part_is_known_and_refuses_the_owners_check() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    let held = c
        .call(
            "record_part",
            json!({ "vehicle_id": v, "name": "Bought pads", "seller": "FCP Euro" }),
        )
        .await;

    let out = c
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": "2026-11-10", "description": "Brakes",
                "part_ids": [held["id"]],
                "fitted_parts_basis": "invoice_mentions_customer_parts",
                "parts": [
                    {"name": "Listed rotor", "install_basis": "invoice_lists_part"},
                    {"name": "Plain clip"}
                ]
            }),
        )
        .await;
    let basis_of = |name: &str| {
        out["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap_or_else(|| panic!("{name}: {out}"))
            .get("install_basis")
            .cloned()
    };
    assert_eq!(
        basis_of("Bought pads"),
        Some(json!("invoice_mentions_customer_parts"))
    );
    assert_eq!(basis_of("Listed rotor"), Some(json!("invoice_lists_part")));
    assert_eq!(
        basis_of("Plain clip"),
        None,
        "no tool chooses a basis: {out}"
    );

    // An invoice cannot verify a part, on either path, and nothing is
    // recorded when it tries.
    let before = c.call("list_services", json!({ "vehicle_id": v })).await;
    let err = c
        .call_err(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": "2026-11-11", "description": "More",
                "parts": [{"name": "Clip", "install_basis": "owner_verified"}]
            }),
        )
        .await;
    assert!(err.contains("owner_verified"), "got: {err}");
    assert!(err.contains("part 1's"), "the part is named: {err}");
    let err = c
        .call_err(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": "2026-11-11", "description": "More",
                "part_ids": [held["id"]], "fitted_parts_basis": "owner_verified"
            }),
        )
        .await;
    assert!(err.contains("fitted_parts_basis"), "got: {err}");
    assert_eq!(
        c.call("list_services", json!({ "vehicle_id": v })).await,
        before
    );
}

#[tokio::test]
async fn correcting_a_service_can_record_the_basis_of_the_parts_it_adds() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    let service = c
        .call(
            "record_service",
            json!({ "vehicle_id": v, "service_date": "2026-11-10", "description": "Brakes" }),
        )
        .await;
    let part = c
        .call("record_part", json!({ "vehicle_id": v, "name": "Pads" }))
        .await;

    c.call(
        "correct_service",
        json!({
            "vehicle_id": v, "service_id": service["id"], "part_ids": [part["id"]],
            "fitted_parts_basis": "invoice_lists_part"
        }),
    )
    .await;
    let full = c
        .call("list_parts", json!({ "vehicle_id": v, "detail": "full" }))
        .await;
    assert_eq!(full[0]["status"], "installed");
    assert_eq!(full[0]["install_basis"], "invoice_lists_part");

    // Sending the list again without a basis keeps the one the service gave.
    c.call(
        "correct_service",
        json!({ "vehicle_id": v, "service_id": service["id"], "part_ids": [part["id"]] }),
    )
    .await;
    let full = c
        .call("list_parts", json!({ "vehicle_id": v, "detail": "full" }))
        .await;
    assert_eq!(full[0]["install_basis"], "invoice_lists_part");

    common::assert_unknown_field_rejected(
        &c,
        "correct_service",
        json!({ "vehicle_id": v, "service_id": service["id"], "parts_basis": "x" }),
        "parts_basis",
    )
    .await;
}

#[tokio::test]
async fn a_correction_gives_its_basis_to_the_added_parts_and_not_to_the_owners_check() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    let a = c
        .call("record_part", json!({ "vehicle_id": v, "name": "A" }))
        .await;
    let b = c
        .call("record_part", json!({ "vehicle_id": v, "name": "B" }))
        .await;
    let service = c
        .call(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": "2026-11-10", "description": "Brakes",
                "part_ids": [a["id"]]
            }),
        )
        .await;
    c.call(
        "correct_part",
        json!({
            "vehicle_id": v, "part_id": a["id"], "install_basis": "owner_verified",
            "install_verified_on": "2026-12-01"
        }),
    )
    .await;

    c.call(
        "correct_service",
        json!({
            "vehicle_id": v, "service_id": service["id"], "part_ids": [a["id"], b["id"]],
            "fitted_parts_basis": "invoice_lists_part"
        }),
    )
    .await;

    let full = c
        .call("list_parts", json!({ "vehicle_id": v, "detail": "full" }))
        .await;
    let part = |name: &str| {
        full.as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(part("A")["install_basis"], "owner_verified");
    assert_eq!(part("A")["install_verified_on"], "2026-12-01");
    assert_eq!(part("B")["install_basis"], "invoice_lists_part");
}

#[tokio::test]
async fn a_basis_sent_with_no_part_ids_is_refused() {
    let c = connect().await;
    let v = vehicle::create(&c.db, new_vehicle("Daily"))
        .await
        .unwrap()
        .id;
    let service = c
        .call(
            "record_service",
            json!({ "vehicle_id": v, "service_date": "2026-11-10", "description": "Brakes" }),
        )
        .await;
    for basis in ["invoice_lists_part", "owner_verified"] {
        let err = c
            .call_err(
                "correct_service",
                json!({
                    "vehicle_id": v, "service_id": service["id"], "fitted_parts_basis": basis
                }),
            )
            .await;
        assert!(err.contains("fitted_parts_basis"), "got: {err}");
        let err = c
            .call_err(
                "record_service",
                json!({
                    "vehicle_id": v, "service_date": "2026-11-11", "description": "More",
                    "part_ids": [], "fitted_parts_basis": basis
                }),
            )
            .await;
        assert!(err.contains("fitted_parts_basis"), "got: {err}");
    }
}

// A work order prints an estimate and no final total.
async fn file_work_order(t: &common::TestClient, vehicle_id: i32) -> serde_json::Value {
    t.call(
        "record_service",
        json!({
            "vehicle_id": vehicle_id,
            "service_date": "2026-11-03",
            "description": "Brake job",
            "invoice_ref": "10442",
            "document_kind": "work_order",
            "estimated_total_cents": 45_000
        }),
    )
    .await
}

#[tokio::test]
async fn a_work_order_is_filed_with_its_kind_and_estimate_and_no_total() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let recorded = file_work_order(&t, v.id).await;
    assert_eq!(recorded["document_kind"], "work_order", "got: {recorded}");
    assert_eq!(recorded["estimated_total_cents"], 45_000);
    assert!(recorded["total_cost_cents"].is_null());

    let got = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": recorded["id"] }),
        )
        .await;
    assert_eq!(got["document_kind"], "work_order", "got: {got}");
    assert_eq!(got["estimated_total_cents"], 45_000);
    assert_eq!(got["invoice_ref"], "10442");
    let listed = t.call("list_services", json!({ "vehicle_id": v.id })).await;
    assert_eq!(listed[0]["estimated_total_cents"], 45_000);

    // The summary counts nothing and lists the work order with its estimate.
    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(summary["total_cost_cents"], 0, "got: {summary}");
    assert_eq!(
        summary["services_without_total"],
        json!([{
            "service_id": recorded["id"],
            "service_date": "2026-11-03",
            "description": "Brake job",
            "document_kind": "work_order",
            "estimated_total_cents": 45_000
        }])
    );
}

#[tokio::test]
async fn the_short_reply_leaves_out_a_kind_and_estimate_that_are_not_set() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let plain = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-11-03" }),
        )
        .await;
    assert!(plain.get("document_kind").is_none(), "got: {plain}");
    assert!(plain.get("estimated_total_cents").is_none(), "got: {plain}");
}

#[tokio::test]
async fn correct_service_sets_changes_and_clears_the_kind_and_estimate() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let id = file_work_order(&t, v.id).await["id"].clone();

    // The final total arrives and the estimate stays as the work order said.
    let totaled = t
        .call(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": id, "total_cost_cents": 52_000 }),
        )
        .await;
    assert_eq!(totaled["total_cost_cents"], 52_000, "got: {totaled}");
    assert_eq!(totaled["estimated_total_cents"], 45_000);
    assert_eq!(totaled["document_kind"], "work_order");
    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(summary["total_cost_cents"], 52_000, "got: {summary}");
    assert_eq!(summary["services_without_total"], json!([]));

    let receipt = t
        .call(
            "correct_service",
            json!({
                "vehicle_id": v.id, "service_id": id,
                "document_kind": "receipt", "estimated_total_cents": 0
            }),
        )
        .await;
    assert_eq!(receipt["document_kind"], "receipt");
    assert_eq!(receipt["estimated_total_cents"], 0);

    let cleared = t
        .call(
            "correct_service",
            json!({
                "vehicle_id": v.id, "service_id": id,
                "document_kind": null, "estimated_total_cents": null
            }),
        )
        .await;
    assert!(cleared.get("document_kind").is_none(), "got: {cleared}");
    assert!(cleared.get("estimated_total_cents").is_none());
    let got = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": id }),
        )
        .await;
    assert!(got["document_kind"].is_null(), "got: {got}");
    assert!(got["estimated_total_cents"].is_null());
}

#[tokio::test]
async fn a_negative_estimate_and_an_unknown_kind_are_refused_with_the_argument_named() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let err = t
        .call_err(
            "record_service",
            json!({
                "vehicle_id": v.id, "service_date": "2026-11-03",
                "estimated_total_cents": -1
            }),
        )
        .await;
    assert!(err.contains("estimated_total_cents"), "got: {err}");
    let err = t
        .call_err(
            "record_service",
            json!({
                "vehicle_id": v.id, "service_date": "2026-11-03",
                "document_kind": "estimate"
            }),
        )
        .await;
    assert!(err.contains("document_kind"), "got: {err}");
    let id = file_work_order(&t, v.id).await["id"].clone();
    let err = t
        .call_err(
            "correct_service",
            json!({ "vehicle_id": v.id, "service_id": id, "estimated_total_cents": -5 }),
        )
        .await;
    assert!(err.contains("estimated_total_cents"), "got: {err}");
}

#[tokio::test]
async fn a_final_total_reaches_a_filed_work_order_through_correct_service() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let order = file_work_order(&t, v.id).await;
    let id = order["id"].clone();

    // Filing the final document under the same number writes nothing and drops its total.
    let again = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id, "service_date": "2026-11-05",
                "invoice_ref": "10442", "document_kind": "invoice",
                "total_cost_cents": 52_000
            }),
        )
        .await;
    assert_eq!(again["already_recorded"], true, "got: {again}");
    assert_eq!(again["id"], id);
    assert!(again["total_cost_cents"].is_null());
    let listed = t.call("list_services", json!({ "vehicle_id": v.id })).await;
    assert_eq!(listed.as_array().unwrap().len(), 1, "got: {listed}");
    let before = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(
        before["services_without_total"].as_array().unwrap().len(),
        1
    );

    let corrected = t
        .call(
            "correct_service",
            json!({
                "vehicle_id": v.id, "service_id": id,
                "total_cost_cents": 52_000, "document_kind": "invoice"
            }),
        )
        .await;
    assert_eq!(corrected["total_cost_cents"], 52_000, "got: {corrected}");
    assert_eq!(corrected["document_kind"], "invoice");
    assert_eq!(corrected["estimated_total_cents"], 45_000);
    let after = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(after["services_without_total"], json!([]), "got: {after}");
    assert_eq!(after["total_cost_cents"], 52_000);
}
