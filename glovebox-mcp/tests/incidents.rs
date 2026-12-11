mod common;

use common::{connect, new_vehicle};
use glovebox_shared::services::vehicle;
use serde_json::json;

#[tokio::test]
async fn log_incident_and_mileage_write_through() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();

    t.call(
        "log_incident",
        json!({
            "vehicle_id": v.id,
            "occurred_at": common::today_text(),
            "title": "Squeak from front left",
            "category": "noise"
        }),
    )
    .await;
    t.call(
        "log_mileage",
        json!({ "vehicle_id": v.id, "mileage": 48_250 }),
    )
    .await;

    let feed = t
        .call("summarize_recent_activity", json!({ "vehicle_id": v.id }))
        .await
        .to_string();
    assert!(feed.contains("Squeak from front left") && feed.contains("48250"));
}

#[tokio::test]
async fn log_incident_rejects_unknown_category_and_wrong_links() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();

    let err = t
        .call_err(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": "Bad category", "category": "bogus" }),
        )
        .await;
    assert!(
        err.contains("category: unknown variant `bogus`") && err.contains("`warning_light`"),
        "the error must steer toward valid categories; got: {err}"
    );

    let incident = t
        .call(
            "log_incident",
            json!({
                "vehicle_id": v.id,
                "occurred_at": common::today_text(),
                "title": "Rear-ended at a stoplight",
                "category": "accident",
                "description": "Other driver ran the light"
            }),
        )
        .await;
    assert_eq!(incident["title"], "Rear-ended at a stoplight");
    let incident_id = incident["id"].as_i64().expect("incident id");

    // A recurrence pointing at another vehicle's incident must be
    // indistinguishable from a nonexistent one.
    let err = t
        .call_err(
            "log_incident",
            json!({
                "vehicle_id": other.id,
                "occurred_at": common::today_text(),
                "title": "Not my incident",
                "recurrence_of_id": incident_id
            }),
        )
        .await;
    assert!(
        err.contains("not found"),
        "cross-vehicle recurrence must read as missing; got: {err}"
    );

    let again = t
        .call(
            "log_incident",
            json!({
                "vehicle_id": v.id,
                "occurred_at": common::today_text(),
                "title": "Hit again in the same spot",
                "category": "accident",
                "recurrence_of_id": incident_id
            }),
        )
        .await;
    assert_eq!(again["recurrence_of_id"], incident_id);
}

#[tokio::test]
async fn save_note_is_searchable_via_search_records() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();

    let note = t
        .call(
            "save_note",
            json!({
                "vehicle_id": v.id,
                "note": "Steve prefers Liqui Moly 5W-40 for this engine"
            }),
        )
        .await;
    assert_eq!(note["category"], "note");

    // The FTS trigger on incidents must make the note findable immediately.
    let hits = t
        .call(
            "search_records",
            json!({ "query": "Liqui Moly", "scope": "incidents" }),
        )
        .await
        .to_string();
    assert!(
        hits.contains("Liqui Moly"),
        "note must be searchable under the incidents scope; got: {hits}"
    );

    t.call_err("save_note", json!({ "vehicle_id": 999, "note": "orphan" }))
        .await;
}

