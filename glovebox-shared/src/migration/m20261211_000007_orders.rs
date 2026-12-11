//! Adds `orders`, one purchase from a seller with its number, date and
//! totals, and `order_lines`, the items it held, each on no car, on a
//! vehicle, or linked to a part of a vehicle.

use sea_orm_migration::prelude::*;

use super::schema::{index, partial_index};

// The tables' rules as this migration writes them. A rule changes only
// through a new migration. The tables are written as SQL because each CHECK
// carries a name, which `schema::has_check` finds it by.
const CREATE_ORDERS: &str = "CREATE TABLE IF NOT EXISTS orders (
    id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
    seller TEXT NOT NULL,
    order_number TEXT,
    ordered_on TEXT,
    subtotal_cents INTEGER,
    tax_cents INTEGER,
    shipping_cents INTEGER,
    total_cents INTEGER,
    notes TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    CONSTRAINT orders_seller_not_blank CHECK (trim(seller) <> ''),
    CONSTRAINT orders_number_not_blank CHECK (order_number IS NULL OR trim(order_number) <> ''),
    CONSTRAINT orders_subtotal_not_negative CHECK (subtotal_cents IS NULL OR subtotal_cents >= 0),
    CONSTRAINT orders_tax_not_negative CHECK (tax_cents IS NULL OR tax_cents >= 0),
    CONSTRAINT orders_shipping_not_negative CHECK (shipping_cents IS NULL OR shipping_cents >= 0),
    CONSTRAINT orders_total_not_negative CHECK (total_cents IS NULL OR total_cents >= 0)
)";

