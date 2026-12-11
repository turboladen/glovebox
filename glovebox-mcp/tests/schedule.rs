mod common;

use common::{connect, new_vehicle, reminder, schedule_item_every_12_months};
use glovebox_shared::{
    inputs::{schedule::NewScheduleItem, vehicle::NewVehicle},
    services::{schedule as schedule_svc, vehicle},
};
use serde_json::json;

#[tokio::test]
async fn dismiss_schedule_item_hides_it_and_rejects_wrong_vehicle() {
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
        schedule_item_every_12_months(v.id, "Dealer inspection"),
    )
    .await
    .unwrap();
    assert_eq!(schedule_svc::resolve(&t.db, v.id).await.unwrap().len(), 1);

    let payload = t
        .call(
            "dismiss_schedule_item",
            json!({
                "vehicle_id": v.id,
                "schedule_item_id": item.id,
                "reason": "independent shop handles this"
            }),
        )
        .await;
    assert_eq!(payload["enabled"], false);
    assert!(
        payload["notes"]
            .as_str()
            .unwrap()
            .contains("independent shop handles this")
    );

    // Gone from the resolved schedule and from the reminders.
    assert!(schedule_svc::resolve(&t.db, v.id).await.unwrap().is_empty());
    let due = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    assert_eq!(
        due["reminders"].as_array().map(Vec::len),
        Some(0),
        "dismissed item must not appear in reminders: {due}"
    );

    // Wrong-vehicle and nonexistent probes are the same clean tool error.
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    for schedule_item_id in [item.id, 9999] {
        let err = t
            .call_err(
                "dismiss_schedule_item",
                json!({ "vehicle_id": other.id, "schedule_item_id": schedule_item_id }),
            )
            .await;
        assert!(err.contains("not found"), "got: {err}");
    }
}

#[tokio::test]
async fn add_and_update_schedule_items_round_trip() {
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

    let added = t
        .call(
            "add_schedule_item",
            json!({
                "vehicle_id": v.id,
                "name": "Smog check",
                "interval_months": 24,
                "est_cost_cents": 4500,
                "notes": "state requirement"
            }),
        )
        .await;
    let item_id = added["id"].clone();
    assert_eq!(added["vehicle_id"], v.id);
    assert_eq!(
        common::reminder_status(&t, v.id, "Smog check").await,
        "overdue"
    );
    let due = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    // The item has only a time interval, so time is its trigger.
    assert_eq!(reminder(&due, "Smog check")["trigger"], "time");
    let listed = t.call("list_schedule", json!({ "vehicle_id": v.id })).await;
    assert_eq!(listed[0]["effective_item"]["name"], "Smog check");

    let updated = t
        .call(
            "update_schedule_item",
            json!({ "vehicle_id": v.id, "schedule_item_id": item_id, "est_cost_cents": 5800 }),
        )
        .await;
    assert_eq!(updated["est_cost_cents"], 5800);
    assert_eq!(updated["notes"], "state requirement");

    let cleared = t
        .call(
            "update_schedule_item",
            json!({ "vehicle_id": v.id, "schedule_item_id": item_id, "notes": null }),
        )
        .await;
    assert!(cleared["notes"].is_null(), "null clears notes: {cleared}");
    assert_eq!(cleared["est_cost_cents"], 5800, "absent keys stay put");

    // An interval of zero would read as due from the day it was serviced.
    for (tool, args) in [
        (
            "add_schedule_item",
            json!({ "vehicle_id": v.id, "name": "Wipers", "interval_months": 0 }),
        ),
        (
            "update_schedule_item",
            json!({ "vehicle_id": v.id, "schedule_item_id": item_id, "interval_months": 0 }),
        ),
    ] {
        let err = t.call_err(tool, args).await;
        assert!(err.starts_with("interval_months: "), "{tool} got: {err}");
    }

    // A warning below zero means nothing.
    for field in ["warning_miles", "warning_days"] {
        for (tool, mut args) in [
            (
                "add_schedule_item",
                json!({ "vehicle_id": v.id, "name": "Wipers" }),
            ),
            (
                "update_schedule_item",
                json!({ "vehicle_id": v.id, "schedule_item_id": item_id }),
            ),
        ] {
            args[field] = json!(-1);
            let err = t.call_err(tool, args).await;
            assert!(err.starts_with(&format!("{field}: ")), "{tool} got: {err}");
        }
    }

    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let wrong = t
        .call_err(
            "update_schedule_item",
            json!({ "vehicle_id": other.id, "schedule_item_id": item_id, "notes": "x" }),
        )
        .await;
    let missing = t
        .call_err(
            "update_schedule_item",
            json!({ "vehicle_id": other.id, "schedule_item_id": 99999, "notes": "x" }),
        )
        .await;
    assert_eq!(
        wrong.replace(&item_id.to_string(), "N"),
        missing.replace("99999", "N"),
        "a wrong-vehicle id must read like a nonexistent one"
    );
}

