//! Orders: one purchase from a seller, with its number, day and totals, and
//! the lines it held. Each line waits on no car, is assigned to a vehicle, or
//! is linked to a part of a vehicle. No cost summary counts an order, its
//! lines, its tax or its shipping: a part's own `cost_cents` is the spend.

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use sea_orm::{sea_query::Expr, *};
use serde::Serialize;

use crate::{
    entities::{order, order_line, part},
    error::{DomainError, DomainResult},
    inputs::order::{NewOrder, NewOrderLine, OrderFilter, UpdateOrder, UpdateOrderLine},
};

use super::{
    begin_write, now,
    part::{order_ref_key, order_ref_key_sql},
    trim_to_none,
};

/// Where an order line stands. The line's `vehicle_id` and `part_id` are
/// written only from this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assignment {
    /// On no car yet.
    Waiting,
    /// On a vehicle, with no part linked.
    Vehicle(i32),
    /// Linked to a part, and so on that part's vehicle.
    Part { vehicle_id: i32, part_id: i32 },
}

impl Assignment {
    /// The assignment a stored line holds.
    #[must_use]
    pub fn of(line: &order_line::Model) -> Self {
        match (line.vehicle_id, line.part_id) {
            (Some(vehicle_id), Some(part_id)) => Self::Part {
                vehicle_id,
                part_id,
            },
            (Some(vehicle_id), None) => Self::Vehicle(vehicle_id),
            // The database refuses a part with no vehicle.
            (None, _) => Self::Waiting,
        }
    }

    /// The vehicle the line is on, if any.
    #[must_use]
    pub const fn vehicle_id(self) -> Option<i32> {
        match self {
            Self::Waiting => None,
            Self::Vehicle(vehicle_id) | Self::Part { vehicle_id, .. } => Some(vehicle_id),
        }
    }

    /// The part the line is linked to, if any.
    #[must_use]
    pub const fn part_id(self) -> Option<i32> {
        match self {
            Self::Part { part_id, .. } => Some(part_id),
            _ => None,
        }
    }

    fn write(self, active: &mut order_line::ActiveModel) {
        active.vehicle_id = Set(self.vehicle_id());
        active.part_id = Set(self.part_id());
    }
}

/// An order with its lines.
#[derive(Debug, Serialize)]
pub struct OrderRead {
    #[serde(flatten)]
    pub order: order::Model,
    /// The lines in the order they were recorded.
    pub lines: Vec<OrderLineRead>,
    /// Quantity times unit price summed over the priced lines; `None` when no
    /// line has a price.
    pub lines_total_cents: Option<i64>,
    /// Present only when the order has a subtotal and priced lines whose sum
    /// differs from it: states both amounts and the difference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// True when `record` found an order with the same seller and number and
    /// returned it instead of writing anything. Serialized only when true.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub already_recorded: bool,
    /// Present only when `already_recorded` is true: says that nothing in the
    /// call was applied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// One line of an order read.
#[derive(Debug, Serialize)]
pub struct OrderLineRead {
    pub id: i32,
    pub name: String,
    pub part_number: Option<String>,
    pub quantity: i32,
    pub unit_price_cents: Option<i32>,
    /// Quantity times unit price; `None` for a line with no price.
    pub line_total_cents: Option<i64>,
    /// The vehicle the line is on; `None` while it waits on no car.
    pub vehicle_id: Option<i32>,
    pub vehicle_name: Option<String>,
    pub part_id: Option<i32>,
    /// Present only when the linked part records an order reference that is
    /// not the order's number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// An order in a list: what picks it out, and how its lines stand.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct OrderRow {
    pub id: i32,
    pub seller: String,
    pub order_number: Option<String>,
    pub ordered_on: Option<NaiveDate>,
    pub total_cents: Option<i32>,
    pub line_count: usize,
    /// The lines on no car.
    pub waiting_line_count: usize,
    /// The lines linked to a part.
    pub linked_line_count: usize,
}

/// A part a deleted order was linked to. The part and its `order_ref` stay.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct UnlinkedPart {
    pub part_id: i32,
    pub vehicle_id: i32,
    pub name: String,
}