#[tokio::test]
async fn a_shop_observation_is_linked_to_the_services_that_noticed_and_fixed_it() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();

    let svc_2023 = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2023-05-03", "description": "Inspection" }),
        )
        .await["id"]
        .as_i64()
        .expect("service id");
    let incident = t
        .call(
            "log_incident",
            json!({
                "vehicle_id": v.id,
                "occurred_at": common::today_text(),
                "title": "N80 purge valve failing",
                "category": "shop_observation",
                "noticed_during_service_id": svc_2023
            }),
        )
        .await;
    assert_eq!(incident["noticed_during"]["id"], svc_2023);
    let incident_id = incident["id"].as_i64().expect("incident id");

    // Before the fix, the observation is open on the 2023 service.
    let open = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": svc_2023 }),
        )
        .await;
    assert_eq!(open["noticed_incidents"][0]["resolved"], false);
    assert!(open["noticed_incidents"][0]["other_service"].is_null());

    let svc_2024 = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2024-06-12",
                "resolved_incident_ids": [incident_id]
            }),
        )
        .await["id"]
        .as_i64()
        .expect("service id");

    let s23 = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": svc_2023 }),
        )
        .await;
    assert_eq!(
        s23["noticed_incidents"][0]["title"],
        "N80 purge valve failing"
    );
    assert_eq!(s23["noticed_incidents"][0]["resolved"], true);
    assert_eq!(
        s23["noticed_incidents"][0]["other_service"]["service_date"],
        "2024-06-12"
    );
    let s24 = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": svc_2024 }),
        )
        .await;
    assert_eq!(
        s24["resolved_incidents"][0]["other_service"]["service_date"],
        "2023-05-03"
    );
    let inc = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": incident_id }),
        )
        .await;
    assert_eq!(inc["noticed_during"]["id"], svc_2023);
    assert_eq!(inc["resolved_by"][0]["id"], svc_2024);

    // Another vehicle's ids read as missing.
    let err = t
        .call_err(
            "get_service",
            json!({ "vehicle_id": other.id, "service_id": svc_2023 }),
        )
        .await;
    assert!(err.contains("not found"), "got: {err}");
    let err = t
        .call_err(
            "get_incident",
            json!({ "vehicle_id": other.id, "incident_id": incident_id }),
        )
        .await;
    assert!(err.contains("not found"), "got: {err}");
}

#[tokio::test]
async fn list_update_followup_and_delete_an_incident() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let incident = t
        .call(
            "log_incident",
            json!({
                "vehicle_id": v.id,
                "occurred_at": common::today_text(),
                "title": "Squeak",
                "category": "noise",
                "notes": "only when cold"
            }),
        )
        .await;
    let iid = incident["id"].clone();

    let open = t
        .call(
            "list_incidents",
            json!({ "vehicle_id": v.id, "resolved": false }),
        )
        .await;
    assert_eq!(open.as_array().map(Vec::len), Some(1));
    let resolved = t
        .call(
            "list_incidents",
            json!({ "vehicle_id": v.id, "resolved": true }),
        )
        .await;
    assert_eq!(resolved, json!([]));

    let updated = t
        .call(
            "update_incident",
            json!({
                "vehicle_id": v.id,
                "incident_id": iid,
                "title": "Squeak, front left",
                "notes": null,
                "resolved": true
            }),
        )
        .await;
    assert_eq!(updated["title"], "Squeak, front left");
    assert!(updated["notes"].is_null(), "null clears notes: {updated}");
    assert_eq!(updated["resolved"], true);
    assert_eq!(updated["category"], "noise", "absent keys stay put");

    let followup = t
        .call(
            "add_incident_followup",
            json!({
                "vehicle_id": v.id,
                "incident_id": iid,
                "occurred_at": "2026-06-02 10:00:00",
                "summary": "Shop could not reproduce it"
            }),
        )
        .await;
    assert_eq!(followup["summary"], "Shop could not reproduce it");
    let full = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": iid }),
        )
        .await;
    assert_eq!(full["followups"].as_array().map(Vec::len), Some(1));

    for (tool, extra) in [
        ("update_incident", json!({ "title": "x" })),
        ("delete_incident", json!({})),
        (
            "add_incident_followup",
            json!({ "occurred_at": "2026-06-02 10:00:00", "summary": "x" }),
        ),
    ] {
        let mut wrong = json!({ "vehicle_id": other.id, "incident_id": iid });
        let mut missing = json!({ "vehicle_id": other.id, "incident_id": 99999 });
        for args in [&mut wrong, &mut missing] {
            for (k, v) in extra.as_object().unwrap() {
                args[k] = v.clone();
            }
        }
        let wrong = t.call_err(tool, wrong).await;
        let missing = t.call_err(tool, missing).await;
        assert_eq!(
            wrong.replace(&iid.to_string(), "N"),
            missing.replace("99999", "N"),
            "{tool}: a wrong-vehicle id must read like a nonexistent one"
        );
    }

    t.call(
        "delete_incident",
        json!({ "vehicle_id": v.id, "incident_id": iid }),
    )
    .await;
    let gone = t
        .call_err(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": iid }),
        )
        .await;
    assert!(gone.contains("not found"), "got: {gone}");
}

