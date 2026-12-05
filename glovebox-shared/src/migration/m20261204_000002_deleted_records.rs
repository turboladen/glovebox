//! Adds `deleted_records`, one row per deleted to-do, odometer reading, wear
//! reading, incident followup, need option or need, holding the deleted rows
//! as JSON so the delete can be undone.

use sea_orm_migration::prelude::*;

use super::schema::index;

// The table's rules as this migration writes them. A rule changes only
// through a new migration. The table is written as SQL because each CHECK
// carries a name, which `schema::has_check` finds it by.
const CREATE_DELETED_RECORDS: &str = "CREATE TABLE IF NOT EXISTS deleted_records (
    id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
    vehicle_id INTEGER NOT NULL,
    kind TEXT NOT NULL,
    record_id INTEGER NOT NULL,
    payload TEXT NOT NULL,
    deleted_at TEXT NOT NULL,
    FOREIGN KEY (vehicle_id) REFERENCES vehicles (id) ON DELETE CASCADE,
    CONSTRAINT deleted_records_kind_listed CHECK (kind IN ('todo', 'mileage', 'wear_reading',
        'incident_followup', 'need_option', 'need'))
)";

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(CREATE_DELETED_RECORDS)
            .await?;
        manager
            .create_index(index(
                "idx_deleted_records_vehicle_deleted_at",
                "deleted_records",
                &["vehicle_id", "deleted_at"],
            ))
            .await?;
        manager
            .create_index(index(
                "idx_deleted_records_deleted_at",
                "deleted_records",
                &["deleted_at"],
            ))
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(Alias::new("deleted_records"))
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

    // Twenty-six migrations run before this one.
    const BEFORE: u32 = 26;

    const STAMP: &str = "'2026-12-04T00:00:00+00:00'";

    async fn trash(db: &sea_orm::DatabaseConnection, kind: &str) -> Result<(), sea_orm::DbErr> {
        db.execute_unprepared(&format!(
            "INSERT INTO deleted_records (vehicle_id, kind, record_id, payload, deleted_at)
             VALUES (1, '{kind}', 7, '{{}}', {STAMP})"
        ))
        .await
        .map(|_| ())
    }

    #[tokio::test]
    async fn the_table_keeps_its_kinds_goes_with_its_vehicle_and_reruns() {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO vehicles (id, name, created_at, updated_at)
                 VALUES (1, 'Golf', {STAMP}, {STAMP});"
        ))
        .await
        .unwrap();

        Migrator::up(&db, Some(1)).await.unwrap();
        Migrator::down(&db, Some(1)).await.unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();

        for kind in [
            "todo",
            "mileage",
            "wear_reading",
            "incident_followup",
            "need_option",
            "need",
        ] {
            trash(&db, kind).await.unwrap();
        }
        assert!(trash(&db, "service").await.is_err());
        assert_eq!(count(&db, "SELECT count(*) FROM deleted_records").await, 6);

        db.execute_unprepared("DELETE FROM vehicles WHERE id = 1")
            .await
            .unwrap();
        assert_eq!(count(&db, "SELECT count(*) FROM deleted_records").await, 0);
    }
}
