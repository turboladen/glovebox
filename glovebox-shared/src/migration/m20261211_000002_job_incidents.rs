//! Adds `work_item_incidents`, which lists the incidents each job addresses,
//! copies every stored `work_items.incident_id` into it, and drops that
//! column with its foreign key and index.
//!
//! Every job keeps its id and every other column, and a job that named an
//! incident lists that one incident. Running it again finds the column gone
//! and changes nothing.

use sea_orm_migration::prelude::*;

use super::{
    m20261124_000001_drop_unused_columns::occurrences,
    schema::{edit_definitions, has_column, index},
};

const WHAT: &str = "moving the incidents of work_items into work_item_incidents";

// The pair is the key, so a job lists an incident once, and each side
// cascades, so deleting a job or an incident removes only its links.
const CREATE_WORK_ITEM_INCIDENTS: &str = "CREATE TABLE IF NOT EXISTS work_item_incidents (
    work_item_id INTEGER NOT NULL,
    incident_id INTEGER NOT NULL,
    PRIMARY KEY (work_item_id, incident_id),
    FOREIGN KEY (work_item_id) REFERENCES work_items (id) ON DELETE CASCADE,
    FOREIGN KEY (incident_id) REFERENCES incidents (id) ON DELETE CASCADE
)";

// The column as `m20261114_000003_work_item_link_foreign_keys` leaves it,
// and as it reads with its foreign key taken out.
const KEYED: &str = "\"incident_id\" integer REFERENCES \"incidents\" (\"id\") ON DELETE SET NULL,";
const PLAIN: &str = "\"incident_id\" integer,";

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // One transaction holds every step, so a failure leaves the database
        // as it was and a rerun starts from there.
        let txn = crate::services::begin_write(manager.get_connection()).await?;
        let schema = SchemaManager::new(&txn);
        txn.execute_unprepared(CREATE_WORK_ITEM_INCIDENTS).await?;
        schema
            .create_index(index(
                "idx_work_item_incidents_incident",
                "work_item_incidents",
                &["incident_id"],
            ))
            .await?;

        if has_column(&txn, "work_items", "incident_id").await? {
            txn.execute_unprepared(
                "INSERT OR IGNORE INTO work_item_incidents (work_item_id, incident_id) SELECT id, \
                 incident_id FROM work_items WHERE incident_id IS NOT NULL",
            )
            .await?;
            drop_incident_column(&txn).await?;
        }
        drop(schema);
        txn.commit().await
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        // A job may list several incidents, which one column cannot hold, so
        // `down` leaves the tables as `up` made them.
        Ok(())
    }
}

