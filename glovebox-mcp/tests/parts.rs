mod common;

use common::{connect, new_vehicle};
use glovebox_shared::services::vehicle;
use serde_json::json;

#[tokio::test]
async fn record_part_round_trips_and_rejects_a_missing_vehicle() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();

    // The tool result payload is the created part record itself.
    let part = t
        .call(
            "record_part",
            json!({
                "vehicle_id": v.id,
                "name": "Sachs SRE clutch kit",
                "cost_cents": 89_900,
                "location": "Front brakes",
                "seller": "FCP Euro"
            }),
        )
        .await;
    assert_eq!(part["name"], "Sachs SRE clutch kit");
    assert_eq!(part["location"], "Front brakes");
    assert!(
        part["id"].is_i64(),
        "created part must carry an id; got: {part}"
    );
    assert_eq!(
        part["status"], "purchased",
        "status must default to purchased"
    );

    t.call_err(
        "record_part",
        json!({ "vehicle_id": 999, "name": "Oil filter" }),
    )
    .await;
}

#[tokio::test]
async fn list_correct_and_delete_a_part() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();
    let part = t
        .call(
            "record_part",
            json!({
                "vehicle_id": v.id,
                "name": "Clutch kit",
                "cost_cents": 89_900,
                "seller": "FCP Euro"
            }),
        )
        .await;
    let pid = part["id"].clone();

    let listed = t.call("list_parts", json!({ "vehicle_id": v.id })).await;
    assert_eq!(listed.as_array().map(Vec::len), Some(1));
    let installed_only = t
        .call(
            "list_parts",
            json!({ "vehicle_id": v.id, "status": "installed" }),
        )
        .await;
    assert_eq!(installed_only, json!([]));

    let corrected = t
        .call(
            "correct_part",
            json!({
                "vehicle_id": v.id,
                "part_id": pid,
                "cost_cents": 79_900,
                "seller": null
            }),
        )
        .await;
    assert_eq!(corrected["cost_cents"], 79_900);
    assert!(
        corrected["seller"].is_null(),
        "null clears seller: {corrected}"
    );
    assert_eq!(corrected["name"], "Clutch kit", "absent keys stay put");

    for tool in ["correct_part", "delete_part"] {
        let wrong = t
            .call_err(tool, json!({ "vehicle_id": other.id, "part_id": pid }))
            .await;
        let missing = t
            .call_err(tool, json!({ "vehicle_id": other.id, "part_id": 99999 }))
            .await;
        assert_eq!(
            wrong.replace(&pid.to_string(), "N"),
            missing.replace("99999", "N"),
            "{tool}: a wrong-vehicle id must read like a nonexistent one"
        );
    }

    t.call("delete_part", json!({ "vehicle_id": v.id, "part_id": pid }))
        .await;
    let after = t.call("list_parts", json!({ "vehicle_id": v.id })).await;
    assert_eq!(after, json!([]));
}

#[tokio::test]
async fn correcting_an_installed_part_to_purchased_clears_its_install_details() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let service = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-11-01", "mileage": 40_000 }),
        )
        .await;
    let part = t
        .call(
            "record_part",
            json!({
                "vehicle_id": v.id,
                "name": "Brake pads",
                "status": "installed",
                "installed_service_id": service["id"],
                "installed_date": "2026-11-01",
                "installed_odometer": 40_000
            }),
        )
        .await;
    assert_eq!(part["installed_service_id"], service["id"], "{part}");

    let corrected = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": part["id"], "status": "purchased" }),
        )
        .await;
    assert_eq!(corrected["status"], "purchased");
    for field in [
        "installed_service_id",
        "installed_date",
        "installed_odometer",
    ] {
        assert!(
            corrected[field].is_null(),
            "{field} is cleared: {corrected}"
        );
    }
}

#[tokio::test]
async fn parts_tools_reject_unknown_arguments() {
    let t = connect().await;
    common::assert_unknown_field_rejected(
        &t,
        "record_part",
        json!({ "vehicle_id": 1, "name": "Pads", "brand": "x" }),
        "brand",
    )
    .await;
    common::assert_unknown_field_rejected(
        &t,
        "record_part",
        json!({ "vehicle_id": 1, "name": "Kit", "contents": [{ "name": "Filter", "sku": "x" }] }),
        "sku",
    )
    .await;
    // `correct_part` adds and removes items by id; a whole list is not an
    // argument it takes.
    common::assert_unknown_field_rejected(
        &t,
        "correct_part",
        json!({ "vehicle_id": 1, "part_id": 1, "contents": [{ "name": "Filter" }] }),
        "contents",
    )
    .await;
}