#[tokio::test]
async fn changing_an_inherited_item_keeps_its_service_history_and_plans() {
    let t = connect().await;
    let template = schedule_svc_template(&t).await;
    let v = vehicle::create(
        &t.db,
        NewVehicle {
            model_template_id: Some(template),
            purchase_date: Some(glovebox_shared::test_support::date("2017-03-05")),
            purchase_mileage: Some(40),
            ..new_vehicle("Golf")
        },
    )
    .await
    .unwrap();
    let coming = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    let plugs_id = reminder(&coming, "Spark Plugs")["schedule_item"]["id"].clone();

    let recorded = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-11-10",
                "mileage": 64_000,
                "description": "Spark plugs",
                "schedule_item_ids": [plugs_id]
            }),
        )
        .await;
    let service_id = recorded["id"].clone();
    let planned = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Plugs again", "schedule_item_id": plugs_id }),
        )
        .await;
    let before = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    assert_eq!(reminder(&before, "Spark Plugs")["status"], "ok");

    let updated = t
        .call(
            "update_schedule_item",
            json!({ "vehicle_id": v.id, "schedule_item_id": plugs_id, "est_cost_cents": 25_000 }),
        )
        .await;
    assert_ne!(updated["id"], plugs_id, "the shared item is never edited");
    assert_eq!(updated["overrides_item_id"], plugs_id);
    assert_eq!(updated["est_cost_cents"], 25_000);

    let after = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    let plugs = reminder(&after, "Spark Plugs");
    assert_eq!(plugs["schedule_item"]["id"], updated["id"]);
    assert_eq!(plugs["status"], "ok", "got: {plugs}");
    assert_eq!(plugs["last_service"]["id"], service_id);
    let work = after["planned_work"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == planned["id"])
        .unwrap_or_else(|| panic!("planned work must still be open: {after}"));
    // The planned work and the service both read as the copy's.
    assert_eq!(work["schedule_item_id"], updated["id"]);
    let service = t
        .call(
            "get_service",
            json!({ "vehicle_id": v.id, "service_id": service_id }),
        )
        .await;
    assert_eq!(
        service["schedule_item_ids"],
        json!([updated["id"]]),
        "got: {service}"
    );

    // The same call on the new id edits the same item.
    let again = t
        .call(
            "update_schedule_item",
            json!({ "vehicle_id": v.id, "schedule_item_id": updated["id"], "notes": "NGK" }),
        )
        .await;
    assert_eq!(again["id"], updated["id"]);
}