// The stored values of an order, checked together whether a call creates the
// order or changes some of them.
struct OrderFields {
    seller: String,
    order_number: Option<String>,
    ordered_on: Option<NaiveDate>,
    subtotal_cents: Option<i32>,
    tax_cents: Option<i32>,
    shipping_cents: Option<i32>,
    total_cents: Option<i32>,
    notes: Option<String>,
}

impl OrderFields {
    fn checked(self) -> DomainResult<Self> {
        super::validate_not_blank("seller", &self.seller)?;
        if let Some(day) = self.ordered_on {
            super::refuse_after_today("ordered_on", day)?;
        }
        for (field, cents) in [
            ("subtotal_cents", self.subtotal_cents),
            ("tax_cents", self.tax_cents),
            ("shipping_cents", self.shipping_cents),
            ("total_cents", self.total_cents),
        ] {
            super::validate_not_negative(field, cents)?;
        }
        Ok(Self {
            seller: self.seller.trim().to_owned(),
            order_number: self.order_number.as_deref().and_then(trim_to_none),
            notes: self.notes.as_deref().and_then(trim_to_none),
            ..self
        })
    }

    fn write(self, active: &mut order::ActiveModel) {
        active.seller = Set(self.seller);
        active.order_number = Set(self.order_number);
        active.ordered_on = Set(self.ordered_on);
        active.subtotal_cents = Set(self.subtotal_cents);
        active.tax_cents = Set(self.tax_cents);
        active.shipping_cents = Set(self.shipping_cents);
        active.total_cents = Set(self.total_cents);
        active.notes = Set(self.notes);
    }
}

// The stored values of a line other than its assignment.
struct LineFields {
    name: String,
    part_number: Option<String>,
    quantity: i32,
    unit_price_cents: Option<i32>,
}

impl LineFields {
    fn checked(self) -> DomainResult<Self> {
        super::validate_not_blank("name", &self.name)?;
        if self.quantity < 1 {
            return Err(DomainError::invalid("quantity", "must be at least 1"));
        }
        super::validate_not_negative("unit_price_cents", self.unit_price_cents)?;
        Ok(Self {
            name: self.name.trim().to_owned(),
            part_number: self.part_number.as_deref().and_then(trim_to_none),
            ..self
        })
    }

    fn write(self, active: &mut order_line::ActiveModel) {
        active.name = Set(self.name);
        active.part_number = Set(self.part_number);
        active.quantity = Set(self.quantity);
        active.unit_price_cents = Set(self.unit_price_cents);
    }
}

/// Records an order and its lines in one transaction; one refused line
/// writes nothing. An order whose seller and number match a stored order's
/// (ASCII case and surrounding spaces aside) is that order: it comes back
/// with `already_recorded` and nothing is written. An order with no number
/// is always written. Linking a part fills the part's empty `order_ref` from
/// the order's number.
///
/// # Errors
/// `Invalid` for a blank seller or line name, a negative amount, a quantity
/// below 1, an `ordered_on` after today, a vehicle beside a part of another
/// vehicle, or a part another line holds; `NotFound` for a missing vehicle
/// or part.
pub async fn record<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    input: NewOrder,
) -> DomainResult<OrderRead> {
    let fields = OrderFields {
        seller: input.seller,
        order_number: input.order_number,
        ordered_on: input.ordered_on,
        subtotal_cents: input.subtotal_cents,
        tax_cents: input.tax_cents,
        shipping_cents: input.shipping_cents,
        total_cents: input.total_cents,
        notes: input.notes,
    }
    .checked()?;
    let txn = begin_write(db).await?;
    if let Some(existing) =
        same_order(&txn, &fields.seller, fields.order_number.as_deref(), None).await?
    {
        let mut found = read(&txn, existing).await?;
        found.already_recorded = true;
        found.message = Some(format!(
            "This seller and order number are already recorded as order {}; nothing in this call \
             was applied.",
            found.order.id
        ));
        return Ok(found);
    }
    let mut active = <order::ActiveModel as ActiveModelTrait>::default();
    fields.write(&mut active);
    let order = active.insert(&txn).await?;
    for line in input.lines {
        insert_line(&txn, &order, line).await?;
    }
    let out = read(&txn, order).await?;
    txn.commit().await?;
    Ok(out)
}

