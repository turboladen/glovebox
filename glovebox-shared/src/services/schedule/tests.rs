use super::*;
use crate::{
    services::reminders::DueStatus,
    test_support::{VehicleFixture, days_ago, test_db},
};

// Reads the schedule items the vehicle itself owns, overrides included.
async fn own_items(db: &impl ConnectionTrait, vid: i32) -> Vec<maintenance_schedule_item::Model> {
    maintenance_schedule_item::Entity::find()
        .filter(maintenance_schedule_item::Column::VehicleId.eq(vid))
        .all(db)
        .await
        .unwrap()
}

async fn seed_vehicle(db: &impl ConnectionTrait, model_template_id: Option<i32>) -> i32 {
    let mut fixture = VehicleFixture::new();
    if let Some(id) = model_template_id {
        fixture = fixture.model_template_id(id);
    }
    fixture.insert_id(db).await
}

#[tokio::test]
async fn create_requires_exactly_one_owner() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let err = create(
        &db,
        NewScheduleItem {
            platform_id: Some(1),
            model_template_id: None,
            vehicle_id: Some(vid),
            overrides_item_id: None,
            name: "Oil change".into(),
            description: None,
            interval_miles: Some(5000),
            interval_months: None,
            warning_miles: None,
            warning_days: None,
            enabled: None,
            source: None,
            notes: None,
            is_factory_recommended: None,
            labor_categories: None,
            est_cost_cents: None,
            next_due_on: None,
            is_renewal: false,
            reason: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, DomainError::Invalid { .. }));
}

#[tokio::test]
async fn only_a_vehicle_item_overrides_another() {
    let db = test_db().await;
    let err = create(
        &db,
        NewScheduleItem {
            platform_id: Some(1),
            overrides_item_id: Some(1),
            name: "Oil change".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, DomainError::Invalid { ref field, .. } if field == "overrides_item_id"));
}

#[tokio::test]
async fn a_new_item_without_warning_values_gets_the_default_window() {
    use crate::{
        entities::{service_record, service_schedule_link},
        services::reminders::calculate_reminders,
    };
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let created = create(
        &db,
        NewScheduleItem {
            vehicle_id: Some(vid),
            interval_miles: None,
            interval_months: Some(24),
            ..item_named("Smog check")
        },
    )
    .await
    .unwrap();
    let read_back = get(&db, created.id).await.unwrap();
    assert_eq!(read_back.warning_miles, Some(1000));
    assert_eq!(read_back.warning_days, Some(30));

    // Done 23.5 months (715 days) ago: due in about 15 days, inside the window.
    let svc = service_record::ActiveModel {
        vehicle_id: Set(vid),
        service_date: Set(days_ago(715)),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();
    service_schedule_link::ActiveModel {
        service_record_id: Set(svc.id),
        schedule_item_id: Set(created.id),
    }
    .insert(&db)
    .await
    .unwrap();
    let resp = calculate_reminders(&db, vid).await.unwrap();
    assert_eq!(resp.reminders[0].status, DueStatus::DueSoon);
}

#[tokio::test]
async fn explicit_warning_values_are_kept_and_clearing_restores_the_default() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let created = create(
        &db,
        NewScheduleItem {
            vehicle_id: Some(vid),
            warning_miles: Some(500),
            warning_days: Some(14),
            ..item_named("Brake fluid")
        },
    )
    .await
    .unwrap();
    assert_eq!(created.warning_miles, Some(500));
    assert_eq!(created.warning_days, Some(14));

    let cleared = update(
        &db,
        created.id,
        UpdateScheduleItem {
            warning_miles: Some(None),
            warning_days: Some(None),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    assert_eq!(cleared.warning_miles, Some(1000));
    assert_eq!(cleared.warning_days, Some(30));
}

#[tokio::test]
async fn create_then_get_and_update() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let created = create(
        &db,
        NewScheduleItem {
            platform_id: None,
            model_template_id: None,
            vehicle_id: Some(vid),
            overrides_item_id: None,
            name: "Oil change".into(),
            description: None,
            interval_miles: Some(5000),
            interval_months: None,
            warning_miles: None,
            warning_days: None,
            enabled: None,
            source: None,
            notes: None,
            is_factory_recommended: None,
            labor_categories: None,
            est_cost_cents: None,
            next_due_on: None,
            is_renewal: false,
            reason: None,
        },
    )
    .await
    .unwrap();
    // enabled defaults to true
    assert!(created.enabled);
    assert_eq!(get(&db, created.id).await.unwrap().name, "Oil change");

    let updated = update(
        &db,
        created.id,
        UpdateScheduleItem {
            interval_miles: Some(Some(7500)),
            enabled: Some(false),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    assert_eq!(updated.interval_miles, Some(7500));
    assert!(!updated.enabled);
}

#[tokio::test]
async fn resolve_applies_vehicle_layer_and_hides_disabled() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    create(
        &db,
        NewScheduleItem {
            platform_id: None,
            model_template_id: None,
            vehicle_id: Some(vid),
            overrides_item_id: None,
            name: "Tire rotation".into(),
            description: None,
            interval_miles: Some(6000),
            interval_months: None,
            warning_miles: None,
            warning_days: None,
            enabled: Some(true),
            source: None,
            notes: None,
            is_factory_recommended: None,
            labor_categories: None,
            est_cost_cents: None,
            next_due_on: None,
            is_renewal: false,
            reason: None,
        },
    )
    .await
    .unwrap();
    create(
        &db,
        NewScheduleItem {
            platform_id: None,
            model_template_id: None,
            vehicle_id: Some(vid),
            overrides_item_id: None,
            name: "Disabled item".into(),
            description: None,
            interval_miles: None,
            interval_months: None,
            warning_miles: None,
            warning_days: None,
            enabled: Some(false),
            source: None,
            notes: None,
            is_factory_recommended: None,
            labor_categories: None,
            est_cost_cents: None,
            next_due_on: None,
            is_renewal: false,
            reason: None,
        },
    )
    .await
    .unwrap();

    let resolved = resolve(&db, vid).await.unwrap();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].effective_item.name, "Tire rotation");
    assert_eq!(resolved[0].inherited_from, None);
}

fn item_named(name: &str) -> NewScheduleItem {
    NewScheduleItem {
        platform_id: None,
        model_template_id: None,
        vehicle_id: None,
        overrides_item_id: None,
        name: name.into(),
        description: None,
        interval_miles: Some(5000),
        interval_months: None,
        warning_miles: None,
        warning_days: None,
        enabled: None,
        source: None,
        notes: None,
        is_factory_recommended: None,
        labor_categories: None,
        est_cost_cents: None,
        next_due_on: None,
        is_renewal: false,
        reason: None,
    }
}