#[tokio::test]
async fn a_kits_contents_are_recorded_listed_added_to_and_removed_by_id() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let kit = t
        .call(
            "record_part",
            json!({
                "vehicle_id": v.id,
                "name": "Oil change kit",
                "part_number": "06K115562LM",
                "contents": [
                    { "name": "Oil filter", "manufacturer": "Mann", "part_number": "HU 7020 z" },
                    { "name": "Engine oil, 1 L", "quantity": 5 }
                ]
            }),
        )
        .await;
    let names = |part: &serde_json::Value| -> Vec<String> {
        part["contents"]
            .as_array()
            .unwrap_or_else(|| panic!("no contents in {part}"))
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&kit), ["Oil filter", "Engine oil, 1 L"]);
    assert_eq!(kit["contents"][1]["quantity"], 5);

    let listed = t
        .call(
            "list_parts",
            json!({ "vehicle_id": v.id, "detail": "full" }),
        )
        .await;
    assert_eq!(names(&listed[0]), ["Oil filter", "Engine oil, 1 L"]);

    let untouched = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": kit["id"], "seller": "FCP Euro" }),
        )
        .await;
    assert_eq!(names(&untouched), ["Oil filter", "Engine oil, 1 L"]);

    let ids = |part: &serde_json::Value| -> Vec<i64> {
        part["contents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_i64().unwrap())
            .collect()
    };
    let filter = ids(&untouched)[0];
    let edited = t
        .call(
            "correct_part",
            json!({
                "vehicle_id": v.id,
                "part_id": kit["id"],
                "add_contents": [{ "name": "Drain plug" }],
                "remove_contents": [filter]
            }),
        )
        .await;
    assert_eq!(names(&edited), ["Engine oil, 1 L", "Drain plug"]);

    // An item copied from a reply, id and all, is added as a new item.
    let copied = edited["contents"][1].clone();
    let readded = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": kit["id"], "add_contents": [copied] }),
        )
        .await;
    assert_eq!(
        names(&readded),
        ["Engine oil, 1 L", "Drain plug", "Drain plug"]
    );
    assert_ne!(readded["contents"][2]["id"], edited["contents"][1]["id"]);
    let edited = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": kit["id"], "remove_contents": [readded["contents"][2]["id"]] }),
        )
        .await;

    let refused = t
        .call_err(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": kit["id"], "add_contents": [{ "name": " " }] }),
        )
        .await;
    assert_eq!(refused, "add_contents: item 1 needs a name");
    let gone = t
        .call_err(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": kit["id"], "remove_contents": [filter] }),
        )
        .await;
    assert_eq!(gone, format!("Kit item {filter} not found"));

    let emptied = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": kit["id"], "remove_contents": ids(&edited) }),
        )
        .await;
    assert_eq!(emptied["contents"], json!([]));
}

#[tokio::test]
async fn a_status_takes_only_the_details_it_has() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();

    // Install details on a part that stays purchased are refused, on a new
    // part and on a stored one.
    let err = t
        .call_err(
            "record_part",
            json!({ "vehicle_id": v.id, "name": "Pads", "installed_date": "2026-11-01" }),
        )
        .await;
    assert!(
        err.contains("A purchased part takes no install details"),
        "{err}"
    );
    let part = t
        .call("record_part", json!({ "vehicle_id": v.id, "name": "Pads" }))
        .await;
    let pid = part["id"].clone();
    let err = t
        .call_err(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": pid, "installed_odometer": 40_000 }),
        )
        .await;
    assert!(
        err.contains("is purchased, so it takes no install or replacement details"),
        "{err}"
    );

    // An installed part takes replacement details only as replaced.
    t.call(
        "correct_part",
        json!({ "vehicle_id": v.id, "part_id": pid, "status": "installed",
                "installed_odometer": 40_000 }),
    )
    .await;
    let err = t
        .call_err(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": pid, "replaced_date": "2026-11-10" }),
        )
        .await;
    assert!(
        err.contains("is installed, so it takes no replacement details"),
        "{err}"
    );
    let replaced = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": pid, "status": "replaced",
                    "replaced_date": "2026-11-10" }),
        )
        .await;
    assert_eq!(replaced["replaced_date"], "2026-11-10", "{replaced}");
    assert_eq!(replaced["installed_odometer"], 40_000, "{replaced}");

    // Setting it back to installed clears the replacement in the same call.
    let err = t
        .call_err(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": pid, "status": "installed" }),
        )
        .await;
    assert!(
        err.contains("clear its replacement date and odometer"),
        "{err}"
    );
    let back = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": pid, "status": "installed",
                    "replaced_date": null }),
        )
        .await;
    assert_eq!(back["status"], "installed", "{back}");
    assert!(back["replaced_date"].is_null(), "{back}");
}

