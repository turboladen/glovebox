//! Adds `shops.predecessor_shop_id`, the shop that ran the same premises
//! before this one. The key is `ON DELETE SET NULL`, so deleting a shop clears
//! the link of the shop that named it, and a CHECK keeps a shop from naming
//! itself.
//!
//! Every stored shop keeps each of its columns and starts with no
//! predecessor.

use sea_orm_migration::prelude::*;

use super::{
    m20261113_000001_job_checklist::add_column,
    schema::{Check, add_checks, index},
};

const CHECKS: &[Check] = &[Check {
    table: "shops",
    name: "shops_not_own_predecessor",
    holds: "predecessor_shop_id IS NOT id",
}];

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The key comes with the new column, which starts out null. A key on
        // a column that already holds data is added by editing the table
        // definition instead (ADR 0003).
        add_column(
            manager,
            "shops",
            "predecessor_shop_id",
            "INTEGER REFERENCES shops(id) ON DELETE SET NULL",
        )
        .await?;
        manager
            .create_index(index(
                "idx_shops_predecessor",
                "shops",
                &["predecessor_shop_id"],
            ))
            .await?;
        // One transaction pins one connection, which `PRAGMA writable_schema`
        // needs.
        let txn = crate::services::begin_write(manager.get_connection()).await?;
        add_checks(&txn, "adding the predecessor check of shops", CHECKS).await?;
        txn.commit().await
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // The column, its key and its CHECK are inert once the code that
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
        schema::testing::{count, migrated_to, text},
    };

    // The number of migrations that run before this one.
    const BEFORE: u32 = 32;

    const STAMP: &str = "'2026-12-11T00:00:00+00:00'";

    async fn db_before() -> DatabaseConnection {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO shops (id, name, address, phone, website, specialty, notes, created_at, \
             updated_at) VALUES (1, 'Clovis Volkswagen', '1 Main St', '555-0100', \
             'https://a.example', 'VW dealer', 'Sold to a new owner.', {STAMP}, {STAMP}), \
             (2, 'Volkswagen of Clovis', NULL, NULL, NULL, NULL, NULL, {STAMP}, {STAMP})"
        ))
        .await
        .unwrap();
        db
    }

    async fn run(db: &DatabaseConnection, sql: &str) -> Result<(), sea_orm::DbErr> {
        db.execute_unprepared(sql).await.map(|_| ())
    }

    #[tokio::test]
    async fn a_stored_shop_keeps_every_other_column_and_has_no_predecessor() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!(
            text(
                &db,
                "SELECT name || '|' || address || '|' || phone || '|' || website || '|' || \
                 specialty || '|' || notes || '|' || created_at FROM shops WHERE id = 1"
            )
            .await,
            "Clovis Volkswagen|1 Main St|555-0100|https://a.example|VW dealer|Sold to a new \
             owner.|2026-12-11T00:00:00+00:00"
        );
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM shops WHERE predecessor_shop_id IS NULL"
            )
            .await,
            2
        );
    }

    #[tokio::test]
    async fn a_shop_cannot_name_itself_and_a_missing_shop_is_refused() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        run(&db, "PRAGMA foreign_keys = ON").await.unwrap();
        assert!(
            run(&db, "UPDATE shops SET predecessor_shop_id = 2 WHERE id = 2")
                .await
                .is_err()
        );
        assert!(
            run(
                &db,
                "UPDATE shops SET predecessor_shop_id = 99 WHERE id = 2"
            )
            .await
            .is_err()
        );
        run(&db, "UPDATE shops SET predecessor_shop_id = 1 WHERE id = 2")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn deleting_a_shop_clears_the_link_of_the_shop_that_named_it() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        run(&db, "PRAGMA foreign_keys = ON").await.unwrap();
        run(&db, "UPDATE shops SET predecessor_shop_id = 1 WHERE id = 2")
            .await
            .unwrap();
        run(&db, "DELETE FROM shops WHERE id = 1").await.unwrap();
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM shops WHERE id = 2 AND predecessor_shop_id IS NULL"
            )
            .await,
            1
        );
    }

    #[tokio::test]
    async fn running_it_again_changes_nothing() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        run(&db, "UPDATE shops SET predecessor_shop_id = 1 WHERE id = 2")
            .await
            .unwrap();
        Migrator::down(&db, Some(1)).await.unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        let sql = "SELECT count(*) FROM sqlite_schema WHERE name = 'shops' AND instr(sql, \
                   'shops_not_own_predecessor') > 0";
        assert_eq!(count(&db, sql).await, 1);
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM shops WHERE predecessor_shop_id = 1"
            )
            .await,
            1
        );
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM sqlite_schema WHERE name = 'idx_shops_predecessor'"
            )
            .await,
            1
        );
    }
}
