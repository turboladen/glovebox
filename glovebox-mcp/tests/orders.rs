mod common;

use common::{TestClient, add_vehicle, assert_unknown_field_rejected, connect, id};
use serde_json::{Value, json};

async fn record_part(t: &TestClient, vid: i64, name: &str, order_ref: Option<&str>) -> i64 {
    id(&t
        .call(
            "record_part",
            json!({ "vehicle_id": vid, "name": name, "cost_cents": 4_500, "order_ref": order_ref }),
        )
        .await)
}

async fn order_ref(t: &TestClient, vid: i64, part_id: i64) -> Value {
    let parts = t.call("list_parts", json!({ "vehicle_id": vid })).await;
    parts
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == part_id)
        .unwrap_or_else(|| panic!("part {part_id} in {parts}"))
        .get("order_ref")
        .cloned()
        .unwrap_or(Value::Null)
}

// The reply with the stamps taken out, so the rest can be compared whole.
fn unstamped(mut read: Value) -> Value {
    let object = read.as_object_mut().unwrap();
    for stamp in ["created_at", "updated_at"] {
        assert!(object.remove(stamp).is_some(), "{stamp} in {read}");
    }
    read
}

#[tokio::test]
async fn record_order_answers_the_order_as_get_order_reads_it() {
    let t = connect().await;
    let golf = add_vehicle(&t, "Golf").await;
    let wagon = add_vehicle(&t, "Wagon").await;
    let pads = record_part(&t, golf, "Front pads", None).await;
    let recorded = t
        .call(
            "record_order",
            json!({
                "seller": "Demo Parts Co", "order_number": "A-1001",
                "ordered_on": "2026-12-01", "subtotal_cents": 10_000, "tax_cents": 800,
                "shipping_cents": 500, "total_cents": 11_300, "notes": "Two cars",
                "lines": [
                    { "name": "Front pads", "part_number": "P-1", "quantity": 2,
                      "unit_price_cents": 4_000, "part_id": pads },
                    { "name": "Wiper blades", "unit_price_cents": 1_500, "vehicle_id": wagon },
                    { "name": "Bulb" },
                ],
            }),
        )
        .await;
    let oid = id(&recorded);
    let read = t.call("get_order", json!({ "order_id": oid })).await;
    assert_eq!(read, recorded);
    let lines = read["lines"].as_array().unwrap();
    let (l1, l2, l3) = (&lines[0]["id"], &lines[1]["id"], &lines[2]["id"]);
    assert_eq!(
        unstamped(read.clone()),
        json!({
            "id": oid, "seller": "Demo Parts Co", "order_number": "A-1001",
            "ordered_on": "2026-12-01", "subtotal_cents": 10_000, "tax_cents": 800,
            "shipping_cents": 500, "total_cents": 11_300, "notes": "Two cars",
            "lines": [
                { "id": l1, "name": "Front pads", "part_number": "P-1", "quantity": 2,
                  "unit_price_cents": 4_000, "line_total_cents": 8_000, "vehicle_id": golf,
                  "vehicle_name": "Golf", "part_id": pads },
                { "id": l2, "name": "Wiper blades", "part_number": null, "quantity": 1,
                  "unit_price_cents": 1_500, "line_total_cents": 1_500, "vehicle_id": wagon,
                  "vehicle_name": "Wagon", "part_id": null },
                { "id": l3, "name": "Bulb", "part_number": null, "quantity": 1,
                  "unit_price_cents": null, "line_total_cents": null, "vehicle_id": null,
                  "vehicle_name": null, "part_id": null },
            ],
            "lines_total_cents": 9_500,
            "note": "The subtotal is 10000 cents and the priced lines add up to 9500 cents, a \
                     difference of 500 cents. One line has no price.",
        })
    );
    assert_eq!(order_ref(&t, golf, pads).await, "A-1001");

    let rows = t.call("list_orders", json!({})).await;
    assert_eq!(
        rows,
        json!([{
            "id": oid, "seller": "Demo Parts Co", "order_number": "A-1001",
            "ordered_on": "2026-12-01", "total_cents": 11_300, "line_count": 3,
            "waiting_line_count": 1, "linked_line_count": 1,
        }])
    );
}