// The stored order with this seller and number, compared as order references
// compare. An order with no number matches none.
async fn same_order(
    db: &impl ConnectionTrait,
    seller: &str,
    order_number: Option<&str>,
    leave_out: Option<i32>,
) -> DomainResult<Option<order::Model>> {
    let (Some(number), Some(seller)) =
        (order_number.and_then(order_ref_key), order_ref_key(seller))
    else {
        return Ok(None);
    };
    let key_is = |column: &str, key: String| {
        Expr::cust_with_values(format!("{} = ?", order_ref_key_sql(column)), [key])
    };
    let mut query = order::Entity::find()
        .filter(key_is("\"orders\".\"order_number\"", number))
        .filter(key_is("\"orders\".\"seller\"", seller));
    if let Some(id) = leave_out {
        query = query.filter(order::Column::Id.ne(id));
    }
    Ok(query.order_by_asc(order::Column::Id).one(db).await?)
}

async fn insert_line(
    txn: &impl ConnectionTrait,
    order: &order::Model,
    input: NewOrderLine,
) -> DomainResult<()> {
    let fields = LineFields {
        name: input.name,
        part_number: input.part_number,
        quantity: input.quantity.unwrap_or(1),
        unit_price_cents: input.unit_price_cents,
    }
    .checked()?;
    let (assignment, linked) = assign(
        txn,
        None,
        Assignment::Waiting,
        input.vehicle_id.map(Some),
        input.part_id.map(Some),
    )
    .await?;
    let mut active = order_line::ActiveModel {
        order_id: Set(order.id),
        ..Default::default()
    };
    fields.write(&mut active);
    assignment.write(&mut active);
    active.insert(txn).await?;
    if let Some(p) = linked {
        fill_order_ref(txn, order, p).await?;
    }
    Ok(())
}

// The assignment a write asks for, read against the line's `current` one: an
// absent `vehicle` or `part` leaves that side alone, and `Some(None)` clears
// it. Returns the part when the write links one the line did not hold.
async fn assign(
    txn: &impl ConnectionTrait,
    line_id: Option<i32>,
    current: Assignment,
    vehicle: Option<Option<i32>>,
    part: Option<Option<i32>>,
) -> DomainResult<(Assignment, Option<part::Model>)> {
    if let Some(Some(vehicle_id)) = vehicle {
        super::vehicle::require(txn, vehicle_id).await?;
    }
    match part {
        Some(Some(part_id)) => {
            let p = part::Entity::find_by_id(part_id)
                .one(txn)
                .await?
                .ok_or_else(|| DomainError::NotFound(format!("Part {part_id} not found")))?;
            check_part_vehicle(&p, vehicle)?;
            let assignment = Assignment::Part {
                vehicle_id: p.vehicle_id,
                part_id,
            };
            if current.part_id() == Some(part_id) {
                return Ok((assignment, None));
            }
            check_part_free(txn, part_id, line_id).await?;
            Ok((assignment, Some(p)))
        }
        Some(None) => {
            let vehicle_id = vehicle.unwrap_or(current.vehicle_id());
            Ok((
                vehicle_id.map_or(Assignment::Waiting, Assignment::Vehicle),
                None,
            ))
        }
        None => match (vehicle, current) {
            (None, _) => Ok((current, None)),
            (Some(Some(v)), Assignment::Part { vehicle_id, .. }) if v == vehicle_id => {
                Ok((current, None))
            }
            (Some(_), Assignment::Part { part_id, .. }) => Err(DomainError::invalid(
                "vehicle_id",
                format!(
                    "the line is linked to part {part_id}, so it stays on that part's vehicle; \
                     unlink the part to move the line"
                ),
            )),
            (Some(v), _) => Ok((v.map_or(Assignment::Waiting, Assignment::Vehicle), None)),
        },
    }
}

