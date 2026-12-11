//! Inputs for the job-checklist tools: appointments, needs, options,
//! purchases, to-dos and past decisions.
//!
//! A field typed `Option<Option<T>>` follows the convention in `schemas`: an
//! absent key leaves the value alone, `null` clears it, and a value sets it.

use glovebox_shared::{
    dates,
    entities::{job_need::Approach, need_option::Fitment, part::Supplier},
    error::DomainResult,
    inputs::{
        appointment::{NewAppointment, StatusChange, UpdateAppointment},
        checklist::ChecklistScope,
        need::{
            ArrivalChange, NewNeed, NewOption, OrderDetails, PartLink, ReturnInput, UpdateNeed,
            UpdateOption,
        },
        part::Arrival,
        todo::{NewTodo, UpdateTodo},
    },
    services::{appointment::AppointmentStatus, checklist, need},
};
use schemars::JsonSchema;
use serde::Deserialize;

use super::nullable;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanAppointmentInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// What the visit is for, in the owner's words, e.g. "60k service + shore
    /// up loose ends". Required.
    pub purpose: String,
    /// The shop, by its id from `list_shops`. Leave it out until the owner
    /// knows.
    pub shop_id: Option<i32>,
    /// The shop by name instead of `shop_id`. It must match one shop from
    /// `list_shops` (case and surrounding spaces aside); add a new shop with
    /// `add_shop` first.
    pub shop_name: Option<String>,
    /// The planned date, `YYYY-MM-DD`. Leave it out until booked.
    pub planned_date: Option<String>,
    /// Free-form notes.
    pub notes: Option<String>,
}

impl PlanAppointmentInput {
    pub fn into_domain(self) -> DomainResult<(i32, NewAppointment)> {
        Ok((
            self.vehicle_id,
            NewAppointment {
                purpose: self.purpose,
                shop: super::shop_choice(self.shop_id, self.shop_name)?,
                planned_date: dates::parse_optional_date("planned_date", self.planned_date)?,
                notes: self.notes,
            },
        ))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateAppointmentInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Appointment id, from `plan_appointment` or `list_appointments`.
    pub appointment_id: i32,
    /// `done` closes the appointment by hand, `cancelled` cancels it, and
    /// `planning` reopens either. Closing is refused while a job is still
    /// planned or a to-do is open. Cancelling takes every planned job and open
    /// to-do off the appointment, with the jobs' needs and research intact,
    /// and the result lists their ids in `unassigned_job_ids` and
    /// `unassigned_todo_ids`. The `phase` a read shows (`booked`, `in_shop`)
    /// follows from the planned date and cannot be set. Omit to leave the
    /// status alone.
    pub status: Option<AppointmentStatus>,
    /// New purpose.
    pub purpose: Option<String>,
    /// The shop, by its id from `list_shops`.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub shop_id: Option<Option<i32>>,
    /// The shop by name instead of `shop_id`. It must match one shop from `list_shops` (case and surrounding spaces aside); add a new shop with `add_shop` first.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub shop_name: Option<Option<String>>,
    /// The planned date, `YYYY-MM-DD`.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub planned_date: Option<Option<String>>,
    /// Free-form notes.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub notes: Option<Option<String>>,
}

impl UpdateAppointmentInput {
    pub fn into_domain(self) -> DomainResult<(i32, i32, UpdateAppointment, Option<StatusChange>)> {
        let change = self.status.map(StatusChange::from);
        Ok((
            self.vehicle_id,
            self.appointment_id,
            UpdateAppointment {
                purpose: self.purpose,
                shop: super::shop_change(self.shop_id, self.shop_name)?,
                planned_date: dates::parse_date_change("planned_date", self.planned_date)?,
                notes: self.notes,
            },
            change,
        ))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListAppointmentsInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Also list appointments that are done or cancelled. Default false.
    pub include_closed: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteAppointmentInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Appointment id, from `list_appointments`.
    pub appointment_id: i32,
}

#[expect(
    clippy::struct_field_names,
    reason = "the field names are the ids the tool accepts"
)]
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetChecklistInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Read this appointment's checklist. Pass at most one of
    /// `appointment_id` and `work_item_id`.
    pub appointment_id: Option<i32>,
    /// Read this one job, with its needs. Pass at most one of
    /// `appointment_id` and `work_item_id`.
    pub work_item_id: Option<i32>,
}