#[tokio::test]
async fn a_line_takes_its_parts_car_and_refuses_another() {
    let t = connect().await;
    let golf = add_vehicle(&t, "Golf").await;
    let wagon = add_vehicle(&t, "Wagon").await;
    let pads = record_part(&t, golf, "Pads", None).await;

    let err = t
        .call_err(
            "record_order",
            json!({ "seller": "Demo Parts Co", "order_number": "A-1001",
                    "lines": [{ "name": "Bulb" },
                              { "name": "Pads", "vehicle_id": wagon, "part_id": pads }] }),
        )
        .await;
    assert!(err.starts_with("part_id: "), "{err}");
    let err = t
        .call_err(
            "record_order",
            json!({ "seller": "Demo Parts Co", "lines": [{ "name": "Pads", "part_id": 999 }] }),
        )
        .await;
    assert_eq!(err, "Part 999 not found");
    assert_eq!(t.call("list_orders", json!({})).await, json!([]));

    let first = t
        .call(
            "record_order",
            json!({ "seller": "Demo Parts Co", "order_number": "A-1001",
                    "lines": [{ "name": "Pads" }] }),
        )
        .await;
    let (oid, lid) = (id(&first), first["lines"][0]["id"].clone());
    let read = t
        .call(
            "update_order_line",
            json!({ "order_id": oid, "order_line_id": lid, "part_id": pads }),
        )
        .await;
    assert_eq!(read["lines"][0]["vehicle_id"], golf);
    let err = t
        .call_err(
            "update_order_line",
            json!({ "order_id": oid, "order_line_id": lid, "vehicle_id": wagon }),
        )
        .await;
    assert!(err.starts_with("vehicle_id: "), "{err}");

    let second = t
        .call(
            "record_order",
            json!({ "seller": "Demo Parts Co", "order_number": "B-2002",
                    "lines": [{ "name": "Pads" }] }),
        )
        .await;
    let err = t
        .call_err(
            "update_order_line",
            json!({ "order_id": id(&second), "order_line_id": second["lines"][0]["id"],
                    "part_id": pads }),
        )
        .await;
    assert!(
        err.contains(&format!("order {oid} (Demo Parts Co, A-1001)")),
        "{err}"
    );

    // A line of another order reads as a missing one.
    let foreign = second["lines"][0]["id"].as_i64().unwrap();
    let err = t
        .call_err(
            "delete_order_line",
            json!({ "order_id": oid, "order_line_id": foreign }),
        )
        .await;
    assert_eq!(err, format!("Order line {foreign} not found"));

    let read = t
        .call(
            "update_order_line",
            json!({ "order_id": oid, "order_line_id": lid, "part_id": null }),
        )
        .await;
    assert_eq!(
        (
            &read["lines"][0]["vehicle_id"],
            &read["lines"][0]["part_id"]
        ),
        (&json!(golf), &Value::Null)
    );
    let read = t
        .call(
            "update_order_line",
            json!({ "order_id": oid, "order_line_id": lid, "vehicle_id": null }),
        )
        .await;
    assert_eq!(read["lines"][0]["vehicle_id"], Value::Null);
}

