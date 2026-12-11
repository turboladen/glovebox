mod common;

use common::{connect, new_vehicle, schedule_item_every_12_months};
use glovebox_shared::{
    inputs::vehicle::NewVehicle,
    services::{schedule as schedule_svc, vehicle},
};
use serde_json::json;

#[tokio::test]
async fn whats_coming_returns_every_section_for_a_bare_vehicle() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();

    let due = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    for key in [
        "reminders",
        "budget",
        "planned_work",
        "recalls",
        "open_findings",
        "open_findings_total",
        "open_incidents",
        "milestone",
    ] {
        assert!(due.get(key).is_some(), "missing {key}; got: {due}");
    }
    assert!(due.get("estimated_mileage").is_some(), "got: {due}");
    // A car with no schedule has no milestone.
    assert!(due["milestone"].is_null(), "got: {due}");
}

#[tokio::test]
async fn whats_coming_names_the_next_milestone_with_the_items_due_by_it() {
    let t = connect().await;
    let v = vehicle::create(
        &t.db,
        NewVehicle {
            purchase_mileage: Some(60_500),
            ..new_vehicle("Daily")
        },
    )
    .await
    .unwrap();
    for (name, miles, factory) in [("Tire rotation", 5_000, true), ("Alignment", 9_000, false)] {
        schedule_svc::create(
            &t.db,
            glovebox_shared::inputs::schedule::NewScheduleItem {
                vehicle_id: Some(v.id),
                name: name.into(),
                interval_miles: Some(miles),
                is_factory_recommended: Some(factory),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }

    let due = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    let m = &due["milestone"];
    assert_eq!(m["mark_miles"], 70_000, "got: {due}");
    assert_eq!(m["name"], "70k service");
    assert_eq!(m["factory_items"][0]["name"], "Tire rotation");
    assert_eq!(m["factory_items"][0]["due_at_miles"], 65_500);
    assert_eq!(m["other_items"][0]["name"], "Alignment");
    for key in ["reached_around", "done_recently"] {
        assert!(m.get(key).is_some(), "missing {key}; got: {m}");
    }
}

#[tokio::test]
async fn whats_coming_flags_missing_history_and_missing_estimates() {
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
    for name in ["Brake fluid", "Cabin filter"] {
        schedule_svc::create(&t.db, schedule_item_every_12_months(v.id, name))
            .await
            .unwrap();
    }
    t.call(
        "plan_work",
        json!({ "vehicle_id": v.id, "title": "Alignment" }),
    )
    .await;

    let due = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    assert_eq!(due["reminders"][0]["baseline"], "purchase", "got: {due}");
    assert_eq!(due["bundle_suggestions"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        due["bundle_suggestions"][0]["items"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(due["budget"]["unestimated_item_count"], 2);
    assert_eq!(due["budget"]["unestimated_planned_work_count"], 1);
    assert_eq!(
        due["budget"]["unestimated_planned_work"][0]["title"],
        "Alignment"
    );
}

// Plans work from a recall finding and from an overdue schedule item, then
// reads the to-do list and the forecast.
#[tokio::test]
async fn recall_and_schedule_item_plan_into_the_todo_list_and_forecast() {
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
    let overdue = schedule_svc::create(
        &t.db,
        schedule_item_every_12_months(v.id, "Water pump replacement"),
    )
    .await
    .unwrap();

    let finding_id = common::seed_recall(&t.db, v.id, "24V110000").await;

    let planned = t
        .call(
            "plan_work",
            json!({
                "vehicle_id": v.id,
                "title": "Coolant pump recall fix",
                "research_finding_id": finding_id,
                "est_cost_cents": 0
            }),
        )
        .await;
    assert_eq!(planned["status"], "planned");

    t.call(
        "plan_work",
        json!({
            "vehicle_id": v.id,
            "title": "Water pump replacement",
            "schedule_item_id": overdue.id,
            "est_cost_cents": 65_000
        }),
    )
    .await;

    let list = t
        .call("list_planned_work", json!({ "vehicle_id": v.id }))
        .await;
    assert_eq!(list["items"].as_array().map(Vec::len), Some(2));
    assert!(
        list.get("visits").is_none(),
        "planning state no longer carries visits"
    );

    // The forecast counts the planned estimates once.
    let due = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    assert_eq!(due["budget"]["planned_work_cents"], 65_000);
    assert!(due["budget"].get("planned_visits_cents").is_none());
}

#[tokio::test]
async fn planning_tools_reject_wrong_vehicle_and_malformed_args() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Mine")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let foreign_item = schedule_svc::create(&t.db, schedule_item_every_12_months(v.id, "Oil"))
        .await
        .unwrap();

    // Another vehicle's schedule item reads as missing.
    let err = t
        .call_err(
            "plan_work",
            json!({
                "vehicle_id": other.id,
                "title": "Not my item",
                "schedule_item_id": foreign_item.id
            }),
        )
        .await;
    assert!(err.contains("not found"), "got: {err}");

    t.call_err("list_planned_work", json!({ "vehicle_id": 999 }))
        .await;

    // A missing required title points at the schema.
    let err = t.call_err("plan_work", json!({ "vehicle_id": v.id })).await;
    assert!(
        err.contains("title") && err.contains("input schema"),
        "must name the missing field and point at the schema; got: {err}"
    );
}

// A to-do item with a revisit-by reports its status, and a service that names
// it completes it.
#[tokio::test]
async fn revisit_by_work_reports_its_status_and_a_service_completes_it() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    t.call(
        "log_mileage",
        json!({ "vehicle_id": v.id, "mileage": 64_000 }),
    )
    .await;

    let planned = t
        .call(
            "plan_work",
            json!({
                "vehicle_id": v.id,
                "title": "Re-check the valve cover seep",
                "revisit_by_date": "2999-05-01",
                "revisit_by_miles": 200_000
            }),
        )
        .await;
    let item_id = planned["id"].as_i64().expect("item id");

    let list = t
        .call("list_planned_work", json!({ "vehicle_id": v.id }))
        .await;
    let item = &list["items"][0];
    assert_eq!(item["revisit_by_date"], "2999-05-01");
    assert_eq!(item["revisit_by_miles"], 200_000);
    assert_eq!(item["revisit_status"], "ok");

    let service = t
        .call_full(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-11-12",
                "work_item_ids": [item_id]
            }),
        )
        .await;
    assert_eq!(
        service["completed_work_items"],
        json!([{ "id": item_id, "title": "Re-check the valve cover seep" }])
    );
    let open = t
        .call("list_planned_work", json!({ "vehicle_id": v.id }))
        .await;
    assert_eq!(open["items"].as_array().map(Vec::len), Some(0));
    let all = t
        .call(
            "list_planned_work",
            json!({ "vehicle_id": v.id, "include_done": true }),
        )
        .await;
    assert_eq!(all["items"][0]["status"], "done");
}

#[tokio::test]
async fn update_and_delete_planned_work() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let item = t
        .call(
            "plan_work",
            json!({
                "vehicle_id": v.id,
                "title": "Replace pads",
                "est_cost_cents": 30_000,
                "notes": "front only"
            }),
        )
        .await;
    let wid = item["id"].clone();

    let updated = t
        .call(
            "update_planned_work",
            json!({
                "vehicle_id": v.id,
                "work_item_id": wid,
                "title": "Replace pads and rotors",
                "notes": null
            }),
        )
        .await;
    assert_eq!(updated["title"], "Replace pads and rotors");
    assert!(updated["notes"].is_null(), "null clears notes: {updated}");
    assert_eq!(updated["est_cost_cents"], 30_000, "absent keys stay put");

    let before = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    assert_eq!(before["planned_work"].as_array().map(Vec::len), Some(1));
    t.call(
        "update_planned_work",
        json!({ "vehicle_id": v.id, "work_item_id": wid, "status": "dropped" }),
    )
    .await;
    let after = t.call("whats_coming", json!({ "vehicle_id": v.id })).await;
    assert_eq!(
        after["planned_work"].as_array().map(Vec::len),
        Some(0),
        "dropped work leaves the forecast: {after}"
    );

    for tool in ["update_planned_work", "delete_planned_work"] {
        let wrong = t
            .call_err(tool, json!({ "vehicle_id": other.id, "work_item_id": wid }))
            .await;
        let missing = t
            .call_err(
                tool,
                json!({ "vehicle_id": other.id, "work_item_id": 99999 }),
            )
            .await;
        assert_eq!(
            wrong.replace(&wid.to_string(), "N"),
            missing.replace("99999", "N"),
            "{tool}: a wrong-vehicle id must read like a nonexistent one"
        );
    }

    t.call(
        "delete_planned_work",
        json!({ "vehicle_id": v.id, "work_item_id": wid }),
    )
    .await;
    let listed = t
        .call(
            "list_planned_work",
            json!({ "vehicle_id": v.id, "include_done": true }),
        )
        .await;
    assert_eq!(listed["items"], json!([]));
}

