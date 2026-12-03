//! Adds `schedule_interval_changes`, one row per change to a schedule item's
//! mileage or time interval with the day it changed, the intervals before and
//! after, and why, and `maintenance_schedule_items.next_due_on`, a due date
//! the owner states, with `next_due_stated_on`, the day they stated it, and
//! `is_renewal`, which marks paperwork such as registration. CHECK constraints keep the
//! two dates set together and both the date and the flag on a vehicle's own
//! items.

use sea_orm_migration::prelude::*;

use super::{
    m20261113_000001_job_checklist::add_column,
    schema::{Check, add_checks, index},
};

// The table's rules as this migration writes them. A rule changes only
// through a new migration. The table is written as SQL because each CHECK
// carries a name, which `schema::has_check` finds it by, and the builder
// writes only unnamed ones.
const CREATE_INTERVAL_CHANGES: &str = "CREATE TABLE IF NOT EXISTS schedule_interval_changes (
    id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
    schedule_item_id INTEGER NOT NULL,
    changed_on TEXT NOT NULL,
    old_interval_miles INTEGER,
    old_interval_months INTEGER,
    new_interval_miles INTEGER,
    new_interval_months INTEGER,
    reason TEXT,
    created_at TEXT NOT NULL,
    FOREIGN KEY (schedule_item_id) REFERENCES maintenance_schedule_items (id) ON DELETE CASCADE,
    CONSTRAINT schedule_interval_changes_old_miles_positive
        CHECK (old_interval_miles IS NULL OR old_interval_miles > 0),
    CONSTRAINT schedule_interval_changes_old_months_positive
        CHECK (old_interval_months IS NULL OR old_interval_months > 0),
    CONSTRAINT schedule_interval_changes_new_miles_positive
        CHECK (new_interval_miles IS NULL OR new_interval_miles > 0),
    CONSTRAINT schedule_interval_changes_new_months_positive
        CHECK (new_interval_months IS NULL OR new_interval_months > 0)
)";

