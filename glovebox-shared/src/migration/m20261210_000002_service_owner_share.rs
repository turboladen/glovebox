//! Adds `service_records.owner_paid_cents`, the share of a service's total
//! the owner paid when a flat amount, such as a deductible, fits no line. A
//! CHECK keeps the share between zero and the total.

use sea_orm_migration::prelude::*;

use super::{
    m20261113_000001_job_checklist::add_column,
    schema::{Check, add_checks},
};

const CHECKS: &[Check] = &[Check {
    table: "service_records",
    name: "service_records_owner_paid_within_total",
    holds: "owner_paid_cents IS NULL OR (owner_paid_cents >= 0 AND total_cost_cents IS NOT NULL \
            AND owner_paid_cents <= total_cost_cents)",
}];

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        add_column(manager, "service_records", "owner_paid_cents", "INTEGER").await?;
        // One transaction pins one connection, which `PRAGMA writable_schema`
        // needs, and leaves nothing half done when a step fails.
        let txn = crate::services::begin_write(manager.get_connection()).await?;
        add_checks(&txn, "adding the owner's share check", CHECKS).await?;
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
    const BEFORE: u32 = 28;

    const STAMP: &str = "'2026-12-10T00:00:00+00:00'";

    async fn db_before() -> DatabaseConnection {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO vehicles (id, name, created_at, updated_at)
                 VALUES (1, 'Golf', {STAMP}, {STAMP});
             INSERT INTO service_records (id, vehicle_id, service_date, total_cost_cents,
                 paid_by, performed_by, created_at, updated_at)
                 VALUES (900, 1, '2026-12-01', 50000, 'insurance', 'shop', {STAMP}, {STAMP}),
                        (901, 1, '2026-12-02', NULL, 'self', 'shop', {STAMP}, {STAMP});"
        ))
        .await
        .unwrap();
        db
    }

    async fn set(db: &DatabaseConnection, id: i32, set: &str) -> Result<(), sea_orm::DbErr> {
        db.execute_unprepared(&format!("UPDATE service_records SET {set} WHERE id = {id}"))
            .await
            .map(|_| ())
    }

    #[tokio::test]
    async fn stored_services_keep_a_null_share_and_the_check_holds() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM service_records WHERE owner_paid_cents IS NULL"
            )
            .await,
            2
        );
        set(&db, 900, "owner_paid_cents = 0").await.unwrap();
        set(&db, 900, "owner_paid_cents = 50000").await.unwrap();
        set(&db, 900, "owner_paid_cents = 25000").await.unwrap();
        for (id, bad) in [
            (900, "owner_paid_cents = -1"),
            (900, "owner_paid_cents = 50001"),
            // A share needs a total to sit under.
            (901, "owner_paid_cents = 100"),
            // The total cannot drop under a stored share or go away.
            (900, "total_cost_cents = 24999"),
            (900, "total_cost_cents = NULL"),
        ] {
            assert!(set(&db, id, bad).await.is_err(), "{bad}");
        }
        set(&db, 900, "owner_paid_cents = NULL, total_cost_cents = NULL")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn running_it_again_changes_nothing() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        Migrator::down(&db, Some(1)).await.unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        let sql = "SELECT count(*) FROM sqlite_schema WHERE name = 'service_records' AND \
                   instr(sql, 'service_records_owner_paid_within_total') > 0";
        assert_eq!(count(&db, sql).await, 1);
    }
}
