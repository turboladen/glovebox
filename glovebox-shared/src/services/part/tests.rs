#[test]
fn label_joins_manufacturer_and_number() {
    assert_eq!(
        super::label(Some("ATE"), Some("1")).as_deref(),
        Some("ATE 1")
    );
    assert_eq!(super::label(None, Some("1")).as_deref(), Some("1"));
    assert_eq!(super::label(Some("ATE"), None), None);
    assert_eq!(super::label(Some(""), Some(" ")), None);
    assert_eq!(super::label(Some(" "), Some("1")).as_deref(), Some("1"));
}

use super::*;
use crate::{
    inputs::part::{InstallPatch, ReplacePatch},
    test_support::{arrived, assert_empty, date, row_count, test_db},
};

use crate::test_support::seed_vehicle;

use crate::test_support::seed_service;

fn fitting(status: PartStatus) -> Fitting {
    Fitting::from_fields(
        Some(status),
        InstallPatch::default(),
        ReplacePatch::default(),
    )
    .unwrap()
}

fn install_patch(patch: InstallPatch) -> Fitting {
    Fitting::Keep(patch, ReplacePatch::default())
}

fn minimal_part(name: &str, installed_service_id: Option<i32>) -> NewPart {
    NewPart {
        name: name.into(),
        manufacturer: None,
        part_number: None,
        oe_part_number_replaced: None,
        seller: None,
        purchase_date: None,
        cost_cents: None,
        manufacturer_url: None,
        retailer_url: None,
        fitting: installed_service_id.map_or(NewFitting::Purchased, |id| {
            NewFitting::Installed(Install {
                service_id: Some(id),
                ..Install::default()
            })
        }),
        notes: None,
        location: None,
        warranty_expires_on: None,
        warranty_expires_miles: None,
        supplied_by: None,
        order_ref: None,
        need_id: None,
        install_basis: None,
        contents: Vec::new(),
        wears_as: None,
    }
}

#[tokio::test]
async fn create_defaults_status_and_get_round_trips() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let created = create(
        &db,
        vid,
        NewPart {
            cost_cents: Some(1_599),
            ..minimal_part("Oil filter", None)
        },
    )
    .await
    .unwrap();
    assert_eq!(created.status, PartStatus::Purchased);
    let fetched = get(&db, vid, created.id).await.unwrap();
    assert_eq!(fetched.name, "Oil filter");
    assert_eq!(fetched.cost_cents, Some(1_599));
}

#[tokio::test]
async fn location_round_trips_and_clears() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let created = create(
        &db,
        vid,
        NewPart {
            location: Some("Front brakes".into()),
            ..minimal_part("Brake pads", None)
        },
    )
    .await
    .unwrap();
    assert_eq!(created.location, Some("Front brakes".into()));

    // Omitted location survives an unrelated update.
    let updated = update(
        &db,
        vid,
        created.id,
        UpdatePart {
            fitting: fitting(PartStatus::Installed),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.location, Some("Front brakes".into()));

    // Explicit null clears it (double-option convention).
    let cleared = update(
        &db,
        vid,
        created.id,
        UpdatePart {
            location: Some(None),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(cleared.location, None);
}

#[tokio::test]
async fn update_preserves_installed_service_link() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let svc_id = seed_service(&db, vid).await;
    let p = create(&db, vid, minimal_part("Brake pads", Some(svc_id)))
        .await
        .unwrap();
    assert_eq!(p.installed_service_id, Some(svc_id));

    // Update an unrelated field; the installed_service_id link must survive.
    let updated = update(
        &db,
        vid,
        p.id,
        UpdatePart {
            fitting: fitting(PartStatus::Installed),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.status, PartStatus::Installed);
    assert_eq!(updated.installed_service_id, Some(svc_id));

    // Explicitly clear the link.
    let cleared = update(
        &db,
        vid,
        p.id,
        UpdatePart {
            fitting: install_patch(InstallPatch {
                service_id: Some(None),
                ..InstallPatch::default()
            }),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(cleared.installed_service_id, None);
}

#[tokio::test]
async fn create_rejects_other_vehicles_service() {
    let db = test_db().await;
    let owner = seed_vehicle(&db).await;
    let other = seed_vehicle(&db).await;
    let foreign_svc = seed_service(&db, other).await;

    // Referencing another vehicle's service must 404 and create nothing.
    assert!(matches!(
        create(&db, owner, minimal_part("Part", Some(foreign_svc)))
            .await
            .unwrap_err(),
        DomainError::NotFound(_)
    ));
    crate::test_support::assert_empty(&list(&db, owner, PartFilter::default()).await.unwrap());
}

#[tokio::test]
async fn update_rejects_other_vehicles_service() {
    let db = test_db().await;
    let owner = seed_vehicle(&db).await;
    let other = seed_vehicle(&db).await;
    let foreign_svc = seed_service(&db, other).await;
    let p = create(&db, owner, minimal_part("Part", None))
        .await
        .unwrap();

    assert!(matches!(
        update(
            &db,
            owner,
            p.id,
            UpdatePart {
                fitting: install_patch(InstallPatch {
                    service_id: Some(Some(foreign_svc)),
                    ..InstallPatch::default()
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap_err(),
        DomainError::NotFound(_)
    ));
    // The part is untouched by the rejected update.
    let fetched = get(&db, owner, p.id).await.unwrap();
    assert_eq!(fetched.installed_service_id, None);
}

#[tokio::test]
async fn list_filters_by_status() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    create(
        &db,
        vid,
        NewPart {
            fitting: NewFitting::Installed(Install::default()),
            ..minimal_part("A", None)
        },
    )
    .await
    .unwrap();
    create(
        &db,
        vid,
        NewPart {
            fitting: NewFitting::Purchased,
            ..minimal_part("B", None)
        },
    )
    .await
    .unwrap();

    assert_eq!(
        list(&db, vid, PartFilter::default()).await.unwrap().len(),
        2
    );
    assert_eq!(
        list(
            &db,
            vid,
            PartFilter {
                status: Some(PartStatus::Purchased),
                ..Default::default()
            }
        )
        .await
        .unwrap()
        .len(),
        1
    );
}

// --- delete ----------------------------------------------------------

fn item(name: &str, number: Option<&str>) -> NewPartContent {
    NewPartContent {
        name: name.into(),
        part_number: number.map(Into::into),
        ..Default::default()
    }
}

async fn record_kit(db: &DatabaseConnection, v: i32, contents: Vec<NewPartContent>) -> i32 {
    record(
        db,
        v,
        NewPart {
            contents,
            ..minimal_part("Oil change kit", None)
        },
    )
    .await
    .unwrap()
    .view
    .part
    .id
}

fn names(view: &PartView) -> Vec<&str> {
    view.contents.iter().map(|c| c.name.as_str()).collect()
}

#[tokio::test]
async fn a_kit_is_recorded_with_its_contents_in_order() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;

    let kit = record(
        &db,
        v,
        NewPart {
            contents: vec![
                item("Oil filter", Some("HU 7020 z")),
                item(" Drain plug ", None),
            ],
            ..minimal_part("Oil change kit", None)
        },
    )
    .await
    .unwrap();

    assert_eq!(names(&kit.view), vec!["Oil filter", "Drain plug"]);
    assert_eq!(
        kit.view.contents[0].part_number.as_deref(),
        Some("HU 7020 z")
    );
    assert_eq!(kit.view.contents[1].quantity, 1);
    let listed = list(&db, v, PartFilter::default()).await.unwrap();
    assert_eq!(names(&listed[0]), vec!["Oil filter", "Drain plug"]);
}

// Adds and removes kit items on `kit` and returns the result.
async fn edit(
    db: &DatabaseConnection,
    v: i32,
    kit: i32,
    add: Vec<NewPartContent>,
    remove: Vec<i32>,
) -> DomainResult<PartView> {
    Ok(correct(
        db,
        v,
        kit,
        UpdatePart {
            add_contents: add,
            remove_contents: remove,
            ..Default::default()
        },
    )
    .await?
    .view)
}

#[tokio::test]
async fn adding_items_puts_them_after_the_ones_the_kit_holds() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let kit = record_kit(
        &db,
        v,
        vec![item("Oil filter", None), item("Drain plug", None)],
    )
    .await;

    let renamed = correct(
        &db,
        v,
        kit,
        UpdatePart {
            name: Some("Liqui Moly kit".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(names(&renamed.view), vec!["Oil filter", "Drain plug"]);

    let added = edit(&db, v, kit, vec![item("Crush washer", None)], vec![])
        .await
        .unwrap();
    assert_eq!(
        names(&added),
        vec!["Oil filter", "Drain plug", "Crush washer"]
    );
}

#[tokio::test]
async fn removing_items_deletes_only_the_named_ones() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let kit = record_kit(
        &db,
        v,
        vec![
            item("Oil filter", None),
            item("Drain plug", None),
            item("Seal", None),
        ],
    )
    .await;
    let ids: Vec<i32> = list(&db, v, PartFilter::default()).await.unwrap()[0]
        .contents
        .iter()
        .map(|c| c.id)
        .collect();

    // Removing the middle item and adding one in the same call keeps the
    // other two in place and puts the new one last.
    let edited = edit(
        &db,
        v,
        kit,
        vec![item("Drain plug", Some("N 908 132 02"))],
        vec![ids[1], ids[1]],
    )
    .await
    .unwrap();
    assert_eq!(names(&edited), vec!["Oil filter", "Seal", "Drain plug"]);
    assert_eq!(
        edited.contents[2].part_number.as_deref(),
        Some("N 908 132 02")
    );

    let all: Vec<i32> = edited.contents.iter().map(|c| c.id).collect();
    let emptied = edit(&db, v, kit, vec![], all).await.unwrap();
    assert_empty(&emptied.contents);
    assert_eq!(row_count::<part_content::Entity>(&db).await, 0);
}

#[tokio::test]
async fn removing_another_parts_item_is_byte_identical_to_a_missing_one() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let kit = record_kit(&db, v, vec![item("Oil filter", None)]).await;
    let other = record_kit(&db, v, vec![item("Rotor bolt", None)]).await;
    let theirs = list(&db, v, PartFilter::default())
        .await
        .unwrap()
        .into_iter()
        .find(|p| p.part.id == other)
        .unwrap()
        .contents[0]
        .id;
    let missing = theirs + 1000;

    let wrong = edit(&db, v, kit, vec![item("Seal", None)], vec![theirs])
        .await
        .unwrap_err();
    let absent = edit(&db, v, kit, vec![item("Seal", None)], vec![missing])
        .await
        .unwrap_err();

    let say = |e: DomainError, id: i32| e.to_string().replace(&id.to_string(), "N");
    assert!(matches!(wrong, DomainError::NotFound(_)), "{wrong:?}");
    assert_eq!(say(wrong, theirs), say(absent, missing));
    // Nothing was written: the kit kept its item and gained none, and the
    // other kit kept its own.
    assert_eq!(row_count::<part_content::Entity>(&db).await, 2);
}

#[tokio::test]
async fn a_bad_added_item_keeps_the_items_named_for_removal() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let kit = record_kit(&db, v, vec![item("Oil filter", None)]).await;
    let id = list(&db, v, PartFilter::default()).await.unwrap()[0].contents[0].id;

    let err = edit(&db, v, kit, vec![item(" ", None)], vec![id])
        .await
        .unwrap_err();

    assert!(matches!(err, DomainError::Invalid { .. }), "{err:?}");
    assert_eq!(row_count::<part_content::Entity>(&db).await, 1);
}

#[tokio::test]
async fn a_blank_item_or_a_zero_quantity_is_refused_and_writes_nothing() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let kit = record_kit(&db, v, vec![item("Oil filter", None)]).await;
    let zero = NewPartContent {
        quantity: Some(0),
        ..item("Oil filter", None)
    };

    for bad in [item("  ", None), zero] {
        let err = correct(
            &db,
            v,
            kit,
            UpdatePart {
                name: Some("Renamed".into()),
                add_contents: vec![bad.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&err, DomainError::Invalid { field, .. } if field == "add_contents"),
            "{err:?}"
        );
        let err = record(
            &db,
            v,
            NewPart {
                contents: vec![bad],
                ..minimal_part("Another kit", None)
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DomainError::Invalid { .. }), "{err:?}");
    }

    let kept = list(&db, v, PartFilter::default()).await.unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].part.name, "Oil change kit");
    assert_eq!(names(&kept[0]), vec!["Oil filter"]);
}

#[tokio::test]
async fn deleting_a_kit_deletes_its_contents() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let kit = record_kit(&db, v, vec![item("Oil filter", None)]).await;

    delete(&db, v, kit).await.unwrap();

    assert_eq!(row_count::<part_content::Entity>(&db).await, 0);
}

#[tokio::test]
async fn delete_wrong_vehicle_is_byte_identical_to_nonexistent() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let other_vid = seed_vehicle(&db).await;
    let part = create(&db, vid, minimal_part("Mine", None)).await.unwrap();

    let wrong_parent = delete(&db, other_vid, part.id).await.unwrap_err();
    // Compare against the nonexistent-id message for the SAME id: no
    // ownership oracle distinguishing "exists elsewhere" from "not at all".
    let DomainError::NotFound(wrong_parent_msg) = wrong_parent else {
        panic!("expected NotFound");
    };
    assert_eq!(wrong_parent_msg, format!("Part {} not found", part.id));
    // The part survives a wrong-parent delete attempt.
    assert!(get(&db, vid, part.id).await.is_ok());
}

// --- supplied_by ------------------------------------------------------

#[tokio::test]
async fn supplied_by_defaults_to_self_and_can_be_changed() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let made = create(&db, vid, minimal_part("Pads", None)).await.unwrap();
    assert_eq!(made.supplied_by, Supplier::Owner);

    let shop_part = create(
        &db,
        vid,
        NewPart {
            supplied_by: Some(Supplier::Shop),
            ..minimal_part("Fluid", None)
        },
    )
    .await
    .unwrap();
    assert_eq!(shop_part.supplied_by, Supplier::Shop);

    let updated = update(
        &db,
        vid,
        made.id,
        UpdatePart {
            supplied_by: Some(Supplier::Shop),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.supplied_by, Supplier::Shop);
}

#[tokio::test]
async fn a_returned_part_cannot_be_installed() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let record = service_record::Entity::find_by_id(sid)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    let p = seed_returned(&db, vid).await;
    let err = install(&db, vid, p.id, &record, None, None)
        .await
        .unwrap_err();
    assert!(matches!(err, DomainError::BadRequest(_)), "{err:?}");
    let after = get(&db, vid, p.id).await.unwrap();
    assert_eq!(after.status, PartStatus::Returned);
    assert_eq!(after.installed_service_id, None);
}

