//! Inputs for the order tools.
//!
//! A field typed `Option<Option<T>>` follows the convention in `schemas`: an
//! absent key leaves the value alone, `null` clears it, and a value sets it.

use glovebox_shared::{
    dates,
    error::DomainResult,
    inputs::order::{NewOrder, NewOrderLine, OrderFilter, UpdateOrder, UpdateOrderLine},
};
use schemars::JsonSchema;
use serde::Deserialize;

use super::nullable;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordOrderInput {
    /// Who sold it, e.g. 'Demo Parts Co'. Required and not blank.
    pub seller: String,
    /// The seller's order or confirmation number. A seller and number already recorded return the stored order with `already_recorded: true` and write nothing; an order with no number is always written.
    pub order_number: Option<String>,
    /// The day it was ordered, `YYYY-MM-DD`, not after today.
    pub ordered_on: Option<String>,
    /// The order's subtotal before tax and shipping, in cents.
    pub subtotal_cents: Option<i32>,
    /// The tax the order states, in cents. No cost summary counts it.
    pub tax_cents: Option<i32>,
    /// The shipping the order states, in cents. No cost summary counts it.
    pub shipping_cents: Option<i32>,
    /// The order's grand total, in cents.
    pub total_cents: Option<i32>,
    pub notes: Option<String>,
    /// The items the order held, each as the seller listed it.
    #[serde(default)]
    pub lines: Vec<OrderLineInput>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrderLineInput {
    /// The item as the seller listed it, e.g. 'Front brake pads'.
    pub name: String,
    /// The item's part number alone, without the manufacturer.
    pub part_number: Option<String>,
    /// How many were bought. At least 1; defaults to 1.
    pub quantity: Option<i32>,
    /// The price of one, in cents.
    pub unit_price_cents: Option<i32>,
    /// The car the item is for, from `list_vehicles`. Omit it while the owner has not chosen a car: the line then waits on no car.
    pub vehicle_id: Option<i32>,
    /// The part recorded for this item, from `record_part` or `list_parts`. The line takes that part's vehicle, and a part with no `order_ref` takes the order's number. A part another line holds is refused.
    pub part_id: Option<i32>,
}

impl OrderLineInput {
    fn into_domain(self) -> NewOrderLine {
        NewOrderLine {
            name: self.name,
            part_number: self.part_number,
            quantity: self.quantity,
            unit_price_cents: self.unit_price_cents,
            vehicle_id: self.vehicle_id,
            part_id: self.part_id,
        }
    }
}

impl RecordOrderInput {
    pub fn into_domain(self) -> DomainResult<NewOrder> {
        Ok(NewOrder {
            seller: self.seller,
            order_number: self.order_number,
            ordered_on: dates::parse_optional_date("ordered_on", self.ordered_on)?,
            subtotal_cents: self.subtotal_cents,
            tax_cents: self.tax_cents,
            shipping_cents: self.shipping_cents,
            total_cents: self.total_cents,
            notes: self.notes,
            lines: self
                .lines
                .into_iter()
                .map(OrderLineInput::into_domain)
                .collect(),
        })
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListOrdersInput {
    /// Only orders with a line on this car, from `list_vehicles`.
    pub vehicle_id: Option<i32>,
    /// `true` lists only orders with a line on no car yet.
    #[serde(default)]
    pub waiting: bool,
    /// The most orders to return, counted from the newest after the other filters. At least 1; 0 is an error. Omit for all.
    pub limit: Option<u32>,
}

impl ListOrdersInput {
    pub fn into_domain(self) -> OrderFilter {
        OrderFilter {
            vehicle_id: self.vehicle_id,
            waiting: self.waiting,
            limit: self.limit,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrderIdInput {
    /// Order id, from `list_orders`.
    pub order_id: i32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateOrderInput {
    /// Order id, from `list_orders`.
    pub order_id: i32,
    /// Who sold it. It cannot be cleared.
    pub seller: Option<String>,
    /// The seller's order number. A new number goes into the `order_ref` of each linked part that has none; a part with its own reference keeps it. A seller and number another order holds are refused. Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub order_number: Option<Option<String>>,
    /// The day it was ordered, `YYYY-MM-DD`, not after today. Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub ordered_on: Option<Option<String>>,
    /// The subtotal in cents. Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub subtotal_cents: Option<Option<i32>>,
    /// The tax in cents. Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub tax_cents: Option<Option<i32>>,
    /// The shipping in cents. Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub shipping_cents: Option<Option<i32>>,
    /// The grand total in cents. Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub total_cents: Option<Option<i32>>,
    /// Notes. This REPLACES the stored notes: to add to them, send the stored text plus the new. Send `null` to clear them; omit the key to leave them unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub notes: Option<Option<String>>,
}

impl UpdateOrderInput {
    pub fn into_domain(self) -> DomainResult<(i32, UpdateOrder)> {
        Ok((
            self.order_id,
            UpdateOrder {
                seller: self.seller,
                order_number: self.order_number,
                ordered_on: dates::parse_date_change("ordered_on", self.ordered_on)?,
                subtotal_cents: self.subtotal_cents,
                tax_cents: self.tax_cents,
                shipping_cents: self.shipping_cents,
                total_cents: self.total_cents,
                notes: self.notes,
            },
        ))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddOrderLineInput {
    /// Order id, from `list_orders`.
    pub order_id: i32,
    /// The item as the seller listed it.
    pub name: String,
    /// The item's part number alone, without the manufacturer.
    pub part_number: Option<String>,
    /// How many were bought. At least 1; defaults to 1.
    pub quantity: Option<i32>,
    /// The price of one, in cents.
    pub unit_price_cents: Option<i32>,
    /// The car the item is for, from `list_vehicles`. Omit it while the owner has not chosen a car.
    pub vehicle_id: Option<i32>,
    /// The part recorded for this item. The line takes that part's vehicle, and a part with no `order_ref` takes the order's number. A part another line holds is refused.
    pub part_id: Option<i32>,
}

impl AddOrderLineInput {
    pub fn into_domain(self) -> (i32, NewOrderLine) {
        (
            self.order_id,
            NewOrderLine {
                name: self.name,
                part_number: self.part_number,
                quantity: self.quantity,
                unit_price_cents: self.unit_price_cents,
                vehicle_id: self.vehicle_id,
                part_id: self.part_id,
            },
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateOrderLineInput {
    /// Order id, from `list_orders`.
    pub order_id: i32,
    /// Line id, from the order's `lines` in `get_order`.
    pub order_line_id: i32,
    /// The item's name. It cannot be cleared.
    pub name: Option<String>,
    /// The part number. Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub part_number: Option<Option<String>>,
    /// How many were bought, at least 1. It cannot be cleared.
    pub quantity: Option<i32>,
    /// The price of one, in cents. Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub unit_price_cents: Option<Option<i32>>,
    /// The car the item is for, from `list_vehicles`. Send `null` to put the line back on no car; omit the key to leave it unchanged. A line linked to a part stays on that part's car: unlink the part to move it.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub vehicle_id: Option<Option<i32>>,
    /// The part recorded for this item. The line takes that part's car, and a part with no `order_ref` takes the order's number. Send `null` to unlink the part, which leaves the line on its car; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub part_id: Option<Option<i32>>,
}

impl UpdateOrderLineInput {
    pub fn into_domain(self) -> (i32, i32, UpdateOrderLine) {
        (
            self.order_id,
            self.order_line_id,
            UpdateOrderLine {
                name: self.name,
                part_number: self.part_number,
                quantity: self.quantity,
                unit_price_cents: self.unit_price_cents,
                vehicle_id: self.vehicle_id,
                part_id: self.part_id,
            },
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrderLineIdInput {
    /// Order id, from `list_orders`.
    pub order_id: i32,
    /// Line id, from the order's `lines` in `get_order`.
    pub order_line_id: i32,
}