#[tokio::test]
async fn linking_keeps_a_parts_own_order_ref_and_says_when_it_differs() {
    let t = connect().await;
    let golf = add_vehicle(&t, "Golf").await;
    let shims = record_part(&t, golf, "Shims", Some("Z-9")).await;
    let read = t
        .call(
            "record_order",
            json!({ "seller": "Demo Parts Co", "order_number": "A-1001",
                    "lines": [{ "name": "Shims", "part_id": shims }] }),
        )
        .await;
    assert_eq!(order_ref(&t, golf, shims).await, "Z-9");
    assert_eq!(
        read["lines"][0]["note"],
        format!("Part {shims} records order reference Z-9, not this order's number A-1001.")
    );

    let pads = record_part(&t, golf, "Pads", None).await;
    t.call(
        "add_order_line",
        json!({ "order_id": id(&read), "name": "Pads", "part_id": pads }),
    )
    .await;
    let changed = t
        .call(
            "update_order",
            json!({ "order_id": id(&read), "order_number": "A-1002" }),
        )
        .await;
    assert_eq!(order_ref(&t, golf, pads).await, "A-1001");
    assert!(changed["lines"][1]["note"].is_string(), "{changed}");
}

#[tokio::test]
async fn update_order_fills_blank_references_and_refuses_another_orders_number() {
    let t = connect().await;
    let golf = add_vehicle(&t, "Golf").await;
    let pads = record_part(&t, golf, "Pads", None).await;
    let first = id(&t
        .call(
            "record_order",
            json!({ "seller": "Demo Parts Co", "order_number": "A-1001" }),
        )
        .await);
    let second = id(&t
        .call(
            "record_order",
            json!({ "seller": "Demo Parts Co",
                    "lines": [{ "name": "Pads", "part_id": pads }] }),
        )
        .await);
    assert_eq!(order_ref(&t, golf, pads).await, Value::Null);

    let err = t
        .call_err(
            "update_order",
            json!({ "order_id": second, "order_number": "a-1001" }),
        )
        .await;
    assert_eq!(
        err,
        format!(
            "order_number: order {first} (Demo Parts Co, A-1001) already has this seller and \
             order number"
        )
    );
    t.call(
        "update_order",
        json!({ "order_id": second, "order_number": "B-2002" }),
    )
    .await;
    assert_eq!(order_ref(&t, golf, pads).await, "B-2002");
}

