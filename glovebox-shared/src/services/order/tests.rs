use super::*;
use crate::{
    inputs::part::NewPart,
    test_support::{VehicleFixture, assert_empty, date, race, race_pools, row_count, test_db},
};

async fn vehicle(db: &impl ConnectionTrait, name: &str) -> i32 {
    VehicleFixture::new().name(name).insert_id(db).await
}

async fn part_on(
    db: &DatabaseConnection,
    vehicle_id: i32,
    name: &str,
    order_ref: Option<&str>,
) -> part::Model {
    super::super::part::create(
        db,
        vehicle_id,
        NewPart {
            name: name.into(),
            cost_cents: Some(4_500),
            order_ref: order_ref.map(str::to_owned),
            ..Default::default()
        },
    )
    .await
    .unwrap()
}

async fn stored_part(db: &DatabaseConnection, id: i32) -> part::Model {
    part::Entity::find_by_id(id).one(db).await.unwrap().unwrap()
}

fn line(name: &str) -> NewOrderLine {
    NewOrderLine {
        name: name.into(),
        ..Default::default()
    }
}

fn linked(name: &str, part_id: i32) -> NewOrderLine {
    NewOrderLine {
        part_id: Some(part_id),
        ..line(name)
    }
}

fn order(lines: Vec<NewOrderLine>) -> NewOrder {
    NewOrder {
        seller: "Demo Parts Co".into(),
        order_number: Some("A-1001".into()),
        lines,
        ..Default::default()
    }
}

fn numbered(number: &str, lines: Vec<NewOrderLine>) -> NewOrder {
    NewOrder {
        order_number: Some(number.into()),
        ..order(lines)
    }
}

fn link(part_id: Option<i32>) -> UpdateOrderLine {
    UpdateOrderLine {
        part_id: Some(part_id),
        ..Default::default()
    }
}

fn move_to(vehicle_id: Option<i32>) -> UpdateOrderLine {
    UpdateOrderLine {
        vehicle_id: Some(vehicle_id),
        ..Default::default()
    }
}