#[tokio::test]
async fn update_planned_work_reports_the_appointment_a_reopened_job_moves() {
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
        t.call(
            "update_planned_work",
            json!({ "vehicle_id": v.id, "work_item_id": job, "status": "done" }),
        )
        .await;
        t.call(
            "update_appointment",
            json!({ "vehicle_id": v.id, "appointment_id": appt, "status": status }),
        )
        .await;
        jobs.push((appt, job));
    }
    let [(closed, on_closed), (cancelled, on_cancelled)] = jobs.try_into().unwrap();
    let back_to_planned =
        |job| json!({ "vehicle_id": v.id, "work_item_id": job, "status": "planned" });

    let reopened = t
        .call("update_planned_work", back_to_planned(on_closed.clone()))
        .await;
    assert_eq!(reopened["reopened_appointment_id"], closed);
    assert_eq!(reopened["appointment_id"], closed);
    assert!(
        reopened.get("left_cancelled_appointment_id").is_none(),
        "{reopened}"
    );

    let left = t
        .call("update_planned_work", back_to_planned(on_cancelled.clone()))
        .await;
    assert_eq!(left["left_cancelled_appointment_id"], cancelled);
    assert!(left["appointment_id"].is_null(), "{left}");
    assert!(left.get("reopened_appointment_id").is_none(), "{left}");

    let edited = t
        .call(
            "update_planned_work",
            json!({ "vehicle_id": v.id, "work_item_id": on_closed, "title": "Rear brakes" }),
        )
        .await;
    assert!(edited.get("reopened_appointment_id").is_none(), "{edited}");
    assert!(
        edited.get("left_cancelled_appointment_id").is_none(),
        "{edited}"
    );
}