#[tokio::test]
async fn order_ref_and_received_on_round_trip() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let p = create(
        &db,
        vid,
        NewPart {
            order_ref: Some("A-1".into()),
            ..minimal_part("Rotors", None)
        },
    )
    .await
    .unwrap();
    assert_eq!(p.order_ref.as_deref(), Some("A-1"));
    let updated = update(
        &db,
        vid,
        p.id,
        UpdatePart {
            received: Some(arrived("2026-11-05").into()),
            order_ref: Some(None),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.received_on, Some(date("2026-11-05")));
    assert_eq!(updated.order_ref, None);
}

async fn seed_returned(db: &impl ConnectionTrait, vid: i32) -> part::Model {
    part::ActiveModel {
        vehicle_id: Set(vid),
        name: Set("Rotors".into()),
        status: Set(PartStatus::Returned),
        supplied_by: Set(Supplier::Owner),
        returned_on: Set(Some(date("2026-11-06"))),
        return_reason: Set(Some("wrong size".into())),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap()
}

#[test]
fn returned_cannot_be_set_through_create_or_update() {
    // The status is refused while the arguments are read, before any write.
    let err = NewFitting::from_fields(Some(PartStatus::Returned), Install::default()).unwrap_err();
    assert!(
        matches!(&err, DomainError::BadRequest(m) if m.contains("return_part")),
        "{err:?}"
    );
    let err = Fitting::from_fields(
        Some(PartStatus::Returned),
        InstallPatch::default(),
        ReplacePatch::default(),
    )
    .unwrap_err();
    assert!(
        matches!(&err, DomainError::BadRequest(m) if m.contains("return_part")),
        "{err:?}"
    );
}

#[tokio::test]
async fn a_returned_part_can_only_go_back_to_purchased_and_loses_its_return_fields() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let p = seed_returned(&db, vid).await;
    for status in [PartStatus::Installed, PartStatus::Replaced] {
        let err = update(
            &db,
            vid,
            p.id,
            UpdatePart {
                fitting: fitting(status),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, DomainError::BadRequest(_)),
            "{status}: {err:?}"
        );
    }
    let noted = update(
        &db,
        vid,
        p.id,
        UpdatePart {
            notes: Some(Some("still at the door".into())),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(noted.status, PartStatus::Returned);
    assert_eq!(noted.return_reason.as_deref(), Some("wrong size"));
    let back = update(
        &db,
        vid,
        p.id,
        UpdatePart {
            fitting: fitting(PartStatus::Purchased),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(back.status, PartStatus::Purchased);
    assert_eq!(back.returned_on, None);
    assert_eq!(back.return_reason, None);
    assert_eq!(back.returned_from_need_id, None);
}

#[tokio::test]
async fn a_returned_part_cannot_be_given_install_details() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_returned(&db, vid).await;
    let attempts = [
        UpdatePart {
            fitting: install_patch(InstallPatch {
                service_id: Some(Some(sid)),
                ..InstallPatch::default()
            }),
            ..Default::default()
        },
        UpdatePart {
            fitting: install_patch(InstallPatch {
                date: Some(Some(date("2026-11-10"))),
                ..InstallPatch::default()
            }),
            ..Default::default()
        },
        UpdatePart {
            fitting: install_patch(InstallPatch {
                odometer: Some(Some(50_000)),
                ..InstallPatch::default()
            }),
            ..Default::default()
        },
    ];
    for attempt in attempts {
        let err = update(&db, vid, p.id, attempt).await.unwrap_err();
        assert!(matches!(err, DomainError::BadRequest(_)), "{err:?}");
    }
    let cleared = update(
        &db,
        vid,
        p.id,
        UpdatePart {
            fitting: install_patch(InstallPatch {
                date: Some(None),
                ..InstallPatch::default()
            }),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(cleared.status, PartStatus::Returned);
}

async fn seed_installed(db: &DatabaseConnection, vid: i32, sid: i32) -> part::Model {
    create(
        db,
        vid,
        NewPart {
            fitting: NewFitting::Installed(Install {
                service_id: Some(sid),
                date: Some(date("2024-01-01")),
                odometer: Some(40_000),
                ..Install::default()
            }),
            ..minimal_part("Brake pads", None)
        },
    )
    .await
    .unwrap()
}

fn to_purchased() -> UpdatePart {
    UpdatePart {
        fitting: fitting(PartStatus::Purchased),
        ..Default::default()
    }
}

#[tokio::test]
async fn correcting_an_installed_part_to_purchased_clears_its_install_details() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_installed(&db, vid, sid).await;

    let updated = update(&db, vid, p.id, to_purchased()).await.unwrap();
    assert_eq!(updated.status, PartStatus::Purchased);
    assert_eq!(updated.installed_service_id, None);
    assert_eq!(updated.installed_date, None);
    assert_eq!(updated.installed_odometer, None);

    // The service no longer holds the part, so deleting it leaves the
    // part as the correction left it.
    super::super::service_record::delete(&db, vid, sid, super::super::service_record::UNDO)
        .await
        .unwrap();
    let after = get(&db, vid, p.id).await.unwrap();
    assert_eq!(after.status, PartStatus::Purchased);
    assert_eq!(after.installed_date, None);
}

#[tokio::test]
async fn correcting_a_replaced_part_to_purchased_clears_its_install_and_replace_details() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_installed(&db, vid, sid).await;
    update(
        &db,
        vid,
        p.id,
        UpdatePart {
            fitting: Fitting::Replaced(
                InstallPatch::default(),
                ReplacePatch {
                    date: Some(Some(date("2025-01-01"))),
                    odometer: Some(Some(50_000)),
                },
            ),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let updated = update(&db, vid, p.id, to_purchased()).await.unwrap();
    assert_eq!(updated.status, PartStatus::Purchased);
    assert_eq!(updated.installed_service_id, None);
    assert_eq!(updated.installed_date, None);
    assert_eq!(updated.installed_odometer, None);
    assert_eq!(updated.replaced_date, None);
    assert_eq!(updated.replaced_odometer, None);
}

#[tokio::test]
async fn a_purchased_part_takes_no_install_or_replacement_details() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let p = create(&db, vid, minimal_part("Wiper", None)).await.unwrap();
    let attempts = [
        install_patch(InstallPatch {
            date: Some(Some(date("2024-01-01"))),
            ..InstallPatch::default()
        }),
        Fitting::Keep(
            InstallPatch::default(),
            ReplacePatch {
                odometer: Some(Some(9_000)),
                ..ReplacePatch::default()
            },
        ),
    ];
    for attempt in attempts {
        let err = update(
            &db,
            vid,
            p.id,
            UpdatePart {
                fitting: attempt,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            format!(
                "Part {} is purchased, so it takes no install or replacement details; set its \
                 status to installed or replaced with them",
                p.id
            )
        );
    }
    let after = get(&db, vid, p.id).await.unwrap();
    assert_eq!(PartState::of(&after).unwrap(), PartState::Purchased);

    // Clearing a detail the part does not hold changes nothing.
    let cleared = update(
        &db,
        vid,
        p.id,
        UpdatePart {
            fitting: install_patch(InstallPatch {
                date: Some(None),
                ..InstallPatch::default()
            }),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(cleared.status, PartStatus::Purchased);

    // A new part with install details names its status.
    let err = NewFitting::from_fields(
        None,
        Install {
            date: Some(date("2024-01-01")),
            ..Install::default()
        },
    )
    .unwrap_err();
    assert!(matches!(err, DomainError::BadRequest(_)), "{err:?}");
}

#[tokio::test]
async fn going_back_to_purchased_refuses_contradicting_details() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_installed(&db, vid, sid).await;

    for (install, replace) in [
        (
            InstallPatch {
                odometer: Some(Some(41_000)),
                ..InstallPatch::default()
            },
            ReplacePatch::default(),
        ),
        (
            InstallPatch::default(),
            ReplacePatch {
                date: Some(Some(date("2025-01-01"))),
                ..ReplacePatch::default()
            },
        ),
    ] {
        let err = Fitting::from_fields(Some(PartStatus::Purchased), install, replace).unwrap_err();
        assert!(matches!(err, DomainError::BadRequest(_)), "{err:?}");
    }
    let err = update(
        &db,
        vid,
        p.id,
        UpdatePart {
            received: Some(None),
            ..to_purchased()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, DomainError::BadRequest(_)), "{err:?}");
    let after = get(&db, vid, p.id).await.unwrap();
    assert_eq!(after.status, PartStatus::Installed);
    assert_eq!(after.installed_odometer, Some(40_000));
}

#[tokio::test]
async fn a_part_off_the_car_reads_received() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_installed(&db, vid, sid).await;
    assert_eq!(p.received_on, None);
    let updated = update(&db, vid, p.id, to_purchased()).await.unwrap();
    assert_eq!(
        updated.received_on,
        Some(date("2024-01-01")),
        "the install date"
    );

    let held = create(
        &db,
        vid,
        NewPart {
            ..minimal_part("Wiper", Some(sid))
        },
    )
    .await
    .unwrap();
    let updated = update(
        &db,
        vid,
        held.id,
        UpdatePart {
            received: Some(arrived("2023-12-20").into()),
            ..to_purchased()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        updated.received_on,
        Some(date("2023-12-20")),
        "the date sent"
    );

    let bulb = create(
        &db,
        vid,
        NewPart {
            ..minimal_part("Bulb", Some(sid))
        },
    )
    .await
    .unwrap();
    let updated = update(&db, vid, bulb.id, to_purchased()).await.unwrap();
    assert_eq!(updated.received_on, Some(crate::services::today()), "today");

    // A part is never received before it was bought.
    let late = create(
        &db,
        vid,
        NewPart {
            fitting: NewFitting::Installed(Install {
                service_id: Some(sid),
                date: Some(date("2024-01-01")),
                odometer: None,
                ..Install::default()
            }),
            purchase_date: Some(date("2024-03-01")),
            ..minimal_part("Fuse", None)
        },
    )
    .await
    .unwrap();
    let updated = update(&db, vid, late.id, to_purchased()).await.unwrap();
    assert_eq!(updated.received_on, Some(date("2024-03-01")));
}

#[tokio::test]
async fn a_shop_part_cannot_go_back_to_purchased() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    for status in [PartStatus::Installed, PartStatus::Replaced] {
        let shop = create(
            &db,
            vid,
            NewPart {
                supplied_by: Some(Supplier::Shop),
                fitting: NewFitting::from_fields(
                    Some(status),
                    Install {
                        service_id: Some(sid),
                        ..Install::default()
                    },
                )
                .unwrap(),
                ..minimal_part("Wiper blades", None)
            },
        )
        .await
        .unwrap();
        let err = update(&db, vid, shop.id, to_purchased()).await.unwrap_err();
        assert!(
            matches!(err, DomainError::BadRequest(_)),
            "{status}: {err:?}"
        );
        assert_eq!(get(&db, vid, shop.id).await.unwrap().status, status);

        // Saying the owner supplied it makes the part the owner's to hold.
        let owned = update(
            &db,
            vid,
            shop.id,
            UpdatePart {
                supplied_by: Some(Supplier::Owner),
                ..to_purchased()
            },
        )
        .await
        .unwrap();
        assert_eq!(owned.status, PartStatus::Purchased);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_records_and_deletes_all_succeed() {
    let (_dir, pools) = crate::test_support::race_pools().await;
    let first = &pools[0];
    let v = seed_vehicle(first).await;
    let mut ids = Vec::new();
    for i in 0..pools.len() * 2 {
        ids.push(
            create(first, v, minimal_part(&format!("Part {i}"), None))
                .await
                .unwrap()
                .id,
        );
    }
    let results = crate::test_support::race(&pools, |i, db| {
        let id = ids[i];
        async move {
            if i % 2 == 0 {
                create(&db, v, minimal_part("New part", None))
                    .await
                    .map(|_| ())
            } else {
                delete(&db, v, id).await
            }
        }
    })
    .await;
    assert!(results.iter().all(Result::is_ok), "{results:?}");
}

async fn refit(
    db: &DatabaseConnection,
    vid: i32,
    id: i32,
    fitting: Fitting,
) -> DomainResult<part::Model> {
    update(
        db,
        vid,
        id,
        UpdatePart {
            fitting,
            ..Default::default()
        },
    )
    .await
}

fn replace(
    date_sent: Option<Option<chrono::NaiveDate>>,
    odometer: Option<Option<i32>>,
) -> ReplacePatch {
    ReplacePatch {
        date: date_sent,
        odometer,
    }
}

#[tokio::test]
async fn each_state_reads_back_as_written() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let install = Install {
        service_id: Some(sid),
        date: Some(date("2024-01-01")),
        odometer: Some(40_000),
        ..Install::default()
    };
    let need_part = create(&db, vid, minimal_part("Pads", None)).await.unwrap();
    for state in [
        PartState::Purchased,
        PartState::Installed(install),
        PartState::Installed(Install::default()),
        PartState::Replaced {
            install,
            on: Some(date("2025-01-01")),
            odometer: Some(50_000),
        },
        PartState::Replaced {
            install: Install::default(),
            on: None,
            odometer: None,
        },
        PartState::Returned {
            on: date("2026-11-06"),
            reason: "wrong size".into(),
            need_id: None,
        },
    ] {
        let mut active: part::ActiveModel = need_part.clone().into();
        state.clone().write(&mut active);
        let stored = active.update(&db).await.unwrap();
        assert_eq!(PartState::of(&stored).unwrap(), state);
        // The reply keeps the flat keys.
        let json = serde_json::to_value(view(&db, stored).await.unwrap()).unwrap();
        for key in [
            "status",
            "installed_service_id",
            "installed_date",
            "replaced_date",
            "returned_on",
            "return_reason",
        ] {
            assert!(json.get(key).is_some(), "{key} in {json}");
        }
    }
}

#[tokio::test]
async fn a_row_no_state_fits_reads_as_an_internal_error() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let p = create(&db, vid, minimal_part("Pads", None)).await.unwrap();
    let unreadable = [
        part::Model {
            installed_date: Some(date("2024-01-01")),
            ..p.clone()
        },
        part::Model {
            status: PartStatus::Installed,
            replaced_odometer: Some(1),
            ..p.clone()
        },
        part::Model {
            status: PartStatus::Returned,
            returned_on: Some(date("2024-01-01")),
            ..p.clone()
        },
        part::Model {
            return_reason: Some("wrong".into()),
            ..p.clone()
        },
    ];
    for row in unreadable {
        let err = PartState::of(&row).unwrap_err();
        assert!(
            matches!(&err, DomainError::Internal(m) if m.starts_with(&format!("part {} is", p.id))),
            "{err:?}"
        );
    }
}

#[tokio::test]
async fn an_installed_part_takes_replacement_details_only_as_replaced() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_installed(&db, vid, sid).await;
    let err = refit(
        &db,
        vid,
        p.id,
        Fitting::Keep(
            InstallPatch::default(),
            replace(Some(Some(date("2025-01-01"))), None),
        ),
    )
    .await
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        format!(
            "Part {} is installed, so it takes no replacement details; set its status to replaced \
             with them",
            p.id
        )
    );
    let err = Fitting::from_fields(
        Some(PartStatus::Installed),
        InstallPatch::default(),
        replace(None, Some(Some(50_000))),
    )
    .unwrap_err();
    assert!(matches!(err, DomainError::BadRequest(_)), "{err:?}");

    let replaced = refit(
        &db,
        vid,
        p.id,
        Fitting::Replaced(
            InstallPatch::default(),
            replace(Some(Some(date("2025-01-01"))), None),
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        PartState::of(&replaced).unwrap(),
        PartState::Replaced {
            install: Install {
                service_id: Some(sid),
                date: Some(date("2024-01-01")),
                odometer: Some(40_000),
                ..Install::default()
            },
            on: Some(date("2025-01-01")),
            odometer: None,
        }
    );
}

#[tokio::test]
async fn a_replaced_part_goes_back_to_installed_only_with_its_replacement_cleared() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_installed(&db, vid, sid).await;
    refit(
        &db,
        vid,
        p.id,
        Fitting::Replaced(
            InstallPatch::default(),
            replace(Some(Some(date("2025-01-01"))), Some(Some(50_000))),
        ),
    )
    .await
    .unwrap();
    let to_installed = |replace_sent| {
        Fitting::from_fields(
            Some(PartStatus::Installed),
            InstallPatch::default(),
            replace_sent,
        )
        .unwrap()
    };
    for half in [
        replace(None, None),
        replace(Some(None), None),
        replace(None, Some(None)),
    ] {
        let err = refit(&db, vid, p.id, to_installed(half)).await.unwrap_err();
        assert_eq!(
            err.to_string(),
            format!(
                "Part {} was replaced; clear its replacement date and odometer in the same change \
                 to set it back to installed",
                p.id
            )
        );
    }
    let back = refit(
        &db,
        vid,
        p.id,
        to_installed(replace(Some(None), Some(None))),
    )
    .await
    .unwrap();
    assert_eq!(back.status, PartStatus::Installed);
    assert_eq!((back.replaced_date, back.replaced_odometer), (None, None));
    assert_eq!(back.installed_service_id, Some(sid));
}

#[tokio::test]
async fn a_service_installing_a_replaced_part_clears_its_replacement() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let first = seed_service(&db, vid).await;
    let p = seed_replaced(&db, vid, first).await;
    let second = service_by_id(&db, seed_service(&db, vid).await).await;
    install(&db, vid, p.id, &second, None, None).await.unwrap();
    let after = get(&db, vid, p.id).await.unwrap();
    assert_eq!(
        PartState::of(&after).unwrap(),
        PartState::Installed(Install {
            service_id: Some(second.id),
            date: Some(date("2024-01-01")),
            odometer: Some(40_000),
            ..Install::default()
        }),
        "the stored odometer is kept"
    );
}

#[tokio::test]
async fn the_service_that_installed_a_replaced_part_leaves_it_replaced() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_replaced(&db, vid, sid).await;
    let record = service_by_id(&db, sid).await;
    install(&db, vid, p.id, &record, None, None).await.unwrap();
    let after = get(&db, vid, p.id).await.unwrap();
    assert_eq!(
        PartState::of(&after).unwrap(),
        PartState::Replaced {
            install: Install {
                service_id: Some(sid),
                date: Some(date("2024-01-01")),
                odometer: Some(40_000),
                ..Install::default()
            },
            on: Some(date("2025-01-01")),
            odometer: None,
        }
    );
}

async fn service_by_id(db: &DatabaseConnection, id: i32) -> service_record::Model {
    service_record::Entity::find_by_id(id)
        .one(db)
        .await
        .unwrap()
        .unwrap()
}

// A part `sid` installed that a later service replaced on 2025-01-01.
async fn seed_replaced(db: &DatabaseConnection, vid: i32, sid: i32) -> part::Model {
    let p = seed_installed(db, vid, sid).await;
    refit(
        db,
        vid,
        p.id,
        Fitting::Replaced(
            InstallPatch::default(),
            replace(Some(Some(date("2025-01-01"))), None),
        ),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn a_part_is_never_received_before_it_was_bought() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let p = create(
        &db,
        vid,
        NewPart {
            purchase_date: Some(date("2026-11-05")),
            ..minimal_part("Rotors", None)
        },
    )
    .await
    .unwrap();
    let early = UpdatePart {
        received: Some(arrived("2026-11-04").into()),
        ..Default::default()
    };
    let err = update(&db, vid, p.id, early).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        "received_on: is before the purchase date 2026-11-05; correct the purchase date first if \
         it is wrong"
    );
    update(
        &db,
        vid,
        p.id,
        UpdatePart {
            received: Some(arrived("2026-11-05").into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    // A later purchase date is refused against the stored arrival.
    let err = update(
        &db,
        vid,
        p.id,
        UpdatePart {
            purchase_date: Some(Some(date("2026-11-06"))),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "received_on: is before the purchase date 2026-11-06; correct the purchase date first if \
         it is wrong"
    );
    assert_eq!(
        get(&db, vid, p.id).await.unwrap().purchase_date,
        Some(date("2026-11-05"))
    );
}

// The column's default is 'USD', and no part names a currency.
#[tokio::test]
async fn a_new_part_stores_no_currency() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let created = create(&db, vid, minimal_part("Wiper blade", None))
        .await
        .unwrap();
    let stored = part::Entity::find_by_id(created.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.cost_currency, None);
}

const WARRANTY_TODAY: &str = "2026-11-24";

async fn part_with_warranty(
    db: &DatabaseConnection,
    vehicle_id: i32,
    name: &str,
    expires_on: Option<&str>,
    expires_miles: Option<i32>,
) -> i32 {
    create(
        db,
        vehicle_id,
        NewPart {
            warranty_expires_on: expires_on.map(date),
            warranty_expires_miles: expires_miles,
            ..minimal_part(name, None)
        },
    )
    .await
    .unwrap()
    .id
}

async fn names_on(
    db: &DatabaseConnection,
    vehicle_id: i32,
    under_warranty: Option<bool>,
) -> Vec<String> {
    let filter = PartFilter {
        under_warranty,
        ..Default::default()
    };
    let mut names: Vec<String> = list_on(db, vehicle_id, filter, date(WARRANTY_TODAY))
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.view.part.name)
        .collect();
    names.sort();
    names
}

// The vehicle has no odometer reading, so its estimated mileage is its
// purchase mileage, 50,000.
#[tokio::test]
async fn under_warranty_lists_the_parts_whose_every_bound_holds() {
    let db = test_db().await;
    let v = crate::test_support::VehicleFixture::new()
        .purchase_mileage(50_000)
        .insert_id(&db)
        .await;
    for (name, on, miles) in [
        ("date ahead", Some("2027-11-24"), None),
        ("date today", Some(WARRANTY_TODAY), None),
        ("date behind", Some("2026-11-23"), None),
        ("miles ahead", None, Some(60_000)),
        ("miles behind", None, Some(49_999)),
        ("both hold", Some("2027-11-24"), Some(60_000)),
        ("date gone miles hold", Some("2020-01-01"), Some(60_000)),
        ("date holds miles gone", Some("2027-11-24"), Some(40_000)),
        ("no bound", None, None),
    ] {
        part_with_warranty(&db, v, name, on, miles).await;
    }

    assert_eq!(
        names_on(&db, v, Some(true)).await,
        ["both hold", "date ahead", "date today", "miles ahead"]
    );
    assert_eq!(
        names_on(&db, v, Some(false)).await,
        [
            "date behind",
            "date gone miles hold",
            "date holds miles gone",
            "miles behind",
            "no bound"
        ]
    );
    assert_eq!(names_on(&db, v, None).await.len(), 9);
}

#[tokio::test]
async fn under_warranty_leaves_out_a_part_that_is_replaced_or_returned() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let ahead = Some("2027-11-24");
    part_with_warranty(&db, v, "purchased", ahead, None).await;
    let installed = part_with_warranty(&db, v, "installed", ahead, None).await;
    let replaced = part_with_warranty(&db, v, "replaced", ahead, None).await;
    let returned = part_with_warranty(&db, v, "returned", ahead, None).await;
    for (id, status) in [
        (installed, PartStatus::Installed),
        (replaced, PartStatus::Replaced),
    ] {
        let change = UpdatePart {
            fitting: fitting(status),
            ..Default::default()
        };
        update(&db, v, id, change).await.unwrap();
    }
    // A return made through `mark_returned` needs a need, which this test has
    // no use for, so the row is written directly.
    part::ActiveModel {
        id: Set(returned),
        status: Set(PartStatus::Returned),
        returned_on: Set(Some(date("2026-11-01"))),
        return_reason: Set(Some("wrong size".into())),
        ..Default::default()
    }
    .update(&db)
    .await
    .unwrap();

    assert_eq!(
        names_on(&db, v, Some(true)).await,
        ["installed", "purchased"]
    );
    assert_eq!(
        names_on(&db, v, Some(false)).await,
        ["replaced", "returned"]
    );

    // The warranty value reads the bounds alone, whatever the status.
    let listed = list_on(&db, v, PartFilter::default(), date(WARRANTY_TODAY))
        .await
        .unwrap();
    assert!(listed.iter().all(|p| p.warranty.as_ref().unwrap().in_force));
}

#[tokio::test]
async fn a_listed_part_carries_what_is_left_of_its_warranty() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    crate::entities::mileage_log::ActiveModel {
        vehicle_id: Set(v),
        mileage: Set(48_500),
        recorded_at: Set(date(WARRANTY_TODAY)),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();
    part_with_warranty(&db, v, "Battery", Some("2026-12-24"), Some(60_000)).await;
    part_with_warranty(&db, v, "Wipers", None, None).await;

    let listed = list_on(&db, v, PartFilter::default(), date(WARRANTY_TODAY))
        .await
        .unwrap();
    let json = serde_json::to_value(&listed).unwrap();
    let battery = &json[1];
    assert_eq!(battery["name"], "Battery");
    assert_eq!(
        battery["warranty"],
        serde_json::json!({
            "in_force": true,
            "date_passed": false,
            "mileage_passed": false,
            "days_left": 30,
            "miles_left": 11_500,
            "judged_at_miles": 48_500
        })
    );
    assert_eq!(battery["contents"], serde_json::json!([]));
    let wipers = &json[0];
    assert_eq!(wipers["name"], "Wipers");
    assert!(wipers.get("warranty").is_none(), "{wipers}");
}

#[tokio::test]
async fn list_on_a_missing_vehicle_is_not_found() {
    let db = test_db().await;
    let err = list_on(&db, 999, PartFilter::default(), date(WARRANTY_TODAY))
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "Vehicle 999 not found");
}

#[tokio::test]
async fn list_limit_keeps_the_most_recently_recorded_after_the_other_filters() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let ahead = Some("2027-11-24");
    part_with_warranty(&db, v, "first", ahead, None).await;
    part_with_warranty(&db, v, "second", None, None).await;
    part_with_warranty(&db, v, "third", ahead, None).await;
    part_with_warranty(&db, v, "fourth", None, None).await;
    let names = |filter: PartFilter| {
        let db = &db;
        async move {
            list_on(db, v, filter, date(WARRANTY_TODAY))
                .await
                .unwrap()
                .into_iter()
                .map(|p| p.view.part.name)
                .collect::<Vec<_>>()
        }
    };

    let newest_two = PartFilter {
        limit: Some(2),
        ..Default::default()
    };
    assert_eq!(names(newest_two).await, ["fourth", "third"]);
    let newest_covered = PartFilter {
        under_warranty: Some(true),
        limit: Some(1),
        ..Default::default()
    };
    assert_eq!(names(newest_covered).await, ["third"]);
}

