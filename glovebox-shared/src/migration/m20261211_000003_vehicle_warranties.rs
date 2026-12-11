//! Adds `vehicle_warranties`, one row per warranty a vehicle holds, copies
//! each vehicle's stored `warranty_expires_on` and `warranty_expires_miles`
//! into a row that covers `Vehicle`, and drops those two columns.
//!
//! Every vehicle keeps its id and every other column, and a vehicle that held
//! neither bound gets no row. Running it again finds the columns gone and
//! changes nothing.

use sea_orm_migration::prelude::*;

use super::{
    m20261124_000001_drop_unused_columns::occurrences,
    schema::{has_column, index},
};

const WHAT: &str = "moving the warranty of vehicles into vehicle_warranties";

// The table's rules as this migration writes them. A rule changes only
// through a new migration. Each CHECK carries a name, which
// `schema::has_check` finds it by, and the builder writes only unnamed ones.
// A warranty with no bound cannot be judged, so a row holds at least one.
const CREATE_VEHICLE_WARRANTIES: &str = "CREATE TABLE IF NOT EXISTS vehicle_warranties (
    id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
    vehicle_id INTEGER NOT NULL,
    covers TEXT NOT NULL,
    granted_by TEXT,
    starts_on TEXT,
    expires_on TEXT,
    expires_miles INTEGER,
    conditions TEXT,
    notes TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (vehicle_id) REFERENCES vehicles (id) ON DELETE CASCADE,
    CONSTRAINT vehicle_warranties_covers_not_blank CHECK (trim(covers) <> ''),
    CONSTRAINT vehicle_warranties_has_a_bound
        CHECK (expires_on IS NOT NULL OR expires_miles IS NOT NULL),
    CONSTRAINT vehicle_warranties_miles_above_zero
        CHECK (expires_miles IS NULL OR expires_miles > 0),
    CONSTRAINT vehicle_warranties_starts_by_its_end
        CHECK (starts_on IS NULL OR expires_on IS NULL OR starts_on <= expires_on)
)";

// The stamps are the vehicle's, so a copied row reads as old as the record
// it came from. A stored mileage of zero or less, which no write refused, is
// no bound and is copied as none, so a vehicle holding only such a mileage
// gets no row. Stopping the upgrade over it would strand the owner: every
// upgraded program refuses the old schema, and no tool sets the column.
const COPY: &str = "INSERT INTO vehicle_warranties (vehicle_id, covers, expires_on, \
                    expires_miles, created_at, updated_at) SELECT id, 'Vehicle', \
                    warranty_expires_on, CASE WHEN warranty_expires_miles > 0 THEN \
                    warranty_expires_miles END, created_at, updated_at FROM vehicles WHERE \
                    warranty_expires_on IS NOT NULL OR warranty_expires_miles > 0";