#[tokio::test]
async fn removing_the_last_fixing_service_through_update_incident_unresolves_it() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": "Leak" }),
        )
        .await;
    t.call(
        "record_service",
        json!({
            "vehicle_id": v.id,
            "service_date": "2026-06-01",
            "resolved_incident_ids": [incident["id"]]
        }),
    )
    .await;

    let cleared = t
        .call(
            "update_incident",
            json!({
                "vehicle_id": v.id,
                "incident_id": incident["id"],
                "resolved_by_service_ids": []
            }),
        )
        .await;
    assert_eq!(cleared["resolved"], false, "got: {cleared}");
}

#[tokio::test]
async fn incidents_tools_reject_unknown_arguments() {
    let t = connect().await;
    common::assert_unknown_field_rejected(
        &t,
        "log_incident",
        json!({ "vehicle_id": 1, "occurred_at": common::today_text(), "title": "Squeak", "severity": "x" }),
        "severity",
    )
    .await;
}

#[tokio::test]
async fn update_incident_sets_changes_and_clears_where_it_was_noticed() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let first = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-01-10" }),
        )
        .await;
    let second = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-02-10" }),
        )
        .await;
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": "Water pump weeping", "category": "shop_observation" }),
        )
        .await;
    let update = |service: serde_json::Value| json!({ "vehicle_id": v.id, "incident_id": incident["id"], "noticed_during_service_id": service });

    let set = t.call("update_incident", update(first["id"].clone())).await;
    assert_eq!(set["noticed_during"]["id"], first["id"], "got: {set}");
    let changed = t
        .call("update_incident", update(second["id"].clone()))
        .await;
    assert_eq!(
        changed["noticed_during"]["id"], second["id"],
        "got: {changed}"
    );
    let cleared = t.call("update_incident", update(json!(null))).await;
    assert!(cleared["noticed_during"].is_null(), "got: {cleared}");

    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let foreign = t
        .call(
            "record_service",
            json!({ "vehicle_id": other.id, "service_date": "2026-02-10" }),
        )
        .await;
    let wrong_vehicle = t
        .call_err("update_incident", update(foreign["id"].clone()))
        .await;
    let missing = t.call_err("update_incident", update(json!(99_999))).await;
    assert_eq!(
        wrong_vehicle.replace(&foreign["id"].to_string(), "N"),
        missing.replace("99999", "N")
    );
}

// Records a service that completes a job filed from a new incident. With
// `named`, the invoice names the incident as well.
async fn service_completing_a_job_from_an_incident(
    t: &common::TestClient,
    vehicle_id: i32,
    named: bool,
) -> (serde_json::Value, serde_json::Value) {
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": vehicle_id, "occurred_at": common::today_text(), "title": "Leak" }),
        )
        .await;
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": vehicle_id, "title": "Fix leak", "incident_ids": [incident["id"]] }),
        )
        .await;
    let mut args = json!({
        "vehicle_id": vehicle_id,
        "service_date": "2026-06-01",
        "work_item_ids": [job["id"]]
    });
    if named {
        args["resolved_incident_ids"] = json!([incident["id"]]);
    }
    let service = t.call_full("record_service", args).await;
    (incident, service)
}

#[tokio::test]
async fn an_incident_the_invoice_named_stays_resolved_when_its_job_is_taken_off() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let (incident, service) = service_completing_a_job_from_an_incident(&t, v.id, true).await;

    let fixed = t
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
    assert_eq!(fixed["resolved_incidents"][0]["id"], incident["id"]);
    let read = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": incident["id"] }),
        )
        .await;
    assert_eq!(read["resolved"], true, "got: {read}");
    assert_eq!(read["resolved_by"][0]["id"], service["id"]);
}

#[tokio::test]
async fn an_incident_only_a_job_resolved_reopens_when_the_job_is_taken_off() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let (incident, service) = service_completing_a_job_from_an_incident(&t, v.id, false).await;
    assert_eq!(service["resolved_incidents"][0]["id"], incident["id"]);

    // The list the read gave, sent back, does not make the service a
    // resolver the job cannot take with it.
    t.call(
        "update_incident",
        json!({
            "vehicle_id": v.id,
            "incident_id": incident["id"],
            "resolved_by_service_ids": [service["id"]]
        }),
    )
    .await;
    t.call_full(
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
    assert_eq!(read["resolved"], false, "got: {read}");
    assert_eq!(read["resolved_by"], json!([]));
}