#[tokio::test]
async fn an_item_added_in_other_capitalization_takes_over_the_inherited_one() {
    let t = connect().await;
    let template = schedule_svc_template(&t).await;
    let v = vehicle::create(
        &t.db,
        NewVehicle {
            model_template_id: Some(template),
            ..new_vehicle("Golf")
        },
    )
    .await
    .unwrap();
    let before = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    let inherited_id = reminder(&before, "Cabin Air Filter")["schedule_item"]["id"].clone();

    let added = t
        .call(
            "add_schedule_item",
            json!({ "vehicle_id": v.id, "name": "Cabin air filter", "interval_months": 12 }),
        )
        .await;
    assert_eq!(added["overrides_item_id"], inherited_id);

    let coming = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    let matching = coming["reminders"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| {
            r["schedule_item"]["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case("cabin air filter"))
        })
        .count();
    assert_eq!(matching, 1, "listed once; got: {coming}");

    let err = t
        .call_err(
            "add_schedule_item",
            json!({ "vehicle_id": v.id, "name": "CABIN AIR FILTER", "interval_months": 12 }),
        )
        .await;
    assert!(err.contains("already has"), "got: {err}");
}

#[tokio::test]
async fn an_item_added_over_an_inherited_one_keeps_its_details_and_shows_what_it_replaces() {
    let t = connect().await;
    let template = schedule_svc_template(&t).await;
    let v = vehicle::create(
        &t.db,
        NewVehicle {
            model_template_id: Some(template),
            ..new_vehicle("Golf")
        },
    )
    .await
    .unwrap();
    let before = t.call("list_schedule", json!({ "vehicle_id": v.id })).await;
    let inherited = before
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["effective_item"]["name"] == "Cabin Air Filter")
        .unwrap()
        .clone();

    let added = t
        .call(
            "add_schedule_item",
            json!({
                "vehicle_id": v.id,
                "name": "cabin air filter",
                "interval_miles": 15000,
                "interval_months": 12,
                "est_cost_cents": 4500
            }),
        )
        .await;
    assert_eq!(added["name"], "Cabin Air Filter");
    assert_eq!(added["notes"], "Behind glove box");
    assert_eq!(added["source"], "factory");
    assert_eq!(added["is_factory_recommended"], true);
    assert_eq!(added["labor_categories"], "[\"interior\"]");
    assert_eq!(added["interval_miles"], 15000);
    assert_eq!(added["interval_months"], 12);
    assert_eq!(added["est_cost_cents"], 4500);

    let after = t.call("list_schedule", json!({ "vehicle_id": v.id })).await;
    let rows = after.as_array().unwrap();
    let mine = rows
        .iter()
        .find(|r| r["effective_item"]["id"] == added["id"])
        .unwrap();
    assert_eq!(mine["inherited_from"], serde_json::Value::Null);
    assert_eq!(
        mine["overrides"],
        json!({
            "id": inherited["effective_item"]["id"],
            "inherited_from": "platform"
        })
    );
    let before_names: Vec<_> = before
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["effective_item"]["name"].clone())
        .collect();
    let after_names: Vec<_> = rows
        .iter()
        .map(|r| r["effective_item"]["name"].clone())
        .collect();
    assert_eq!(
        after_names, before_names,
        "the override keeps its place in the list"
    );
}

async fn schedule_svc_template(t: &common::TestClient) -> i32 {
    glovebox_shared::services::model_template::list(&t.db)
        .await
        .unwrap()[0]
        .id
}

// The platform's row is shadowed by the template's row of the same name, and
// a change or a dismissal sent with the platform row's id lands on a copy of
// the template's row, the one the vehicle tracks.
#[tokio::test]
async fn a_shadowed_platform_id_changes_a_copy_of_the_tracked_item() {
    let t = connect().await;
    let template = glovebox_shared::services::model_template::list(&t.db)
        .await
        .unwrap()
        .remove(0);
    let inherited = |name: &str, miles: i32| NewScheduleItem {
        vehicle_id: None,
        interval_miles: Some(miles),
        ..schedule_item_every_12_months(0, name)
    };
    let mut ids = Vec::new();
    for name in ["Shadowed check", "Shadowed flush"] {
        let platform = schedule_svc::create(
            &t.db,
            NewScheduleItem {
                platform_id: template.platform_id,
                ..inherited(name, 10_000)
            },
        )
        .await
        .unwrap();
        let tracked = schedule_svc::create(
            &t.db,
            NewScheduleItem {
                model_template_id: Some(template.id),
                ..inherited(name, 5000)
            },
        )
        .await
        .unwrap();
        ids.push((platform.id, tracked.id));
    }
    let v = vehicle::create(
        &t.db,
        NewVehicle {
            model_template_id: Some(template.id),
            ..new_vehicle("Golf")
        },
    )
    .await
    .unwrap();

    let updated = t
        .call(
            "update_schedule_item",
            json!({ "vehicle_id": v.id, "schedule_item_id": ids[0].0, "est_cost_cents": 9000 }),
        )
        .await;
    assert_eq!(updated["interval_miles"], 5000);
    assert_eq!(updated["overrides_item_id"], ids[0].1);

    let dismissed = t
        .call(
            "dismiss_schedule_item",
            json!({ "vehicle_id": v.id, "schedule_item_id": ids[1].0 }),
        )
        .await;
    assert_eq!(dismissed["interval_miles"], 5000);
    assert_eq!(dismissed["overrides_item_id"], ids[1].1);

    let listed = t.call("list_schedule", json!({ "vehicle_id": v.id })).await;
    let check = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["effective_item"]["name"] == "Shadowed check")
        .unwrap();
    assert_eq!(check["effective_item"]["id"], updated["id"]);
    assert_eq!(check["overrides"]["id"], ids[0].1);
    // The cost change moved no interval, so the item lists no interval change.
    assert!(check["interval_changes"].is_null(), "got: {check}");
}