// A line goes with its order. The vehicle key has no action, so the database
// refuses to delete a vehicle a line names, and a deleted part leaves its line
// on the part's vehicle.
const CREATE_ORDER_LINES: &str = "CREATE TABLE IF NOT EXISTS order_lines (
    id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
    order_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    part_number TEXT,
    quantity INTEGER NOT NULL DEFAULT 1,
    unit_price_cents INTEGER,
    vehicle_id INTEGER,
    part_id INTEGER,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (order_id) REFERENCES orders (id) ON DELETE CASCADE,
    FOREIGN KEY (vehicle_id) REFERENCES vehicles (id),
    FOREIGN KEY (part_id) REFERENCES parts (id) ON DELETE SET NULL,
    CONSTRAINT order_lines_name_not_blank CHECK (trim(name) <> ''),
    CONSTRAINT order_lines_quantity_positive CHECK (quantity >= 1),
    CONSTRAINT order_lines_price_not_negative
        CHECK (unit_price_cents IS NULL OR unit_price_cents >= 0),
    CONSTRAINT order_lines_part_has_vehicle CHECK (part_id IS NULL OR vehicle_id IS NOT NULL)
)";

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(CREATE_ORDERS).await?;
        db.execute_unprepared(CREATE_ORDER_LINES).await?;
        manager
            .create_index(index("idx_order_lines_order", "order_lines", &["order_id"]))
            .await?;
        manager
            .create_index(index(
                "idx_order_lines_vehicle",
                "order_lines",
                &["vehicle_id"],
            ))
            .await?;
        // One line at most holds a part.
        manager
            .create_index(partial_index(
                "idx_order_lines_part",
                "order_lines",
                &["part_id"],
                "part_id",
                true,
            ))
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in ["order_lines", "orders"] {
            manager
                .drop_table(
                    Table::drop()
                        .table(Alias::new(table))
                        .if_exists()
                        .to_owned(),
                )
                .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::{ConnectionTrait, DatabaseConnection, DbErr};
    use sea_orm_migration::MigratorTrait;

    use crate::migration::{
        Migrator,
        schema::testing::{count, migrated_to},
    };

    // Thirty-one migrations run before this one.
    const BEFORE: u32 = 35;

    const STAMP: &str = "'2026-12-11T00:00:00+00:00'";

    async fn order(db: &DatabaseConnection, values: &str) -> Result<(), DbErr> {
        db.execute_unprepared(&format!(
            "INSERT INTO orders (seller, order_number, subtotal_cents, tax_cents, shipping_cents,
                 total_cents, created_at, updated_at)
             VALUES ({values}, {STAMP}, {STAMP})"
        ))
        .await
        .map(|_| ())
    }

    async fn line(db: &DatabaseConnection, values: &str) -> Result<(), DbErr> {
        db.execute_unprepared(&format!(
            "INSERT INTO order_lines (order_id, name, quantity, unit_price_cents, vehicle_id,
                 part_id, created_at, updated_at)
             VALUES ({values}, {STAMP}, {STAMP})"
        ))
        .await
        .map(|_| ())
    }

    // Vehicle 1 holds parts 1 and 2, and vehicle 2 holds nothing.
    async fn db_after() -> DatabaseConnection {
        let db = migrated_to(BEFORE).await;
        db.execute_unprepared(&format!(
            "INSERT INTO vehicles (id, name, created_at, updated_at)
                 VALUES (1, 'Golf', {STAMP}, {STAMP}), (2, 'Wagon', {STAMP}, {STAMP});
             INSERT INTO parts (id, vehicle_id, name, status, supplied_by, created_at, updated_at)
                 VALUES (1, 1, 'Pads', 'purchased', 'self', {STAMP}, {STAMP}),
                        (2, 1, 'Rotor', 'purchased', 'self', {STAMP}, {STAMP});"
        ))
        .await
        .unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        Migrator::down(&db, Some(1)).await.unwrap();
        Migrator::up(&db, Some(1)).await.unwrap();
        db
    }

    #[tokio::test]
    async fn an_order_keeps_its_rules() {
        let db = db_after().await;
        order(&db, "'Demo Parts Co', 'A-1001', 100, 8, 5, 113")
            .await
            .unwrap();
        order(&db, "'Demo Parts Co', NULL, NULL, NULL, NULL, NULL")
            .await
            .unwrap();
        for bad in [
            "' ', NULL, NULL, NULL, NULL, NULL",
            "'Demo Parts Co', ' ', NULL, NULL, NULL, NULL",
            "'Demo Parts Co', NULL, -1, NULL, NULL, NULL",
            "'Demo Parts Co', NULL, NULL, -1, NULL, NULL",
            "'Demo Parts Co', NULL, NULL, NULL, -1, NULL",
            "'Demo Parts Co', NULL, NULL, NULL, NULL, -1",
        ] {
            assert!(order(&db, bad).await.is_err(), "{bad}");
        }
        assert_eq!(count(&db, "SELECT count(*) FROM orders").await, 2);
    }

    #[tokio::test]
    async fn a_line_keeps_its_rules() {
        let db = db_after().await;
        order(&db, "'Demo Parts Co', 'A-1001', NULL, NULL, NULL, NULL")
            .await
            .unwrap();
        line(&db, "1, 'Wipers', 1, 1500, NULL, NULL").await.unwrap();
        line(&db, "1, 'Pads', 2, NULL, 1, 1").await.unwrap();
        line(&db, "1, 'Bulb', 1, 0, 2, NULL").await.unwrap();
        for bad in [
            "1, ' ', 1, NULL, NULL, NULL",
            "1, 'Rotor', 0, NULL, NULL, NULL",
            "1, 'Rotor', 1, -1, NULL, NULL",
            // A line with a part has a vehicle.
            "1, 'Rotor', 1, NULL, NULL, 2",
            // One line at most holds a part.
            "1, 'Pads again', 1, NULL, 1, 1",
            "2, 'Rotor', 1, NULL, NULL, NULL",
            "1, 'Rotor', 1, NULL, 3, NULL",
            "1, 'Rotor', 1, NULL, 1, 3",
        ] {
            assert!(line(&db, bad).await.is_err(), "{bad}");
        }
        assert_eq!(count(&db, "SELECT count(*) FROM order_lines").await, 3);
    }

    #[tokio::test]
    async fn a_line_goes_with_its_order_loses_its_part_and_holds_its_vehicle() {
        let db = db_after().await;
        order(&db, "'Demo Parts Co', 'A-1001', NULL, NULL, NULL, NULL")
            .await
            .unwrap();
        line(&db, "1, 'Pads', 1, NULL, 1, 1").await.unwrap();
        line(&db, "1, 'Bulb', 1, NULL, 2, NULL").await.unwrap();

        db.execute_unprepared("DELETE FROM parts WHERE id = 1")
            .await
            .unwrap();
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM order_lines WHERE name = 'Pads' AND vehicle_id = 1 AND \
                 part_id IS NULL"
            )
            .await,
            1
        );
        assert!(
            db.execute_unprepared("DELETE FROM vehicles WHERE id = 2")
                .await
                .is_err()
        );

        db.execute_unprepared("DELETE FROM orders WHERE id = 1")
            .await
            .unwrap();
        assert_eq!(count(&db, "SELECT count(*) FROM order_lines").await, 0);
        assert_eq!(count(&db, "SELECT count(*) FROM parts").await, 1);
    }
}