#[tokio::test]
async fn resolving_by_hand_shows_in_the_incident_and_reopening_clears_it() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": "Leak" }),
        )
        .await;
    assert_eq!(incident["resolved_by_hand"], false, "got: {incident}");

    let args = |resolved: bool| json!({ "vehicle_id": v.id, "incident_id": incident["id"], "resolved": resolved });
    let resolved = t.call("update_incident", args(true)).await;
    assert_eq!(resolved["resolved"], true, "got: {resolved}");
    assert_eq!(resolved["resolved_by_hand"], true, "got: {resolved}");

    let reopened = t.call("update_incident", args(false)).await;
    assert_eq!(reopened["resolved_by_hand"], false, "got: {reopened}");
}

#[tokio::test]
async fn a_followup_is_corrected_and_deleted() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let log = |vehicle_id: i32, title: &'static str| {
        t.call(
            "log_incident",
            json!({ "vehicle_id": vehicle_id, "occurred_at": common::today_text(), "title": title, "category": "noise" }),
        )
    };
    let iid = log(v.id, "Squeak").await["id"].clone();
    let followup = t
        .call(
            "add_incident_followup",
            json!({
                "vehicle_id": v.id,
                "incident_id": iid,
                "occurred_at": "2026-06-02",
                "summary": "Shop could not reproduce the squeak",
                "contact_method": "phone",
                "notes": "Ask again in winter"
            }),
        )
        .await;
    let fid = followup["id"].clone();

    let updated = t
        .call(
            "update_incident_followup",
            json!({
                "vehicle_id": v.id,
                "incident_id": iid,
                "followup_id": fid,
                "summary": "Shop heard the chirp on a cold start",
                "notes": null
            }),
        )
        .await;
    assert_eq!(updated["summary"], "Shop heard the chirp on a cold start");
    assert!(updated["notes"].is_null(), "null clears notes: {updated}");
    assert_eq!(updated["contact_method"], "phone", "absent keys stay put");
    assert_eq!(updated["occurred_at"], "2026-06-02");

    let search = |query: &'static str| {
        t.call(
            "search_records",
            json!({ "vehicle_id": v.id, "query": query }),
        )
    };
    assert_eq!(search("reproduce").await, json!([]));
    assert_eq!(search("chirp").await.as_array().map(Vec::len), Some(1));

    let err = t
        .call_err(
            "update_incident_followup",
            json!({
                "vehicle_id": v.id,
                "incident_id": iid,
                "followup_id": fid,
                "summary": "x",
                "bogus": 1
            }),
        )
        .await;
    assert!(err.contains("bogus"), "got: {err}");

    let deleted = t
        .call(
            "delete_incident_followup",
            json!({ "vehicle_id": v.id, "incident_id": iid, "followup_id": fid }),
        )
        .await;
    assert_eq!(
        deleted,
        json!({ "deleted": "incident_followup", "id": fid, "undo_id": deleted["undo_id"] })
    );
    let full = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": iid }),
        )
        .await;
    assert_eq!(full["followups"], json!([]));
    assert_eq!(search("chirp").await, json!([]));
}

#[tokio::test]
async fn a_followup_of_another_parent_reads_like_a_missing_one() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let log = |title: &'static str| {
        t.call(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": title, "category": "noise" }),
        )
    };
    let iid = log("Squeak").await["id"].clone();
    let sibling = log("Rattle").await["id"].clone();
    let fid = t
        .call(
            "add_incident_followup",
            json!({
                "vehicle_id": v.id,
                "incident_id": iid,
                "occurred_at": "2026-06-02",
                "summary": "Shop could not reproduce the squeak"
            }),
        )
        .await["id"]
        .clone();

    // Another vehicle and another incident of the same vehicle both read
    // like a followup that does not exist.
    for (tool, extra) in [
        ("update_incident_followup", json!({ "summary": "x" })),
        ("delete_incident_followup", json!({})),
    ] {
        let args =
            |vehicle_id: i32, incident_id: &serde_json::Value, followup_id: &serde_json::Value| {
                let mut args = json!({
                    "vehicle_id": vehicle_id,
                    "incident_id": incident_id,
                    "followup_id": followup_id
                });
                for (k, v) in extra.as_object().unwrap() {
                    args[k] = v.clone();
                }
                args
            };
        let missing = t.call_err(tool, args(v.id, &iid, &json!(99999))).await;
        for wrong in [args(other.id, &iid, &fid), args(v.id, &sibling, &fid)] {
            let wrong = t.call_err(tool, wrong).await;
            assert_eq!(
                wrong.replace(&fid.to_string(), "N"),
                missing.replace("99999", "N"),
                "{tool}: a wrong-parent id must read like a nonexistent one"
            );
        }
    }
    let full = t
        .call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": iid }),
        )
        .await;
    assert_eq!(
        full["followups"][0]["summary"],
        "Shop could not reproduce the squeak"
    );
}

