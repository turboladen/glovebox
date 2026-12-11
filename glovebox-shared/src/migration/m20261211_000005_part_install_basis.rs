//! Adds `parts.install_basis` and `parts.install_verified_on`, which record
//! how the owner knows a part is on the car, with the CHECK constraints that keep the
//! pair inside the states `part::HowKnown` holds.
//!
//! No stored part gets a basis, because nothing says how any of them was
//! known. Running it again finds the columns and the checks and changes
//! nothing.

use sea_orm_migration::prelude::*;

use super::{
    m20261113_000001_job_checklist::add_column,
    schema::{Check, add_checks},
};

const CHECKS: &[Check] = &[
    Check {
        table: "parts",
        name: "parts_install_basis_listed",
        holds: "install_basis IS NULL OR install_basis IN ('invoice_lists_part', \
                'invoice_mentions_customer_parts', 'owner_verified')",
    },
    Check {
        table: "parts",
        name: "parts_install_basis_while_fitted",
        holds: "install_basis IS NULL OR status IN ('installed', 'replaced')",
    },
    Check {
        table: "parts",
        name: "parts_verified_day_needs_owner",
        holds: "install_verified_on IS NULL OR install_basis IS 'owner_verified'",
    },
];

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        add_column(manager, "parts", "install_basis", "TEXT").await?;
        add_column(manager, "parts", "install_verified_on", "TEXT").await?;
        let txn = crate::services::begin_write(manager.get_connection()).await?;
        add_checks(&txn, "adding the install basis checks of parts", CHECKS).await?;
        txn.commit().await
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // The columns and their CHECK constraints are inert once the code that reads
        // them is gone, so nothing is undone.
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
    const BEFORE: u32 = 33;

    const STAMP: &str = "'2026-12-11T00:00:00+00:00'";

    // A database holding one part bought and one installed.
    async fn db_before() -> DatabaseConnection {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO vehicles (id, name, created_at, updated_at)
                 VALUES (1, 'Golf', {STAMP}, {STAMP});
             INSERT INTO parts (id, vehicle_id, name, status, installed_date, created_at,
                     updated_at)
                 VALUES (1, 1, 'Bought', 'purchased', NULL, {STAMP}, {STAMP}),
                        (2, 1, 'Fitted', 'installed', '2026-11-01', {STAMP}, {STAMP});"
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
    async fn stored_parts_keep_every_column_and_get_no_basis() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!(count(&db, "SELECT count(*) FROM parts").await, 2);
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM parts WHERE install_basis IS NOT NULL OR \
                 install_verified_on IS NOT NULL"
            )
            .await,
            0
        );
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM parts WHERE id = 2 AND installed_date = '2026-11-01'"
            )
            .await,
            1
        );
    }

    #[tokio::test]
    async fn each_check_refuses_a_row_that_breaks_it() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        // A value outside the list.
        assert!(set(&db, 2, "install_basis = 'guess'").await.is_err());
        // A basis on a part that is not on the car.
        assert!(
            set(&db, 1, "install_basis = 'invoice_lists_part'")
                .await
                .is_err()
        );
        // A verified day with another basis, or with none.
        assert!(
            set(
                &db,
                2,
                "install_basis = 'invoice_lists_part', install_verified_on = '2026-12-01'"
            )
            .await
            .is_err()
        );
        assert!(
            set(&db, 2, "install_verified_on = '2026-12-01'")
                .await
                .is_err()
        );
        set(
            &db,
            2,
            "install_basis = 'owner_verified', install_verified_on = '2026-12-01'",
        )
        .await
        .unwrap();
        set(
            &db,
            2,
            "install_basis = 'owner_verified', install_verified_on = NULL",
        )
        .await
        .unwrap();
        // A part cannot come off the car holding a basis.
        assert!(set(&db, 2, "status = 'purchased'").await.is_err());
    }

    #[tokio::test]
    async fn running_it_again_changes_nothing() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        Migrator::down(&db, Some(1)).await.unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        let sql = "SELECT count(*) FROM sqlite_schema WHERE name = 'parts' AND instr(sql, \
                   'parts_install_basis_while_fitted') > 0";
        assert_eq!(count(&db, sql).await, 1);
        assert_eq!(count(&db, "SELECT count(*) FROM parts").await, 2);
    }
}