#[tokio::test]
async fn a_part_is_never_received_before_it_was_bought() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let part = t
        .call(
            "record_part",
            json!({ "vehicle_id": v.id, "name": "Pads", "purchase_date": "2026-11-05" }),
        )
        .await;
    let err = t
        .call_err(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": part["id"], "received_on": "2026-11-04" }),
        )
        .await;
    assert!(
        err.contains("received_on: is before the purchase date 2026-11-05"),
        "{err}"
    );
}

#[tokio::test]
async fn list_parts_reads_each_warranty_and_filters_on_it() {
    let t = connect().await;
    let v = t
        .call(
            "add_vehicle",
            json!({ "name": "Daily", "purchase_mileage": 50_000 }),
        )
        .await["id"]
        .clone();
    for (name, on, miles) in [
        ("Battery", Some("2099-01-01"), Some(60_000)),
        ("Wheel bearing", Some("2099-01-01"), Some(40_000)),
        ("Alternator", Some("2020-01-01"), Some(60_000)),
        ("Wipers", None, None),
    ] {
        t.call(
            "record_part",
            json!({
                "vehicle_id": v,
                "name": name,
                "warranty_expires_on": on,
                "warranty_expires_miles": miles
            }),
        )
        .await;
    }
    let names = |listed: &serde_json::Value| -> Vec<String> {
        let mut names: Vec<String> = listed
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    };

    let all = t.call("list_parts", json!({ "vehicle_id": v })).await;
    assert_eq!(all.as_array().map(Vec::len), Some(4));
    let by_name = |name: &str| {
        all.as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap()
            .clone()
    };
    let battery = by_name("Battery");
    assert_eq!(battery["warranty"]["in_force"], true);
    assert_eq!(battery["warranty"]["miles_left"], 10_000);
    assert_eq!(battery["warranty"]["date_passed"], false);
    assert!(battery["warranty"]["judged_at_miles"].is_i64(), "{battery}");
    // A warranty ends at the first bound passed, here the mileage.
    let bearing = by_name("Wheel bearing");
    assert_eq!(bearing["warranty"]["in_force"], false);
    assert_eq!(bearing["warranty"]["mileage_passed"], true);
    assert_eq!(bearing["warranty"]["date_passed"], false);
    let alternator = by_name("Alternator");
    assert_eq!(alternator["warranty"]["in_force"], false);
    assert_eq!(alternator["warranty"]["days_left"], 0);
    assert!(by_name("Wipers").get("warranty").is_none());

    let covered = t
        .call(
            "list_parts",
            json!({ "vehicle_id": v, "under_warranty": true }),
        )
        .await;
    assert_eq!(names(&covered), ["Battery"]);
    let rest = t
        .call(
            "list_parts",
            json!({ "vehicle_id": v, "under_warranty": false }),
        )
        .await;
    assert_eq!(names(&rest), ["Alternator", "Wheel bearing", "Wipers"]);

    // A part reply outside the list carries no warranty reading.
    let recorded = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v, "part_id": battery["id"], "notes": "AGM" }),
        )
        .await;
    assert!(recorded.get("warranty").is_none(), "{recorded}");

    common::assert_unknown_field_rejected(
        &t,
        "list_parts",
        json!({ "vehicle_id": v, "in_warranty": true }),
        "in_warranty",
    )
    .await;
}

