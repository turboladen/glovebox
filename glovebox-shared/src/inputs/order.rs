//! Inputs for orders and their lines.

/// An order to record, with its lines.
#[derive(Clone, Debug, Default)]
pub struct NewOrder {
    pub seller: String,
    /// The seller's order or confirmation number. Blank text is stored as
    /// absent.
    pub order_number: Option<String>,
    pub ordered_on: Option<chrono::NaiveDate>,
    pub subtotal_cents: Option<i32>,
    pub tax_cents: Option<i32>,
    pub shipping_cents: Option<i32>,
    pub total_cents: Option<i32>,
    pub notes: Option<String>,
    pub lines: Vec<NewOrderLine>,
}

/// One item of an order. A line with neither `vehicle_id` nor `part_id`
/// waits on no car; a line with `part_id` takes that part's vehicle.
#[derive(Clone, Debug, Default)]
pub struct NewOrderLine {
    pub name: String,
    pub part_number: Option<String>,
    /// Defaults to 1.
    pub quantity: Option<i32>,
    pub unit_price_cents: Option<i32>,
    pub vehicle_id: Option<i32>,
    pub part_id: Option<i32>,
}

/// Changes to an order. An absent field is left alone and `Some(None)`
/// clears it; the seller cannot be cleared.
#[derive(Clone, Debug, Default)]
pub struct UpdateOrder {
    pub seller: Option<String>,
    pub order_number: Option<Option<String>>,
    pub ordered_on: Option<Option<chrono::NaiveDate>>,
    pub subtotal_cents: Option<Option<i32>>,
    pub tax_cents: Option<Option<i32>>,
    pub shipping_cents: Option<Option<i32>>,
    pub total_cents: Option<Option<i32>>,
    pub notes: Option<Option<String>>,
}

/// Changes to an order line. An absent field is left alone and `Some(None)`
/// clears it; the name and the quantity cannot be cleared. `Some(None)` in
/// `vehicle_id` puts the line on no car, and in `part_id` unlinks its part.
#[derive(Clone, Debug, Default)]
pub struct UpdateOrderLine {
    pub name: Option<String>,
    pub part_number: Option<Option<String>>,
    pub quantity: Option<i32>,
    pub unit_price_cents: Option<Option<i32>>,
    pub vehicle_id: Option<Option<i32>>,
    pub part_id: Option<Option<i32>>,
}

/// Which orders `services::order::list` returns. Both filters hold when both are set.
#[derive(Clone, Debug, Default)]
pub struct OrderFilter {
    /// Only orders with a line assigned to this vehicle.
    pub vehicle_id: Option<i32>,
    /// Only orders with a line on no car.
    pub waiting: bool,
    /// The most orders to return, counted from the newest.
    pub limit: Option<u32>,
}