#[tokio::test]
async fn a_dismissed_item_can_be_found_and_restored() {
    let t = connect().await;
    let template = schedule_svc_template(&t).await;
    let v = vehicle::create(
        &t.db,
        NewVehicle {
            model_template_id: Some(template),
            ..new_vehicle("Golf")
        },
    )
    .await
    .unwrap();
    let coming = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    let wipers = reminder(&coming, "Wiper Blades")["schedule_item"]["id"].clone();
    t.call(
        "dismiss_schedule_item",
        json!({ "vehicle_id": v.id, "schedule_item_id": wipers }),
    )
    .await;

    let named = |listed: &serde_json::Value| -> Option<serde_json::Value> {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["effective_item"]["name"] == "Wiper Blades")
            .map(|i| i["effective_item"].clone())
    };
    let shown = t.call("list_schedule", json!({ "vehicle_id": v.id })).await;
    assert!(
        named(&shown).is_none(),
        "dismissed items are hidden by default"
    );
    let all = t
        .call(
            "list_schedule",
            json!({ "vehicle_id": v.id, "include_dismissed": true }),
        )
        .await;
    let dismissed = named(&all).unwrap_or_else(|| panic!("dismissed item listed: {all}"));
    assert_eq!(dismissed["enabled"], false);

    let restored = t
        .call(
            "restore_schedule_item",
            json!({ "vehicle_id": v.id, "schedule_item_id": dismissed["id"] }),
        )
        .await;
    assert_eq!(restored["enabled"], true);
    let coming = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    reminder(&coming, "Wiper Blades");

    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let err = t
        .call_err(
            "restore_schedule_item",
            json!({ "vehicle_id": other.id, "schedule_item_id": dismissed["id"] }),
        )
        .await;
    assert!(err.contains("not found"), "got: {err}");
}

#[tokio::test]
async fn schedule_tools_reject_unknown_arguments() {
    let t = connect().await;
    common::assert_unknown_field_rejected(
        &t,
        "add_schedule_item",
        json!({ "vehicle_id": 1, "name": "Smog", "interval_km": 5 }),
        "interval_km",
    )
    .await;
}

#[tokio::test]
async fn add_schedule_item_defaults_the_warning_window() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let added = t
        .call(
            "add_schedule_item",
            json!({ "vehicle_id": v.id, "name": "Smog check", "interval_months": 24 }),
        )
        .await;
    assert_eq!(added["warning_miles"], 1000, "got: {added}");
    assert_eq!(added["warning_days"], 30, "got: {added}");
}

#[tokio::test]
async fn an_interval_change_and_its_reason_come_back_in_list_schedule() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let added = t
        .call(
            "add_schedule_item",
            json!({ "vehicle_id": v.id, "name": "Oil change", "interval_miles": 10000 }),
        )
        .await;

    let err = t
        .call_err(
            "update_schedule_item",
            json!({
                "vehicle_id": v.id,
                "schedule_item_id": added["id"],
                "notes": "synthetic",
                "reason": "Stage 1 tune"
            }),
        )
        .await;
    assert!(err.starts_with("reason:"), "got: {err}");

    t.call(
        "update_schedule_item",
        json!({
            "vehicle_id": v.id,
            "schedule_item_id": added["id"],
            "interval_miles": 5000,
            "reason": "Stage 1 tune"
        }),
    )
    .await;
    let listed = t.call("list_schedule", json!({ "vehicle_id": v.id })).await;
    let changes = &listed[0]["interval_changes"];
    assert_eq!(changes.as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!(changes[0]["old_interval_miles"], 10000);
    assert_eq!(changes[0]["new_interval_miles"], 5000);
    assert_eq!(changes[0]["reason"], "Stage 1 tune");
    assert_eq!(changes[0]["changed_on"], common::today_text());
    assert_eq!(
        listed[0]["effective_item"]["notes"],
        serde_json::Value::Null
    );
}