#[tokio::test]
async fn list_parts_limit_keeps_the_most_recently_recorded() {
    let t = connect().await;
    let v = common::add_vehicle(&t, "Daily").await;
    for name in ["First", "Second", "Third"] {
        t.call("record_part", json!({ "vehicle_id": v, "name": name }))
            .await;
    }
    let listed = t
        .call("list_parts", json!({ "vehicle_id": v, "limit": 2 }))
        .await;
    let names: Vec<&str> = listed
        .as_array()
        .expect("list_parts answers with a bare array")
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Third", "Second"]);
}

#[tokio::test]
async fn record_and_correct_part_list_the_parts_on_the_same_order() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let other = vehicle::create(&t.db, new_vehicle("Other")).await.unwrap();

    let first = t
        .call(
            "record_part",
            json!({ "vehicle_id": v.id, "name": "Front rotors", "order_ref": "ORD-2001" }),
        )
        .await;
    assert!(first.get("same_order_parts").is_none(), "got: {first}");

    let second = t
        .call(
            "record_part",
            json!({ "vehicle_id": other.id, "name": "Rear rotors", "order_ref": " ord-2001" }),
        )
        .await;
    let listed = &second["same_order_parts"];
    assert_eq!(listed.as_array().unwrap().len(), 1, "got: {second}");
    assert_eq!(listed[0]["part_id"], first["id"]);
    assert_eq!(listed[0]["vehicle_id"], v.id);
    assert_eq!(listed[0]["name"], "Front rotors");
    assert_eq!(listed[0]["status"], "purchased");

    let unrelated = t
        .call(
            "record_part",
            json!({ "vehicle_id": v.id, "name": "Wipers", "order_ref": "ORD-3" }),
        )
        .await;
    assert!(unrelated.get("same_order_parts").is_none());

    let renamed = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": unrelated["id"], "name": "Wiper blades" }),
        )
        .await;
    assert!(renamed.get("same_order_parts").is_none(), "got: {renamed}");
    let moved = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v.id, "part_id": unrelated["id"], "order_ref": "ORD-2001" }),
        )
        .await;
    let ids: Vec<_> = moved["same_order_parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["part_id"].clone())
        .collect();
    assert_eq!(ids, [first["id"].clone(), second["id"].clone()]);

    // The list read carries no such key.
    let listed = t.call("list_parts", json!({ "vehicle_id": v.id })).await;
    assert!(listed[0].get("same_order_parts").is_none(), "got: {listed}");
}

// A list answers one small row per part, and `detail: "full"` answers the
// whole part.
#[tokio::test]
async fn list_parts_answers_a_short_row_unless_full_detail_is_asked_for() {
    let t = connect().await;
    let v = common::add_vehicle(&t, "Daily").await;
    t.call(
        "record_part",
        json!({
            "vehicle_id": v, "name": "Oil change kit", "part_number": "06K115562",
            "purchase_date": "2026-10-01", "order_ref": "ORD-5", "notes": "Torque to 25 Nm",
            "retailer_url": "https://example.com/kit",
            "contents": [{ "name": "Oil filter", "part_number": "HU 7020 z" }]
        }),
    )
    .await;
    t.call("record_part", json!({ "vehicle_id": v, "name": "Wipers" }))
        .await;

    let short = t.call("list_parts", json!({ "vehicle_id": v })).await;
    let wipers = short[0].as_object().unwrap();
    assert_eq!(wipers.len(), 3, "a key with no value is left out: {short}");
    assert_eq!(short[0]["name"], "Wipers");
    assert_eq!(short[0]["status"], "purchased");
    assert!(short[0]["id"].is_i64());
    let kit = short[1].as_object().unwrap();
    let mut keys: Vec<&str> = kit.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "id",
            "name",
            "order_ref",
            "part_number",
            "status",
            "status_on"
        ]
    );
    assert_eq!(short[1]["status_on"], "2026-10-01");

    let full = t
        .call("list_parts", json!({ "vehicle_id": v, "detail": "full" }))
        .await;
    assert_eq!(full[1]["notes"], "Torque to 25 Nm");
    assert_eq!(full[1]["contents"][0]["name"], "Oil filter");
    assert_eq!(full[1]["retailer_url"], "https://example.com/kit");

    t.call_err(
        "list_parts",
        json!({ "vehicle_id": v, "detail": "everything" }),
    )
    .await;
}