// Refuses a vehicle sent beside a part that is not that vehicle's.
fn check_part_vehicle(p: &part::Model, vehicle: Option<Option<i32>>) -> DomainResult<()> {
    match vehicle {
        Some(Some(vehicle_id)) if vehicle_id != p.vehicle_id => Err(DomainError::invalid(
            "part_id",
            format!(
                "part {} is on vehicle {}, not vehicle {vehicle_id}; a line linked to a part is \
                 on that part's vehicle",
                p.id, p.vehicle_id
            ),
        )),
        Some(None) => Err(DomainError::invalid(
            "vehicle_id",
            format!(
                "a line linked to part {} is on that part's vehicle {}",
                p.id, p.vehicle_id
            ),
        )),
        _ => Ok(()),
    }
}

// Refuses a part another line already holds, naming that line's order.
async fn check_part_free(
    txn: &impl ConnectionTrait,
    part_id: i32,
    line_id: Option<i32>,
) -> DomainResult<()> {
    let mut query = order_line::Entity::find().filter(order_line::Column::PartId.eq(part_id));
    if let Some(line_id) = line_id {
        query = query.filter(order_line::Column::Id.ne(line_id));
    }
    let holder = query.find_also_related(order::Entity).one(txn).await?;
    let Some((held_by, Some(held_in))) = holder else {
        return Ok(());
    };
    let number = held_in
        .order_number
        .map_or_else(String::new, |n| format!(", {n}"));
    Err(DomainError::invalid(
        "part_id",
        format!(
            "part {part_id} is already on line {} of order {} ({}{number}); unlink it there first",
            held_by.id, held_in.id, held_in.seller
        ),
    ))
}

// Gives a part linked to the order the order's number as its `order_ref`
// when the part records none. A reference it already records is never
// overwritten.
async fn fill_order_ref(
    txn: &impl ConnectionTrait,
    order: &order::Model,
    p: part::Model,
) -> DomainResult<()> {
    let Some(number) = &order.order_number else {
        return Ok(());
    };
    if p.order_ref.as_deref().and_then(order_ref_key).is_some() {
        return Ok(());
    }
    part::ActiveModel {
        id: Unchanged(p.id),
        order_ref: Set(Some(number.clone())),
        updated_at: Set(now()),
        ..Default::default()
    }
    .update(txn)
    .await?;
    Ok(())
}

/// One order with its lines.
///
/// # Errors
/// `NotFound` for a missing order.
pub async fn get(db: &impl ConnectionTrait, id: i32) -> DomainResult<OrderRead> {
    let order = require(db, id).await?;
    read(db, order).await
}

async fn require(db: &impl ConnectionTrait, id: i32) -> DomainResult<order::Model> {
    order::Entity::find_by_id(id)
        .one(db)
        .await?
        .ok_or_else(|| DomainError::NotFound(format!("Order {id} not found")))
}

// The line `line_id` of order `order_id`. A line of another order is the same
// `NotFound` as a missing one.
async fn require_line(
    db: &impl ConnectionTrait,
    order_id: i32,
    line_id: i32,
) -> DomainResult<order_line::Model> {
    order_line::Entity::find_by_id(line_id)
        .filter(order_line::Column::OrderId.eq(order_id))
        .one(db)
        .await?
        .ok_or_else(|| DomainError::NotFound(format!("Order line {line_id} not found")))
}