const CHECKS: &[Check] = &[
    Check {
        table: "maintenance_schedule_items",
        name: "maintenance_schedule_items_due_date_stated_on_a_day",
        holds: "(next_due_on IS NULL) = (next_due_stated_on IS NULL)",
    },
    Check {
        table: "maintenance_schedule_items",
        name: "maintenance_schedule_items_due_date_on_vehicle_item",
        holds: "next_due_on IS NULL OR vehicle_id IS NOT NULL",
    },
    Check {
        table: "maintenance_schedule_items",
        name: "maintenance_schedule_items_renewal_on_vehicle_item",
        holds: "is_renewal = 0 OR vehicle_id IS NOT NULL",
    },
];

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(CREATE_INTERVAL_CHANGES).await?;
        manager
            .create_index(index(
                "idx_schedule_interval_changes_schedule_item",
                "schedule_interval_changes",
                &["schedule_item_id"],
            ))
            .await?;
        add_column(manager, "maintenance_schedule_items", "next_due_on", "TEXT").await?;
        add_column(
            manager,
            "maintenance_schedule_items",
            "next_due_stated_on",
            "TEXT",
        )
        .await?;
        add_column(
            manager,
            "maintenance_schedule_items",
            "is_renewal",
            "INTEGER NOT NULL DEFAULT 0",
        )
        .await?;
        // One transaction pins one connection, which `PRAGMA writable_schema`
        // needs, and leaves nothing half done when a step fails.
        let txn = crate::services::begin_write(db).await?;
        add_checks(
            &txn,
            "adding the stated due date and renewal checks",
            CHECKS,
        )
        .await?;
        txn.commit().await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The schedule item columns and their CHECK constraints are inert once the code
        // that reads them is gone, so `down` drops only the table.
        manager
            .drop_table(
                Table::drop()
                    .table(Alias::new("schedule_interval_changes"))
                    .if_exists()
                    .to_owned(),
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::ConnectionTrait;
    use sea_orm_migration::MigratorTrait;

    use crate::migration::{
        Migrator,
        schema::testing::{count, migrated_to},
    };

    // Twenty-four migrations run before this one.
    const BEFORE: u32 = 24;

    const STAMP: &str = "'2026-12-02T00:00:00+00:00'";

    async fn change(db: &sea_orm::DatabaseConnection, values: &str) -> Result<(), sea_orm::DbErr> {
        db.execute_unprepared(&format!(
            "INSERT INTO schedule_interval_changes (schedule_item_id, changed_on,
                 old_interval_miles, old_interval_months, new_interval_miles,
                 new_interval_months, reason, created_at)
             VALUES (900, '2026-12-02', {values}, {STAMP})"
        ))
        .await
        .map(|_| ())
    }

    async fn stated(db: &sea_orm::DatabaseConnection, set: &str) -> Result<(), sea_orm::DbErr> {
        db.execute_unprepared(&format!(
            "UPDATE maintenance_schedule_items SET {set} WHERE id = 900"
        ))
        .await
        .map(|_| ())
    }

    #[tokio::test]
    async fn the_table_and_the_stated_date_keep_their_rules_and_rerun() {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO vehicles (id, name, created_at, updated_at)
                 VALUES (1, 'Golf', {STAMP}, {STAMP});
             INSERT INTO maintenance_schedule_items (id, vehicle_id, name, interval_miles,
                 enabled, created_at, updated_at)
                 VALUES (900, 1, 'Oil change', 10000, 1, {STAMP}, {STAMP});"
        ))
        .await
        .unwrap();

        Migrator::up(&db, Some(1)).await.unwrap();
        Migrator::down(&db, Some(1)).await.unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();

        change(&db, "10000, NULL, 5000, NULL, 'Stage 1 tune'")
            .await
            .unwrap();
        change(&db, "NULL, NULL, NULL, 6, NULL").await.unwrap();
        for bad in [
            "0, NULL, 5000, NULL, NULL",
            "NULL, -1, 5000, NULL, NULL",
            "NULL, NULL, 0, NULL, NULL",
            "NULL, NULL, NULL, 0, NULL",
        ] {
            assert!(change(&db, bad).await.is_err(), "{bad}");
        }
        assert_eq!(
            count(&db, "SELECT count(*) FROM schedule_interval_changes").await,
            2
        );

        assert!(stated(&db, "next_due_on = '2027-03-31'").await.is_err());
        assert!(
            stated(&db, "next_due_stated_on = '2026-12-02'")
                .await
                .is_err()
        );
        stated(
            &db,
            "next_due_on = '2027-03-31', next_due_stated_on = '2026-12-02'",
        )
        .await
        .unwrap();
        assert!(stated(&db, "next_due_stated_on = NULL").await.is_err());
        // The stated date and the renewal flag stay on a vehicle's own items.
        let inherited = "(SELECT min(id) FROM maintenance_schedule_items WHERE vehicle_id IS NULL)";
        for set in [
            "next_due_on = '2027-03-31', next_due_stated_on = '2026-12-02'",
            "is_renewal = 1",
        ] {
            let sql = format!("UPDATE maintenance_schedule_items SET {set} WHERE id = {inherited}");
            assert!(db.execute_unprepared(&sql).await.is_err(), "{set}");
        }
        assert_eq!(
            count(
                &db,
                "SELECT is_renewal FROM maintenance_schedule_items WHERE id = 900"
            )
            .await,
            0
        );
        stated(&db, "is_renewal = 1").await.unwrap();
        stated(&db, "next_due_on = NULL, next_due_stated_on = NULL")
            .await
            .unwrap();
        for name in [
            "maintenance_schedule_items_due_date_stated_on_a_day",
            "maintenance_schedule_items_due_date_on_vehicle_item",
            "maintenance_schedule_items_renewal_on_vehicle_item",
        ] {
            let sql = format!(
                "SELECT count(*) FROM sqlite_schema WHERE name = 'maintenance_schedule_items' AND \
                 instr(sql, '{name}') > 0"
            );
            assert_eq!(count(&db, &sql).await, 1, "{name}");
        }

        db.execute_unprepared("DELETE FROM maintenance_schedule_items WHERE id = 900")
            .await
            .unwrap();
        assert_eq!(
            count(&db, "SELECT count(*) FROM schedule_interval_changes").await,
            0
        );
    }
}
