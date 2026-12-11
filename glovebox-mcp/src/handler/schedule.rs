//! Tools for the schedule area.

use rmcp::{ErrorData as McpError, model::CallToolResult, tool, tool_router};

use super::{GloveboxMcp, Parameters, domain_result};
use glovebox_shared::services::{milestone, schedule, today};

use crate::schemas::{
    AddScheduleItemInput, DismissScheduleItemInput, ListPassedMilestonesInput, ListScheduleInput,
    RestoreScheduleItemInput, UpdateScheduleItemInput,
};

#[tool_router(router = schedule_router, vis = "pub(super)")]
impl GloveboxMcp {
    #[tool(
        name = "dismiss_schedule_item",
        description = "Waive a maintenance schedule item for this vehicle: it stops appearing in \
                       the schedule and in `whats_coming`. Works on any item `list_schedule` \
                       shows, inherited or not; other cars are not affected, and services already \
                       linked to it stay linked. The result's `id` is what \
                       `restore_schedule_item` takes. Use for items that genuinely do not apply \
                       (e.g. a dealer-only service the owner skips deliberately). For work that \
                       was actually done before tracking started, prefer `record_service` with a \
                       minimal past-dated entry linked via `schedule_item_ids` instead, so \
                       history stays honest."
    )]
    async fn dismiss_schedule_item(
        &self,
        params: Parameters<DismissScheduleItemInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "dismiss_schedule_item");
        domain_result(
            schedule::dismiss_for_vehicle(&*self.db, p.vehicle_id, p.schedule_item_id, p.reason)
                .await,
        )
    }

    #[tool(
        name = "list_schedule",
        description = "The vehicle's maintenance schedule as configured: every item that applies, \
                       each with its intervals and where it came from (`inherited_from` names the \
                       platform or model template, null for items specific to this car). An item \
                       specific to this car that replaces an inherited one also carries \
                       `overrides`, the replaced item's `id` and `inherited_from`. An item shows \
                       `next_due_on` when the owner stated a due date, with `next_due_stated_on`, \
                       the day it was stated, `is_renewal` (true for paperwork such as \
                       registration), and `interval_changes` (newest first: `changed_on`, the old \
                       and new intervals and `reason`) when its interval was ever changed. Items \
                       the owner dismissed are left out unless `include_dismissed` is true. Use \
                       this to find a `schedule_item_id` for `update_schedule_item`, \
                       `dismiss_schedule_item` or `record_service`; use `whats_coming` instead \
                       for what is due or overdue."
    )]
    async fn list_schedule(
        &self,
        params: Parameters<ListScheduleInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "list_schedule");
        domain_result(
            schedule::list_for_vehicle(
                &*self.db,
                p.vehicle_id,
                p.include_dismissed.unwrap_or(false),
            )
            .await,
        )
    }

    #[tool(
        name = "list_passed_milestones",
        description = "Read back each 10,000-mile mark the car has passed, newest first, item by \
                       item: what the records say about every maintenance item whose mileage \
                       interval divides the mark. `done` means a service that did the item reads \
                       inside the mark's window. `not_done` means the recorded readings reach \
                       both edges of the window, no service did the item there and every service \
                       of the item has an odometer. `no_record` means no service did it and the \
                       records start after the window's lower edge, end before its upper edge, or \
                       hold a service of the item no reading can place; it is not evidence the \
                       work was skipped, only that the records say nothing, so report it as a \
                       question about missing records, never as late work. By default each mark \
                       lists only its `not_done` and `no_record` items (`factory_items` and \
                       `other_items`), with `counts` covering all three results; send \
                       `include_done: true` to list the `done` items with their services. A mark \
                       carries `passed_by` (the first reading at or above it), the records' start \
                       and end (`records_start_miles`, `records_end_miles`), `time_only_items` \
                       (the names of items counted only by time, which are not judged), \
                       `unplaced_services` (how many services of the mark's items have no \
                       odometer and no reading to place them), and notes present only when they \
                       apply: `records_start_note` and `records_end_note` say where the records \
                       start or end when that explains a `no_record` item, and `unplaced_note` \
                       says that services were left out of the reading because no odometer places \
                       them. The list starts at the first mark at or above the start of the \
                       records minus 10,000 miles and holds every passed mark from there up, so \
                       nothing below it was judged. Send `mark` to read one mark; a mark off the \
                       10,000-mile grid or not reached yet is an error. A car with no passed mark \
                       answers an empty list. Read it after importing a history, and use \
                       `whats_coming` instead for what is due next."
    )]
    async fn list_passed_milestones(
        &self,
        params: Parameters<ListPassedMilestonesInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "list_passed_milestones");
        domain_result(
            milestone::list_passed(
                &*self.db,
                p.vehicle_id,
                p.mark,
                p.include_done.unwrap_or(false),
                today(),
            )
            .await,
        )
    }

    #[tool(
        name = "restore_schedule_item",
        description = "Undo `dismiss_schedule_item`: the item appears in the schedule and in \
                       `whats_coming` again, with the services linked to it still counting. Takes \
                       the id `dismiss_schedule_item` returned; `list_schedule` with \
                       `include_dismissed: true` shows dismissed items with `enabled: false` when \
                       that id is not at hand."
    )]
    async fn restore_schedule_item(
        &self,
        params: Parameters<RestoreScheduleItemInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "restore_schedule_item");
        domain_result(
            schedule::undismiss_for_vehicle(&*self.db, p.vehicle_id, p.schedule_item_id).await,
        )
    }

    #[tool(
        name = "add_schedule_item",
        description = "Add a maintenance item that applies to this car only, e.g. \"Smog check\" \
                       every 24 months, with `interval_miles` and/or `interval_months`, an \
                       optional `est_cost_cents` for the budget forecast, a `source` and `notes`. \
                       Before the first schedule change of a conversation, read `guide` with \
                       `topic: \"building_the_schedule\"`. Registration, a state inspection \
                       sticker and insurance are items like this with `renewal: true` (paperwork, \
                       never bundled into a shop trip or a milestone): give `interval_months` \
                       and, when the next date is known, `next_due_on`. Any item of this car may \
                       hold `next_due_on`; it is the due date until a service that satisfies the \
                       item (one naming it, or completing a job filed for it) is dated after \
                       today, and from then on the item counts from its latest service by \
                       `interval_months`; a service dated today counts only when the date falls \
                       within half an `interval_months` of it, as the expiry it renewed. An item \
                       that replaces an inherited one with different intervals keeps that change \
                       in `interval_changes`; send `reason` to say why. It appears in \
                       `whats_coming` and clears when a service is linked to it. To change an \
                       item the car already has, inherited or not, use `update_schedule_item` \
                       instead. Names are compared ignoring case and surrounding spaces: an item \
                       named like one the car inherits (\"Cabin air filter\" for \"Cabin Air \
                       Filter\") becomes this car's version of it, with its history, its spelling \
                       of the name, and every detail you leave out (notes, labor categories, \
                       source, factory-recommended flag, intervals, warning window, estimated \
                       cost) copied from it, and a name the car already has its own item for is \
                       an error."
    )]
    async fn add_schedule_item(
        &self,
        params: Parameters<AddScheduleItemInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "add_schedule_item");
        let (vehicle_id, input) = domain_input!(p.into_domain());
        domain_result(schedule::create_for_vehicle(&*self.db, vehicle_id, input).await)
    }

    #[tool(
        name = "update_schedule_item",
        description = "Change a maintenance item as this car sees it: its intervals, warning \
                       thresholds, estimated cost, source, notes, `next_due_on`, `renewal`, \
                       `enabled`, or (for an item added with `add_schedule_item`) its name. A \
                       sent `next_due_on` is stated as of today and is the due date until a \
                       service that satisfies the item (one naming it, or completing a job filed \
                       for it) is dated after today, or one dated today when the date falls \
                       within half an `interval_months` of it; send it only to state a date, \
                       never to echo one back from a read. After recording the item's newest \
                       renewal, send the new expiry the paperwork gives, or null when it is not \
                       known yet so the item counts from the renewal; a renewal recorded for an \
                       earlier period changes neither. A change to either interval is kept, dated \
                       today, with the old and new intervals; send `reason` with it to say why (a \
                       `reason` with no interval change is an error). Works on any item \
                       `list_schedule` shows. An item inherited from the platform or model \
                       template is shared with other cars, so the first change gives this car its \
                       own copy (the result has a new `id` and `overrides_item_id` set to the \
                       inherited one); later calls with either id change that copy. Services and \
                       planned work already linked to the item stay linked, so its last service \
                       and status carry over. Send only the fields to change; null clears a \
                       field. Do not use this to record that work was done; that is \
                       `record_service` with `schedule_item_ids`."
    )]
    async fn update_schedule_item(
        &self,
        params: Parameters<UpdateScheduleItemInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "update_schedule_item");
        let (vehicle_id, item_id, input) = domain_input!(p.into_domain());
        domain_result(schedule::update_for_vehicle(&*self.db, vehicle_id, item_id, input).await)
    }
}