async fn read(db: &impl ConnectionTrait, order: order::Model) -> DomainResult<OrderRead> {
    let lines = order_line::Entity::find()
        .filter(order_line::Column::OrderId.eq(order.id))
        .order_by_asc(order_line::Column::Id)
        .all(db)
        .await?;
    let names =
        super::vehicle::vehicle_names(db, lines.iter().filter_map(|l| l.vehicle_id)).await?;
    let part_refs: HashMap<i32, Option<String>> = linked_parts(db, &lines)
        .await?
        .into_iter()
        .map(|p| (p.id, p.order_ref))
        .collect();
    let lines: Vec<OrderLineRead> = lines
        .into_iter()
        .map(|l| OrderLineRead {
            note: l.part_id.and_then(|part_id| {
                let stored = part_refs.get(&part_id)?.as_deref()?;
                line_note(part_id, stored, order.order_number.as_deref())
            }),
            line_total_cents: line_total(&l),
            vehicle_name: l.vehicle_id.and_then(|v| names.get(&v).cloned()),
            id: l.id,
            name: l.name,
            part_number: l.part_number,
            quantity: l.quantity,
            unit_price_cents: l.unit_price_cents,
            vehicle_id: l.vehicle_id,
            part_id: l.part_id,
        })
        .collect();
    let lines_total_cents = lines
        .iter()
        .filter_map(|l| l.line_total_cents)
        .fold(None, |acc, c| Some(acc.unwrap_or(0) + c));
    let unpriced = lines
        .iter()
        .filter(|l| l.line_total_cents.is_none())
        .count();
    Ok(OrderRead {
        note: order
            .subtotal_cents
            .zip(lines_total_cents)
            .and_then(|(subtotal, lines)| totals_note(i64::from(subtotal), lines, unpriced)),
        order,
        lines,
        lines_total_cents,
        already_recorded: false,
        message: None,
    })
}

// The parts `lines` link, from one query made only when a line links one.
async fn linked_parts(
    db: &impl ConnectionTrait,
    lines: &[order_line::Model],
) -> DomainResult<Vec<part::Model>> {
    let ids: HashSet<i32> = lines.iter().filter_map(|l| l.part_id).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(part::Entity::find()
        .filter(part::Column::Id.is_in(ids))
        .order_by_asc(part::Column::Id)
        .all(db)
        .await?)
}

fn line_total(line: &order_line::Model) -> Option<i64> {
    line.unit_price_cents
        .map(|price| i64::from(price) * i64::from(line.quantity))
}

// Says so when the subtotal differs from the sum of the priced lines.
fn totals_note(subtotal: i64, lines: i64, unpriced: usize) -> Option<String> {
    if subtotal == lines {
        return None;
    }
    let unpriced = match unpriced {
        0 => String::new(),
        1 => " One line has no price.".to_owned(),
        n => format!(" {n} lines have no price."),
    };
    Some(format!(
        "The subtotal is {subtotal} cents and the priced lines add up to {lines} cents, a \
         difference of {} cents.{unpriced}",
        (subtotal - lines).abs()
    ))
}

// Says so when a linked part records an order reference other than the
// order's number.
fn line_note(part_id: i32, stored: &str, order_number: Option<&str>) -> Option<String> {
    let number = order_number?;
    let stored_key = order_ref_key(stored)?;
    (order_ref_key(number)? != stored_key).then(|| {
        format!(
            "Part {part_id} records order reference {}, not this order's number {number}.",
            stored.trim()
        )
    })
}