#[tokio::test]
async fn list_incidents_filters_by_category_and_keeps_the_newest() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    for (title, category, occurred_at) in [
        ("Old squeak", "noise", "2026-01-05"),
        ("Drip", "leak", "2026-03-05"),
        ("New squeak", "noise", "2026-05-05"),
    ] {
        t.call(
            "log_incident",
            json!({
                "vehicle_id": v.id,
                "title": title,
                "category": category,
                "occurred_at": occurred_at
            }),
        )
        .await;
    }
    let list = |extra: serde_json::Value| {
        let mut args = json!({ "vehicle_id": v.id });
        for (k, value) in extra.as_object().unwrap() {
            args[k] = value.clone();
        }
        let t = &t;
        async move {
            let listed = t.call("list_incidents", args).await;
            listed
                .as_array()
                .expect("list_incidents answers with a bare array")
                .iter()
                .map(|i| i["title"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        }
    };

    assert_eq!(list(json!({})).await, ["New squeak", "Drip", "Old squeak"]);
    assert_eq!(list(json!({ "limit": 2 })).await, ["New squeak", "Drip"]);
    assert_eq!(
        list(json!({ "category": "noise" })).await,
        ["New squeak", "Old squeak"]
    );
    assert_eq!(
        list(json!({ "category": "noise", "resolved": false, "limit": 1 })).await,
        ["New squeak"]
    );
    assert_eq!(
        t.call(
            "list_incidents",
            json!({ "vehicle_id": v.id, "category": "accident" })
        )
        .await,
        json!([])
    );
    let err = t
        .call_err(
            "list_incidents",
            json!({ "vehicle_id": v.id, "category": "bang" }),
        )
        .await;
    assert!(err.contains("category"), "got: {err}");
}

#[tokio::test]
async fn a_followup_needs_a_summary_and_a_list_needs_a_limit_of_at_least_one() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let iid = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "occurred_at": common::today_text(), "title": "Squeak", "category": "noise" }),
        )
        .await["id"]
        .clone();
    let err = t
        .call_err(
            "add_incident_followup",
            json!({
                "vehicle_id": v.id,
                "incident_id": iid,
                "occurred_at": "2026-06-02",
                "summary": "  "
            }),
        )
        .await;
    assert_eq!(err, "summary: must not be blank");
    let fid = t
        .call(
            "add_incident_followup",
            json!({
                "vehicle_id": v.id,
                "incident_id": iid,
                "occurred_at": "2026-06-02",
                "summary": "Called the shop",
                "contact_with": " Dana ",
                "notes": " "
            }),
        )
        .await;
    assert_eq!(fid["contact_with"], "Dana");
    assert!(fid["notes"].is_null(), "{fid}");

    let args = |extra: serde_json::Value| {
        let mut args = json!({
            "vehicle_id": v.id,
            "incident_id": iid,
            "followup_id": fid["id"]
        });
        for (k, value) in extra.as_object().unwrap() {
            args[k] = value.clone();
        }
        args
    };
    let err = t
        .call_err("update_incident_followup", args(json!({ "summary": "" })))
        .await;
    assert_eq!(err, "summary: must not be blank");
    let updated = t
        .call(
            "update_incident_followup",
            args(json!({ "contact_with": "  " })),
        )
        .await;
    assert!(updated["contact_with"].is_null(), "{updated}");
    assert_eq!(updated["summary"], "Called the shop");

    for tool in ["list_incidents", "list_services", "list_parts"] {
        let err = t
            .call_err(tool, json!({ "vehicle_id": v.id, "limit": 0 }))
            .await;
        assert_eq!(err, "limit: must be at least 1", "{tool}");
    }
}