#[tokio::test]
async fn an_order_recorded_again_writes_nothing() {
    let t = connect().await;
    let args = json!({ "seller": "Demo Parts Co", "order_number": "A-1001",
                       "lines": [{ "name": "Pads" }] });
    let first = t.call("record_order", args.clone()).await;
    assert!(first.get("already_recorded").is_none(), "{first}");
    let again = t
        .call(
            "record_order",
            json!({ "seller": "demo parts co ", "order_number": " a-1001",
                    "lines": [{ "name": "Pads" }, { "name": "Bulb" }] }),
        )
        .await;
    assert_eq!(again["already_recorded"], true);
    assert_eq!(id(&again), id(&first));
    assert!(again["message"].is_string());
    assert_eq!(again["lines"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn no_cost_summary_counts_an_order_and_a_car_on_an_order_line_stays() {
    let t = connect().await;
    let golf = add_vehicle(&t, "Golf").await;
    let pads = record_part(&t, golf, "Pads", None).await;
    let before = t.call("cost_summary", json!({ "vehicle_id": golf })).await;
    let read = t
        .call(
            "record_order",
            json!({ "seller": "Demo Parts Co", "subtotal_cents": 20_000, "tax_cents": 1_600,
                    "shipping_cents": 900, "total_cents": 22_500,
                    "lines": [{ "name": "Pads", "unit_price_cents": 10_000, "part_id": pads },
                              { "name": "Wipers", "unit_price_cents": 10_000,
                                "vehicle_id": golf }] }),
        )
        .await;
    assert_eq!(
        t.call("cost_summary", json!({ "vehicle_id": golf })).await,
        before
    );

    let spare = add_vehicle(&t, "Spare").await;
    t.call(
        "add_order_line",
        json!({ "order_id": id(&read), "name": "Bulb", "vehicle_id": spare }),
    )
    .await;
    let err = t
        .call_err("delete_vehicle", json!({ "vehicle_id": spare }))
        .await;
    assert!(err.contains("order lines"), "{err}");
}

#[tokio::test]
async fn deletes_keep_every_part() {
    let t = connect().await;
    let golf = add_vehicle(&t, "Golf").await;
    let pads = record_part(&t, golf, "Pads", None).await;
    let rotor = record_part(&t, golf, "Rotor", None).await;
    let read = t
        .call(
            "record_order",
            json!({ "seller": "Demo Parts Co", "order_number": "A-1001",
                    "lines": [{ "name": "Pads", "part_id": pads },
                              { "name": "Rotor", "part_id": rotor },
                              { "name": "Bulb" }] }),
        )
        .await;
    let oid = id(&read);
    t.call(
        "delete_part",
        json!({ "vehicle_id": golf, "part_id": pads }),
    )
    .await;
    let after = t.call("get_order", json!({ "order_id": oid })).await;
    assert_eq!(
        (
            &after["lines"][0]["vehicle_id"],
            &after["lines"][0]["part_id"]
        ),
        (&json!(golf), &Value::Null)
    );

    let bulb = &read["lines"][2]["id"];
    assert_eq!(
        t.call(
            "delete_order_line",
            json!({ "order_id": oid, "order_line_id": bulb })
        )
        .await,
        json!({ "deleted": "order_line", "id": bulb })
    );
    assert_eq!(
        t.call("delete_order", json!({ "order_id": oid })).await,
        json!({ "deleted": "order", "id": oid,
                "unlinked_parts": [{ "part_id": rotor, "vehicle_id": golf, "name": "Rotor" }] })
    );
    assert_eq!(order_ref(&t, golf, rotor).await, "A-1001");
    let err = t.call_err("get_order", json!({ "order_id": oid })).await;
    assert_eq!(err, format!("Order {oid} not found"));
}

#[tokio::test]
async fn list_orders_filters_by_car_and_by_lines_on_no_car() {
    let t = connect().await;
    let golf = add_vehicle(&t, "Golf").await;
    let waiting = id(&t
        .call(
            "record_order",
            json!({ "seller": "Demo Parts Co", "ordered_on": "2025-01-02",
                    "lines": [{ "name": "Bulb" }] }),
        )
        .await);
    let assigned = id(&t
        .call(
            "record_order",
            json!({ "seller": "Demo Parts Co", "ordered_on": "2026-01-02",
                    "lines": [{ "name": "Wipers", "vehicle_id": golf }] }),
        )
        .await);
    let ids = |rows: Value| -> Vec<i64> {
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect()
    };
    assert_eq!(
        ids(t.call("list_orders", json!({})).await),
        [assigned, waiting]
    );
    assert_eq!(
        ids(t.call("list_orders", json!({ "vehicle_id": golf })).await),
        [assigned]
    );
    assert_eq!(
        ids(t.call("list_orders", json!({ "waiting": true })).await),
        [waiting]
    );
    assert_eq!(
        ids(t.call("list_orders", json!({ "limit": 1 })).await),
        [assigned]
    );
    let err = t.call_err("list_orders", json!({ "limit": 0 })).await;
    assert!(err.starts_with("limit: "), "{err}");
}

#[tokio::test]
async fn order_tools_reject_unknown_arguments() {
    let t = connect().await;
    assert_unknown_field_rejected(
        &t,
        "record_order",
        json!({ "seller": "Demo Parts Co", "vendor": "x" }),
        "vendor",
    )
    .await;
    assert_unknown_field_rejected(
        &t,
        "record_order",
        json!({ "seller": "Demo Parts Co", "lines": [{ "name": "Pads", "price": 1 }] }),
        "price",
    )
    .await;
    assert_unknown_field_rejected(
        &t,
        "update_order_line",
        json!({ "order_id": 1, "order_line_id": 1, "car": 1 }),
        "car",
    )
    .await;
}