/// Orders newest first: by `ordered_on`, an order with no day by the day it
/// was recorded, and the higher id first on a tie. `vehicle_id` keeps the
/// orders with a line on that vehicle, `waiting` those with a line on no car,
/// and `limit` is applied after both.
///
/// # Errors
/// `NotFound` for a missing vehicle; `Invalid` for a `limit` of 0.
pub async fn list(db: &impl ConnectionTrait, filter: OrderFilter) -> DomainResult<Vec<OrderRow>> {
    super::validate_limit(filter.limit)?;
    if let Some(vehicle_id) = filter.vehicle_id {
        super::vehicle::require(db, vehicle_id).await?;
    }
    let orders = order::Entity::find().all(db).await?;
    let mut lines: HashMap<i32, Vec<Assignment>> = HashMap::new();
    for line in order_line::Entity::find()
        .filter(order_line::Column::OrderId.is_in(orders.iter().map(|o| o.id)))
        .all(db)
        .await?
    {
        lines
            .entry(line.order_id)
            .or_default()
            .push(Assignment::of(&line));
    }
    let mut kept: Vec<(NaiveDate, OrderRow)> = orders
        .into_iter()
        .filter_map(|o| {
            let held = lines.remove(&o.id).unwrap_or_default();
            let on_vehicle = filter
                .vehicle_id
                .is_none_or(|v| held.iter().any(|a| a.vehicle_id() == Some(v)));
            let waiting = held.iter().filter(|a| **a == Assignment::Waiting).count();
            (on_vehicle && (!filter.waiting || waiting > 0)).then(|| {
                let day = o.ordered_on.unwrap_or_else(|| o.created_at.date_naive());
                let row = OrderRow {
                    id: o.id,
                    seller: o.seller,
                    order_number: o.order_number,
                    ordered_on: o.ordered_on,
                    total_cents: o.total_cents,
                    line_count: held.len(),
                    waiting_line_count: waiting,
                    linked_line_count: held.iter().filter(|a| a.part_id().is_some()).count(),
                };
                (day, row)
            })
        })
        .collect();
    kept.sort_by(|(a_day, a), (b_day, b)| b_day.cmp(a_day).then(b.id.cmp(&a.id)));
    let rows = kept.into_iter().map(|(_, row)| row);
    Ok(match filter.limit {
        Some(limit) => rows.take(limit as usize).collect(),
        None => rows.collect(),
    })
}

/// Changes an order's own fields. A new number fills the blank `order_ref`
/// of each part the order's lines link and overwrites none; clearing the
/// number changes no part.
///
/// # Errors
/// `NotFound` for a missing order; `Invalid` as [`record`] refuses a field,
/// and on `order_number` when a change to the seller or the number gives the
/// order the seller and number of another stored order.
pub async fn update<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    id: i32,
    input: UpdateOrder,
) -> DomainResult<OrderRead> {
    let txn = begin_write(db).await?;
    let existing = require(&txn, id).await?;
    let renames = input.seller.is_some() || input.order_number.is_some();
    let renumbers = matches!(input.order_number, Some(Some(_)));
    let fields = OrderFields {
        seller: input.seller.unwrap_or_else(|| existing.seller.clone()),
        order_number: input
            .order_number
            .unwrap_or_else(|| existing.order_number.clone()),
        ordered_on: input.ordered_on.unwrap_or(existing.ordered_on),
        subtotal_cents: input.subtotal_cents.unwrap_or(existing.subtotal_cents),
        tax_cents: input.tax_cents.unwrap_or(existing.tax_cents),
        shipping_cents: input.shipping_cents.unwrap_or(existing.shipping_cents),
        total_cents: input.total_cents.unwrap_or(existing.total_cents),
        notes: input.notes.unwrap_or_else(|| existing.notes.clone()),
    }
    .checked()?;
    if renames {
        refuse_taken_identity(&txn, id, &fields).await?;
    }
    let mut active: order::ActiveModel = existing.into();
    fields.write(&mut active);
    active.updated_at = Set(now());
    let order = active.update(&txn).await?;
    if renumbers {
        let lines = order_line::Entity::find()
            .filter(order_line::Column::OrderId.eq(id))
            .all(&txn)
            .await?;
        for p in linked_parts(&txn, &lines).await? {
            fill_order_ref(&txn, &order, p).await?;
        }
    }
    let out = read(&txn, order).await?;
    txn.commit().await?;
    Ok(out)
}

// Refuses a seller and number another stored order holds, which would leave
// one of the two unreachable by `record`.
async fn refuse_taken_identity(
    txn: &impl ConnectionTrait,
    id: i32,
    fields: &OrderFields,
) -> DomainResult<()> {
    let Some(other) = same_order(
        txn,
        &fields.seller,
        fields.order_number.as_deref(),
        Some(id),
    )
    .await?
    else {
        return Ok(());
    };
    Err(DomainError::invalid(
        "order_number",
        format!(
            "order {} ({}, {}) already has this seller and order number",
            other.id,
            other.seller,
            other.order_number.unwrap_or_default()
        ),
    ))
}