#[tokio::test]
async fn planning_tools_reject_unknown_arguments() {
    let t = connect().await;
    common::assert_unknown_field_rejected(
        &t,
        "plan_work",
        json!({ "vehicle_id": 1, "title": "Pads", "priority": "high" }),
        "priority",
    )
    .await;
}

#[tokio::test]
async fn a_quote_is_planned_work_with_its_source() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    t.call("add_shop", json!({ "name": "City VW" })).await;
    let service = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2020-06-01", "shop_name": "City VW" }),
        )
        .await;
    let quote = t
        .call(
            "plan_work",
            json!({
                "vehicle_id": v.id, "title": "Repair the driver's mirror", "est_cost_cents": 42_000,
                "quoted_by": "City VW", "quoted_on": "2020-06-01", "quote_service_id": service["id"]
            }),
        )
        .await;
    assert_eq!(quote["quoted_by"], "City VW", "got: {quote}");
    assert_eq!(quote["quoted_on"], "2020-06-01");
    assert_eq!(quote["quote_service_id"], service["id"]);

    let listed = t
        .call("list_planned_work", json!({ "vehicle_id": v.id }))
        .await;
    assert_eq!(listed["items"][0]["quoted_by"], "City VW", "got: {listed}");

    let cleared = t
        .call(
            "update_planned_work",
            json!({ "vehicle_id": v.id, "work_item_id": quote["id"], "quote_service_id": null }),
        )
        .await;
    assert!(cleared["quote_service_id"].is_null(), "got: {cleared}");

    let err = t
        .call_err(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Mirror", "quoted_on": "June 2020" }),
        )
        .await;
    assert!(err.contains("quoted_on"), "got: {err}");
}

#[tokio::test]
async fn update_planned_work_names_the_schedule_item_that_stopped_counting() {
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
            json!({ "vehicle_id": v.id, "title": "Flush", "schedule_item_id": item.id }),
        )
        .await["id"]
        .clone();
    let service = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-06-01", "work_item_ids": [job] }),
        )
        .await;

    let edited = t
        .call(
            "update_planned_work",
            json!({ "vehicle_id": v.id, "work_item_id": job, "title": "Flush fluid" }),
        )
        .await;
    assert!(
        edited.get("released_schedule_item_id").is_none(),
        "{edited}"
    );

    let back = t
        .call(
            "update_planned_work",
            json!({ "vehicle_id": v.id, "work_item_id": job, "status": "planned" }),
        )
        .await;
    assert_eq!(back["released_schedule_item_id"], item.id);
    assert_eq!(back["released_from_service_id"], service["id"]);
}