#[tokio::test]
async fn a_stated_due_date_reaches_whats_coming_and_null_clears_it() {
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
    let due = glovebox_shared::services::today()
        .iter_days()
        .nth(90)
        .unwrap();
    let added = t
        .call(
            "add_schedule_item",
            json!({
                "vehicle_id": v.id,
                "name": "Registration",
                "interval_months": 12,
                "next_due_on": due.to_string()
            }),
        )
        .await;
    let today = common::today_text();
    assert_eq!(added["next_due_on"], due.to_string());
    assert_eq!(added["next_due_stated_on"], today);
    let listed = t.call("list_schedule", json!({ "vehicle_id": v.id })).await;
    assert_eq!(listed[0]["effective_item"]["next_due_on"], due.to_string());
    assert_eq!(listed[0]["effective_item"]["next_due_stated_on"], today);

    let coming = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    let r = reminder(&coming, "Registration");
    assert_eq!(r["due_at_date"], due.to_string());
    assert_eq!(r["stated_due_on"], due.to_string());
    assert_eq!(r["baseline"], "purchase");
    assert_eq!(r["status"], "ok");

    let cleared = t
        .call(
            "update_schedule_item",
            json!({ "vehicle_id": v.id, "schedule_item_id": added["id"], "next_due_on": null }),
        )
        .await;
    assert_eq!(cleared["next_due_on"], serde_json::Value::Null);
    assert_eq!(cleared["next_due_stated_on"], serde_json::Value::Null);
    let coming = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    let r = reminder(&coming, "Registration");
    assert_eq!(r["baseline"], "purchase");
    assert!(r.get("stated_due_on").is_none(), "{r}");
}

#[tokio::test]
async fn the_renewal_flag_round_trips_and_is_listed() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let added = t
        .call(
            "add_schedule_item",
            json!({
                "vehicle_id": v.id,
                "name": "Registration",
                "interval_months": 12,
                "renewal": true
            }),
        )
        .await;
    assert_eq!(added["is_renewal"], true);
    let listed = t.call("list_schedule", json!({ "vehicle_id": v.id })).await;
    assert_eq!(listed[0]["effective_item"]["is_renewal"], true);

    let cleared = t
        .call(
            "update_schedule_item",
            json!({ "vehicle_id": v.id, "schedule_item_id": added["id"], "renewal": false }),
        )
        .await;
    assert_eq!(cleared["is_renewal"], false);
    let plain = t
        .call(
            "add_schedule_item",
            json!({ "vehicle_id": v.id, "name": "Smog check", "interval_months": 24 }),
        )
        .await;
    assert_eq!(plain["is_renewal"], false);
}

#[tokio::test]
async fn a_bad_due_date_is_a_tool_error_naming_the_argument() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let err = t
        .call_err(
            "add_schedule_item",
            json!({ "vehicle_id": v.id, "name": "Registration", "next_due_on": "March 31" }),
        )
        .await;
    assert!(err.starts_with("next_due_on:"), "got: {err}");

    let added = t
        .call(
            "add_schedule_item",
            json!({ "vehicle_id": v.id, "name": "Registration", "interval_months": 12 }),
        )
        .await;
    let err = t
        .call_err(
            "update_schedule_item",
            json!({
                "vehicle_id": v.id,
                "schedule_item_id": added["id"],
                "next_due_on": "2027-02-30"
            }),
        )
        .await;
    assert!(err.starts_with("next_due_on:"), "got: {err}");
}

// A car whose records run from 40,000 mi three years ago to 72,000 mi
// yesterday, with oil changes at 40,000 mi and 70,000 mi only. The tool
// judges on the server's clock, so the dates count from it.
async fn car_with_an_oil_gap(t: &common::TestClient) -> i64 {
    let year = common::today_text()[..4].parse::<i32>().unwrap();
    let yesterday = glovebox_shared::services::today()
        .pred_opt()
        .unwrap()
        .to_string();
    let v = common::add_vehicle(t, "Gap").await;
    let oil = t
        .call(
            "add_schedule_item",
            json!({
                "vehicle_id": v, "name": "Oil", "interval_miles": 10_000,
                "interval_months": 12, "is_factory_recommended": true
            }),
        )
        .await["id"]
        .clone();
    for (mileage, recorded_at) in [(40_000, format!("{}-01-01", year - 3)), (72_000, yesterday)] {
        t.call(
            "log_mileage",
            json!({ "vehicle_id": v, "mileage": mileage, "recorded_at": recorded_at }),
        )
        .await;
    }
    for (mileage, on) in [
        (40_000, format!("{}-01-01", year - 3)),
        (70_000, format!("{}-06-01", year - 1)),
    ] {
        t.call(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": on, "mileage": mileage,
                "description": "Oil change", "performed_by": "self",
                "schedule_item_ids": [oil]
            }),
        )
        .await;
    }
    v
}