// Platform → template → vehicle chain; returns (`platform_id`,
// `template_id`, `vehicle_id`).
async fn seed_chain(db: &impl ConnectionTrait) -> (i32, i32, i32) {
    use crate::entities::platform;
    let platform_id = platform::ActiveModel {
        name: Set("MQB".into()),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap()
    .id;
    let template_id = model_template::ActiveModel {
        platform_id: Set(Some(platform_id)),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap()
    .id;
    let vid = seed_vehicle(db, Some(template_id)).await;
    (platform_id, template_id, vid)
}

#[tokio::test]
async fn dismiss_vehicle_owned_disables_in_place() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let item = create(
        &db,
        NewScheduleItem {
            vehicle_id: Some(vid),
            notes: Some("factory says 5k".into()),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();

    let dismissed = dismiss_for_vehicle(&db, vid, item.id, Some("switched to synthetic".into()))
        .await
        .unwrap();
    assert_eq!(
        dismissed.id, item.id,
        "no shadow row for vehicle-owned items"
    );
    assert!(!dismissed.enabled);
    let notes = dismissed.notes.as_deref().unwrap();
    assert!(
        notes.contains("factory says 5k"),
        "existing notes kept: {notes}"
    );
    assert!(
        notes.contains("switched to synthetic"),
        "reason appended: {notes}"
    );

    assert!(resolve(&db, vid).await.unwrap().is_empty());
}

#[tokio::test]
async fn dismiss_inherited_creates_hidden_shadow() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Haldex service")
        },
    )
    .await
    .unwrap();
    assert_eq!(resolve(&db, vid).await.unwrap().len(), 1);

    let shadow = dismiss_for_vehicle(&db, vid, inherited.id, None)
        .await
        .unwrap();
    assert_ne!(shadow.id, inherited.id);
    assert_eq!(shadow.vehicle_id, Some(vid));
    assert_eq!(shadow.overrides_item_id, Some(inherited.id));
    assert_eq!(shadow.name, "Haldex service");
    assert!(!shadow.enabled);
    // The shadow copies the source definition so a later re-enable is
    // behaviorally identical to the inherited item.
    assert_eq!(shadow.interval_miles, inherited.interval_miles);

    // Name-shadowing + disabled filter hide it from the resolved schedule.
    assert!(resolve(&db, vid).await.unwrap().is_empty());
    // The inherited item itself is untouched.
    assert!(get(&db, inherited.id).await.unwrap().enabled);
}

#[tokio::test]
async fn dismiss_inherited_twice_reuses_the_existing_override() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Haldex service")
        },
    )
    .await
    .unwrap();

    let first = dismiss_for_vehicle(&db, vid, inherited.id, None)
        .await
        .unwrap();
    let second = dismiss_for_vehicle(&db, vid, inherited.id, None)
        .await
        .unwrap();
    assert_eq!(first.id, second.id, "no duplicate shadow rows");

    let vehicle_rows = own_items(&db, vid).await;
    assert_eq!(vehicle_rows.len(), 1);
}

#[tokio::test]
async fn dismiss_wrong_vehicle_is_indistinguishable_not_found() {
    let db = test_db().await;
    let owner = seed_vehicle(&db, None).await;
    let intruder = seed_vehicle(&db, None).await;
    let item = create(
        &db,
        NewScheduleItem {
            vehicle_id: Some(owner),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();

    // Another vehicle's item and a nonexistent item must be the same error.
    let foreign = dismiss_for_vehicle(&db, intruder, item.id, None)
        .await
        .unwrap_err();
    let missing = dismiss_for_vehicle(&db, intruder, 9999, None)
        .await
        .unwrap_err();
    assert!(matches!(foreign, DomainError::NotFound(_)));
    assert!(matches!(missing, DomainError::NotFound(_)));
    assert_eq!(
        foreign.to_string().replace(&item.id.to_string(), "N"),
        missing.to_string().replace("9999", "N"),
        "wrong-vehicle must be indistinguishable from nonexistent"
    );
    // Nothing was disabled or shadowed.
    assert!(get(&db, item.id).await.unwrap().enabled);
    assert_eq!(resolve(&db, owner).await.unwrap().len(), 1);

    // A template item outside the vehicle's chain is also invisible.
    let (_pid, template_id, _chain_vid) = seed_chain(&db).await;
    let unrelated = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Unrelated template item")
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        dismiss_for_vehicle(&db, owner, unrelated.id, None)
            .await
            .unwrap_err(),
        DomainError::NotFound(_)
    ));
}

#[tokio::test]
async fn undismiss_restores_vehicle_owned_and_shadowed_items() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let own = create(
        &db,
        NewScheduleItem {
            vehicle_id: Some(vid),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Haldex service")
        },
    )
    .await
    .unwrap();

    dismiss_for_vehicle(&db, vid, own.id, None).await.unwrap();
    let shadow = dismiss_for_vehicle(&db, vid, inherited.id, None)
        .await
        .unwrap();
    assert!(resolve(&db, vid).await.unwrap().is_empty());

    let restored = undismiss_for_vehicle(&db, vid, own.id).await.unwrap();
    assert!(restored.enabled);
    let restored_shadow = undismiss_for_vehicle(&db, vid, shadow.id).await.unwrap();
    assert!(restored_shadow.enabled);

    let resolved = resolve(&db, vid).await.unwrap();
    let names: Vec<&str> = resolved
        .iter()
        .map(|r| r.effective_item.name.as_str())
        .collect();
    assert_eq!(names, vec!["Haldex service", "Oil change"]);
}