// Records a service that completes a new job, and logs an incident the job
// was not filed from. Returns the job id, the service id and the incident id.
async fn completed_job_and_an_incident(
    t: &common::TestClient,
    vehicle_id: i32,
) -> (serde_json::Value, serde_json::Value, serde_json::Value) {
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": vehicle_id, "title": "Fix leak" }),
        )
        .await["id"]
        .clone();
    let service = t
        .call(
            "record_service",
            json!({ "vehicle_id": vehicle_id, "service_date": "2026-06-01", "work_item_ids": [job] }),
        )
        .await["id"]
        .clone();
    let incident = t
        .call(
            "log_incident",
            json!({ "vehicle_id": vehicle_id, "occurred_at": common::today_text(), "title": "Leak" }),
        )
        .await["id"]
        .clone();
    (job, service, incident)
}

#[tokio::test]
async fn giving_a_completed_job_an_incident_resolves_it_and_deleting_the_job_keeps_that() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let (job, service, incident) = completed_job_and_an_incident(&t, v.id).await;

    t.call(
        "update_planned_work",
        json!({ "vehicle_id": v.id, "work_item_id": job, "incident_ids": [incident] }),
    )
    .await;
    let read = || {
        t.call(
            "get_incident",
            json!({ "vehicle_id": v.id, "incident_id": incident }),
        )
    };
    let linked = read().await;
    assert_eq!(linked["resolved"], true, "got: {linked}");
    assert_eq!(linked["resolved_by"][0]["id"], service);

    t.call(
        "delete_planned_work",
        json!({ "vehicle_id": v.id, "work_item_id": job }),
    )
    .await;
    let kept = read().await;
    assert_eq!(kept["resolved"], true, "got: {kept}");
    assert_eq!(kept["resolved_by"][0]["id"], service);
}

#[tokio::test]
async fn update_planned_work_names_the_incident_its_service_stopped_resolving() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let (job, service, incident) = completed_job_and_an_incident(&t, v.id).await;
    let linked = t
        .call(
            "update_planned_work",
            json!({ "vehicle_id": v.id, "work_item_id": job, "incident_ids": [incident] }),
        )
        .await;
    assert!(
        linked.get("released_incident_ids").is_none(),
        "got: {linked}"
    );

    let back = t
        .call(
            "update_planned_work",
            json!({ "vehicle_id": v.id, "work_item_id": job, "status": "planned" }),
        )
        .await;
    assert_eq!(back["released_incident_ids"], json!([incident]));
    assert_eq!(back["released_from_service_id"], service);
}

// The car's own warranty is long past its date and still under its mileage
// limit, so it has ended, and a component's coverage is still in force.
#[tokio::test]
async fn whats_coming_lists_every_warranty_with_its_reading() {
    let t = connect().await;
    let car = t
        .call(
            "add_vehicle",
            json!({ "name": "Old", "purchase_mileage": 50_000 }),
        )
        .await["id"]
        .clone();
    let bare = common::add_vehicle(&t, "Bare").await;
    for (covers, expires_on) in [("Vehicle", "2016-01-01"), ("Turbocharger", "2099-01-01")] {
        t.call(
            "add_warranty",
            json!({
                "vehicle_id": car,
                "covers": covers,
                "expires_on": expires_on,
                "expires_miles": 60_000
            }),
        )
        .await;
    }

    let coming = t.call("whats_coming", json!({ "vehicle_id": car })).await;
    assert!(coming.get("warranty").is_none(), "{coming}");
    let listed = coming["warranties"].as_array().unwrap();
    assert_eq!(listed.len(), 2, "{coming}");
    let turbo = &listed[0];
    assert_eq!(turbo["covers"], "Turbocharger", "{coming}");
    assert_eq!(turbo["warranty"]["in_force"], true, "{turbo}");
    assert_eq!(turbo["warranty"]["miles_left"], 10_000);
    assert!(
        turbo["warranty"].get("possibly_covered").is_none(),
        "{turbo}"
    );
    let own = &listed[1];
    assert_eq!(own["covers"], "Vehicle");
    let w = &own["warranty"];
    assert_eq!(w["in_force"], false, "{w}");
    assert_eq!(w["judged_at_miles"], coming["estimated_mileage"], "{w}");
    assert_eq!(w["date_passed"], true);
    assert_eq!(w["days_left"], 0);
    assert_eq!(w["mileage_passed"], false);
    assert_eq!(w["miles_left"], 10_000);

    let due = t.call("whats_coming", json!({ "vehicle_id": bare })).await;
    assert_eq!(due["warranties"], json!([]), "{due}");
}