/// Adds a line to an order, as [`record`] writes each of its lines.
///
/// # Errors
/// `NotFound` for a missing order, vehicle or part; `Invalid` as [`record`]
/// refuses a line.
pub async fn add_line<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    order_id: i32,
    input: NewOrderLine,
) -> DomainResult<OrderRead> {
    let txn = begin_write(db).await?;
    let order = require(&txn, order_id).await?;
    insert_line(&txn, &order, input).await?;
    let out = read(&txn, order).await?;
    txn.commit().await?;
    Ok(out)
}

/// Corrects a line, assigns it to a vehicle or to no car, or links or
/// unlinks its part. Linking a part puts the line on the part's vehicle and
/// fills the part's empty `order_ref` from the order's number. A line linked
/// to a part stays on that part's vehicle until the part is unlinked.
///
/// # Errors
/// `NotFound` for a missing order, a line not of the order, or a missing
/// vehicle or part; `Invalid` for a field [`record`] refuses, a vehicle
/// beside a part of another vehicle, a part another line holds, or a move of
/// a line whose part stays linked.
pub async fn update_line<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    order_id: i32,
    line_id: i32,
    input: UpdateOrderLine,
) -> DomainResult<OrderRead> {
    let txn = begin_write(db).await?;
    let order = require(&txn, order_id).await?;
    let existing = require_line(&txn, order_id, line_id).await?;
    let fields = LineFields {
        name: input.name.unwrap_or_else(|| existing.name.clone()),
        part_number: input
            .part_number
            .unwrap_or_else(|| existing.part_number.clone()),
        quantity: input.quantity.unwrap_or(existing.quantity),
        unit_price_cents: input.unit_price_cents.unwrap_or(existing.unit_price_cents),
    }
    .checked()?;
    let (assignment, linked) = assign(
        &txn,
        Some(line_id),
        Assignment::of(&existing),
        input.vehicle_id,
        input.part_id,
    )
    .await?;
    let mut active: order_line::ActiveModel = existing.into();
    fields.write(&mut active);
    assignment.write(&mut active);
    active.updated_at = Set(now());
    active.update(&txn).await?;
    if let Some(p) = linked {
        fill_order_ref(&txn, &order, p).await?;
    }
    let out = read(&txn, order).await?;
    txn.commit().await?;
    Ok(out)
}

/// Deletes one line of an order. Its part, if any, stays as it is.
///
/// # Errors
/// `NotFound` for a missing order or a line not of the order.
pub async fn delete_line<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    order_id: i32,
    line_id: i32,
) -> DomainResult<()> {
    let txn = begin_write(db).await?;
    require(&txn, order_id).await?;
    require_line(&txn, order_id, line_id)
        .await?
        .delete(&txn)
        .await?;
    txn.commit().await?;
    Ok(())
}

/// Deletes an order with its lines and returns the parts its lines were
/// linked to. Every part stays, with its `order_ref`.
///
/// # Errors
/// `NotFound` for a missing order.
pub async fn delete<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    id: i32,
) -> DomainResult<Vec<UnlinkedPart>> {
    let txn = begin_write(db).await?;
    let order = require(&txn, id).await?;
    let part_ids: Vec<i32> = order_line::Entity::find()
        .filter(order_line::Column::OrderId.eq(id))
        .filter(order_line::Column::PartId.is_not_null())
        .all(&txn)
        .await?
        .into_iter()
        .filter_map(|l| l.part_id)
        .collect();
    let unlinked = part::Entity::find()
        .filter(part::Column::Id.is_in(part_ids))
        .order_by_asc(part::Column::Id)
        .all(&txn)
        .await?
        .into_iter()
        .map(|p| UnlinkedPart {
            part_id: p.id,
            vehicle_id: p.vehicle_id,
            name: p.name,
        })
        .collect();
    order.delete(&txn).await?;
    txn.commit().await?;
    Ok(unlinked)
}

#[cfg(test)]
mod tests;