#[tokio::test]
async fn list_refuses_a_limit_of_zero() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let filter = PartFilter {
        limit: Some(0),
        ..Default::default()
    };
    let err = list_on(&db, v, filter, date(WARRANTY_TODAY))
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "limit: must be at least 1");
}

async fn ordered(
    db: &DatabaseConnection,
    v: i32,
    name: &str,
    order_ref: Option<&str>,
) -> WrittenPart {
    record(
        db,
        v,
        NewPart {
            order_ref: order_ref.map(str::to_owned),
            part_number: Some("34116-1".into()),
            ..minimal_part(name, None)
        },
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn a_part_on_an_order_lists_the_others_on_that_order_on_any_vehicle() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let other = crate::test_support::VehicleFixture::new()
        .name("Second car")
        .insert_id(&db)
        .await;
    let first = ordered(&db, v, "Front rotor", Some("ORD-1001")).await;
    assert_empty(&first.same_order_parts);

    let second = ordered(&db, other, "Rear rotor", Some("ORD-1001")).await;
    assert_eq!(
        second.same_order_parts,
        [SameOrderPart {
            part_id: first.view.part.id,
            vehicle_id: v,
            vehicle_name: "Car".into(),
            name: "Front rotor".into(),
            part_number: Some("34116-1".into()),
            status: PartStatus::Purchased,
        }]
    );

    let third = ordered(&db, v, "Pads", Some("ORD-1001")).await;
    let ids: Vec<i32> = third.same_order_parts.iter().map(|p| p.part_id).collect();
    assert_eq!(ids, [first.view.part.id, second.view.part.id]);
}

#[tokio::test]
async fn the_order_comparison_ignores_ascii_case_and_surrounding_spaces() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let first = ordered(&db, v, "Front rotor", Some("Ord-77")).await;
    let second = ordered(&db, v, "Rear rotor", Some("  ORD-77 ")).await;
    assert_eq!(second.same_order_parts.len(), 1);
    assert_eq!(second.same_order_parts[0].part_id, first.view.part.id);
    assert_empty(
        &ordered(&db, v, "Pads", Some("ORD-770"))
            .await
            .same_order_parts,
    );
}

