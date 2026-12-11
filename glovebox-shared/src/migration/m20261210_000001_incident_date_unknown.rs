//! Lets `incidents.occurred_at` be empty, which records an incident whose
//! date the owner does not know. The column keeps its stored values, and a
//! followup's `occurred_at` stays required.
//!
//! SQLite cannot drop NOT NULL from a column in place, so the stored table
//! definition is edited. Running it again finds the column nullable and
//! edits nothing.

use sea_orm_migration::prelude::*;

use super::schema::{edit_definitions, scalar};

const REQUIRED: &str = r#""occurred_at" text NOT NULL,"#;
const OPTIONAL: &str = r#""occurred_at" text,"#;

async fn required(db: &impl ConnectionTrait) -> Result<bool, DbErr> {
    scalar::<i64>(
        db,
        "SELECT \"notnull\" FROM pragma_table_info('incidents') WHERE name = 'occurred_at'",
    )
    .await
    .map(|notnull| notnull != 0)
}

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        const WHAT: &str = "letting an incident's date be unknown";
        // One transaction pins one connection, which `PRAGMA writable_schema`
        // needs, holds the write lock from its start and leaves nothing half
        // done when a step fails.
        let txn = crate::services::begin_write(manager.get_connection()).await?;
        if required(&txn).await? {
            edit_definitions(&txn, WHAT, async |txn| {
                txn.execute_unprepared(&format!(
                    "UPDATE sqlite_schema SET sql = replace(sql, '{REQUIRED}', '{OPTIONAL}') \
                     WHERE type = 'table' AND name = 'incidents'"
                ))
                .await?;
                Ok(true)
            })
            .await?;
            if required(&txn).await? {
                return Err(DbErr::Migration(format!(
                    "{WHAT} did not finish: incidents.occurred_at is still NOT NULL, because its \
                     stored definition does not read {REQUIRED}. Nothing was changed."
                )));
            }
        }
        txn.commit().await
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // Nothing is undone: making the column required again would refuse
        // every incident stored with an unknown date.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::{ConnectionTrait, DatabaseConnection};
    use sea_orm_migration::MigratorTrait;

    use crate::migration::{
        Migrator,
        schema::testing::{migrated_to, surrounding_sql, table_sql, text},
    };

    // The number of migrations that run before this one.
    const BEFORE: u32 = 27;

    const STAMP: &str = "'2026-12-10T00:00:00+00:00'";

    // A database as the previous migration leaves it: two dated incidents and
    // a followup.
    async fn db_before() -> DatabaseConnection {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO vehicles (id, name, created_at, updated_at)
                 VALUES (1, 'Golf', {STAMP}, {STAMP});
             INSERT INTO incidents (id, vehicle_id, category, title, occurred_at, created_at,
                     updated_at)
                 VALUES (1, 1, 'noise', 'Rattle', '2026-11-02', {STAMP}, {STAMP}),
                        (2, 1, 'leak', 'Drip', '2026-11-03 08:15:00', {STAMP}, {STAMP});
             INSERT INTO incident_followups (id, incident_id, occurred_at, summary, created_at)
                 VALUES (1, 1, '2026-11-04', 'Called the shop', {STAMP});"
        ))
        .await
        .unwrap();
        db
    }

    async fn dates(db: &DatabaseConnection) -> String {
        text(
            db,
            "SELECT group_concat(id || '=' || ifnull(occurred_at, '-'), ',') FROM incidents",
        )
        .await
    }

    const UNDATED: &str = "INSERT INTO incidents (id, vehicle_id, category, title, occurred_at, \
                           created_at, updated_at) VALUES (3, 1, 'noise', 'Hum', NULL, \
                           '2026-12-10T00:00:00+00:00', '2026-12-10T00:00:00+00:00')";
    const UNDATED_FOLLOWUP: &str = "INSERT INTO incident_followups (id, incident_id, occurred_at, \
                                    summary, created_at) VALUES (2, 1, NULL, 'Waited', \
                                    '2026-12-10T00:00:00+00:00')";

    #[tokio::test]
    async fn an_incident_takes_no_date_afterwards_and_keeps_its_rows() {
        let db = db_before().await;
        let err = db
            .execute_unprepared(UNDATED)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("NOT NULL"), "{err}");
        let before = dates(&db).await;
        let around = surrounding_sql(&db, &["incidents"]).await;

        Migrator::up(&db, Some(1)).await.unwrap();

        assert_eq!(dates(&db).await, before);
        db.execute_unprepared(UNDATED).await.unwrap();
        assert_eq!(dates(&db).await, format!("{before},3=-"));
        assert_eq!(surrounding_sql(&db, &["incidents"]).await, around);
        assert!(super::required(&db).await.is_ok_and(|required| !required));
    }

    #[tokio::test]
    async fn a_followup_still_needs_its_date() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        let err = db
            .execute_unprepared(UNDATED_FOLLOWUP)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("NOT NULL"), "{err}");
    }

    #[tokio::test]
    async fn running_it_again_changes_nothing() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        let after = table_sql(&db, &["incidents", "incident_followups"]).await;
        let version = text(
            &db,
            "SELECT CAST(schema_version AS TEXT) FROM pragma_schema_version",
        )
        .await;
        Migrator::down(&db, Some(1)).await.unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!(
            table_sql(&db, &["incidents", "incident_followups"]).await,
            after
        );
        assert_eq!(
            text(
                &db,
                "SELECT CAST(schema_version AS TEXT) FROM pragma_schema_version"
            )
            .await,
            version
        );
    }

    #[tokio::test]
    async fn a_definition_spelled_otherwise_stops_it_before_anything_changes() {
        let db = db_before().await;
        // Rewrite the column's stored text to a spelling the edit does not
        // match, as a hand-altered database might hold.
        db.execute_unprepared(
            "PRAGMA writable_schema = ON;
             UPDATE sqlite_schema SET sql = replace(sql, '\"occurred_at\" text NOT NULL,', \
             '\"occurred_at\"  text NOT NULL,') WHERE type = 'table' AND name = 'incidents';
             PRAGMA writable_schema = OFF;",
        )
        .await
        .unwrap();
        let before = table_sql(&db, &["incidents"]).await;

        let err = Migrator::up(&db, Some(1)).await.unwrap_err().to_string();

        assert!(err.contains("Nothing was changed."), "{err}");
        assert_eq!(table_sql(&db, &["incidents"]).await, before);
    }
}