#[tokio::test]
async fn list_parts_filters_by_order_and_by_installing_service() {
    let t = connect().await;
    let v = common::add_vehicle(&t, "Daily").await;
    let service = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v, "service_date": "2026-11-01",
                "parts": [{ "name": "Brake pads" }]
            }),
        )
        .await;
    let bought = t
        .call(
            "record_part",
            json!({ "vehicle_id": v, "name": "Rotors", "order_ref": "ORD-77" }),
        )
        .await;
    t.call("record_part", json!({ "vehicle_id": v, "name": "Wipers" }))
        .await;

    let by_order = t
        .call(
            "list_parts",
            json!({ "vehicle_id": v, "order_ref": " ord-77 " }),
        )
        .await;
    assert_eq!(
        by_order.as_array().map(Vec::len),
        Some(1),
        "got: {by_order}"
    );
    assert_eq!(by_order[0]["id"], bought["id"]);

    let by_service = t
        .call(
            "list_parts",
            json!({ "vehicle_id": v, "installed_service_id": service["id"] }),
        )
        .await;
    assert_eq!(
        by_service.as_array().map(Vec::len),
        Some(1),
        "got: {by_service}"
    );
    assert_eq!(by_service[0]["name"], "Brake pads");
    assert_eq!(by_service[0]["status"], "installed");
    assert_eq!(by_service[0]["status_on"], "2026-11-01");

    let padded = t
        .call(
            "record_part",
            json!({ "vehicle_id": v, "name": "Hub", "order_ref": "\tORD-78\n" }),
        )
        .await;
    let by_padded = t
        .call(
            "list_parts",
            json!({ "vehicle_id": v, "order_ref": "ord-78" }),
        )
        .await;
    assert_eq!(by_padded[0]["id"], padded["id"], "got: {by_padded}");

    let none = t
        .call(
            "list_parts",
            json!({ "vehicle_id": v, "installed_service_id": 9_999 }),
        )
        .await;
    assert_eq!(none, json!([]));
}

// A car with 116 parts, named and numbered the way an import records them,
// fits in one reply.
#[tokio::test]
async fn list_parts_for_a_car_with_116_parts_stays_under_the_reply_limit() {
    let t = connect().await;
    let v = common::add_vehicle(&t, "Daily").await;
    for n in 0..116 {
        t.call(
            "record_part",
            json!({
                "vehicle_id": v,
                "name": format!("Front brake pad set, ceramic, style {n}"),
                "manufacturer": "Example Brakes",
                "part_number": format!("1K0698151{n:03}"),
                "seller": "Example Parts Warehouse",
                "purchase_date": "2025-06-14",
                "cost_cents": 8_999,
                "order_ref": format!("EX-2025-{:06}", 480_000 + n),
                "notes": "Bought with the rotors on the same order; the seller's SKU is \
                          EBP-1K0698151-CER, packed with a tube of grease and new clips.",
                "retailer_url": "https://example.com/parts/front-brake-pad-set"
            }),
        )
        .await;
    }
    let reply = t.call_text("list_parts", json!({ "vehicle_id": v })).await;
    assert!(
        reply.len() < 25_000,
        "the short list of 116 parts is {} characters",
        reply.len()
    );
}