fn marks(listed: &serde_json::Value) -> Vec<i64> {
    let all = listed.as_array().expect("an array");
    all.iter()
        .map(|m| m["mark_miles"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn list_passed_milestones_lists_the_gaps_and_counts_every_result() {
    let t = connect().await;
    let v = car_with_an_oil_gap(&t).await;

    let listed = t
        .call("list_passed_milestones", json!({ "vehicle_id": v }))
        .await;

    assert_eq!(marks(&listed), [70_000, 60_000, 50_000, 40_000, 30_000]);
    // The mark at 70,000 mi was done, so nothing is listed and the counts say so.
    assert_eq!(listed[0]["factory_items"], json!([]));
    assert_eq!(
        listed[0]["counts"],
        json!({ "done": 1, "not_done": 0, "no_record": 0 })
    );
    assert_eq!(listed[1]["name"], "60k service");
    assert_eq!(listed[1]["counts"]["not_done"], 1);
    assert_eq!(listed[1]["factory_items"][0]["name"], "Oil");
    assert_eq!(listed[1]["factory_items"][0]["result"], "not_done");
    assert_eq!(listed[1]["factory_items"][0]["service"], json!(null));
    assert_eq!(listed[4]["factory_items"][0]["result"], "no_record");
    assert_eq!(
        listed[4]["records_start_note"],
        "The records start at 40,000 mi."
    );
}

#[tokio::test]
async fn list_passed_milestones_with_include_done_lists_the_service_that_counted() {
    let t = connect().await;
    let v = car_with_an_oil_gap(&t).await;

    let listed = t
        .call(
            "list_passed_milestones",
            json!({ "vehicle_id": v, "mark": 70_000, "include_done": true }),
        )
        .await;

    assert_eq!(marks(&listed), [70_000]);
    let item = &listed[0]["factory_items"][0];
    assert_eq!(item["result"], "done");
    assert_eq!(item["service"]["odometer"], 70_000);
    assert_eq!(item["service"]["miles_from_mark"], 0);
    assert_eq!(item["service"]["odometer_is_estimate"], false);
}

#[tokio::test]
async fn list_passed_milestones_refuses_a_mark_off_the_grid_or_not_reached() {
    let t = connect().await;
    let v = car_with_an_oil_gap(&t).await;

    for mark in [55_000, 80_000] {
        let err = t
            .call_err(
                "list_passed_milestones",
                json!({ "vehicle_id": v, "mark": mark }),
            )
            .await;
        assert!(err.starts_with("mark:"), "{mark}: {err}");
    }
}

#[tokio::test]
async fn list_passed_milestones_answers_empty_for_a_car_with_no_record() {
    let t = connect().await;
    let v = common::add_vehicle(&t, "Bare").await;

    let listed = t
        .call("list_passed_milestones", json!({ "vehicle_id": v }))
        .await;

    assert_eq!(listed, json!([]));
}

#[tokio::test]
async fn list_passed_milestones_rejects_an_unknown_argument_and_a_missing_car() {
    let t = connect().await;
    let v = car_with_an_oil_gap(&t).await;

    common::assert_unknown_field_rejected(
        &t,
        "list_passed_milestones",
        json!({ "vehicle_id": v, "marks": 60_000 }),
        "marks",
    )
    .await;
    let err = t
        .call_err("list_passed_milestones", json!({ "vehicle_id": v + 100 }))
        .await;
    assert!(err.contains("not found"), "{err}");
}

#[tokio::test]
async fn list_passed_milestones_reads_only_the_named_car() {
    let t = connect().await;
    let gap = car_with_an_oil_gap(&t).await;
    let other = common::add_vehicle(&t, "Other").await;

    let listed = t
        .call("list_passed_milestones", json!({ "vehicle_id": other }))
        .await;
    assert_eq!(listed, json!([]));
    let err = t
        .call_err(
            "list_passed_milestones",
            json!({ "vehicle_id": other, "mark": 60_000 }),
        )
        .await;
    assert!(err.starts_with("mark:"), "{err}");
    let own = t
        .call("list_passed_milestones", json!({ "vehicle_id": gap }))
        .await;
    assert_eq!(marks(&own).len(), 5);
}