/// Drops `work_items.incident_id`, its index and its foreign key on `txn`, a
/// transaction holding the write lock.
async fn drop_incident_column<C: ConnectionTrait>(txn: &C) -> Result<(), DbErr> {
    // SQLite refuses to drop a column that an index or a foreign key names.
    // The key lives in the stored definition, which is edited in place,
    // because `work_items` has children and a rebuild would run their keys'
    // actions (docs/adr/0027-unused-columns-are-dropped.md).
    txn.execute_unprepared("DROP INDEX IF EXISTS idx_work_items_incident")
        .await?;
    if occurrences(txn, "work_items", KEYED).await? > 0 {
        edit_definitions(txn, WHAT, async |txn: &C| {
            txn.execute_unprepared(&format!(
                "UPDATE sqlite_schema SET sql = replace(sql, '{KEYED}', '{PLAIN}') WHERE type = \
                 'table' AND name = 'work_items'"
            ))
            .await?;
            Ok(true)
        })
        .await?;
    }
    // The column's own declaration is the one place left that may name it,
    // and a definition spelled another way would make SQLite refuse the drop
    // with a message that does not say why.
    let named = occurrences(txn, "work_items", "incident_id").await?;
    if named != 1 {
        return Err(DbErr::Migration(format!(
            "{WHAT} stopped: the stored definition of work_items names incident_id {named} times \
             where one declaration is expected. Nothing was changed."
        )));
    }
    txn.execute_unprepared("ALTER TABLE work_items DROP COLUMN incident_id")
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, QuerySelect};
    use sea_orm_migration::MigratorTrait;

    use crate::{
        entities::work_item,
        migration::{
            Migrator,
            schema::testing::{
                count, fts_integrity, migrated_to, surrounding_sql, table_sql, text,
            },
        },
    };

    // Thirty migrations run before this one.
    const BEFORE: u32 = 30;

    const STAMP: &str = "'2026-12-11T00:00:00+00:00'";

    // A database as the previous migration leaves it. Job 1 was filed from
    // incident 7 and has a need, job 2 from no incident, and job 3 from
    // incident 8.
    async fn db_before() -> DatabaseConnection {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO vehicles (id, name, created_at, updated_at)
                 VALUES (1, 'Golf', {STAMP}, {STAMP});
             INSERT INTO incidents (id, vehicle_id, category, title, created_at, updated_at)
                 VALUES (7, 1, 'noise', 'Rattle', {STAMP}, {STAMP}),
                        (8, 1, 'leak', 'Leak', {STAMP}, {STAMP});
             INSERT INTO work_items (id, vehicle_id, title, notes, incident_id, status,
                     created_at, updated_at)
                 VALUES (1, 1, 'Find the rattle', 'heat shield', 7, 'planned', {STAMP}, {STAMP}),
                        (2, 1, 'Wipers', NULL, NULL, 'planned', {STAMP}, {STAMP}),
                        (3, 1, 'Fix the leak', NULL, 8, 'planned', {STAMP}, {STAMP});
             INSERT INTO job_needs (id, work_item_id, name, created_at, updated_at)
                 VALUES (4, 1, 'Clamp', {STAMP}, {STAMP});"
        ))
        .await
        .unwrap();
        db
    }

    async fn links(db: &DatabaseConnection) -> String {
        text(
            db,
            "SELECT ifnull(group_concat(work_item_id || ':' || incident_id, ' '), '') FROM \
             (SELECT * FROM work_item_incidents ORDER BY work_item_id, incident_id)",
        )
        .await
    }

    #[tokio::test]
    async fn each_stored_incident_becomes_a_link_and_the_column_goes() {
        let db = db_before().await;
        assert!(table_sql(&db, &["work_items"]).await.contains(super::KEYED));
        let indexes = surrounding_sql(&db, &["work_items"]).await;
        assert!(indexes.contains("idx_work_items_incident"), "{indexes}");

        Migrator::up(&db, Some(1)).await.unwrap();

        assert_eq!(links(&db).await, "1:7 3:8");
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM pragma_table_info('work_items') WHERE name = 'incident_id'"
            )
            .await,
            0
        );
        let indexes = surrounding_sql(&db, &["work_items"]).await;
        assert!(!indexes.contains("idx_work_items_incident"), "{indexes}");
        // The rows keep their ids and the columns this test reads.
        let jobs: Vec<(i32, String, Option<String>)> = work_item::Entity::find()
            .select_only()
            .column(work_item::Column::Id)
            .column(work_item::Column::Title)
            .column(work_item::Column::Notes)
            .into_tuple()
            .all(&db)
            .await
            .unwrap();
        assert_eq!(
            jobs,
            [
                (
                    1,
                    "Find the rattle".to_owned(),
                    Some("heat shield".to_owned())
                ),
                (2, "Wipers".to_owned(), None),
                (3, "Fix the leak".to_owned(), None),
            ]
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM job_needs WHERE work_item_id = 1").await,
            1
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM pragma_foreign_key_check").await,
            0
        );
        assert_eq!(text(&db, "PRAGMA integrity_check").await, "ok");
        fts_integrity(&db, &["fts_work_items"]).await;
    }

    #[tokio::test]
    async fn a_link_goes_with_its_job_or_its_incident_and_nothing_else() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        db.execute_unprepared(
            "INSERT INTO work_item_incidents (work_item_id, incident_id) VALUES (1, 8);
             DELETE FROM incidents WHERE id = 7;",
        )
        .await
        .unwrap();
        assert_eq!(links(&db).await, "1:8 3:8");
        db.execute_unprepared("DELETE FROM work_items WHERE id = 3")
            .await
            .unwrap();
        assert_eq!(links(&db).await, "1:8");
        assert_eq!(
            count(&db, "SELECT count(*) FROM incidents WHERE id = 8").await,
            1
        );
        assert!(
            db.execute_unprepared(
                "INSERT INTO work_item_incidents (work_item_id, incident_id) VALUES (1, 99)"
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn a_second_run_changes_nothing() {
        let db = db_before().await;
        Migrator::up(&db, Some(1)).await.unwrap();
        let schema =
            "SELECT group_concat(sql, ';') FROM (SELECT sql FROM sqlite_schema ORDER BY name)";
        let before = (text(&db, schema).await, links(&db).await);
        db.execute_unprepared("DELETE FROM seaql_migrations WHERE version LIKE '%job_incidents'")
            .await
            .unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!((text(&db, schema).await, links(&db).await), before);
    }
}
