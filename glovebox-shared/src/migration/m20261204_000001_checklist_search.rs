//! Adds full-text indexes over needs, researched options, appointments and
//! to-dos, so a search finds the checklist's records. Rows stored before the
//! migration are indexed by it.

use sea_orm_migration::prelude::*;

use super::schema::{FtsSpec, create_fts, drop_fts};

#[derive(DeriveMigrationName)]
pub struct Migration;

const FTS_SPECS: &[FtsSpec] = &[
    FtsSpec {
        content: "job_needs",
        fts: "fts_job_needs",
        cols: &["name", "decision_reason"],
    },
    FtsSpec {
        content: "need_options",
        fts: "fts_need_options",
        cols: &[
            "description",
            "manufacturer",
            "part_number",
            "seller",
            "fitment_note",
            "rejected_reason",
            "chosen_reason",
        ],
    },
    FtsSpec {
        content: "appointments",
        fts: "fts_appointments",
        cols: &["purpose", "notes"],
    },
    FtsSpec {
        content: "todos",
        fts: "fts_todos",
        cols: &["title", "notes"],
    },
];

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        create_fts(manager, FTS_SPECS).await?;
        // `rebuild` fills each index from the rows already stored, and running
        // it again is harmless, so a crash in the middle of `up()` reruns
        // cleanly.
        for FtsSpec { fts, .. } in FTS_SPECS {
            manager
                .get_connection()
                .execute_unprepared(&format!("INSERT INTO {fts}({fts}) VALUES ('rebuild')"))
                .await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        drop_fts(manager, FTS_SPECS).await
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::ConnectionTrait;
    use sea_orm_migration::MigratorTrait;

    use crate::migration::{
        Migrator,
        schema::testing::{count, fts_integrity, migrated_to},
    };

    // Twenty-five migrations run before this one.
    const BEFORE: u32 = 25;

    const INDEXES: [&str; 4] = [
        "fts_job_needs",
        "fts_need_options",
        "fts_appointments",
        "fts_todos",
    ];

    // One word per index, each stored in a column the index covers.
    const FOUND: [(&str, &str); 4] = [
        ("fts_job_needs", "dogbone"),
        ("fts_need_options", "Bilstein"),
        ("fts_appointments", "Saturday"),
        ("fts_todos", "receipt"),
    ];

    async fn counts(db: &sea_orm::DatabaseConnection) -> Vec<i64> {
        let mut found = Vec::new();
        for (fts, word) in FOUND {
            found.push(
                count(
                    db,
                    &format!("SELECT count(*) FROM {fts} WHERE {fts} MATCH '\"{word}\"'"),
                )
                .await,
            );
        }
        found
    }

    #[tokio::test]
    async fn the_indexes_cover_checklist_rows_stored_before_them() {
        let db = migrated_to(BEFORE).await;
        let stamp = "'2026-12-04T00:00:00+00:00'";
        for sql in [
            format!(
                "INSERT INTO vehicles (id, name, created_at, updated_at) VALUES (1, 'Golf', \
                 {stamp}, {stamp})"
            ),
            format!(
                "INSERT INTO appointments (id, vehicle_id, purpose, notes, created_at, \
                 updated_at) VALUES (1, 1, 'Spring service', 'Drop off Saturday', {stamp}, \
                 {stamp})"
            ),
            format!(
                "INSERT INTO work_items (id, vehicle_id, appointment_id, title, status, \
                 created_at, updated_at) VALUES (1, 1, 1, 'Mounts', 'planned', {stamp}, {stamp})"
            ),
            format!(
                "INSERT INTO job_needs (id, work_item_id, name, quantity, created_at, updated_at) \
                 VALUES (1, 1, 'Dogbone insert', 1, {stamp}, {stamp})"
            ),
            format!(
                "INSERT INTO need_options (id, need_id, description, manufacturer, fitment, \
                 created_at, updated_at) VALUES (1, 1, 'Shock', 'Bilstein', 'unconfirmed', \
                 {stamp}, {stamp})"
            ),
            format!(
                "INSERT INTO todos (id, vehicle_id, appointment_id, title, notes, created_at, \
                 updated_at) VALUES (1, 1, 1, 'Bring the key', 'and the receipt', {stamp}, \
                 {stamp})"
            ),
        ] {
            db.execute_unprepared(&sql).await.unwrap();
        }

        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!(counts(&db).await, [1, 1, 1, 1]);
        fts_integrity(&db, &INDEXES).await;

        Migrator::down(&db, Some(1)).await.unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        assert_eq!(counts(&db).await, [1, 1, 1, 1]);

        // Each row is deleted by its own statement, children first, so every
        // index's delete trigger runs.
        for table in [
            "need_options",
            "job_needs",
            "todos",
            "work_items",
            "appointments",
        ] {
            db.execute_unprepared(&format!("DELETE FROM {table} WHERE id = 1"))
                .await
                .unwrap();
        }
        assert_eq!(counts(&db).await, [0, 0, 0, 0]);
        fts_integrity(&db, &INDEXES).await;
    }
}