impl GetChecklistInput {
    pub fn into_domain(self) -> DomainResult<(i32, ChecklistScope)> {
        Ok((
            self.vehicle_id,
            checklist::scope(self.appointment_id, self.work_item_id)?,
        ))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddNeedInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// The job (planned work id, from `plan_work` or `list_planned_work`) that
    /// needs this.
    pub work_item_id: i32,
    /// What is needed, e.g. "Rear rotors".
    pub name: String,
    /// How many, default 1.
    pub quantity: Option<i32>,
    /// Who supplies it: `self` or `shop`. Leave it out until the owner has
    /// said; do not choose for them.
    pub supplied_by: Option<Supplier>,
    /// `replacement` (the same part as the car has) or `upgrade`. Leave it out
    /// until the owner has said.
    pub approach: Option<Approach>,
}

impl AddNeedInput {
    pub fn into_domain(self) -> (i32, i32, NewNeed) {
        (
            self.vehicle_id,
            self.work_item_id,
            NewNeed {
                name: self.name,
                quantity: self.quantity,
                supplied_by: self.supplied_by,
                approach: self.approach,
            },
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateNeedInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Need id, from `get_checklist` or `add_need`.
    pub need_id: i32,
    /// New name.
    pub name: Option<String>,
    /// New quantity, at least 1.
    pub quantity: Option<i32>,
    /// `self` or `shop`. Set it only from the owner's answer. Changing it away
    /// from `shop` on a need with no chosen option clears the stored
    /// `decision_reason`, so tell the owner before you do.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<Supplier>")]
    pub supplied_by: Option<Option<Supplier>>,
    /// Whether the need is filled like for like or with something better.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<Approach>")]
    pub approach: Option<Option<Approach>>,
    /// The option the owner chose (an id from `add_need_option` or
    /// `get_checklist`). Choosing a different option stamps the decision date;
    /// choosing the option already chosen keeps the date. Either way the
    /// stored reason is REPLACED with `decision_reason`, and cleared when that
    /// is left out, and the option's own `chosen_reason` and `chosen_on` are
    /// cleared. An option whose fitment is `does_not_fit`, or that is rejected, is
    /// refused. Choose only what the owner chose.
    ///
    /// Send `null` to clear the choice, its reason and its date; on a need
    /// with no chosen option it changes nothing unless `decision_reason` is
    /// sent too, though a `supplied_by` change away from `shop` in the same
    /// call still clears the reason. A `decision_reason` sent with `null` is kept only for a need
    /// the shop supplies, and refused otherwise. Omit the key to leave the
    /// choice unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub chosen_option_id: Option<Option<i32>>,
    /// Why the owner decided as they did, in their words. Sent with
    /// `chosen_option_id` it is stored with the choice; sent alone it edits
    /// the reason of the choice already made, or, for a need the shop
    /// supplies, records why. It is refused when the need is left with no
    /// chosen option and the shop does not supply it.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged, unless
    /// `chosen_option_id` chooses an option or clears a choice, or
    /// `supplied_by` moves a need with no chosen option away from `shop`; each
    /// of those clears it.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub decision_reason: Option<Option<String>>,
}

impl UpdateNeedInput {
    pub fn into_domain(self) -> (i32, i32, UpdateNeed, Option<Option<i32>>) {
        (
            self.vehicle_id,
            self.need_id,
            UpdateNeed {
                name: self.name,
                quantity: self.quantity,
                supplied_by: self.supplied_by,
                approach: self.approach,
                decision_reason: self.decision_reason,
            },
            self.chosen_option_id,
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteNeedInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Need id, from `get_checklist`.
    pub need_id: i32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddNeedOptionInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Need id, from `get_checklist` or `add_need`.
    pub need_id: i32,
    /// What the option is, e.g. "310 mm slotted rotor". Ordering it names the
    /// bought part after this, and the work sheet prints that name beside the
    /// need's quantity, so leave out counts such as "set of 4".
    pub description: String,
    /// Brand. Always fill it when known: the owner reads an option by
    /// manufacturer and part number.
    pub manufacturer: Option<String>,
    /// Manufacturer part number. Always fill it when known. It holds the number only: a seller's SKU or a size belongs in the notes.
    pub part_number: Option<String>,
    /// Where it can be bought, e.g. "FCP Euro".
    pub seller: Option<String>,
    /// Price of one, integer cents.
    pub price_cents: Option<i32>,
    /// Listing URL.
    pub url: Option<String>,
    /// Whether it fits this car: `confirmed`, `unconfirmed` (the default) or
    /// `does_not_fit`. Record every option researched, including ones that do
    /// not fit, so the same mistake is not made twice.
    pub fitment: Option<Fitment>,
    /// The evidence for the fitment verdict, e.g. "340 x 30 mm, Performance
    /// Pack, checked against sales code AU16X2".
    pub fitment_note: Option<String>,
}

impl AddNeedOptionInput {
    pub fn into_domain(self) -> (i32, i32, NewOption) {
        (
            self.vehicle_id,
            self.need_id,
            NewOption {
                description: self.description,
                manufacturer: self.manufacturer,
                part_number: self.part_number,
                seller: self.seller,
                price_cents: self.price_cents,
                url: self.url,
                fitment: self.fitment,
                fitment_note: self.fitment_note,
            },
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateNeedOptionInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Option id, from `add_need_option` or `get_checklist`.
    pub option_id: i32,
    /// New description.
    pub description: Option<String>,
    /// `confirmed`, `unconfirmed` or `does_not_fit`. Marking the chosen option
    /// `does_not_fit` clears the choice.
    pub fitment: Option<Fitment>,
    /// Brand.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub manufacturer: Option<Option<String>>,
    /// Manufacturer part number. It holds the number only: a seller's SKU or a size belongs in the notes.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub part_number: Option<Option<String>>,
    /// Where it can be bought.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub seller: Option<Option<String>>,
    /// Price of one, integer cents.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub price_cents: Option<Option<i32>>,
    /// Listing URL.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub url: Option<Option<String>>,
    /// The evidence for the fitment verdict.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub fitment_note: Option<Option<String>>,
    /// Why the option was ruled out. Setting a reason rejects the option, and a
    /// rejected option cannot be chosen; the rejection is kept as history.
    ///
    /// Send `null` to un-reject it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub rejected_reason: Option<Option<String>>,
}

impl UpdateNeedOptionInput {
    pub fn into_domain(self) -> (i32, i32, UpdateOption) {
        (
            self.vehicle_id,
            self.option_id,
            UpdateOption {
                description: self.description,
                manufacturer: self.manufacturer,
                part_number: self.part_number,
                seller: self.seller,
                price_cents: self.price_cents,
                url: self.url,
                fitment: self.fitment,
                fitment_note: self.fitment_note,
                rejected_reason: self.rejected_reason,
            },
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteNeedOptionInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Option id, from `get_checklist`.
    pub option_id: i32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MarkNeedOrderedInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Need id, from `get_checklist`. It must have a chosen option and must
    /// not be supplied by the shop.
    pub need_id: i32,
    /// Seller, when it differs from the chosen option's.
    pub seller: Option<String>,
    /// The order's date, `YYYY-MM-DD`. Defaults to today.
    pub purchase_date: Option<String>,
    /// What was paid for the whole quantity, integer cents, when it differs
    /// from the option's price times the need's quantity.
    pub cost_cents: Option<i32>,
    /// The seller's order or confirmation number.
    pub order_ref: Option<String>,
    /// For a kit: each item inside it, with the number printed on that item's
    /// own packaging, in the order the work sheet should list them. Omit for a
    /// part that is not a kit. The option's own
    /// number is often the seller's kit number, which no item in the box
    /// carries.
    pub contents: Option<Vec<super::PartContentInput>>,
}

impl MarkNeedOrderedInput {
    pub fn into_domain(self) -> DomainResult<(i32, i32, OrderDetails)> {
        Ok((
            self.vehicle_id,
            self.need_id,
            OrderDetails {
                seller: self.seller,
                purchase_date: dates::parse_optional_date("purchase_date", self.purchase_date)?,
                cost_cents: self.cost_cents,
                order_ref: self.order_ref,
                contents: super::kit_contents(self.contents),
            },
        ))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkPartToNeedInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Need id, from `get_checklist`.
    pub need_id: i32,
    /// Required. The id of a part already recorded (from `list_parts` or
    /// `record_part`) to link to the need, or `null` to unlink the need's
    /// current part (the part itself is kept).
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub part_id: Option<Option<i32>>,
    /// The day the part arrived, `YYYY-MM-DD`, when linking a part that is
    /// already in hand, or `unknown` when the owner holds it and nobody knows
    /// the day. Ask the owner once and set it here. Not allowed when
    /// `part_id` is `null`, or for a part that is installed or replaced. A
    /// day cannot fall before the part's `purchase_date`; fix a wrong one
    /// with `correct_part` first.
    pub received_on: Option<String>,
}

impl LinkPartToNeedInput {
    pub fn into_domain(self) -> DomainResult<(i32, i32, PartLink)> {
        let received = self
            .received_on
            .map(|v| Arrival::parse("received_on", &v))
            .transpose()?;
        Ok((
            self.vehicle_id,
            self.need_id,
            need::part_link(self.part_id, received)?,
        ))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MarkNeedReceivedInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Need id, from `get_checklist`. It must have a part linked that is not
    /// installed or replaced.
    pub need_id: i32,
    /// `true` (the default) records that the part arrived; `false` clears the
    /// receipt so the need reads `ordered` again.
    pub received: Option<bool>,
    /// The day it arrived, `YYYY-MM-DD`, or `unknown` for a part the owner
    /// already holds when nobody knows the day. Left out, it is today, which
    /// fits a part that arrives the day the owner says so; send `unknown`
    /// rather than today's date for a part that came earlier. A part that
    /// has arrived already is refused unless this names the new day. Not
    /// allowed with `received: false`. A day cannot fall before the part's
    /// `purchase_date`, which `mark_need_ordered` sets to today when none is
    /// given; fix a wrong one with `correct_part` first.
    pub received_on: Option<String>,
}

impl MarkNeedReceivedInput {
    pub fn into_domain(self) -> DomainResult<(i32, i32, ArrivalChange)> {
        let received = self
            .received_on
            .map(|v| Arrival::parse("received_on", &v))
            .transpose()?;
        Ok((
            self.vehicle_id,
            self.need_id,
            need::arrival(self.received.unwrap_or(true), received)?,
        ))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReturnPartInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// Need id, from `get_checklist`. Its stage must be `ordered` or
    /// `received`.
    pub need_id: i32,
    /// Why the part is going back, e.g. "box held 272 mm rotors".
    pub reason: String,
    /// `true` when the chosen option itself was the mistake: the option is
    /// rejected for the same reason and the need goes back to `undecided`.
    /// Default `false`: the need goes back to `to_order`.
    pub option_was_wrong: Option<bool>,
}

impl ReturnPartInput {
    pub fn into_domain(self) -> (i32, i32, ReturnInput) {
        (
            self.vehicle_id,
            self.need_id,
            ReturnInput {
                reason: self.reason,
                option_was_wrong: self.option_was_wrong.unwrap_or(false),
            },
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddTodoInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// What to do, e.g. "Ask KW to confirm the VAQ differential".
    pub title: String,
    /// Free-form notes.
    pub notes: Option<String>,
    /// The appointment it belongs to (from `list_appointments`). Leave it out
    /// for a to-do on the vehicle alone.
    pub appointment_id: Option<i32>,
}

impl AddTodoInput {
    pub fn into_domain(self) -> (i32, NewTodo) {
        (
            self.vehicle_id,
            NewTodo {
                title: self.title,
                notes: self.notes,
                appointment_id: self.appointment_id,
            },
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateTodoInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// To-do id, from `get_checklist` or `add_todo`.
    pub todo_id: i32,
    /// `true` ticks it off with today's date; `false` un-ticks it. Omit to
    /// leave it alone.
    pub done: Option<bool>,
    /// New title.
    pub title: Option<String>,
    /// Free-form notes.
    ///
    /// Send `null` to clear it; omit the key to leave it unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<String>")]
    pub notes: Option<Option<String>>,
    /// The appointment it belongs to.
    ///
    /// Send `null` to take it off its appointment; omit the key to leave it
    /// unchanged.
    #[serde(default, deserialize_with = "nullable")]
    #[schemars(with = "Option<i32>")]
    pub appointment_id: Option<Option<i32>>,
}

impl UpdateTodoInput {
    pub fn into_domain(self) -> (i32, i32, Option<bool>, UpdateTodo) {
        (
            self.vehicle_id,
            self.todo_id,
            self.done,
            UpdateTodo {
                title: self.title,
                notes: self.notes,
                appointment_id: self.appointment_id,
            },
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteTodoInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// To-do id, from `get_checklist`.
    pub todo_id: i32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetWorkSheetInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// The appointment to read the work sheet of, from `list_appointments`.
    pub appointment_id: i32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PastDecisionsInput {
    /// What kind of part to look up, e.g. "brake pads" or "rotor". Matches a
    /// need's name and its options' description, manufacturer and part number
    /// on every vehicle.
    pub query: String,
}