#[tokio::test]
async fn a_part_records_how_its_install_is_known_and_the_keys_follow_the_value() {
    let t = connect().await;
    let v = common::add_vehicle(&t, "Daily").await;

    let part = t
        .call(
            "record_part",
            json!({
                "vehicle_id": v, "name": "Pads", "status": "installed",
                "install_basis": "invoice_mentions_customer_parts"
            }),
        )
        .await;
    assert_eq!(part["install_basis"], "invoice_mentions_customer_parts");
    assert!(part.get("install_verified_on").is_none(), "got: {part}");
    let pid = part["id"].clone();

    // The short row leaves the keys out and the full row carries them.
    let short = t.call("list_parts", json!({ "vehicle_id": v })).await;
    assert!(short[0].get("install_basis").is_none(), "got: {short}");
    let full = t
        .call("list_parts", json!({ "vehicle_id": v, "detail": "full" }))
        .await;
    assert_eq!(full[0]["install_basis"], "invoice_mentions_customer_parts");
    t.call("record_part", json!({ "vehicle_id": v, "name": "Wipers" }))
        .await;
    let filtered = t
        .call(
            "list_parts",
            json!({ "vehicle_id": v, "install_basis": "invoice_mentions_customer_parts" }),
        )
        .await;
    assert_eq!(filtered.as_array().map(Vec::len), Some(1));
    assert_eq!(filtered[0]["name"], "Pads");

    // The owner looked, with no day, then on a day.
    let looked = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v, "part_id": pid, "install_basis": "owner_verified" }),
        )
        .await;
    assert_eq!(looked["install_basis"], "owner_verified");
    assert!(looked.get("install_verified_on").is_none(), "got: {looked}");
    let dated = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v, "part_id": pid, "install_verified_on": "2026-12-01" }),
        )
        .await;
    assert_eq!(dated["install_verified_on"], "2026-12-01");
    // An omitted key leaves both alone.
    let untouched = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v, "part_id": pid, "notes": "Checked" }),
        )
        .await;
    assert_eq!(untouched["install_basis"], "owner_verified");
    assert_eq!(untouched["install_verified_on"], "2026-12-01");
    // Null clears the basis and its day.
    let cleared = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v, "part_id": pid, "install_basis": null }),
        )
        .await;
    assert!(cleared.get("install_basis").is_none(), "got: {cleared}");
    assert!(
        cleared.get("install_verified_on").is_none(),
        "got: {cleared}"
    );
}

#[tokio::test]
async fn a_basis_the_part_cannot_hold_is_refused() {
    let t = connect().await;
    let v = common::add_vehicle(&t, "Daily").await;
    let bought = t
        .call("record_part", json!({ "vehicle_id": v, "name": "Wipers" }))
        .await;
    let err = t
        .call_err(
            "correct_part",
            json!({
                "vehicle_id": v, "part_id": bought["id"], "install_basis": "owner_verified"
            }),
        )
        .await;
    assert!(err.contains("install_basis"), "got: {err}");
    let err = t
        .call_err(
            "record_part",
            json!({ "vehicle_id": v, "name": "Pads", "install_basis": "invoice_lists_part" }),
        )
        .await;
    assert!(err.contains("install_basis"), "got: {err}");

    let fitted = t
        .call(
            "record_part",
            json!({
                "vehicle_id": v, "name": "Pads", "status": "installed",
                "install_basis": "invoice_lists_part"
            }),
        )
        .await;
    let err = t
        .call_err(
            "correct_part",
            json!({
                "vehicle_id": v, "part_id": fitted["id"], "install_verified_on": "2026-12-01"
            }),
        )
        .await;
    assert!(err.contains("install_verified_on"), "got: {err}");
    let err = t
        .call_err(
            "correct_part",
            json!({
                "vehicle_id": v, "part_id": fitted["id"], "install_basis": "owner_verified",
                "install_verified_on": "2999-01-01"
            }),
        )
        .await;
    assert!(err.contains("must not be after today"), "got: {err}");
    t.call_err(
        "correct_part",
        json!({ "vehicle_id": v, "part_id": fitted["id"], "install_basis": "guess" }),
    )
    .await;

    // A part set back to purchased loses its basis.
    let back = t
        .call(
            "correct_part",
            json!({ "vehicle_id": v, "part_id": fitted["id"], "status": "purchased" }),
        )
        .await;
    assert!(back.get("install_basis").is_none(), "got: {back}");
}

#[tokio::test]
async fn the_basis_arguments_reject_unknown_names() {
    let t = connect().await;
    common::assert_unknown_field_rejected(
        &t,
        "record_part",
        json!({ "vehicle_id": 1, "name": "Pads", "install_basis_note": "x" }),
        "install_basis_note",
    )
    .await;
    common::assert_unknown_field_rejected(
        &t,
        "list_parts",
        json!({ "vehicle_id": 1, "basis": "owner_verified" }),
        "basis",
    )
    .await;
}