#[track_caller]
fn invalid(err: &DomainError) -> (&str, &str) {
    match err {
        DomainError::Invalid { field, message } => (field.as_str(), message.as_str()),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[tokio::test]
async fn an_order_holds_lines_waiting_assigned_and_linked() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let wagon = vehicle(&db, "Wagon").await;
    let pads = part_on(&db, golf, "Pads", None).await;
    let recorded = record(
        &db,
        NewOrder {
            seller: "  Demo Parts Co ".into(),
            order_number: Some(" ".into()),
            ordered_on: Some(date("2026-12-01")),
            subtotal_cents: Some(9_000),
            tax_cents: Some(720),
            shipping_cents: Some(500),
            total_cents: Some(10_220),
            notes: None,
            lines: vec![
                NewOrderLine {
                    quantity: Some(2),
                    unit_price_cents: Some(4_500),
                    part_number: Some(" P-1 ".into()),
                    ..linked("Pads", pads.id)
                },
                NewOrderLine {
                    vehicle_id: Some(wagon),
                    ..line("Wiper blades")
                },
                line("Bulb"),
            ],
        },
    )
    .await
    .unwrap();

    assert_eq!(recorded.order.seller, "Demo Parts Co");
    assert_eq!(recorded.order.order_number, None);
    let shown: Vec<_> = recorded
        .lines
        .iter()
        .map(|l| {
            (
                l.name.as_str(),
                l.part_number.as_deref(),
                l.quantity,
                l.line_total_cents,
                l.vehicle_id,
                l.vehicle_name.as_deref(),
                l.part_id,
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                "Pads",
                Some("P-1"),
                2,
                Some(9_000),
                Some(golf),
                Some("Golf"),
                Some(pads.id)
            ),
            (
                "Wiper blades",
                None,
                1,
                None,
                Some(wagon),
                Some("Wagon"),
                None
            ),
            ("Bulb", None, 1, None, None, None, None),
        ]
    );
    assert_eq!(recorded.lines_total_cents, Some(9_000));
    assert_eq!(recorded.note, None);
    assert_eq!(get(&db, recorded.order.id).await.unwrap().lines.len(), 3);
}

#[tokio::test]
async fn an_order_refuses_bad_fields() {
    let db = test_db().await;
    let cases = [
        (
            NewOrder {
                seller: " ".into(),
                ..order(Vec::new())
            },
            "seller",
        ),
        (
            NewOrder {
                tax_cents: Some(-1),
                ..order(Vec::new())
            },
            "tax_cents",
        ),
        (
            NewOrder {
                ordered_on: Some(date("2999-01-01")),
                ..order(Vec::new())
            },
            "ordered_on",
        ),
        (order(vec![line(" ")]), "name"),
        (
            order(vec![NewOrderLine {
                quantity: Some(0),
                ..line("Pads")
            }]),
            "quantity",
        ),
        (
            order(vec![NewOrderLine {
                unit_price_cents: Some(-5),
                ..line("Pads")
            }]),
            "unit_price_cents",
        ),
    ];
    for (input, field) in cases {
        let err = record(&db, input).await.unwrap_err();
        assert_eq!(invalid(&err).0, field, "{err}");
    }
    assert_eq!(row_count::<order::Entity>(&db).await, 0);
}

#[tokio::test]
async fn linking_a_part_puts_the_line_on_the_parts_vehicle() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let wagon = vehicle(&db, "Wagon").await;
    let pads = part_on(&db, golf, "Pads", None).await;
    let recorded = record(&db, order(vec![line("Pads")])).await.unwrap();
    let (oid, lid) = (recorded.order.id, recorded.lines[0].id);

    let read = update_line(&db, oid, lid, link(Some(pads.id)))
        .await
        .unwrap();
    assert_eq!(
        (read.lines[0].vehicle_id, read.lines[0].part_id),
        (Some(golf), Some(pads.id))
    );
    // A linked line stays on its part's vehicle until the part is unlinked.
    let err = update_line(&db, oid, lid, move_to(Some(wagon)))
        .await
        .unwrap_err();
    assert_eq!(invalid(&err).0, "vehicle_id");
    let err = update_line(&db, oid, lid, move_to(None)).await.unwrap_err();
    assert_eq!(invalid(&err).0, "vehicle_id");
    update_line(&db, oid, lid, move_to(Some(golf)))
        .await
        .unwrap();

    let read = update_line(&db, oid, lid, link(None)).await.unwrap();
    assert_eq!(
        (read.lines[0].vehicle_id, read.lines[0].part_id),
        (Some(golf), None)
    );
    let read = update_line(&db, oid, lid, move_to(None)).await.unwrap();
    assert_eq!(read.lines[0].vehicle_id, None);
}