const DROPPED: [&str; 2] = ["warranty_expires_on", "warranty_expires_miles"];

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // One transaction holds every step, so a failure leaves the database
        // as it was and a rerun starts from there.
        let txn = crate::services::begin_write(manager.get_connection()).await?;
        let schema = SchemaManager::new(&txn);
        txn.execute_unprepared(CREATE_VEHICLE_WARRANTIES).await?;
        schema
            .create_index(index(
                "idx_vehicle_warranties_vehicle",
                "vehicle_warranties",
                &["vehicle_id"],
            ))
            .await?;

        // The copy and the drop share the transaction, so a database that
        // still has the columns has no copied row yet.
        if has_column(&txn, "vehicles", DROPPED[0]).await? {
            txn.execute_unprepared(COPY).await?;
        }
        for column in DROPPED {
            if !has_column(&txn, "vehicles", column).await? {
                continue;
            }
            // No constraint, index or trigger names either column: the
            // full-text index of vehicles covers only its text columns. The
            // column's own declaration is then the one place that names it,
            // and a definition spelled another way would make SQLite refuse
            // the drop with a message that does not say why.
            let named = occurrences(&txn, "vehicles", column).await?;
            if named != 1 {
                return Err(DbErr::Migration(format!(
                    "{WHAT} stopped: the stored definition of vehicles names {column} {named} \
                     times where one declaration is expected. Nothing was changed."
                )));
            }
            // DROP COLUMN rewrites the rows in place, so every rowid stays and
            // no foreign key action runs, which a rebuild of vehicles would
            // set off (docs/adr/0027-unused-columns-are-dropped.md).
            txn.execute_unprepared(&format!("ALTER TABLE vehicles DROP COLUMN {column}"))
                .await?;
        }
        drop(schema);
        txn.commit().await
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // A vehicle may hold several warranties, which two columns cannot
        // hold, so `down` leaves the tables as `up` made them.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, QuerySelect};
    use sea_orm_migration::MigratorTrait;

    use crate::{
        entities::vehicle,
        migration::{
            Migrator,
            schema::testing::{count, fts_integrity, migrated_to, text},
        },
    };

    // Thirty-one migrations run before this one.
    const BEFORE: u32 = 31;

    const STAMP: &str = "'2026-12-11T00:00:00+00:00'";

    // A database as the previous migration leaves it. Vehicle 1 holds both
    // bounds and a mileage reading, vehicle 2 only a date, and vehicle 3 none.
    async fn db_before() -> DatabaseConnection {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO vehicles (id, name, warranty_expires_on, warranty_expires_miles,
                     created_at, updated_at)
                 VALUES (1, 'Golf', '2027-06-30', 60000, {STAMP}, {STAMP}),
                        (2, 'Alltrack', '2025-01-31', NULL, {STAMP}, {STAMP}),
                        (3, 'Beetle', NULL, NULL, {STAMP}, {STAMP});
             INSERT INTO mileage_log (id, vehicle_id, mileage, recorded_at, created_at)
                 VALUES (5, 1, 41000, '2026-12-01', {STAMP});"
        ))
        .await
        .unwrap();
        db
    }

    async fn rows(db: &DatabaseConnection) -> String {
        text(
            db,
            "SELECT ifnull(group_concat(vehicle_id || ':' || covers || ':' || ifnull(expires_on, \
             '-') || ':' || ifnull(expires_miles, '-'), ' '), '') FROM (SELECT * FROM \
             vehicle_warranties ORDER BY vehicle_id)",
        )
        .await
    }

    #[tokio::test]
    async fn each_stored_warranty_becomes_a_row_and_the_columns_go() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();

        assert_eq!(
            rows(&db).await,
            "1:Vehicle:2027-06-30:60000 2:Vehicle:2025-01-31:-"
        );
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM pragma_table_info('vehicles') WHERE name LIKE 'warranty%'"
            )
            .await,
            0
        );
        assert_eq!(
            text(
                &db,
                "SELECT created_at || '|' || updated_at FROM vehicle_warranties WHERE vehicle_id \
                 = 1"
            )
            .await,
            "2026-12-11T00:00:00+00:00|2026-12-11T00:00:00+00:00"
        );
        // The vehicles keep their ids and the columns this test reads, and
        // their children stay.
        let cars: Vec<(i32, String)> = vehicle::Entity::find()
            .select_only()
            .column(vehicle::Column::Id)
            .column(vehicle::Column::Name)
            .into_tuple()
            .all(&db)
            .await
            .unwrap();
        assert_eq!(
            cars,
            [
                (1, "Golf".to_owned()),
                (2, "Alltrack".to_owned()),
                (3, "Beetle".to_owned()),
            ]
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM mileage_log WHERE vehicle_id = 1").await,
            1
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM pragma_foreign_key_check").await,
            0
        );
        assert_eq!(text(&db, "PRAGMA integrity_check").await, "ok");
        fts_integrity(&db, &["fts_vehicles"]).await;
    }

    #[tokio::test]
    async fn the_table_refuses_a_row_that_breaks_a_rule() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        let insert = |values: &str| {
            format!(
                "INSERT INTO vehicle_warranties (vehicle_id, covers, starts_on, expires_on, \
                 expires_miles, created_at, updated_at) VALUES ({values}, {STAMP}, {STAMP})"
            )
        };
        for refused in [
            "3, 'Turbo', NULL, NULL, NULL",
            "3, '  ', NULL, '2027-01-01', NULL",
            "3, 'Turbo', NULL, NULL, 0",
            "3, 'Turbo', '2027-02-01', '2027-01-01', NULL",
            "99, 'Turbo', NULL, '2027-01-01', NULL",
        ] {
            assert!(
                db.execute_unprepared(&insert(refused)).await.is_err(),
                "{refused}"
            );
        }
        db.execute_unprepared(&insert("3, 'Turbo', '2027-01-01', '2027-01-01', 1"))
            .await
            .unwrap();
        db.execute_unprepared("DELETE FROM vehicles WHERE id = 3")
            .await
            .unwrap();
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM vehicle_warranties WHERE vehicle_id = 3"
            )
            .await,
            0
        );
    }

    // A stored mileage of zero or less is no bound: vehicle 2 keeps its date
    // alone, and vehicle 3, with no date, gets no row.
    #[tokio::test]
    async fn a_stored_mileage_of_zero_or_less_is_copied_as_no_bound() {
        let db = db_before().await;
        db.execute_unprepared(
            "UPDATE vehicles SET warranty_expires_miles = -5 WHERE id = 2;
             UPDATE vehicles SET warranty_expires_miles = 0 WHERE id = 3;",
        )
        .await
        .unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!(
            rows(&db).await,
            "1:Vehicle:2027-06-30:60000 2:Vehicle:2025-01-31:-"
        );
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM pragma_table_info('vehicles') WHERE name LIKE 'warranty%'"
            )
            .await,
            0
        );
    }

    #[tokio::test]
    async fn a_second_run_changes_nothing() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        let schema =
            "SELECT group_concat(sql, ';') FROM (SELECT sql FROM sqlite_schema ORDER BY name)";
        let before = (text(&db, schema).await, rows(&db).await);
        db.execute_unprepared(
            "DELETE FROM seaql_migrations WHERE version LIKE '%vehicle_warranties'",
        )
        .await
        .unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!((text(&db, schema).await, rows(&db).await), before);
    }
}