#[tokio::test]
async fn undismiss_wrong_vehicle_is_indistinguishable_not_found() {
    let db = test_db().await;
    let owner = seed_vehicle(&db, None).await;
    let intruder = seed_vehicle(&db, None).await;
    let item = create(
        &db,
        NewScheduleItem {
            vehicle_id: Some(owner),
            enabled: Some(false),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();

    let foreign = undismiss_for_vehicle(&db, intruder, item.id)
        .await
        .unwrap_err();
    let missing = undismiss_for_vehicle(&db, intruder, 9999)
        .await
        .unwrap_err();
    assert!(matches!(foreign, DomainError::NotFound(_)));
    assert!(matches!(missing, DomainError::NotFound(_)));
    assert_eq!(
        foreign.to_string().replace(&item.id.to_string(), "N"),
        missing.to_string().replace("9999", "N"),
        "wrong-vehicle must be indistinguishable from nonexistent"
    );
    assert!(!get(&db, item.id).await.unwrap().enabled, "untouched");
}

async fn service_on(db: &DatabaseConnection, vehicle_id: i32, item_id: i32) -> i32 {
    crate::services::service_record::create(
        db,
        vehicle_id,
        crate::inputs::service_record::NewServiceRecord {
            service_date: days_ago(30),
            schedule_item_ids: Some(vec![item_id]),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .record
    .id
}

fn reminder_for<'a>(
    rems: &'a crate::services::reminders::RemindersResponse,
    name: &str,
) -> &'a crate::services::reminders::ReminderStatus {
    rems.reminders
        .iter()
        .find(|r| r.schedule_item.name == name)
        .unwrap_or_else(|| panic!("no reminder named {name}"))
}

#[tokio::test]
async fn changing_an_inherited_item_keeps_its_history_and_planned_work() {
    use crate::services::{budget, reminders, work_item};
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_miles: None,
            interval_months: Some(12),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let svc = service_on(&db, vid, inherited.id).await;
    let planned = work_item::create(
        &db,
        vid,
        crate::inputs::work_item::NewWorkItem {
            title: "Plugs".into(),
            schedule_item_id: Some(inherited.id),
            est_cost_cents: Some(9_000),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let over = update_for_vehicle(
        &db,
        vid,
        inherited.id,
        UpdateScheduleItem {
            est_cost_cents: Some(Some(12_000)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_ne!(over.id, inherited.id, "the shared item is never edited");
    assert_eq!(over.vehicle_id, Some(vid));
    assert_eq!(over.overrides_item_id, Some(inherited.id));
    assert_eq!(over.interval_months, Some(12), "definition copied");
    assert_eq!(over.est_cost_cents, Some(12_000));
    assert_eq!(get(&db, inherited.id).await.unwrap().est_cost_cents, None);

    let rems = reminders::calculate_reminders(&db, vid).await.unwrap();
    let plugs = reminder_for(&rems, "Spark Plugs");
    assert_eq!(plugs.schedule_item.id, over.id);
    assert_eq!(plugs.status, DueStatus::NotDue);
    assert_eq!(plugs.last_service.as_ref().map(|s| s.id), Some(svc));

    // The planned work names the inherited row and counts toward the
    // override, so it still stands in for the first projected occurrence.
    let kept = work_item::get(&db, vid, planned.id).await.unwrap();
    assert_eq!(kept.schedule_item_id, Some(inherited.id));
    let today = crate::services::today();
    let backlog = crate::services::upcoming::planned_work(&db, vid, today)
        .await
        .unwrap();
    let f = budget::forecast_from(&rems, &backlog, today);
    assert!(
        !f.lines.iter().any(|l| l.label == "Spark Plugs"),
        "first occurrence is already planned: {:?}",
        f.lines
    );

    // Calling again, on either id, edits the same override.
    for id in [inherited.id, over.id] {
        let again = update_for_vehicle(
            &db,
            vid,
            id,
            UpdateScheduleItem {
                notes: Some(Some(format!("edit via {id}"))),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(again.id, over.id);
    }
    let own_rows = own_items(&db, vid).await;
    assert_eq!(own_rows.len(), 1, "one override, never two");
}

#[tokio::test]
async fn overriding_an_item_on_one_car_leaves_the_other_cars_links_alone() {
    use crate::services::reminders;
    let db = test_db().await;
    let (_pid, template_id, first) = seed_chain(&db).await;
    let second = seed_vehicle(&db, Some(template_id)).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_miles: None,
            interval_months: Some(12),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    service_on(&db, first, inherited.id).await;
    let second_svc = service_on(&db, second, inherited.id).await;

    update_for_vehicle(
        &db,
        first,
        inherited.id,
        UpdateScheduleItem {
            est_cost_cents: Some(Some(12_000)),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let rems = reminders::calculate_reminders(&db, second).await.unwrap();
    let plugs = reminder_for(&rems, "Spark Plugs");
    assert_eq!(plugs.schedule_item.id, inherited.id);
    assert_eq!(plugs.last_service.as_ref().map(|s| s.id), Some(second_svc));
}

#[tokio::test]
async fn adding_an_item_that_shadows_an_inherited_one_keeps_its_history() {
    use crate::services::reminders;
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_miles: None,
            interval_months: Some(12),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let svc = service_on(&db, vid, inherited.id).await;

    let own = create_for_vehicle(
        &db,
        vid,
        NewScheduleItem {
            interval_months: Some(24),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    assert_eq!(own.overrides_item_id, Some(inherited.id));

    let rems = reminders::calculate_reminders(&db, vid).await.unwrap();
    let plugs = reminder_for(&rems, "Spark Plugs");
    assert_eq!(plugs.schedule_item.id, own.id);
    assert_eq!(plugs.last_service.as_ref().map(|s| s.id), Some(svc));

    // A second item under the same name would make the schedule ambiguous.
    let err = create_for_vehicle(&db, vid, item_named("Spark Plugs"))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, DomainError::BadRequest(m) if m.contains("update_schedule_item")),
        "got: {err}"
    );
}

#[tokio::test]
async fn an_inherited_item_keeps_its_name() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let err = update_for_vehicle(
        &db,
        vid,
        inherited.id,
        UpdateScheduleItem {
            name: Some("Plugs".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, DomainError::BadRequest(_)), "got: {err}");
    // A refused change leaves no override behind.
    crate::test_support::assert_empty(&own_items(&db, vid).await);
}

#[tokio::test]
async fn dismissing_and_restoring_an_inherited_item_keeps_its_history() {
    use crate::services::reminders;
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_miles: None,
            interval_months: Some(12),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let svc = service_on(&db, vid, inherited.id).await;
    let shadow = dismiss_for_vehicle(&db, vid, inherited.id, None)
        .await
        .unwrap();
    undismiss_for_vehicle(&db, vid, shadow.id).await.unwrap();

    let rems = reminders::calculate_reminders(&db, vid).await.unwrap();
    let plugs = reminder_for(&rems, "Spark Plugs");
    assert_eq!(plugs.last_service.as_ref().map(|s| s.id), Some(svc));
}

#[tokio::test]
async fn history_follows_a_vehicle_to_another_template_with_an_item_of_the_same_name() {
    use crate::services::reminders;
    let db = test_db().await;
    let (pid, template_id, vid) = seed_chain(&db).await;
    let old = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_months: Some(12),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let svc = service_on(&db, vid, old.id).await;

    let other_template = model_template::ActiveModel {
        platform_id: Set(Some(pid)),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap()
    .id;
    let new = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(other_template),
            interval_months: Some(12),
            ..item_named("spark plugs")
        },
    )
    .await
    .unwrap();
    crate::services::vehicle::update(
        &db,
        vid,
        crate::inputs::vehicle::UpdateVehicle {
            model_template_id: Some(Some(other_template)),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // The link names the first template's row, and the service counts
    // toward the item the vehicle tracks under that name.
    let rems = reminders::calculate_reminders(&db, vid).await.unwrap();
    let plugs = reminder_for(&rems, "spark plugs");
    assert_eq!(plugs.schedule_item.id, new.id);
    assert_eq!(plugs.last_service.as_ref().map(|s| s.id), Some(svc));
    let read = crate::services::service_record::get(&db, vid, svc)
        .await
        .unwrap();
    assert_eq!(read.schedule_item_ids, vec![new.id]);
}

#[tokio::test]
async fn a_link_to_the_inherited_row_follows_a_job_on_the_cars_own_item() {
    use crate::{
        inputs::service_record::UpdateServiceRecord,
        services::{service_record, work_item},
    };
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    // The invoice names the item while the vehicle still tracks the
    // inherited row, and the vehicle gets its own copy afterwards.
    let svc = service_on(&db, vid, inherited.id).await;
    let over = update_for_vehicle(
        &db,
        vid,
        inherited.id,
        UpdateScheduleItem {
            est_cost_cents: Some(Some(1)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let job = work_item::create(
        &db,
        vid,
        crate::inputs::work_item::NewWorkItem {
            title: "Plugs".into(),
            schedule_item_id: Some(over.id),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // Completing the job drops the stored link that counts toward the
    // same item, so the item goes with the job when it is taken off.
    let done = service_record::update(
        &db,
        vid,
        svc,
        UpdateServiceRecord {
            work_item_ids: Some(vec![job.id]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(done.schedule_item_ids, vec![over.id]);
    let off = service_record::update(
        &db,
        vid,
        svc,
        UpdateServiceRecord {
            work_item_ids: Some(vec![]),
            completed_work: Some(service_record::CompletedWork::DidNotHappen),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    crate::test_support::assert_empty(&off.schedule_item_ids);
    assert_eq!(off.released_schedule_item_ids, vec![over.id]);
}

// An inherited "Spark Plugs", a job planned on it, and then the vehicle's
// own copy, so the job names a row the vehicle does not track.
async fn job_on_a_row_the_copy_replaced(db: &DatabaseConnection) -> (i32, i32, i32, i32) {
    let (_pid, template_id, vid) = seed_chain(db).await;
    let inherited = create(
        db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let job = crate::services::work_item::create(
        db,
        vid,
        crate::inputs::work_item::NewWorkItem {
            title: "Plugs".into(),
            schedule_item_id: Some(inherited.id),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let over = update_for_vehicle(
        db,
        vid,
        inherited.id,
        UpdateScheduleItem {
            est_cost_cents: Some(Some(1)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    (vid, inherited.id, over.id, job.id)
}

#[tokio::test]
async fn the_planned_work_list_names_the_item_each_job_counts_toward() {
    use crate::services::work_item;
    let db = test_db().await;
    let (vid, inherited, over, job) = job_on_a_row_the_copy_replaced(&db).await;

    let stored = work_item::get(&db, vid, job).await.unwrap();
    assert_eq!(stored.schedule_item_id, Some(inherited));
    let listed = work_item::list_with_status(&db, vid, false, crate::services::today())
        .await
        .unwrap();
    assert_eq!(listed[0].item.schedule_item_id, Some(over));
}

#[tokio::test]
async fn a_job_on_a_replaced_row_releases_and_shields_the_tracked_item() {
    use crate::{
        inputs::service_record::{NewServiceRecord, UpdateServiceRecord},
        services::service_record,
    };
    let db = test_db().await;
    let (vid, inherited, over, job) = job_on_a_row_the_copy_replaced(&db).await;
    let svc = service_record::create(
        &db,
        vid,
        NewServiceRecord {
            service_date: days_ago(1),
            work_item_ids: Some(vec![job]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(svc.schedule_item_ids, vec![over]);

    // A list that names the item by its inherited id, sent with the call
    // that takes the job off, stores nothing for it.
    let off = service_record::update(
        &db,
        vid,
        svc.record.id,
        UpdateServiceRecord {
            work_item_ids: Some(vec![]),
            schedule_item_ids: Some(vec![inherited]),
            completed_work: Some(service_record::CompletedWork::DoneAnotherWay),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    crate::test_support::assert_empty(&off.schedule_item_ids);
    assert_eq!(off.released_schedule_item_ids, vec![over]);
}

#[tokio::test]
async fn a_job_edit_names_the_tracked_item_it_released() {
    use crate::{
        entities::work_item::JobStatus,
        inputs::{service_record::NewServiceRecord, work_item::UpdateWorkItem},
        services::{service_record, work_item},
    };
    let db = test_db().await;
    let (vid, _inherited, over, job) = job_on_a_row_the_copy_replaced(&db).await;
    service_record::create(
        &db,
        vid,
        NewServiceRecord {
            service_date: days_ago(1),
            work_item_ids: Some(vec![job]),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let back = work_item::update(
        &db,
        vid,
        job,
        UpdateWorkItem {
            status: Some(JobStatus::Planned),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(back.released_schedule_item_id, Some(over));
}

#[tokio::test]
async fn an_item_renamed_onto_an_inherited_name_drops_the_link_its_job_repeats() {
    use crate::{
        inputs::service_record::UpdateServiceRecord,
        services::{service_record, work_item},
    };
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let own = create_for_vehicle(&db, vid, item_named("Plugs"))
        .await
        .unwrap();
    let svc = service_on(&db, vid, inherited.id).await;
    let job = work_item::create(
        &db,
        vid,
        crate::inputs::work_item::NewWorkItem {
            title: "Plugs".into(),
            schedule_item_id: Some(own.id),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let complete = |ids: Vec<i32>, completed_work| UpdateServiceRecord {
        work_item_ids: Some(ids),
        completed_work,
        ..Default::default()
    };
    service_record::update(&db, vid, svc, complete(vec![job.id], None))
        .await
        .unwrap();

    update_for_vehicle(
        &db,
        vid,
        own.id,
        UpdateScheduleItem {
            name: Some("Spark Plugs".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // The link and the job count toward one item, so the item goes with
    // the job.
    let off = service_record::update(
        &db,
        vid,
        svc,
        complete(vec![], Some(service_record::CompletedWork::DidNotHappen)),
    )
    .await
    .unwrap();
    assert_eq!(off.released_schedule_item_ids, vec![own.id]);
    crate::test_support::assert_empty(&off.schedule_item_ids);
}

#[tokio::test]
async fn links_sent_with_a_shadowed_id_land_on_the_cars_own_item() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let over = update_for_vehicle(
        &db,
        vid,
        inherited.id,
        UpdateScheduleItem {
            est_cost_cents: Some(Some(1)),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let record = crate::services::service_record::create(
        &db,
        vid,
        crate::inputs::service_record::NewServiceRecord {
            service_date: days_ago(1),
            schedule_item_ids: Some(vec![inherited.id, over.id]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(record.schedule_item_ids, vec![over.id]);
}

#[tokio::test]
async fn update_for_vehicle_edits_own_items_only() {
    let db = test_db().await;
    let template_id = crate::services::model_template::list(&db).await.unwrap()[0].id;
    let vid = seed_vehicle(&db, Some(template_id)).await;
    let other = seed_vehicle(&db, None).await;

    let own = create_for_vehicle(
        &db,
        vid,
        NewScheduleItem {
            name: "Smog check".into(),
            interval_months: Some(24),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let updated = update_for_vehicle(
        &db,
        vid,
        own.id,
        UpdateScheduleItem {
            est_cost_cents: Some(Some(5800)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.est_cost_cents, Some(5800));

    let shared = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            name: "Shared item".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let over = update_for_vehicle(&db, vid, shared.id, UpdateScheduleItem::default())
        .await
        .unwrap();
    assert_eq!(over.overrides_item_id, Some(shared.id));
    assert_eq!(over.vehicle_id, Some(vid));

    let foreign = update_for_vehicle(&db, other, own.id, UpdateScheduleItem::default())
        .await
        .unwrap_err();
    let missing = update_for_vehicle(&db, other, 99_999, UpdateScheduleItem::default())
        .await
        .unwrap_err();
    assert_eq!(
        foreign.to_string().replace(&own.id.to_string(), "N"),
        missing.to_string().replace("99999", "N")
    );
}

#[tokio::test]
async fn an_interval_of_zero_or_less_is_refused_and_nothing_is_stored() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    for (miles, months, field) in [
        (Some(0), None, "interval_miles"),
        (Some(-5), None, "interval_miles"),
        (None, Some(0), "interval_months"),
    ] {
        let err = create_for_vehicle(
            &db,
            vid,
            NewScheduleItem {
                interval_miles: miles,
                interval_months: months,
                ..item_named("Smog check")
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&err, DomainError::Invalid { field: f, .. } if f == field),
            "got: {err}"
        );
    }

    // A refused change to an inherited item leaves no copy behind.
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let err = update_for_vehicle(
        &db,
        vid,
        inherited.id,
        UpdateScheduleItem {
            interval_months: Some(Some(0)),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, DomainError::Invalid { .. }), "got: {err}");
    crate::test_support::assert_empty(&own_items(&db, vid).await);
}

#[tokio::test]
async fn a_negative_warning_is_refused_and_zero_is_accepted() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    for (miles, days, field) in [
        (Some(-1), None, "warning_miles"),
        (None, Some(-1), "warning_days"),
    ] {
        let err = create_for_vehicle(
            &db,
            vid,
            NewScheduleItem {
                warning_miles: miles,
                warning_days: days,
                ..item_named("Smog check")
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&err, DomainError::Invalid { field: f, .. } if f == field),
            "got: {err}"
        );
    }

    // A refused change to an inherited item leaves no copy behind.
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    for (miles, days, field) in [
        (Some(Some(-1)), None, "warning_miles"),
        (None, Some(Some(-1)), "warning_days"),
    ] {
        let err = update_for_vehicle(
            &db,
            vid,
            inherited.id,
            UpdateScheduleItem {
                warning_miles: miles,
                warning_days: days,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&err, DomainError::Invalid { field: f, .. } if f == field),
            "got: {err}"
        );
    }
    crate::test_support::assert_empty(&own_items(&db, vid).await);

    let zero = create_for_vehicle(
        &db,
        vid,
        NewScheduleItem {
            warning_miles: Some(0),
            warning_days: Some(0),
            ..item_named("Smog check")
        },
    )
    .await
    .unwrap();
    assert_eq!((zero.warning_miles, zero.warning_days), (Some(0), Some(0)));
    let defaults = create_for_vehicle(&db, vid, item_named("Wipers"))
        .await
        .unwrap();
    let updated = update_for_vehicle(
        &db,
        vid,
        defaults.id,
        UpdateScheduleItem {
            warning_miles: Some(Some(0)),
            warning_days: Some(Some(0)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        (updated.warning_miles, updated.warning_days),
        (Some(0), Some(0))
    );
}

#[tokio::test]
async fn an_item_renamed_onto_an_inherited_name_takes_its_place_and_its_history() {
    use crate::services::reminders;
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let svc = service_on(&db, vid, inherited.id).await;
    let own = create_for_vehicle(&db, vid, item_named("Plugs"))
        .await
        .unwrap();

    let renamed = update_for_vehicle(
        &db,
        vid,
        own.id,
        UpdateScheduleItem {
            name: Some("Spark Plugs".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(renamed.overrides_item_id, Some(inherited.id));
    let rems = reminders::calculate_reminders(&db, vid).await.unwrap();
    let plugs = reminder_for(&rems, "Spark Plugs");
    assert_eq!(plugs.schedule_item.id, own.id);
    assert_eq!(plugs.last_service.as_ref().map(|s| s.id), Some(svc));

    // Renaming it away again would strand that history on a name the
    // inherited item takes back, so it keeps the name.
    let err = update_for_vehicle(
        &db,
        vid,
        own.id,
        UpdateScheduleItem {
            name: Some("Plugs".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, DomainError::BadRequest(_)), "got: {err}");
}

#[tokio::test]
async fn an_item_added_in_other_capitalization_replaces_the_inherited_one_and_keeps_its_history() {
    use crate::services::reminders;
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_miles: None,
            interval_months: Some(12),
            ..item_named("Cabin Air Filter")
        },
    )
    .await
    .unwrap();
    let svc = service_on(&db, vid, inherited.id).await;

    let own = create_for_vehicle(&db, vid, item_named("  cabin air filter "))
        .await
        .unwrap();
    assert_eq!(own.overrides_item_id, Some(inherited.id));
    assert_eq!(
        own.name, "Cabin Air Filter",
        "the stored name takes the inherited item's spelling"
    );

    let resolved = resolve(&db, vid).await.unwrap();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].effective_item.id, own.id);
    let rems = reminders::calculate_reminders(&db, vid).await.unwrap();
    assert_eq!(rems.reminders.len(), 1);
    assert_eq!(
        rems.reminders[0].last_service.as_ref().map(|s| s.id),
        Some(svc)
    );

    let err = create_for_vehicle(&db, vid, item_named("CABIN AIR FILTER"))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, DomainError::BadRequest(m) if m.contains("update_schedule_item")),
        "got: {err}"
    );
}

#[tokio::test]
async fn a_rename_that_differs_only_in_case_from_another_item_is_refused() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    for name in ["Oil Change", "Wipers"] {
        create_for_vehicle(&db, vid, item_named(name))
            .await
            .unwrap();
    }
    let wipers = own_item_named(&db, vid, "wipers").await.unwrap().unwrap();
    let err = update_for_vehicle(
        &db,
        vid,
        wipers.id,
        UpdateScheduleItem {
            name: Some("oil change".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, DomainError::BadRequest(_)), "got: {err}");

    // Respelling an item's own name is not a rename onto another item.
    let respelled = update_for_vehicle(
        &db,
        vid,
        wipers.id,
        UpdateScheduleItem {
            name: Some("WIPERS".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(respelled.name, "WIPERS");
}

#[tokio::test]
async fn an_inherited_item_still_keeps_its_name_when_the_rename_is_only_a_respelling() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let updated = update_for_vehicle(
        &db,
        vid,
        inherited.id,
        UpdateScheduleItem {
            name: Some("spark plugs".into()),
            interval_miles: Some(Some(20_000)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.name, "Spark Plugs");
    assert_eq!(updated.interval_miles, Some(20_000));
}

#[tokio::test]
async fn two_vehicles_on_one_template_keep_their_own_same_named_items() {
    let db = test_db().await;
    let (_pid, template_id, first) = seed_chain(&db).await;
    let second = seed_vehicle(&db, Some(template_id)).await;
    create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Cabin Air Filter")
        },
    )
    .await
    .unwrap();

    let own = create_for_vehicle(
        &db,
        first,
        NewScheduleItem {
            interval_miles: Some(9_000),
            ..item_named("cabin air filter")
        },
    )
    .await
    .unwrap();

    let seen_by_first = resolve(&db, first).await.unwrap();
    assert_eq!(seen_by_first.len(), 1);
    assert_eq!(seen_by_first[0].effective_item.id, own.id);
    let seen_by_second = resolve(&db, second).await.unwrap();
    assert_eq!(seen_by_second.len(), 1);
    assert_eq!(seen_by_second[0].effective_item.interval_miles, Some(5_000));
    assert_eq!(
        seen_by_second[0].inherited_from.as_deref(),
        Some("model_template")
    );
    // The second car may add its own under yet another spelling.
    create_for_vehicle(&db, second, item_named("CABIN AIR FILTER"))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_restores_of_one_item_all_succeed() {
    let (_dir, pools) = crate::test_support::race_pools().await;
    let first = &pools[0];
    let v = seed_vehicle(first, None).await;
    let item = create_for_vehicle(first, v, item_named("Wipers"))
        .await
        .unwrap()
        .id;
    dismiss_for_vehicle(first, v, item, None).await.unwrap();
    let results = crate::test_support::race(&pools, |_, db| async move {
        undismiss_for_vehicle(&db, v, item).await
    })
    .await;
    assert!(results.iter().all(Result::is_ok), "{results:?}");
}

// The interval changes stored for any item, oldest first.
async fn all_changes(db: &impl ConnectionTrait) -> Vec<schedule_interval_change::Model> {
    schedule_interval_change::Entity::find()
        .order_by_asc(schedule_interval_change::Column::Id)
        .all(db)
        .await
        .unwrap()
}

fn day(literal: &str) -> chrono::NaiveDate {
    crate::test_support::date(literal)
}

#[test]
fn interval_label_names_each_interval_and_joins_both() {
    assert_eq!(
        interval_label(Some(5000), Some(6)),
        "every 5,000 mi or 6 months"
    );
    assert_eq!(interval_label(Some(10_000), None), "every 10,000 mi");
    assert_eq!(interval_label(None, Some(1)), "every 1 month");
    assert_eq!(interval_label(None, Some(24)), "every 24 months");
    assert_eq!(interval_label(None, None), "no interval");
}

#[tokio::test]
async fn an_interval_change_is_kept_with_its_day_and_reason() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let oil = create(
        &db,
        NewScheduleItem {
            vehicle_id: Some(vid),
            interval_months: Some(12),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();

    let updated = update_for_vehicle_on(
        &db,
        vid,
        oil.id,
        UpdateScheduleItem {
            interval_miles: Some(Some(3000)),
            reason: Some("  Stage 1 tune  ".into()),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    assert_eq!(updated.interval_miles, Some(3000));

    let changes = all_changes(&db).await;
    assert_eq!(changes.len(), 1);
    let c = &changes[0];
    assert_eq!(c.schedule_item_id, oil.id);
    assert_eq!(c.changed_on, day("2026-11-20"));
    assert_eq!(
        (c.old_interval_miles, c.old_interval_months),
        (Some(5000), Some(12))
    );
    assert_eq!(
        (c.new_interval_miles, c.new_interval_months),
        (Some(3000), Some(12))
    );
    assert_eq!(c.reason.as_deref(), Some("Stage 1 tune"));
}

#[tokio::test]
async fn a_blank_reason_is_stored_as_absent() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let oil = create(
        &db,
        NewScheduleItem {
            vehicle_id: Some(vid),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();
    update_for_vehicle_on(
        &db,
        vid,
        oil.id,
        UpdateScheduleItem {
            interval_months: Some(Some(6)),
            reason: Some("   ".into()),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    let changes = all_changes(&db).await;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].reason, None);
}

#[tokio::test]
async fn the_first_change_to_an_inherited_item_records_the_inherited_interval() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_months: Some(12),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();

    let copy = update_for_vehicle_on(
        &db,
        vid,
        inherited.id,
        UpdateScheduleItem {
            interval_miles: Some(Some(3000)),
            reason: Some("Stage 1 tune".into()),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    assert_ne!(copy.id, inherited.id);

    let changes = all_changes(&db).await;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].schedule_item_id, copy.id);
    assert_eq!(
        (
            changes[0].old_interval_miles,
            changes[0].old_interval_months
        ),
        (Some(5000), Some(12))
    );
    assert_eq!(changes[0].new_interval_miles, Some(3000));
    // The listing shows the change on the row the vehicle tracks.
    let listed = list_for_vehicle(&db, vid, false).await.unwrap();
    assert_eq!(listed[0].resolved.effective_item.id, copy.id);
    assert_eq!(listed[0].interval_changes.len(), 1);
}

// The vehicle tracks the template's 5,000 mi row, which shadows the
// platform's 10,000 mi row of the same name, so the change counts from 5,000.
#[tokio::test]
async fn a_change_sent_with_a_shadowed_platform_id_counts_from_the_tracked_interval() {
    let db = test_db().await;
    let (pid, template_id, vid) = seed_chain(&db).await;
    let platform = create(
        &db,
        NewScheduleItem {
            platform_id: Some(pid),
            interval_miles: Some(10_000),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();
    create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();

    update_for_vehicle_on(
        &db,
        vid,
        platform.id,
        UpdateScheduleItem {
            interval_miles: Some(Some(6000)),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();

    let changes = all_changes(&db).await;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].old_interval_miles, Some(5000));
    assert_eq!(changes[0].new_interval_miles, Some(6000));
}

// Seeds a platform row (10,000 mi) and the template row (5,000 mi) that
// shadows it, and returns the platform row, the template row and the vehicle.
async fn shadowed_oil_change(
    db: &impl ConnectionTrait,
) -> (
    maintenance_schedule_item::Model,
    maintenance_schedule_item::Model,
    i32,
) {
    let (pid, template_id, vid) = seed_chain(db).await;
    let platform = create(
        db,
        NewScheduleItem {
            platform_id: Some(pid),
            interval_miles: Some(10_000),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();
    let template = create(
        db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();
    (platform, template, vid)
}

// The copy starts from the template row the vehicle tracks, not from the
// platform row the id names.
#[tokio::test]
async fn an_update_through_a_shadowed_platform_id_copies_the_tracked_row() {
    let db = test_db().await;
    let (platform, template, vid) = shadowed_oil_change(&db).await;

    let copy = update_for_vehicle_on(
        &db,
        vid,
        platform.id,
        UpdateScheduleItem {
            est_cost_cents: Some(Some(7000)),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();

    assert_eq!(copy.interval_miles, Some(5000));
    assert_eq!(copy.overrides_item_id, Some(template.id));
    crate::test_support::assert_empty(&all_changes(&db).await);
    let listed = list_for_vehicle(&db, vid, false).await.unwrap();
    assert_eq!(listed[0].resolved.effective_item.id, copy.id);
    let overrides = listed[0].resolved.overrides.as_ref().unwrap();
    assert_eq!(Some(overrides.id), copy.overrides_item_id);
}

#[tokio::test]
async fn a_dismissal_through_a_shadowed_platform_id_restores_the_tracked_interval() {
    let db = test_db().await;
    let (platform, template, vid) = shadowed_oil_change(&db).await;

    let dismissed = dismiss_for_vehicle(&db, vid, platform.id, None)
        .await
        .unwrap();
    assert_eq!(dismissed.overrides_item_id, Some(template.id));
    let restored = undismiss_for_vehicle(&db, vid, dismissed.id).await.unwrap();

    assert!(restored.enabled);
    assert_eq!(restored.interval_miles, Some(5000));
}

#[tokio::test]
async fn a_reason_with_no_interval_change_is_refused_and_writes_nothing() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();

    for interval_miles in [None, Some(Some(5000))] {
        let err = update_for_vehicle_on(
            &db,
            vid,
            inherited.id,
            UpdateScheduleItem {
                interval_miles,
                notes: Some(Some("synthetic".into())),
                reason: Some("Stage 1 tune".into()),
                ..Default::default()
            },
            day("2026-11-20"),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&err, DomainError::Invalid { field, .. } if field == "reason"),
            "{err:?}"
        );
    }
    crate::test_support::assert_empty(&own_items(&db, vid).await);
    crate::test_support::assert_empty(&all_changes(&db).await);
    assert_eq!(get(&db, inherited.id).await.unwrap().notes, None);
}

#[tokio::test]
async fn a_change_that_sets_the_same_interval_writes_no_row() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let oil = create(
        &db,
        NewScheduleItem {
            vehicle_id: Some(vid),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();
    update_for_vehicle_on(
        &db,
        vid,
        oil.id,
        UpdateScheduleItem {
            interval_miles: Some(Some(5000)),
            interval_months: Some(None),
            notes: Some(Some("same as before".into())),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    crate::test_support::assert_empty(&all_changes(&db).await);
}

#[tokio::test]
async fn the_listing_carries_each_items_changes_newest_first() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let mut ids = Vec::new();
    for name in ["Air filter", "Oil change", "Wipers"] {
        ids.push(
            create(
                &db,
                NewScheduleItem {
                    vehicle_id: Some(vid),
                    ..item_named(name)
                },
            )
            .await
            .unwrap()
            .id,
        );
    }
    for (id, miles, on) in [
        (ids[1], 4000, "2026-01-10"),
        (ids[1], 3000, "2026-06-10"),
        (ids[0], 15_000, "2026-03-01"),
    ] {
        update_for_vehicle_on(
            &db,
            vid,
            id,
            UpdateScheduleItem {
                interval_miles: Some(Some(miles)),
                ..Default::default()
            },
            day(on),
        )
        .await
        .unwrap();
    }

    let listed = list_for_vehicle(&db, vid, false).await.unwrap();
    let changes = |name: &str| -> Vec<Option<i32>> {
        listed
            .iter()
            .find(|r| r.resolved.effective_item.name == name)
            .unwrap()
            .interval_changes
            .iter()
            .map(|c| c.new_interval_miles)
            .collect()
    };
    assert_eq!(changes("Oil change"), [Some(3000), Some(4000)]);
    assert_eq!(changes("Air filter"), [Some(15_000)]);
    crate::test_support::assert_empty(&changes("Wipers"));

    let json = serde_json::to_value(&listed).unwrap();
    let wipers = json
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["effective_item"]["name"] == "Wipers")
        .unwrap();
    assert!(wipers.get("interval_changes").is_none(), "{wipers}");

    let for_vehicle = interval_changes_for_vehicle(&db, vid).await.unwrap();
    let names: Vec<(&str, chrono::NaiveDate)> = for_vehicle
        .iter()
        .map(|c| (c.schedule_item_name.as_str(), c.change.changed_on))
        .collect();
    assert_eq!(
        names,
        [
            ("Oil change", day("2026-06-10")),
            ("Air filter", day("2026-03-01")),
            ("Oil change", day("2026-01-10")),
        ]
    );
    assert_eq!(for_vehicle[0].old_text(), "every 4,000 mi");
    assert_eq!(for_vehicle[0].new_text(), "every 3,000 mi");
}

#[tokio::test]
async fn interval_changes_for_vehicle_leaves_out_other_vehicles() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let other = seed_vehicle(&db, None).await;
    let item = create(
        &db,
        NewScheduleItem {
            vehicle_id: Some(other),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();
    update_for_vehicle_on(
        &db,
        other,
        item.id,
        UpdateScheduleItem {
            interval_miles: Some(Some(3000)),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    crate::test_support::assert_empty(&interval_changes_for_vehicle(&db, vid).await.unwrap());
    assert_eq!(
        interval_changes_for_vehicle(&db, other)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_sent_due_date_is_stated_that_day_clears_together_and_stays_off_inherited_items() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let err = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            next_due_on: Some(day("2027-03-31")),
            ..item_named("Registration")
        },
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, DomainError::Invalid { field, .. } if field == "next_due_on"),
        "{err:?}"
    );

    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_miles: None,
            interval_months: Some(12),
            ..item_named("Registration")
        },
    )
    .await
    .unwrap();
    let copy = update_for_vehicle_on(
        &db,
        vid,
        inherited.id,
        UpdateScheduleItem {
            next_due_on: Some(Some(day("2027-03-31"))),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    assert_eq!(
        StatedDue::of(&copy),
        Some(StatedDue {
            due_on: day("2027-03-31"),
            stated_on: day("2026-11-20"),
        })
    );
    assert_eq!(get(&db, inherited.id).await.unwrap().next_due_on, None);
    crate::test_support::assert_empty(&all_changes(&db).await);

    let send = |next_due_on, on| {
        update_for_vehicle_on(
            &db,
            vid,
            copy.id,
            UpdateScheduleItem {
                next_due_on: Some(next_due_on),
                ..Default::default()
            },
            day(on),
        )
    };
    // Sending the held date again states it again.
    let restated = send(Some(day("2027-03-31")), "2026-11-25").await.unwrap();
    assert_eq!(restated.next_due_stated_on, Some(day("2026-11-25")));
    // Leaving the key out leaves both columns alone.
    let noted = update_for_vehicle_on(
        &db,
        vid,
        copy.id,
        UpdateScheduleItem {
            notes: Some(Some("From the card".into())),
            ..Default::default()
        },
        day("2026-11-26"),
    )
    .await
    .unwrap();
    assert_eq!(StatedDue::of(&noted), StatedDue::of(&restated));
    let moved = send(Some(day("2027-04-30")), "2026-11-26").await.unwrap();
    assert_eq!(moved.next_due_stated_on, Some(day("2026-11-26")));
    let cleared = send(None, "2026-11-27").await.unwrap();
    assert_eq!(StatedDue::of(&cleared), None);
    assert_eq!(
        (cleared.next_due_on, cleared.next_due_stated_on),
        (None, None)
    );

    let own = create_for_vehicle_on(
        &db,
        vid,
        NewScheduleItem {
            interval_miles: None,
            interval_months: Some(24),
            next_due_on: Some(day("2027-06-30")),
            ..item_named("State inspection")
        },
        day("2026-11-28"),
    )
    .await
    .unwrap();
    assert_eq!(own.next_due_on, Some(day("2027-06-30")));
    assert_eq!(own.next_due_stated_on, Some(day("2026-11-28")));
}

// The (old miles, old months, new miles, new months, reason) of each stored
// change, oldest first.
async fn change_rows(
    db: &impl ConnectionTrait,
) -> Vec<(
    Option<i32>,
    Option<i32>,
    Option<i32>,
    Option<i32>,
    Option<String>,
)> {
    all_changes(db)
        .await
        .into_iter()
        .map(|c| {
            (
                c.old_interval_miles,
                c.old_interval_months,
                c.new_interval_miles,
                c.new_interval_months,
                c.reason,
            )
        })
        .collect()
}

#[tokio::test]
async fn a_new_own_version_of_an_inherited_item_records_the_interval_it_replaces() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_months: Some(12),
            ..item_named("Oil change")
        },
    )
    .await
    .unwrap();
    create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Air filter")
        },
    )
    .await
    .unwrap();

    // The same intervals change nothing the car tracks, so a reason is
    // refused and the call writes nothing.
    let err = create_for_vehicle_on(
        &db,
        vid,
        NewScheduleItem {
            reason: Some("Same as before".into()),
            ..item_named("Air filter")
        },
        day("2026-11-20"),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, DomainError::Invalid { field, .. } if field == "reason"),
        "{err:?}"
    );
    crate::test_support::assert_empty(&own_items(&db, vid).await);
    create_for_vehicle_on(&db, vid, item_named("Air filter"), day("2026-11-20"))
        .await
        .unwrap();
    crate::test_support::assert_empty(&all_changes(&db).await);

    let own = create_for_vehicle_on(
        &db,
        vid,
        NewScheduleItem {
            interval_miles: Some(3000),
            reason: Some("Stage 1 tune".into()),
            ..item_named("oil change")
        },
        day("2026-11-21"),
    )
    .await
    .unwrap();
    assert_eq!(
        change_rows(&db).await,
        [(
            Some(5000),
            Some(12),
            Some(3000),
            Some(12),
            Some("Stage 1 tune".into())
        )]
    );
    assert_eq!(all_changes(&db).await[0].schedule_item_id, own.id);
    assert_eq!(all_changes(&db).await[0].changed_on, day("2026-11-21"));
}

#[tokio::test]
async fn a_reason_on_a_new_item_that_replaces_nothing_is_refused() {
    let db = test_db().await;
    let vid = seed_vehicle(&db, None).await;
    let err = create_for_vehicle(
        &db,
        vid,
        NewScheduleItem {
            reason: Some("New job".into()),
            ..item_named("Smog check")
        },
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, DomainError::Invalid { field, .. } if field == "reason"),
        "{err:?}"
    );
    assert_eq!(
        err.to_string(),
        "reason: a reason is kept only when the new item replaces an inherited one with different \
         intervals"
    );
    crate::test_support::assert_empty(&own_items(&db, vid).await);
}

#[tokio::test]
async fn a_rename_onto_an_inherited_name_records_the_interval_it_replaces() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_miles: Some(40_000),
            ..item_named("Spark Plugs")
        },
    )
    .await
    .unwrap();
    let own = create_for_vehicle(
        &db,
        vid,
        NewScheduleItem {
            interval_miles: Some(20_000),
            ..item_named("Plugs")
        },
    )
    .await
    .unwrap();
    crate::test_support::assert_empty(&all_changes(&db).await);

    update_for_vehicle_on(
        &db,
        vid,
        own.id,
        UpdateScheduleItem {
            name: Some("Spark Plugs".into()),
            reason: Some("Colder plugs".into()),
            ..Default::default()
        },
        day("2026-11-22"),
    )
    .await
    .unwrap();
    assert_eq!(
        change_rows(&db).await,
        [(
            Some(40_000),
            None,
            Some(20_000),
            None,
            Some("Colder plugs".into())
        )]
    );
}

#[tokio::test]
async fn a_renewal_is_a_vehicles_own_item_and_never_copied_from_an_inherited_one() {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let err = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            is_renewal: true,
            ..item_named("Registration")
        },
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, DomainError::Invalid { field, .. } if field == "is_renewal"),
        "{err:?}"
    );
    let inherited = create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            ..item_named("Inspection")
        },
    )
    .await
    .unwrap();
    let copy = update_for_vehicle(
        &db,
        vid,
        inherited.id,
        UpdateScheduleItem {
            notes: Some(Some("State sticker".into())),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(!copy.is_renewal);
    let flagged = update_for_vehicle(
        &db,
        vid,
        copy.id,
        UpdateScheduleItem {
            is_renewal: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(flagged.is_renewal);
    assert!(!get(&db, inherited.id).await.unwrap().is_renewal);
}

// A vehicle's own "Oil Change" at 5,000 mi that a template's 10,000-mile
// "Oil Change" came to share a name with after it was added.
async fn own_item_under_a_later_inherited_name() -> (DatabaseConnection, i32, i32) {
    let db = test_db().await;
    let (_pid, template_id, vid) = seed_chain(&db).await;
    let own = maintenance_schedule_item::ActiveModel {
        vehicle_id: Set(Some(vid)),
        name: Set("Oil Change".into()),
        interval_miles: Set(Some(5000)),
        enabled: Set(true),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap()
    .id;
    create(
        &db,
        NewScheduleItem {
            model_template_id: Some(template_id),
            interval_miles: Some(10_000),
            ..item_named("Oil Change")
        },
    )
    .await
    .unwrap();
    (db, vid, own)
}

#[tokio::test]
async fn an_update_without_a_rename_records_against_the_items_own_interval() {
    let (db, vid, own) = own_item_under_a_later_inherited_name().await;
    let costed = update_for_vehicle_on(
        &db,
        vid,
        own,
        UpdateScheduleItem {
            est_cost_cents: Some(Some(9_500)),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    crate::test_support::assert_empty(&all_changes(&db).await);
    assert!(costed.overrides_item_id.is_some());

    let (db, vid, own) = own_item_under_a_later_inherited_name().await;
    update_for_vehicle_on(
        &db,
        vid,
        own,
        UpdateScheduleItem {
            interval_miles: Some(Some(4000)),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    assert_eq!(
        change_rows(&db).await,
        [(Some(5000), None, Some(4000), None, None)]
    );

    let (db, vid, own) = own_item_under_a_later_inherited_name().await;
    update_for_vehicle_on(
        &db,
        vid,
        own,
        UpdateScheduleItem {
            interval_miles: Some(Some(10_000)),
            reason: Some("Back to the factory interval".into()),
            ..Default::default()
        },
        day("2026-11-20"),
    )
    .await
    .unwrap();
    assert_eq!(
        change_rows(&db).await,
        [(
            Some(5000),
            None,
            Some(10_000),
            None,
            Some("Back to the factory interval".into())
        )]
    );
}