#[tokio::test]
async fn a_vehicle_beside_a_part_of_another_vehicle_is_invalid() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let wagon = vehicle(&db, "Wagon").await;
    let pads = part_on(&db, golf, "Pads", None).await;
    let on = |vehicle_id| NewOrderLine {
        vehicle_id: Some(vehicle_id),
        ..linked("Pads", pads.id)
    };
    let err = record(&db, order(vec![on(wagon)])).await.unwrap_err();
    assert_eq!(invalid(&err).0, "part_id", "{err}");
    assert_eq!(row_count::<order::Entity>(&db).await, 0);

    let recorded = record(&db, order(vec![line("Pads")])).await.unwrap();
    let err = update_line(
        &db,
        recorded.order.id,
        recorded.lines[0].id,
        UpdateOrderLine {
            vehicle_id: Some(Some(wagon)),
            part_id: Some(Some(pads.id)),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert_eq!(invalid(&err).0, "part_id", "{err}");

    record(&db, numbered("B-2002", vec![on(golf)]))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_part_another_line_holds_is_invalid_and_names_its_order() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let pads = part_on(&db, golf, "Pads", None).await;
    let first = record(&db, order(vec![linked("Pads", pads.id)]))
        .await
        .unwrap();
    let second = record(&db, numbered("B-2002", vec![line("Pads again")]))
        .await
        .unwrap();
    let err = update_line(
        &db,
        second.order.id,
        second.lines[0].id,
        link(Some(pads.id)),
    )
    .await
    .unwrap_err();
    let (field, message) = invalid(&err);
    assert_eq!(field, "part_id");
    assert!(
        message.contains(&format!("order {}", first.order.id)) && message.contains("A-1001"),
        "{message}"
    );
    // Linking the part its own line holds again changes nothing.
    update_line(&db, first.order.id, first.lines[0].id, link(Some(pads.id)))
        .await
        .unwrap();

    // Two lines of one new order naming one part write nothing.
    let rotor = part_on(&db, golf, "Rotor", None).await;
    let err = record(
        &db,
        numbered(
            "C-3003",
            vec![linked("Rotor", rotor.id), linked("Rotor", rotor.id)],
        ),
    )
    .await
    .unwrap_err();
    assert_eq!(invalid(&err).0, "part_id");
    assert_eq!(row_count::<order::Entity>(&db).await, 2);
    assert_eq!(stored_part(&db, rotor.id).await.order_ref, None);
}

#[tokio::test]
async fn a_missing_part_or_vehicle_is_not_found_and_a_line_of_another_order_reads_as_missing() {
    let db = test_db().await;
    let err = record(&db, order(vec![linked("Pads", 999)]))
        .await
        .unwrap_err();
    assert!(matches!(err, DomainError::NotFound(_)), "{err}");
    let err = record(
        &db,
        order(vec![NewOrderLine {
            vehicle_id: Some(999),
            ..line("Pads")
        }]),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, DomainError::NotFound(_)), "{err}");
    assert_eq!(row_count::<order::Entity>(&db).await, 0);

    let first = record(&db, order(vec![line("Pads")])).await.unwrap();
    let second = record(&db, numbered("B-2002", vec![line("Bulb")]))
        .await
        .unwrap();
    let foreign = second.lines[0].id;
    let missing = foreign + 100;
    let message = |result: DomainResult<OrderRead>| match result.unwrap_err() {
        DomainError::NotFound(message) => message.replace(&missing.to_string(), "N"),
        other => panic!("expected NotFound, got {other:?}"),
    };
    let wrong = update_line(&db, first.order.id, foreign, UpdateOrderLine::default()).await;
    let gone = update_line(&db, first.order.id, missing, UpdateOrderLine::default()).await;
    assert_eq!(
        message(wrong).replace(&foreign.to_string(), "N"),
        message(gone)
    );
    let err = delete_line(&db, first.order.id, foreign).await.unwrap_err();
    assert_eq!(err.to_string(), format!("Order line {foreign} not found"));
    assert_eq!(get(&db, second.order.id).await.unwrap().lines.len(), 1);
}

#[tokio::test]
async fn linking_fills_an_empty_order_ref_and_never_overwrites_one() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let empty = part_on(&db, golf, "Pads", None).await;
    let same = part_on(&db, golf, "Rotor", Some(" a-1001 ")).await;
    let other = part_on(&db, golf, "Shims", Some("Z-9")).await;
    let read = record(
        &db,
        order(vec![
            linked("Pads", empty.id),
            linked("Rotor", same.id),
            linked("Shims", other.id),
        ]),
    )
    .await
    .unwrap();

    assert_eq!(
        stored_part(&db, empty.id).await.order_ref.as_deref(),
        Some("A-1001")
    );
    assert_eq!(
        stored_part(&db, same.id).await.order_ref.as_deref(),
        Some(" a-1001 ")
    );
    assert_eq!(
        stored_part(&db, other.id).await.order_ref.as_deref(),
        Some("Z-9")
    );
    let notes: Vec<Option<&str>> = read.lines.iter().map(|l| l.note.as_deref()).collect();
    assert_eq!(notes[..2], [None, None]);
    let note = notes[2].expect("a note on the line whose part records another order");
    assert!(note.contains("Z-9") && note.contains("A-1001"), "{note}");

    // An order with no number gives a part nothing.
    let loose = part_on(&db, golf, "Clips", None).await;
    record(
        &db,
        NewOrder {
            order_number: None,
            ..order(vec![linked("Clips", loose.id)])
        },
    )
    .await
    .unwrap();
    assert_eq!(stored_part(&db, loose.id).await.order_ref, None);
}