// An incident is logged with the date as precisely as the owner knows it,
// and every read returns it as stored: a month, a year, or null for unknown.
#[tokio::test]
async fn log_incident_takes_a_month_a_year_or_unknown_and_reads_it_back() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let mut ids = Vec::new();
    for (title, occurred_at, stored) in [
        ("Hum", "unknown", json!(null)),
        ("Rattle", "2025-10", json!("2025-10")),
        ("Scrape", "2024", json!("2024")),
        ("Drip", "2025-11-03", json!("2025-11-03")),
    ] {
        let logged = t
            .call(
                "log_incident",
                json!({ "vehicle_id": v.id, "title": title, "occurred_at": occurred_at }),
            )
            .await;
        assert_eq!(logged["occurred_at"], stored, "{title}");
        let id = common::id(&logged);
        let read = t
            .call(
                "get_incident",
                json!({ "vehicle_id": v.id, "incident_id": id }),
            )
            .await;
        assert_eq!(read["occurred_at"], stored, "{title}");
        ids.push(id);
    }

    // Newest first: a month counts as its end, and the unknown date is last.
    let listed = t
        .call("list_incidents", json!({ "vehicle_id": v.id }))
        .await;
    let titles: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Drip", "Rattle", "Scrape", "Hum"]);

    let coming = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    let open: Vec<&serde_json::Value> = coming["open_incidents"]
        .as_array()
        .expect("whats_coming lists open incidents")
        .iter()
        .map(|i| &i["occurred_at"])
        .collect();
    assert_eq!(
        open,
        [
            &json!("2025-11-03"),
            &json!("2025-10"),
            &json!("2024"),
            &json!(null)
        ]
    );

    // `unknown` clears a date, and a month sets one.
    let updated = t
        .call(
            "update_incident",
            json!({ "vehicle_id": v.id, "incident_id": ids[3], "occurred_at": "unknown" }),
        )
        .await;
    assert_eq!(updated["occurred_at"], json!(null));
    let updated = t
        .call(
            "update_incident",
            json!({ "vehicle_id": v.id, "incident_id": ids[0], "occurred_at": "2023-04" }),
        )
        .await;
    assert_eq!(updated["occurred_at"], "2023-04");

    // An explicit null clears the date as `unknown` does, and a key left out
    // leaves it alone.
    let updated = t
        .call(
            "update_incident",
            json!({ "vehicle_id": v.id, "incident_id": ids[1], "title": "Rattle again" }),
        )
        .await;
    assert_eq!(updated["occurred_at"], "2025-10");
    let updated = t
        .call(
            "update_incident",
            json!({ "vehicle_id": v.id, "incident_id": ids[1], "occurred_at": null }),
        )
        .await;
    assert_eq!(updated["occurred_at"], json!(null));
}

#[tokio::test]
async fn log_incident_needs_a_date_or_unknown() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let err = t
        .call_err(
            "log_incident",
            json!({ "vehicle_id": v.id, "title": "Hum" }),
        )
        .await;
    assert!(
        err.contains("missing field `occurred_at`"),
        "must name the missing argument; got: {err}"
    );
    for bad in ["2025-13", "0000", "Unknown", "last fall"] {
        let err = t
            .call_err(
                "log_incident",
                json!({ "vehicle_id": v.id, "title": "Hum", "occurred_at": bad }),
            )
            .await;
        assert_eq!(
            err,
            "occurred_at: must be a date like 2027-05-01, a date and time like 2027-05-01 \
             14:30:00, a month like 2027-05 or a year like 2027, or `unknown` when nobody knows",
            "{bad}"
        );
    }
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": v.id, "title": "Hum", "occurred_at": "2025" }),
        )
        .await;
    let err = t
        .call_err(
            "update_incident",
            json!({ "vehicle_id": v.id, "incident_id": incident["id"], "occurred_at": "2025-1" }),
        )
        .await;
    assert!(err.starts_with("occurred_at: must be a date"), "{err}");
    let listed = t
        .call("list_incidents", json!({ "vehicle_id": v.id }))
        .await;
    assert_eq!(listed[0]["occurred_at"], "2025");
}

// A note is something said in the conversation, so it is dated now.
#[tokio::test]
async fn save_note_is_dated_now() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let note = t
        .call(
            "save_note",
            json!({ "vehicle_id": v.id, "note": "Prefers the dealer on Main" }),
        )
        .await;
    let at = note["occurred_at"].as_str().expect("a note has a date");
    assert!(at.starts_with(&common::today_text()), "{at}");
    assert_eq!(at.len(), 19, "{at}");
}