// A job lists every incident it addresses, `update_planned_work` replaces
// the list (null leaves it, `[]` clears it), and an incident of another
// vehicle is refused exactly as a missing one is.
#[tokio::test]
async fn a_job_lists_its_incidents_and_an_update_replaces_them() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let log = async |vehicle_id: i32, title: &str| {
        t.call(
            "log_incident",
            json!({ "vehicle_id": vehicle_id, "occurred_at": common::today_text(), "title": title }),
        )
        .await["id"]
            .clone()
    };
    let (rattle, pull) = (log(v.id, "Rattle").await, log(v.id, "Pull").await);
    let theirs = log(other.id, "Their rattle").await;

    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Diagnose", "incident_ids": [pull, rattle] }),
        )
        .await;
    assert_eq!(job["incident_ids"], json!([rattle, pull]), "got: {job}");
    assert!(job.get("incident_id").is_none(), "got: {job}");
    let listed = t
        .call("list_planned_work", json!({ "vehicle_id": v.id }))
        .await;
    assert_eq!(listed["items"][0]["incident_ids"], json!([rattle, pull]));

    let update = async |ids: serde_json::Value| {
        t.call(
            "update_planned_work",
            json!({ "vehicle_id": v.id, "work_item_id": job["id"], "incident_ids": ids }),
        )
        .await["incident_ids"]
            .clone()
    };
    assert_eq!(update(json!([pull])).await, json!([pull]));
    assert_eq!(update(json!(null)).await, json!([pull]));
    assert_eq!(update(json!([])).await, json!([]));

    let refusal = async |id: &serde_json::Value| {
        t.call_err(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Diagnose", "incident_ids": [rattle, id] }),
        )
        .await
    };
    let wrong = refusal(&theirs).await;
    let missing = refusal(&json!(99_999)).await;
    assert_eq!(
        wrong.replace(&theirs.to_string(), "N"),
        missing.replace("99999", "N")
    );
    let jobs = t
        .call("list_planned_work", json!({ "vehicle_id": v.id }))
        .await;
    assert_eq!(jobs["items"].as_array().unwrap().len(), 1, "got: {jobs}");
}

// The text of the day `n` days after today on the server's clock.
fn days_ahead(n: u32) -> String {
    let mut day = glovebox_shared::dates::parse_date("day", &common::today_text()).unwrap();
    for _ in 0..n {
        day = day.succ_opt().unwrap();
    }
    day.to_string()
}

#[tokio::test]
async fn whats_coming_forecasts_over_the_horizon_it_is_given() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    for (title, cents, day) in [
        ("No date", 8_000, None),
        ("Fifty days", 1_000, Some(days_ahead(50))),
        ("Two hundred days", 2_000, Some(days_ahead(200))),
    ] {
        t.call(
            "plan_work",
            json!({
                "vehicle_id": v.id, "title": title, "est_cost_cents": cents,
                "revisit_by_date": day
            }),
        )
        .await;
    }
    let budget = |months: Option<u32>| {
        let t = &t;
        async move {
            let args = months.map_or(
                json!({ "vehicle_id": v.id }),
                |m| json!({ "vehicle_id": v.id, "horizon_months": m }),
            );
            t.call("whats_coming", args).await["budget"].clone()
        }
    };
    let titles = |b: &serde_json::Value| -> Vec<String> {
        b["planned_after_horizon"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["title"].as_str().unwrap().to_owned())
            .collect()
    };

    let one = budget(Some(1)).await;
    assert_eq!(one["horizon_months"], 1);
    assert_eq!(one["total_cents"], 8_000);
    assert_eq!(titles(&one), ["Fifty days", "Two hundred days"]);
    assert_eq!(one["planned_after_horizon"][0]["day"], days_ahead(50));
    assert_eq!(one["planned_after_horizon"][0]["est_cost_cents"], 1_000);

    let four = budget(Some(4)).await;
    assert_eq!(four["total_cents"], 9_000);
    assert_eq!(titles(&four), ["Two hundred days"]);

    for months in [Some(12), None] {
        let year = budget(months).await;
        assert_eq!(year["horizon_months"], 12);
        assert_eq!(year["total_cents"], 11_000);
        assert_eq!(year["planned_after_horizon"], json!([]));
    }
}

#[tokio::test]
async fn whats_coming_refuses_a_horizon_outside_one_to_sixty_months() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    for months in [0, 61] {
        let err = t
            .call_err(
                "whats_coming",
                json!({ "vehicle_id": v.id, "horizon_months": months }),
            )
            .await;
        assert!(err.contains("horizon_months"), "{err}");
    }
    common::assert_unknown_field_rejected(
        &t,
        "whats_coming",
        json!({ "vehicle_id": v.id, "months": 4 }),
        "months",
    )
    .await;
}