fn renumber(number: Option<&str>) -> UpdateOrder {
    UpdateOrder {
        order_number: Some(number.map(str::to_owned)),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_new_order_number_fills_only_the_empty_references_of_linked_parts() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let pads = part_on(&db, golf, "Pads", None).await;
    let rotor = part_on(&db, golf, "Rotor", None).await;
    let shims = part_on(&db, golf, "Shims", Some("Z-9")).await;
    let loose = part_on(&db, golf, "Clips", None).await;
    let read = record(
        &db,
        NewOrder {
            order_number: None,
            ..order(vec![
                linked("Pads", pads.id),
                linked("Shims", shims.id),
                line("Bulb"),
            ])
        },
    )
    .await
    .unwrap();
    assert_eq!(stored_part(&db, pads.id).await.order_ref, None);

    let changed = update(&db, read.order.id, renumber(Some("A-1001")))
        .await
        .unwrap();
    assert_eq!(
        stored_part(&db, pads.id).await.order_ref.as_deref(),
        Some("A-1001")
    );
    assert_eq!(
        stored_part(&db, shims.id).await.order_ref.as_deref(),
        Some("Z-9")
    );
    assert_eq!(stored_part(&db, loose.id).await.order_ref, None);
    let notes: Vec<bool> = changed.lines.iter().map(|l| l.note.is_some()).collect();
    assert_eq!(notes, [false, true, false]);

    // A second number overwrites no reference, and the line says so.
    add_line(&db, read.order.id, linked("Rotor", rotor.id))
        .await
        .unwrap();
    let changed = update(&db, read.order.id, renumber(Some("A-1002")))
        .await
        .unwrap();
    for id in [pads.id, rotor.id] {
        assert_eq!(
            stored_part(&db, id).await.order_ref.as_deref(),
            Some("A-1001")
        );
    }
    assert!(changed.lines[0].note.is_some());

    // Clearing the number clears no reference.
    update(&db, read.order.id, renumber(None)).await.unwrap();
    assert_eq!(
        stored_part(&db, pads.id).await.order_ref.as_deref(),
        Some("A-1001")
    );

    let err = update(
        &db,
        read.order.id,
        UpdateOrder {
            seller: Some(String::new()),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert_eq!(invalid(&err).0, "seller");
}

#[tokio::test]
async fn a_correction_cannot_take_another_orders_seller_and_number() {
    let db = test_db().await;
    let first = record(&db, order(Vec::new())).await.unwrap();
    let second = record(&db, numbered("B-2002", Vec::new())).await.unwrap();
    let other_seller = record(
        &db,
        NewOrder {
            seller: "Demo Tire Co".into(),
            ..order(Vec::new())
        },
    )
    .await
    .unwrap();

    let err = update(&db, second.order.id, renumber(Some(" a-1001")))
        .await
        .unwrap_err();
    let (field, message) = invalid(&err);
    assert_eq!(field, "order_number");
    assert!(
        message.contains(&format!("order {}", first.order.id)),
        "{message}"
    );
    let err = update(
        &db,
        other_seller.order.id,
        UpdateOrder {
            seller: Some("demo parts co".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    let (field, message) = invalid(&err);
    assert_eq!(field, "order_number");
    assert!(
        message.contains(&format!("order {}", first.order.id)),
        "{message}"
    );
    assert_eq!(
        get(&db, second.order.id)
            .await
            .unwrap()
            .order
            .order_number
            .as_deref(),
        Some("B-2002")
    );

    // An order's own seller and number sent back are its own.
    update(
        &db,
        first.order.id,
        UpdateOrder {
            seller: Some("Demo Parts Co".into()),
            order_number: Some(Some("A-1001".into())),
            ..Default::default()
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn an_order_recorded_again_is_returned_and_nothing_is_written() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let first = record(&db, order(vec![line("Pads")])).await.unwrap();
    assert!(!first.already_recorded);

    let pads = part_on(&db, golf, "Pads", None).await;
    let again = record(
        &db,
        NewOrder {
            seller: " demo parts co".into(),
            order_number: Some("a-1001 ".into()),
            ..order(vec![linked("Pads", pads.id), line("Bulb")])
        },
    )
    .await
    .unwrap();
    assert!(again.already_recorded);
    assert_eq!(again.order.id, first.order.id);
    assert!(again.message.is_some());
    assert_eq!(again.lines.len(), 1);
    assert_eq!(row_count::<order::Entity>(&db).await, 1);
    assert_eq!(row_count::<order_line::Entity>(&db).await, 1);
    assert_eq!(stored_part(&db, pads.id).await.order_ref, None);

    // Another seller's order of the same number, and an order with no
    // number, are new orders.
    let other = record(
        &db,
        NewOrder {
            seller: "Demo Tire Co".into(),
            ..order(Vec::new())
        },
    )
    .await
    .unwrap();
    assert!(!other.already_recorded);
    for _ in 0..2 {
        let loose = record(
            &db,
            NewOrder {
                order_number: None,
                ..order(Vec::new())
            },
        )
        .await
        .unwrap();
        assert!(!loose.already_recorded);
    }
    assert_eq!(row_count::<order::Entity>(&db).await, 4);
}

#[tokio::test]
async fn a_read_states_the_lines_total_and_a_subtotal_that_differs() {
    let db = test_db().await;
    let priced = |price| NewOrderLine {
        quantity: Some(3),
        unit_price_cents: Some(price),
        ..line("Clips")
    };
    let read = record(
        &db,
        NewOrder {
            subtotal_cents: Some(1_000),
            ..order(vec![priced(200), priced(100), line("Free sticker")])
        },
    )
    .await
    .unwrap();
    assert_eq!(read.lines_total_cents, Some(900));
    let note = read.note.expect("a note on a subtotal that differs");
    assert!(
        note.contains("1000") && note.contains("900") && note.contains("100 cents"),
        "{note}"
    );

    let read = update(
        &db,
        read.order.id,
        UpdateOrder {
            subtotal_cents: Some(Some(900)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(read.note, None);
    let read = update(
        &db,
        read.order.id,
        UpdateOrder {
            subtotal_cents: Some(None),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!((read.lines_total_cents, read.note), (Some(900), None));

    let unpriced = record(&db, numbered("B-2002", vec![line("Clips")]))
        .await
        .unwrap();
    assert_eq!((unpriced.lines_total_cents, unpriced.note), (None, None));
}

#[tokio::test]
async fn no_cost_summary_counts_an_order() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let pads = part_on(&db, golf, "Pads", None).await;
    let rotor = part_on(&db, golf, "Rotor", None).await;
    let summary = |db| async move {
        serde_json::to_value(crate::services::costs::summary(db, golf).await.unwrap()).unwrap()
    };
    let before = summary(&db).await;
    record(
        &db,
        NewOrder {
            ordered_on: Some(date("2026-01-05")),
            subtotal_cents: Some(30_000),
            tax_cents: Some(2_400),
            shipping_cents: Some(1_500),
            total_cents: Some(33_900),
            ..order(vec![
                NewOrderLine {
                    quantity: Some(2),
                    unit_price_cents: Some(10_000),
                    ..linked("Pads", pads.id)
                },
                NewOrderLine {
                    unit_price_cents: Some(10_000),
                    ..linked("Rotor", rotor.id)
                },
                NewOrderLine {
                    vehicle_id: Some(golf),
                    unit_price_cents: Some(5_000),
                    ..line("Wipers")
                },
            ])
        },
    )
    .await
    .unwrap();
    assert_eq!(summary(&db).await, before);
}

#[tokio::test]
async fn a_vehicle_an_order_line_is_on_cannot_be_deleted() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let read = record(
        &db,
        order(vec![NewOrderLine {
            vehicle_id: Some(golf),
            ..line("Wipers")
        }]),
    )
    .await
    .unwrap();
    let err = crate::services::vehicle::delete_unused(&db, golf)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, DomainError::BadRequest(m) if m.contains("order lines")),
        "got: {err}"
    );
    update_line(&db, read.order.id, read.lines[0].id, move_to(None))
        .await
        .unwrap();
    crate::services::vehicle::delete_unused(&db, golf)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_deleted_part_leaves_its_line_on_the_vehicle_and_a_deleted_order_keeps_its_parts() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let wagon = vehicle(&db, "Wagon").await;
    let pads = part_on(&db, golf, "Pads", None).await;
    let rotor = part_on(&db, golf, "Rotor", None).await;
    let wiper = part_on(&db, wagon, "Wiper", Some("Z-9")).await;
    let read = record(
        &db,
        order(vec![
            linked("Pads", pads.id),
            linked("Rotor", rotor.id),
            linked("Wiper", wiper.id),
            line("Bulb"),
        ]),
    )
    .await
    .unwrap();

    super::super::part::delete(&db, golf, pads.id)
        .await
        .unwrap();
    let after = get(&db, read.order.id).await.unwrap();
    assert_eq!(
        (after.lines[0].vehicle_id, after.lines[0].part_id),
        (Some(golf), None)
    );

    let unlinked = delete(&db, read.order.id).await.unwrap();
    assert_eq!(
        unlinked,
        [
            UnlinkedPart {
                part_id: rotor.id,
                vehicle_id: golf,
                name: "Rotor".into(),
            },
            UnlinkedPart {
                part_id: wiper.id,
                vehicle_id: wagon,
                name: "Wiper".into(),
            },
        ]
    );
    assert_eq!(row_count::<order_line::Entity>(&db).await, 0);
    assert_eq!(
        stored_part(&db, rotor.id).await.order_ref.as_deref(),
        Some("A-1001")
    );
    assert_eq!(
        stored_part(&db, wiper.id).await.order_ref.as_deref(),
        Some("Z-9")
    );
    assert!(matches!(
        get(&db, read.order.id).await.unwrap_err(),
        DomainError::NotFound(_)
    ));
    assert_eq!(
        row_count::<crate::entities::deleted_record::Entity>(&db).await,
        0
    );
}

#[tokio::test]
async fn lines_are_added_corrected_and_deleted() {
    let db = test_db().await;
    let read = record(&db, order(Vec::new())).await.unwrap();
    let oid = read.order.id;
    let read = add_line(
        &db,
        oid,
        NewOrderLine {
            unit_price_cents: Some(250),
            ..line("Clips")
        },
    )
    .await
    .unwrap();
    let lid = read.lines[0].id;
    let read = update_line(
        &db,
        oid,
        lid,
        UpdateOrderLine {
            name: Some("Trim clips".into()),
            quantity: Some(4),
            part_number: Some(Some("C-1".into())),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let l = &read.lines[0];
    assert_eq!(
        (l.name.as_str(), l.quantity, l.part_number.as_deref()),
        ("Trim clips", 4, Some("C-1"))
    );
    assert_eq!(l.line_total_cents, Some(1_000));
    let err = update_line(
        &db,
        oid,
        lid,
        UpdateOrderLine {
            quantity: Some(0),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert_eq!(invalid(&err).0, "quantity");
    delete_line(&db, oid, lid).await.unwrap();
    assert_empty(&get(&db, oid).await.unwrap().lines);
}

#[tokio::test]
async fn list_answers_short_rows_newest_first_with_its_filters() {
    let db = test_db().await;
    let golf = vehicle(&db, "Golf").await;
    let wagon = vehicle(&db, "Wagon").await;
    let pads = part_on(&db, golf, "Pads", None).await;
    let dated = |number: &str, day: &str, lines| NewOrder {
        ordered_on: Some(date(day)),
        total_cents: Some(1_000),
        ..numbered(number, lines)
    };
    let old = record(
        &db,
        dated(
            "A-1",
            "2025-03-01",
            vec![linked("Pads", pads.id), line("Bulb")],
        ),
    )
    .await
    .unwrap();
    let new = record(
        &db,
        dated(
            "A-2",
            "2026-03-01",
            vec![NewOrderLine {
                vehicle_id: Some(wagon),
                ..line("Wipers")
            }],
        ),
    )
    .await
    .unwrap();

    let all = list(&db, OrderFilter::default()).await.unwrap();
    assert_eq!(
        all,
        [
            OrderRow {
                id: new.order.id,
                seller: "Demo Parts Co".into(),
                order_number: Some("A-2".into()),
                ordered_on: Some(date("2026-03-01")),
                total_cents: Some(1_000),
                line_count: 1,
                waiting_line_count: 0,
                linked_line_count: 0,
            },
            OrderRow {
                id: old.order.id,
                seller: "Demo Parts Co".into(),
                order_number: Some("A-1".into()),
                ordered_on: Some(date("2025-03-01")),
                total_cents: Some(1_000),
                line_count: 2,
                waiting_line_count: 1,
                linked_line_count: 1,
            },
        ]
    );
    let ids = |rows: Vec<OrderRow>| rows.into_iter().map(|r| r.id).collect::<Vec<_>>();
    let filtered = |filter| list(&db, filter);
    assert_eq!(
        ids(filtered(OrderFilter {
            vehicle_id: Some(golf),
            ..Default::default()
        })
        .await
        .unwrap()),
        [old.order.id]
    );
    assert_eq!(
        ids(filtered(OrderFilter {
            waiting: true,
            ..Default::default()
        })
        .await
        .unwrap()),
        [old.order.id]
    );
    assert_eq!(
        ids(filtered(OrderFilter {
            limit: Some(1),
            ..Default::default()
        })
        .await
        .unwrap()),
        [new.order.id]
    );
    let err = filtered(OrderFilter {
        limit: Some(0),
        ..Default::default()
    })
    .await
    .unwrap_err();
    assert_eq!(invalid(&err).0, "limit");
}

#[tokio::test]
async fn list_refuses_a_missing_vehicle() {
    let db = test_db().await;
    let err = list(
        &db,
        OrderFilter {
            vehicle_id: Some(999),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, DomainError::NotFound(_)), "{err}");
}

// Each run links the one part to a line of its own. With the write lock held
// from the start, every run but one is refused as a part another line holds;
// a plain `BEGIN` fails some runs on the lock instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_links_of_one_part_at_once_link_it_once() {
    let (_dir, pools) = race_pools().await;
    let golf = vehicle(&pools[0], "Golf").await;
    let pads = part_on(&pools[0], golf, "Pads", None).await;
    let read = record(
        &pools[0],
        order((0..6).map(|i| line(&format!("Pads {i}"))).collect()),
    )
    .await
    .unwrap();
    let (oid, lines): (i32, Vec<i32>) = (read.order.id, read.lines.iter().map(|l| l.id).collect());
    let results = race(&pools, |i, db| {
        let lid = lines[i];
        async move { update_line(&db, oid, lid, link(Some(pads.id))).await }
    })
    .await;
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    for err in results.iter().filter_map(|r| r.as_ref().err()) {
        assert_eq!(invalid(err).0, "part_id", "{err}");
    }
}

// Each run records the same order. With the write lock held from the start,
// one writes it and the others find it; a plain `BEGIN` fails some runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_records_of_one_order_at_once_write_it_once() {
    let (_dir, pools) = race_pools().await;
    let results = race(&pools, |_, db| async move {
        record(&db, order(vec![line("Pads")])).await
    })
    .await;
    let written = results
        .iter()
        .map(|r| r.as_ref().map(|read| read.already_recorded))
        .collect::<Result<Vec<bool>, _>>()
        .unwrap();
    assert_eq!(written.iter().filter(|again| !**again).count(), 1);
    assert_eq!(row_count::<order::Entity>(&pools[0]).await, 1);
}
