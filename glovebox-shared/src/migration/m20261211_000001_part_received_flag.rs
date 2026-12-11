//! Adds `parts.received`, whether the part has arrived, so a part can be
//! received on a day nobody knows. A stored `received_on` marks its part
//! received, and a CHECK keeps a day from sitting on a part that is not.

use sea_orm_migration::prelude::*;

use super::{
    m20261113_000001_job_checklist::add_column,
    schema::{Check, add_checks},
};

const CHECKS: &[Check] = &[Check {
    table: "parts",
    name: "parts_day_while_received",
    holds: "received_on IS NULL OR received = 1",
}];

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        add_column(manager, "parts", "received", "INTEGER NOT NULL DEFAULT 0").await?;
        // One transaction pins one connection, which `PRAGMA writable_schema`
        // needs, and leaves nothing half done when a step fails.
        let txn = crate::services::begin_write(manager.get_connection()).await?;
        txn.execute_unprepared("UPDATE parts SET received = 1 WHERE received_on IS NOT NULL")
            .await?;
        add_checks(&txn, "adding the received check of parts", CHECKS).await?;
        txn.commit().await
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // The column and its CHECK are inert once the code that reads them is
        // gone, so nothing is undone.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::{ConnectionTrait, DatabaseConnection};
    use sea_orm_migration::MigratorTrait;

    use crate::migration::{
        Migrator,
        schema::testing::{count, migrated_to},
    };

    // The number of migrations that run before this one.
    const BEFORE: u32 = 29;

    const STAMP: &str = "'2026-12-11T00:00:00+00:00'";

    // A database holding one part with an arrival day, one bought and not
    // received, and one installed.
    async fn db_before() -> DatabaseConnection {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO vehicles (id, name, created_at, updated_at)
                 VALUES (1, 'Golf', {STAMP}, {STAMP});
             INSERT INTO parts (id, vehicle_id, name, status, received_on, created_at,
                     updated_at)
                 VALUES (1, 1, 'Arrived', 'purchased', '2026-12-01', {STAMP}, {STAMP}),
                        (2, 1, 'Ordered', 'purchased', NULL, {STAMP}, {STAMP}),
                        (3, 1, 'Fitted', 'installed', '2026-11-01', {STAMP}, {STAMP});"
        ))
        .await
        .unwrap();
        db
    }

    async fn set(db: &DatabaseConnection, id: i32, set: &str) -> Result<(), sea_orm::DbErr> {
        db.execute_unprepared(&format!("UPDATE parts SET {set} WHERE id = {id}"))
            .await
            .map(|_| ())
    }

    #[tokio::test]
    async fn a_stored_day_marks_its_part_received() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!(
            count(&db, "SELECT count(*) FROM parts WHERE received = 1").await,
            2
        );
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM parts WHERE received = 1 AND received_on IS NULL"
            )
            .await,
            0
        );
        assert_eq!(
            count(&db, "SELECT received FROM parts WHERE id = 2").await,
            0
        );
    }

    #[tokio::test]
    async fn a_day_needs_a_received_part_and_a_part_may_be_received_with_no_day() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        // Received on a day nobody knows.
        set(&db, 2, "received = 1").await.unwrap();
        // A day on a part that is not received, either way round.
        assert!(set(&db, 1, "received = 0").await.is_err());
        set(&db, 2, "received = 0").await.unwrap();
        assert!(set(&db, 2, "received_on = '2026-12-02'").await.is_err());
        set(&db, 2, "received = 1, received_on = '2026-12-02'")
            .await
            .unwrap();
        set(&db, 1, "received = 0, received_on = NULL")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn running_it_again_changes_nothing() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        Migrator::down(&db, Some(1)).await.unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        let sql = "SELECT count(*) FROM sqlite_schema WHERE name = 'parts' AND instr(sql, \
                   'parts_day_while_received') > 0";
        assert_eq!(count(&db, sql).await, 1);
        assert_eq!(
            count(&db, "SELECT count(*) FROM parts WHERE received = 1").await,
            2
        );
    }
}