#[tokio::test]
async fn a_blank_or_missing_order_matches_nothing() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    ordered(&db, v, "A", None).await;
    ordered(&db, v, "B", Some("   ")).await;
    assert_empty(&ordered(&db, v, "C", None).await.same_order_parts);
    assert_empty(&ordered(&db, v, "D", Some("  ")).await.same_order_parts);
    assert_empty(&on_same_orders(&db, [Some(" "), None], &[]).await.unwrap());
}

#[tokio::test]
async fn correcting_the_order_reference_lists_the_other_parts_on_it() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let first = ordered(&db, v, "Front rotor", Some("ORD-5")).await;
    let second = ordered(&db, v, "Rear rotor", None).await;
    let set = |order_ref: Option<Option<String>>| UpdatePart {
        order_ref,
        ..Default::default()
    };

    let renamed = correct(&db, v, second.view.part.id, set(None))
        .await
        .unwrap();
    assert_empty(&renamed.same_order_parts);

    let matched = correct(&db, v, second.view.part.id, set(Some(Some("ord-5".into()))))
        .await
        .unwrap();
    assert_eq!(matched.same_order_parts.len(), 1);
    assert_eq!(matched.same_order_parts[0].part_id, first.view.part.id);

    let cleared = correct(&db, v, second.view.part.id, set(Some(None)))
        .await
        .unwrap();
    assert_empty(&cleared.same_order_parts);
}

