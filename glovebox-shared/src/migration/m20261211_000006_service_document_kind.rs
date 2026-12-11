//! Adds `service_records.document_kind` and `service_records.estimated_total_cents`,
//! which record the kind of document a service came from and the estimated
//! total it prints. CHECK constraints keep the kind to its list and the
//! estimate to zero or more.
//!
//! No stored service gets a kind or an estimate, because nothing says what
//! any of them came from. Running it again finds the columns and the checks
//! and changes nothing.

use sea_orm_migration::prelude::*;

use super::{
    m20261113_000001_job_checklist::add_column,
    schema::{Check, add_checks},
};

const CHECKS: &[Check] = &[
    Check {
        table: "service_records",
        name: "service_records_document_kind_listed",
        holds: "document_kind IS NULL OR document_kind IN ('invoice', 'work_order', 'receipt')",
    },
    Check {
        table: "service_records",
        name: "service_records_estimate_not_negative",
        holds: "estimated_total_cents IS NULL OR estimated_total_cents >= 0",
    },
];

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        add_column(manager, "service_records", "document_kind", "TEXT").await?;
        add_column(
            manager,
            "service_records",
            "estimated_total_cents",
            "INTEGER",
        )
        .await?;
        let txn = crate::services::begin_write(manager.get_connection()).await?;
        add_checks(&txn, "adding the document kind checks of services", CHECKS).await?;
        txn.commit().await
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // The columns and their CHECK constraints are inert once the code that
        // reads them is gone, so nothing is undone.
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
    const BEFORE: u32 = 34;

    const STAMP: &str = "'2026-12-11T00:00:00+00:00'";

    async fn db_before() -> DatabaseConnection {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO vehicles (id, name, created_at, updated_at)
                 VALUES (1, 'Golf', {STAMP}, {STAMP});
             INSERT INTO service_records (id, vehicle_id, service_date, total_cost_cents,
                 paid_by, performed_by, created_at, updated_at)
                 VALUES (900, 1, '2026-12-01', 50000, 'self', 'shop', {STAMP}, {STAMP}),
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
    async fn stored_services_keep_every_column_and_get_no_kind_or_estimate() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!(count(&db, "SELECT count(*) FROM service_records").await, 2);
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM service_records WHERE document_kind IS NOT NULL OR \
                 estimated_total_cents IS NOT NULL"
            )
            .await,
            0
        );
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM service_records WHERE id = 900 AND total_cost_cents = 50000"
            )
            .await,
            1
        );
    }

    #[tokio::test]
    async fn each_check_refuses_a_row_that_breaks_it() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        assert!(set(&db, 900, "document_kind = 'estimate'").await.is_err());
        assert!(set(&db, 900, "estimated_total_cents = -1").await.is_err());
        for kind in ["invoice", "work_order", "receipt"] {
            set(&db, 900, &format!("document_kind = '{kind}'"))
                .await
                .unwrap();
        }
        // An estimate sits beside a total, and an estimate sits with no total.
        set(&db, 900, "estimated_total_cents = 0").await.unwrap();
        set(
            &db,
            901,
            "estimated_total_cents = 45000, document_kind = 'work_order'",
        )
        .await
        .unwrap();
        set(
            &db,
            900,
            "document_kind = NULL, estimated_total_cents = NULL",
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn running_it_again_changes_nothing() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        Migrator::down(&db, Some(1)).await.unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        for name in [
            "service_records_document_kind_listed",
            "service_records_estimate_not_negative",
        ] {
            let sql = format!(
                "SELECT count(*) FROM sqlite_schema WHERE name = 'service_records' AND instr(sql, \
                 '{name}') > 0"
            );
            assert_eq!(count(&db, &sql).await, 1, "{name}");
        }
    }
}