#[tokio::test]
async fn the_order_comparison_strips_the_same_characters_on_both_sides() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    // Each stored reference is padded or cased differently from the clean one
    // a later write sends, and the other way round.
    let stored = [
        ordered(&db, v, "Newline", Some("ORD-8\n"))
            .await
            .view
            .part
            .id,
        ordered(&db, v, "Tabs", Some("\tord-8\t"))
            .await
            .view
            .part
            .id,
        ordered(&db, v, "Mixed", Some(" \r\nOrd-8 \t"))
            .await
            .view
            .part
            .id,
    ];
    let clean = ordered(&db, v, "Clean", Some("ORD-8")).await;
    let ids: Vec<i32> = clean.same_order_parts.iter().map(|p| p.part_id).collect();
    assert_eq!(ids, stored);

    let padded = ordered(&db, v, "Padded", Some("\t Ord-8\r\n")).await;
    let ids: Vec<i32> = padded.same_order_parts.iter().map(|p| p.part_id).collect();
    assert_eq!(ids, [stored[0], stored[1], stored[2], clean.view.part.id]);

    let other = ordered(&db, v, "Other", Some("ORD-80\n")).await;
    assert_empty(&other.same_order_parts);
}

#[tokio::test]
async fn list_filters_by_the_installing_service_and_the_order() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let other = seed_vehicle(&db).await;
    let service = seed_service(&db, v).await;
    let other_service = seed_service(&db, other).await;
    let installed = create(&db, v, minimal_part("Pads", Some(service)))
        .await
        .unwrap();
    let bought = ordered(&db, v, "Rotors", Some("ORD-12")).await;
    ordered(&db, v, "Wipers", None).await;
    let ids =
        |listed: Vec<ListedPart>| -> Vec<i32> { listed.iter().map(|p| p.view.part.id).collect() };
    let filter = |installed_service_id, order_ref: Option<&str>| PartFilter {
        installed_service_id,
        order_ref: order_ref.map(str::to_owned),
        ..Default::default()
    };
    let on = date("2026-11-13");

    let by_service = list_on(&db, v, filter(Some(service), None), on)
        .await
        .unwrap();
    assert_eq!(ids(by_service), [installed.id]);
    // Another vehicle's service matches nothing, as a missing one does.
    assert_empty(
        &list_on(&db, v, filter(Some(other_service), None), on)
            .await
            .unwrap(),
    );
    assert_empty(
        &list_on(&db, v, filter(Some(9_999), None), on)
            .await
            .unwrap(),
    );

    let by_order = list_on(&db, v, filter(None, Some("  ord-12")), on)
        .await
        .unwrap();
    assert_eq!(ids(by_order), [bought.view.part.id]);
    assert_empty(
        &list_on(&db, v, filter(None, Some("ORD-1")), on)
            .await
            .unwrap(),
    );
    assert_empty(&list_on(&db, v, filter(None, Some("  ")), on).await.unwrap());
    // The filter strips the padding and the case the write comparison does.
    let padded = ordered(&db, v, "Padded", Some("\tORD-9\r\n")).await;
    for key in ["ord-9", " ORD-9\n", "\tOrd-9 "] {
        let found = list_on(&db, v, filter(None, Some(key)), on).await.unwrap();
        assert_eq!(ids(found), [padded.view.part.id], "{key:?}");
    }
    // The order filter stays inside the vehicle.
    assert_empty(
        &list_on(&db, other, filter(None, Some("ORD-12")), on)
            .await
            .unwrap(),
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one part for each way a status is dated"
)]
async fn a_short_row_carries_the_day_its_status_records() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let service = seed_service(&db, v).await;
    let day = |s: &str| Some(date(s));
    let with = |name: &str, fitting: NewFitting| NewPart {
        purchase_date: day("2024-02-01"),
        fitting,
        ..minimal_part(name, None)
    };
    record(&db, v, with("Bought", NewFitting::Purchased))
        .await
        .unwrap();
    record(
        &db,
        v,
        with(
            "Fitted on a day",
            NewFitting::Installed(Install {
                service_id: Some(service),
                date: day("2024-03-05"),
                odometer: None,
                ..Install::default()
            }),
        ),
    )
    .await
    .unwrap();
    // The service seeded above is dated 2024-01-01.
    record(
        &db,
        v,
        with(
            "Fitted at a service",
            NewFitting::Installed(Install {
                service_id: Some(service),
                date: None,
                odometer: None,
                ..Install::default()
            }),
        ),
    )
    .await
    .unwrap();
    let never_dated = NewPart {
        purchase_date: None,
        ..minimal_part("Undated", None)
    };
    record(&db, v, never_dated).await.unwrap();
    let replaced = record(&db, v, with("Swapped", NewFitting::Purchased))
        .await
        .unwrap();
    update(
        &db,
        v,
        replaced.view.part.id,
        UpdatePart {
            fitting: Fitting::from_fields(
                Some(PartStatus::Installed),
                InstallPatch {
                    date: Some(day("2024-04-01")),
                    ..Default::default()
                },
                ReplacePatch::default(),
            )
            .unwrap(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    update(
        &db,
        v,
        replaced.view.part.id,
        UpdatePart {
            fitting: Fitting::from_fields(
                Some(PartStatus::Replaced),
                InstallPatch::default(),
                ReplacePatch {
                    date: Some(day("2024-09-09")),
                    ..Default::default()
                },
            )
            .unwrap(),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let PartList::Short(rows) = list_detail_on(
        &db,
        v,
        PartFilter::default(),
        Detail::Short,
        date("2026-11-13"),
    )
    .await
    .unwrap() else {
        panic!("short detail answers short rows");
    };
    let days: Vec<(&str, Option<NaiveDate>)> = rows
        .iter()
        .map(|r| (r.name.as_str(), r.status_on))
        .collect();
    assert_eq!(
        days,
        [
            ("Swapped", day("2024-09-09")),
            ("Undated", None),
            ("Fitted at a service", day("2024-01-01")),
            ("Fitted on a day", day("2024-03-05")),
            ("Bought", day("2024-02-01")),
        ]
    );
}

#[tokio::test]
async fn a_returned_parts_short_row_is_dated_by_its_return() {
    let db = test_db().await;
    let v = seed_vehicle(&db).await;
    let part = ordered(&db, v, "Wrong rotor", None).await;
    let mut active: part::ActiveModel = part.view.part.clone().into();
    active.status = Set(PartStatus::Returned);
    active.returned_on = Set(Some(date("2024-05-05")));
    active.return_reason = Set(Some("Wrong size".into()));
    active.update(&db).await.unwrap();

    let PartList::Short(rows) = list_detail_on(
        &db,
        v,
        PartFilter::default(),
        Detail::Short,
        date("2026-11-13"),
    )
    .await
    .unwrap() else {
        panic!("short detail answers short rows");
    };
    assert_eq!(rows[0].status, PartStatus::Returned);
    assert_eq!(rows[0].status_on, Some(date("2024-05-05")));
}

#[tokio::test]
async fn a_correction_can_receive_a_part_on_an_unknown_day_and_clear_it() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let part = create(&db, vid, minimal_part("Wiper", None)).await.unwrap();
    assert!(!part.received);

    let held = update(
        &db,
        vid,
        part.id,
        UpdatePart {
            received: Some(Some(Arrival::UnknownDay)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(held.received);
    assert_eq!(held.received_on, None);
    assert_eq!(Receipt::of(&held), Receipt::Received(Arrival::UnknownDay));

    // A correction that leaves the receipt out keeps it.
    let renamed = update(
        &db,
        vid,
        part.id,
        UpdatePart {
            name: Some("Wiper blade".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(renamed.received);

    let cleared = update(
        &db,
        vid,
        part.id,
        UpdatePart {
            received: Some(None),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(!cleared.received);
    assert_eq!(cleared.received_on, None);
}

#[tokio::test]
async fn an_unknown_day_keeps_its_place_when_a_part_goes_back_to_purchased() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_installed(&db, vid, sid).await;
    update(
        &db,
        vid,
        p.id,
        UpdatePart {
            received: Some(Some(Arrival::UnknownDay)),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let back = update(&db, vid, p.id, to_purchased()).await.unwrap();
    assert_eq!(back.status, PartStatus::Purchased);
    assert!(back.received);
    assert_eq!(
        back.received_on, None,
        "a part that has arrived on no known day does not take the install date"
    );
}

#[tokio::test]
async fn a_day_on_a_part_that_has_not_arrived_is_refused_by_the_table() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let part = create(&db, vid, minimal_part("Wiper", None)).await.unwrap();
    // No service writes this state, so the check is tried with raw SQL.
    let err = db
        .execute_unprepared(&format!(
            "UPDATE parts SET received_on = '2026-11-05' WHERE id = {}",
            part.id
        ))
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("parts_day_while_received"),
        "{err}"
    );
}

#[tokio::test]
async fn a_receipt_reads_from_its_columns_and_prints_its_day() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let mut p = create(&db, vid, minimal_part("Wiper", None)).await.unwrap();
    assert_eq!(Receipt::of(&p), Receipt::NotReceived);
    assert_eq!(Receipt::NotReceived.day_text(), None);
    p.received = true;
    assert_eq!(Receipt::of(&p), Receipt::Received(Arrival::UnknownDay));
    assert_eq!(Receipt::of(&p).day_text().as_deref(), Some("day unknown"));
    p.received_on = Some(date("2026-11-05"));
    let on = Receipt::of(&p);
    assert_eq!(on, Receipt::Received(arrived("2026-11-05")));
    assert_eq!(on.day_text().as_deref(), Some("2026-11-05"));
    assert_eq!(on.sentence().as_deref(), Some("received on 2026-11-05"));
    assert_eq!(Receipt::NotReceived.sentence(), None);
    p.received = false;
    // A day with no arrival cannot be stored; it reads as received on the day.
    assert_eq!(Receipt::of(&p), on);
}

// ---- how an install is known ----

async fn seed_fitted(
    db: &DatabaseConnection,
    vid: i32,
    sid: i32,
    how_known: HowKnown,
) -> part::Model {
    create(
        db,
        vid,
        NewPart {
            fitting: NewFitting::Installed(Install {
                service_id: Some(sid),
                date: Some(date("2024-01-01")),
                odometer: Some(40_000),
                how_known,
            }),
            ..minimal_part("Brake pads", None)
        },
    )
    .await
    .unwrap()
}

fn basis_patch(
    basis: Option<Option<InstallBasis>>,
    verified_on: Option<Option<chrono::NaiveDate>>,
) -> Fitting {
    install_patch(InstallPatch {
        basis,
        verified_on,
        ..InstallPatch::default()
    })
}

fn invalid_field(err: &DomainError) -> &str {
    match err {
        DomainError::Invalid { field, .. } => field,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[tokio::test]
async fn a_new_part_stores_the_basis_it_is_given() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_fitted(&db, vid, sid, HowKnown::InvoiceMentionsCustomerParts).await;
    assert_eq!(
        p.install_basis,
        Some(InstallBasis::InvoiceMentionsCustomerParts)
    );
    assert_eq!(p.install_verified_on, None);
    assert_eq!(
        HowKnown::of(&get(&db, vid, p.id).await.unwrap()),
        HowKnown::InvoiceMentionsCustomerParts
    );
}

#[tokio::test]
async fn a_part_records_that_the_owner_checked_it_with_or_without_a_day() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_fitted(&db, vid, sid, HowKnown::NotRecorded).await;
    let no_day = refit(
        &db,
        vid,
        p.id,
        basis_patch(Some(Some(InstallBasis::OwnerVerified)), None),
    )
    .await
    .unwrap();
    assert_eq!(HowKnown::of(&no_day), HowKnown::OwnerVerified(None));
    let with_day = refit(
        &db,
        vid,
        p.id,
        basis_patch(None, Some(Some(date("2026-12-11")))),
    )
    .await
    .unwrap();
    assert_eq!(
        HowKnown::of(&with_day),
        HowKnown::OwnerVerified(Some(date("2026-12-11")))
    );
    // Sending the basis again keeps the day, and an unrelated edit does too.
    let again = refit(
        &db,
        vid,
        p.id,
        basis_patch(Some(Some(InstallBasis::OwnerVerified)), None),
    )
    .await
    .unwrap();
    assert_eq!(again.install_verified_on, Some(date("2026-12-11")));
    let unrelated = refit(&db, vid, p.id, install_patch(InstallPatch::default()))
        .await
        .unwrap();
    assert_eq!(unrelated.install_verified_on, Some(date("2026-12-11")));
}

#[tokio::test]
async fn clearing_the_basis_clears_the_day_and_changing_it_drops_the_day() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_fitted(
        &db,
        vid,
        sid,
        HowKnown::OwnerVerified(Some(date("2026-12-01"))),
    )
    .await;
    let changed = refit(
        &db,
        vid,
        p.id,
        basis_patch(Some(Some(InstallBasis::InvoiceListsPart)), None),
    )
    .await
    .unwrap();
    assert_eq!(
        (changed.install_basis, changed.install_verified_on),
        (Some(InstallBasis::InvoiceListsPart), None)
    );
    let verified = refit(
        &db,
        vid,
        p.id,
        basis_patch(
            Some(Some(InstallBasis::OwnerVerified)),
            Some(Some(date("2026-12-02"))),
        ),
    )
    .await
    .unwrap();
    assert_eq!(verified.install_verified_on, Some(date("2026-12-02")));
    let cleared = refit(&db, vid, p.id, basis_patch(Some(None), None))
        .await
        .unwrap();
    assert_eq!(
        (cleared.install_basis, cleared.install_verified_on),
        (None, None)
    );
}

#[tokio::test]
async fn a_verified_day_needs_the_owner_basis_and_cannot_be_after_today() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_fitted(&db, vid, sid, HowKnown::InvoiceListsPart).await;
    let err = refit(
        &db,
        vid,
        p.id,
        basis_patch(None, Some(Some(date("2026-12-01")))),
    )
    .await
    .unwrap_err();
    assert_eq!(invalid_field(&err), "install_verified_on");
    let err = refit(
        &db,
        vid,
        p.id,
        basis_patch(
            Some(Some(InstallBasis::OwnerVerified)),
            Some(Some(date("2999-01-01"))),
        ),
    )
    .await
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "install_verified_on: must not be after today"
    );
    let err = create(
        &db,
        vid,
        NewPart {
            fitting: NewFitting::Installed(Install {
                how_known: HowKnown::OwnerVerified(Some(date("2999-01-01"))),
                ..Install::default()
            }),
            ..minimal_part("Future", None)
        },
    )
    .await
    .unwrap_err();
    assert_eq!(invalid_field(&err), "install_verified_on");
    let unchanged = get(&db, vid, p.id).await.unwrap();
    assert_eq!(HowKnown::of(&unchanged), HowKnown::InvoiceListsPart);
}

#[tokio::test]
async fn only_an_installed_or_replaced_part_takes_a_basis() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let bought = create(&db, vid, minimal_part("Bought", None))
        .await
        .unwrap();
    let err = refit(
        &db,
        vid,
        bought.id,
        basis_patch(Some(Some(InstallBasis::OwnerVerified)), None),
    )
    .await
    .unwrap_err();
    assert_eq!(invalid_field(&err), "install_basis");
    let err = Fitting::from_fields(
        Some(PartStatus::Purchased),
        InstallPatch {
            basis: Some(Some(InstallBasis::InvoiceListsPart)),
            ..InstallPatch::default()
        },
        ReplacePatch::default(),
    )
    .unwrap_err();
    assert_eq!(invalid_field(&err), "install_basis");
    let err = NewFitting::from_fields(
        Some(PartStatus::Purchased),
        Install {
            how_known: HowKnown::InvoiceListsPart,
            ..Install::default()
        },
    )
    .unwrap_err();
    assert_eq!(invalid_field(&err), "install_basis");
    // Clearing a basis the part does not have is harmless.
    refit(&db, vid, bought.id, basis_patch(Some(None), None))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_part_that_comes_off_the_car_loses_its_basis_and_a_replaced_part_keeps_it() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let p = seed_fitted(&db, vid, sid, HowKnown::InvoiceMentionsCustomerParts).await;
    let replaced = refit(
        &db,
        vid,
        p.id,
        Fitting::Replaced(
            InstallPatch::default(),
            replace(Some(Some(date("2025-01-01"))), None),
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        replaced.install_basis,
        Some(InstallBasis::InvoiceMentionsCustomerParts)
    );
    let back = refit(&db, vid, p.id, fitting(PartStatus::Purchased))
        .await
        .unwrap();
    assert_eq!(back.status, PartStatus::Purchased);
    assert_eq!((back.install_basis, back.install_verified_on), (None, None));
}

#[tokio::test]
async fn a_row_that_breaks_a_basis_rule_is_refused_by_the_database() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let fitted = seed_fitted(&db, vid, sid, HowKnown::NotRecorded).await;
    let bought = create(&db, vid, minimal_part("Bought", None))
        .await
        .unwrap();
    for sql in [
        format!(
            "UPDATE parts SET install_basis = 'guess' WHERE id = {}",
            fitted.id
        ),
        format!(
            "UPDATE parts SET install_basis = 'owner_verified' WHERE id = {}",
            bought.id
        ),
        format!(
            "UPDATE parts SET install_verified_on = '2026-12-01' WHERE id = {}",
            fitted.id
        ),
    ] {
        assert!(db.execute_unprepared(&sql).await.is_err(), "{sql}");
    }
}

#[tokio::test]
async fn a_service_installing_a_part_records_the_basis_it_is_given() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let record = service_by_id(&db, sid).await;
    let p = create(&db, vid, minimal_part("Pads", None)).await.unwrap();
    install(
        &db,
        vid,
        p.id,
        &record,
        None,
        Some(InstallBasis::InvoiceMentionsCustomerParts),
    )
    .await
    .unwrap();
    let after = get(&db, vid, p.id).await.unwrap();
    assert_eq!(
        after.install_basis,
        Some(InstallBasis::InvoiceMentionsCustomerParts)
    );
    // Installing again with no basis keeps it while the service is the same.
    install(&db, vid, p.id, &record, None, None).await.unwrap();
    assert_eq!(
        get(&db, vid, p.id).await.unwrap().install_basis,
        Some(InstallBasis::InvoiceMentionsCustomerParts)
    );
    // An invoice cannot verify a part it newly installs.
    let fresh = create(&db, vid, minimal_part("Clip", None)).await.unwrap();
    let err = install(
        &db,
        vid,
        fresh.id,
        &record,
        None,
        Some(InstallBasis::OwnerVerified),
    )
    .await
    .unwrap_err();
    assert_eq!(invalid_field(&err), "fitted_parts_basis");
}

#[tokio::test]
async fn another_service_does_not_inherit_an_invoice_basis_but_keeps_the_owners_check() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let first = seed_service(&db, vid).await;
    let second = service_by_id(&db, seed_service(&db, vid).await).await;
    let by_invoice = seed_fitted(&db, vid, first, HowKnown::InvoiceListsPart).await;
    let by_owner = seed_fitted(&db, vid, first, HowKnown::OwnerVerified(None)).await;
    install(&db, vid, by_invoice.id, &second, None, None)
        .await
        .unwrap();
    install(&db, vid, by_owner.id, &second, None, None)
        .await
        .unwrap();
    assert_eq!(
        get(&db, vid, by_invoice.id).await.unwrap().install_basis,
        None
    );
    assert_eq!(
        get(&db, vid, by_owner.id).await.unwrap().install_basis,
        Some(InstallBasis::OwnerVerified)
    );
}

#[tokio::test]
async fn releasing_a_part_from_its_service_drops_the_invoice_basis_only() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let listed = seed_fitted(&db, vid, sid, HowKnown::InvoiceListsPart).await;
    let checked = seed_fitted(
        &db,
        vid,
        sid,
        HowKnown::OwnerVerified(Some(date("2026-12-01"))),
    )
    .await;
    release_from_service(
        &db,
        vec![listed.clone(), checked.clone()],
        CompletedWork::DoneAnotherWay,
    )
    .await
    .unwrap();
    assert_eq!(get(&db, vid, listed.id).await.unwrap().install_basis, None);
    let kept = get(&db, vid, checked.id).await.unwrap();
    assert_eq!(
        HowKnown::of(&kept),
        HowKnown::OwnerVerified(Some(date("2026-12-01")))
    );
    // Undoing the work takes an installed part off the car, basis included.
    let listed = seed_fitted(&db, vid, sid, HowKnown::InvoiceListsPart).await;
    release_from_service(&db, vec![listed.clone()], CompletedWork::DidNotHappen)
        .await
        .unwrap();
    let after = get(&db, vid, listed.id).await.unwrap();
    assert_eq!(
        (after.status, after.install_basis),
        (PartStatus::Purchased, None)
    );
}

#[test]
fn the_basis_reads_as_a_sentence_for_a_page() {
    assert_eq!(HowKnown::NotRecorded.text(), None);
    assert_eq!(
        HowKnown::InvoiceListsPart.text().as_deref(),
        Some("The invoice lists this part.")
    );
    assert_eq!(
        HowKnown::InvoiceMentionsCustomerParts.text().as_deref(),
        Some("The invoice says the shop fitted the customer's parts and names none.")
    );
    assert_eq!(
        HowKnown::OwnerVerified(None).text().as_deref(),
        Some("The owner checked it on the car.")
    );
    assert_eq!(
        HowKnown::OwnerVerified(Some(date("2026-12-11")))
            .text()
            .as_deref(),
        Some("The owner checked it on the car on 2026-12-11.")
    );
}

#[tokio::test]
async fn a_basis_sent_to_a_part_the_service_already_installs_changes_nothing() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let sid = seed_service(&db, vid).await;
    let record = service_by_id(&db, sid).await;
    let checked = seed_fitted(
        &db,
        vid,
        sid,
        HowKnown::OwnerVerified(Some(date("2026-12-01"))),
    )
    .await;
    let listed = seed_fitted(&db, vid, sid, HowKnown::InvoiceListsPart).await;
    for p in [&checked, &listed] {
        install(
            &db,
            vid,
            p.id,
            &record,
            None,
            Some(InstallBasis::InvoiceMentionsCustomerParts),
        )
        .await
        .unwrap();
    }
    assert_eq!(
        HowKnown::of(&get(&db, vid, checked.id).await.unwrap()),
        HowKnown::OwnerVerified(Some(date("2026-12-01")))
    );
    assert_eq!(
        HowKnown::of(&get(&db, vid, listed.id).await.unwrap()),
        HowKnown::InvoiceListsPart
    );
}

#[tokio::test]
async fn moving_a_part_to_another_service_drops_an_invoice_basis_and_keeps_the_owners_check() {
    let db = test_db().await;
    let vid = seed_vehicle(&db).await;
    let first = seed_service(&db, vid).await;
    let second = seed_service(&db, vid).await;
    let listed = seed_fitted(&db, vid, first, HowKnown::InvoiceListsPart).await;
    let checked = seed_fitted(&db, vid, first, HowKnown::OwnerVerified(None)).await;
    let moved = |service: Option<i32>| {
        install_patch(InstallPatch {
            service_id: Some(service),
            ..InstallPatch::default()
        })
    };
    for service in [Some(second), None] {
        refit(&db, vid, listed.id, moved(service)).await.unwrap();
        refit(&db, vid, checked.id, moved(service)).await.unwrap();
        assert_eq!(
            get(&db, vid, listed.id).await.unwrap().install_basis,
            None,
            "{service:?}"
        );
        assert_eq!(
            get(&db, vid, checked.id).await.unwrap().install_basis,
            Some(InstallBasis::OwnerVerified)
        );
        // Put the invoice basis back for the next move.
        refit(
            &db,
            vid,
            listed.id,
            basis_patch(Some(Some(InstallBasis::InvoiceListsPart)), None),
        )
        .await
        .unwrap();
    }
    // A move that sends its own basis keeps that basis.
    let both = refit(
        &db,
        vid,
        listed.id,
        install_patch(InstallPatch {
            service_id: Some(Some(first)),
            basis: Some(Some(InstallBasis::InvoiceMentionsCustomerParts)),
            ..InstallPatch::default()
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        both.install_basis,
        Some(InstallBasis::InvoiceMentionsCustomerParts)
    );
}
