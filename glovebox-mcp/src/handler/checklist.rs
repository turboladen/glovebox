//! Tools for appointments, needs, options, purchases, to-dos and past
//! decisions.

use rmcp::{ErrorData as McpError, model::CallToolResult, tool, tool_router};

use glovebox_shared::services::{appointment, checklist, need, today, todo, work_sheet};

use super::{GloveboxMcp, Parameters, deleted_result, deleted_with_undo, domain_result};
use crate::schemas::{
    AddNeedInput, AddNeedOptionInput, AddTodoInput, DeleteAppointmentInput, DeleteNeedInput,
    DeleteNeedOptionInput, DeleteTodoInput, GetChecklistInput, GetWorkSheetInput,
    LinkPartToNeedInput, ListAppointmentsInput, MarkNeedOrderedInput, MarkNeedReceivedInput,
    PastDecisionsInput, PlanAppointmentInput, ReturnPartInput, UpdateAppointmentInput,
    UpdateNeedInput, UpdateNeedOptionInput, UpdateTodoInput,
};

#[tool_router(router = checklist_router, vis = "pub(super)")]
impl GloveboxMcp {
    #[tool(
        name = "plan_appointment",
        description = "Start an appointment: one shop trip that groups jobs and to-dos, with a \
                       purpose in the owner's words (\"60k service + shore up loose ends\"). \
                       Before planning the first appointment or job of a conversation, read \
                       `guide` with `topic: \"planning_a_job\"`. The shop (`shop_id` from \
                       `list_shops`, or a `shop_name` that matches one listed shop) and date are \
                       optional until known. Put jobs on it with `plan_work` (`appointment_id`) \
                       or `update_planned_work`, add what each job needs with `add_need`, and \
                       read the whole picture with `get_checklist`."
    )]
    async fn plan_appointment(
        &self,
        params: Parameters<PlanAppointmentInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "plan_appointment");
        let (vehicle_id, input) = domain_input!(p.into_domain());
        domain_result(appointment::plan(&*self.db, vehicle_id, input, today()).await)
    }

    #[tool(
        name = "update_appointment",
        description = "Change an appointment's purpose, shop, planned date or notes, and its \
                       `status`: `done` closes it by hand, `cancelled` cancels it, and `planning` \
                       reopens either. Closing is refused while a job is still planned or a to-do \
                       is open, and the error names each one: ask the owner whether each was done \
                       (`record_service`, `update_planned_work` or `update_todo`) or should come \
                       off the appointment, then close it. Cancelling unassigns the planned jobs, \
                       which return to the unscheduled pool with their needs and research intact, \
                       and the open to-dos, and lists their ids in `unassigned_job_ids` and \
                       `unassigned_todo_ids`. An appointment also reads `done` by itself once it \
                       has jobs and every one is done or dropped. Send only the fields to change; \
                       null clears a field. All changes apply together or not at all."
    )]
    async fn update_appointment(
        &self,
        params: Parameters<UpdateAppointmentInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "update_appointment");
        let (vehicle_id, appointment_id, input, change) = domain_input!(p.into_domain());
        domain_result(
            appointment::update_with_status(
                &*self.db,
                vehicle_id,
                appointment_id,
                input,
                change,
                today(),
            )
            .await,
        )
    }

    #[tool(
        name = "list_appointments",
        description = "The vehicle's appointments with their status, their `phase` (`planning` \
                       with no date, `booked` before the date, `in_shop` from the date until the \
                       appointment is done, then `done` or `cancelled`), and counts of jobs, open \
                       needs and open to-dos, soonest first. Done and cancelled ones are left out \
                       unless `include_closed` is set. Use `get_checklist` to read one \
                       appointment in full."
    )]
    async fn list_appointments(
        &self,
        params: Parameters<ListAppointmentsInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "list_appointments");
        domain_result(
            appointment::list(
                &*self.db,
                p.vehicle_id,
                p.include_closed.unwrap_or(false),
                today(),
            )
            .await,
        )
    }

    #[tool(
        name = "delete_appointment",
        description = "Permanently delete an appointment made by mistake. Its jobs, to-dos and \
                       services stay and simply lose the appointment. To put one away, use \
                       `update_appointment` with a `status` instead."
    )]
    async fn delete_appointment(
        &self,
        params: Parameters<DeleteAppointmentInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "delete_appointment");
        deleted_result(
            "appointment",
            p.appointment_id,
            appointment::delete(&*self.db, p.vehicle_id, p.appointment_id).await,
        )
    }

    #[tool(
        name = "get_checklist",
        description = "The job checklist. With `appointment_id`, that appointment's: counts, \
                       `next_steps` in the order the owner works (`decide` for needs nobody has \
                       decided, `order` for decided needs still to buy, `arriving` for ordered \
                       parts not yet received, `todos`, then `done`), each job with its needs \
                       (stage, supplier, chosen option, fitment, reason, purchase, the linked \
                       `part` with a kit's `contents`, and the other options with their rejection \
                       reasons), and `warnings`. With neither id, the same view for the planned \
                       jobs that have needs and are on no appointment. With `work_item_id`, one \
                       job and its needs. Call it before advising on what is left to do, and read \
                       the `warnings` aloud: an option whose fitment is only `unconfirmed`, or a \
                       part number that differs from the chosen option's. Pass at most one id."
    )]
    async fn get_checklist(
        &self,
        params: Parameters<GetChecklistInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "get_checklist");
        let (vehicle_id, scope) = domain_input!(p.into_domain());
        domain_result(checklist::get(&*self.db, vehicle_id, scope, today()).await)
    }

    #[tool(
        name = "get_work_sheet",
        description = "The work sheet to hand the mechanic for an appointment: the car \
                       (`vehicle_description`, its year, make, model and trim, with `vin`, \
                       `license_plate`, and `odometer`, the newest logged reading and never an \
                       estimate, read on `odometer_read_on`; each is null when the vehicle has \
                       none), then each planned job. A job filed from an incident carries \
                       `incident_id`, and, when that incident is unresolved and its category is \
                       not `note`, `symptom` (the incident's title) and `symptom_description` \
                       (null when blank), which tell the mechanic what the owner noticed. A \
                       resolved incident and a note print no symptom, and all three are null for \
                       a job filed from no incident. Under each job come the parts the owner \
                       brings (`owner_supplies`, with `label`, the part's manufacturer and number \
                       such as \"Akebono ACT1633\", when the part records a number) and the parts \
                       the shop should supply (`shop_supplies`, by name, with no `label` or \
                       `contents`; `part_id` is set only when a part is linked). A job's `notes` \
                       and a linked part's `notes` are the owner's instructions for the shop, \
                       such as a torque value, and are null when blank. `unsettled` lists needs \
                       that are undecided or not yet ordered, which are not on the sheet. Tell \
                       the owner about those first and offer to settle them with the existing \
                       tools, or set `supplied_by` to `shop` with `update_need`. Present the \
                       sheet as a plain checklist: the car's details first, then a checkbox per \
                       job with its symptom and the two part lists."
    )]
    async fn get_work_sheet(
        &self,
        params: Parameters<GetWorkSheetInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "get_work_sheet");
        domain_result(
            work_sheet::for_appointment(&*self.db, p.vehicle_id, p.appointment_id, today()).await,
        )
    }

    #[tool(
        name = "past_decisions",
        description = "What the owner decided before for a kind of part, on every vehicle: the \
                       needs whose name or options match `query` (\"brake pads\", \"rotor\"), \
                       newest decision first, each with the chosen option, the reason in the \
                       owner's words, the options ruled out in `rejected` (the rejected ones with \
                       their reasons and the ones marked `does_not_fit`; one that was chosen \
                       first keeps the reason it was chosen in `chosen_reason` and the date in \
                       `chosen_on`), and any part that was ordered and returned. Call it before \
                       researching a part the owner may have chosen before, and to answer \"what \
                       did I choose for X and why?\"."
    )]
    async fn past_decisions(
        &self,
        params: Parameters<PastDecisionsInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "past_decisions");
        domain_result(checklist::past_decisions(&*self.db, &p.query).await)
    }

    #[tool(
        name = "add_need",
        description = "Add one thing a job needs (\"Rear rotors\"), as research finds it. A need \
                       starts `undecided`. Then record every option researched with \
                       `add_need_option`, and ask the owner who supplies it and which option they \
                       want; never choose the supplier or the option for them. `work_item_id` is \
                       a job from `plan_work` or `list_planned_work`."
    )]
    async fn add_need(&self, params: Parameters<AddNeedInput>) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "add_need");
        let (vehicle_id, work_item_id, input) = p.into_domain();
        domain_result(need::add(&*self.db, vehicle_id, work_item_id, input).await)
    }

    #[tool(
        name = "update_need",
        description = "Change a need: its name, quantity, supplier (`self` or `shop`), approach \
                       (`replacement` or `upgrade`), and the owner's decision. Record a decision \
                       by passing `chosen_option_id` with `decision_reason`, the owner's reason \
                       in their words; this refuses an option that does not fit or is rejected, \
                       and replaces any earlier reason. `chosen_option_id: null` clears the \
                       choice. A need with no chosen option keeps a reason only while the shop \
                       supplies it. Ask the owner first; record their answer, do not make it. A \
                       need is `to_order` once the supplier is `self` and an option is chosen, \
                       and `shop_supplies` when the supplier is `shop`. Send only the fields to \
                       change; all changes apply together or not at all. Next, \
                       `mark_need_ordered` when the owner has bought it."
    )]
    async fn update_need(
        &self,
        params: Parameters<UpdateNeedInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "update_need");
        let (vehicle_id, need_id, input, choice) = p.into_domain();
        domain_result(need::update_with_choice(&*self.db, vehicle_id, need_id, input, choice).await)
    }

    #[tool(
        name = "delete_need",
        description = "Delete a need and its options, added by mistake. To record that a need is \
                       no longer wanted, drop the job with `update_planned_work` instead. A part \
                       already bought for the need stays in `list_parts`. The reply's `undo_id` \
                       puts it back with `undo_delete` for 30 days."
    )]
    async fn delete_need(
        &self,
        params: Parameters<DeleteNeedInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "delete_need");
        deleted_with_undo(
            "need",
            p.need_id,
            need::delete(&*self.db, p.vehicle_id, p.need_id).await,
        )
    }

    #[tool(
        name = "add_need_option",
        description = "Record one researched candidate for a need. Record every option \
                       considered, including ones that do not fit, with a `fitment` verdict \
                       (`confirmed`, `unconfirmed` or `does_not_fit`) and the evidence for it in \
                       `fitment_note`. Always fill `manufacturer` and `part_number` when known: \
                       the owner reads an option by those. Choose among options with \
                       `update_need`; rule one out with `update_need_option` and a \
                       `rejected_reason`."
    )]
    async fn add_need_option(
        &self,
        params: Parameters<AddNeedOptionInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "add_need_option");
        let (vehicle_id, need_id, input) = p.into_domain();
        domain_result(need::add_option(&*self.db, vehicle_id, need_id, input).await)
    }

    #[tool(
        name = "update_need_option",
        description = "Change an option: its facts, its `fitment` and `fitment_note` (when \
                       research confirms or rules out a fit), or reject it by setting \
                       `rejected_reason`. Rejected options are kept as history, cannot be chosen, \
                       and `rejected_reason: null` un-rejects one. Marking the chosen option \
                       `does_not_fit` or rejecting it clears the choice, so tell the owner the \
                       need is undecided again."
    )]
    async fn update_need_option(
        &self,
        params: Parameters<UpdateNeedOptionInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "update_need_option");
        let (vehicle_id, option_id, input) = p.into_domain();
        domain_result(need::update_option(&*self.db, vehicle_id, option_id, input).await)
    }

    #[tool(
        name = "delete_need_option",
        description = "Delete an option added by mistake; a need that had chosen it is left with \
                       no choice. To keep the history of an option that was ruled out, use \
                       `update_need_option` with a `rejected_reason` instead. The reply's \
                       `undo_id` puts it back with `undo_delete` for 30 days."
    )]
    async fn delete_need_option(
        &self,
        params: Parameters<DeleteNeedOptionInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "delete_need_option");
        deleted_with_undo(
            "option",
            p.option_id,
            need::delete_option(&*self.db, p.vehicle_id, p.option_id).await,
        )
    }

    #[tool(
        name = "mark_need_ordered",
        description = "Record that the owner ordered a need's chosen option. It creates the part \
                       record from the option (name, manufacturer, part number, seller, price, \
                       link) with the owner as supplier, links it to the need and returns the \
                       need as `ordered`. Fields left out take the option's values, the option's \
                       unit price times the need's quantity for the cost, or today for the date; \
                       pass what the order actually was (`order_ref`, `cost_cents`, \
                       `purchase_date`, `seller`), and for a kit its `contents`. The need needs a \
                       chosen option and a supplier other than `shop`. For a part that is already \
                       recorded, use `link_part_to_need` so it is not entered twice. A mistaken \
                       order is corrected with `correct_part`, `link_part_to_need` or \
                       `return_part`. When another part is already recorded under the same \
                       `order_ref`, the reply has `same_order_parts`, which lists parts already \
                       recorded from the same order, on this car or another; it is not an error, \
                       so ask Steve whether the new part is one of them. Next, \
                       `mark_need_received` when it arrives."
    )]
    async fn mark_need_ordered(
        &self,
        params: Parameters<MarkNeedOrderedInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "mark_need_ordered");
        let (vehicle_id, need_id, details) = domain_input!(p.into_domain());
        domain_result(need::mark_ordered(&*self.db, vehicle_id, need_id, details).await)
    }

    #[tool(
        name = "link_part_to_need",
        description = "Attach a part that is already recorded (from `list_parts`) to a need, so \
                       it is not entered again, or detach it with `part_id: null` (the part is \
                       kept). Linking needs no chosen option; a need with no supplier takes the \
                       part's. Pass `received_on` when the part is already in hand: its day, or \
                       `unknown` when the owner holds it and nobody knows the day, never today's \
                       date for a part that came earlier; ask the owner once and set it here. \
                       `unknown` never replaces a day the part already has. A part that is \
                       installed or replaced takes no `received_on` here; `correct_part` corrects \
                       a stored receipt. A part reads `ordered` until someone marks it received, \
                       and a part linked to one need cannot be linked to another. `part_id` is \
                       required: send null to unlink, never leave it out."
    )]
    async fn link_part_to_need(
        &self,
        params: Parameters<LinkPartToNeedInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "link_part_to_need");
        let (vehicle_id, need_id, link) = domain_input!(p.into_domain());
        domain_result(need::set_part(&*self.db, vehicle_id, need_id, link).await)
    }

    #[tool(
        name = "mark_need_received",
        description = "Record that a need's part arrived, stamping the part with the day \
                       (`received_on`). Left out, it is today, which fits a part that arrives the \
                       day the owner says so; send `received_on: \"unknown\"` for a part the \
                       owner already holds when nobody knows the day, and never today's date for \
                       a part that came earlier. Arrival is its own step because checking the box \
                       is when a wrong part is caught. A part that has already arrived is refused \
                       unless `received_on` names the new day or `unknown`, and `unknown` never \
                       replaces a day the part already has (`correct_part` does). `received: \
                       false` clears the receipt so the need reads `ordered` again. The need must \
                       have a part linked, and a part that is installed or replaced is refused; \
                       `correct_part` corrects its stored receipt. If the part is wrong, call \
                       `return_part`."
    )]
    async fn mark_need_received(
        &self,
        params: Parameters<MarkNeedReceivedInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "mark_need_received");
        let (vehicle_id, need_id, change) = domain_input!(p.into_domain());
        domain_result(need::set_arrival(&*self.db, vehicle_id, need_id, change).await)
    }

    #[tool(
        name = "return_part",
        description = "Record that an ordered or received part is wrong and going back. In one \
                       write it marks the part `returned` with the reason and today's date (kept \
                       in history, and left out of parts spending), unlinks it from the need, and \
                       adds a to-do \"Return <part> to <seller>\" on the job's appointment, or on \
                       the vehicle when the job has none or its appointment is closed or \
                       cancelled. The need goes back to `to_order`, or to `undecided` with the \
                       chosen option rejected for the same reason when `option_was_wrong` is \
                       true, so set it when the option itself was the mistake (the wrong size or \
                       fitment) and leave it false for a damaged or wrongly shipped part. The \
                       reason the owner gave for choosing a rejected option stays on it as \
                       `chosen_reason` until the option is chosen again. To undo a return made by \
                       mistake, three calls are needed: `correct_part` with status `purchased`, \
                       `link_part_to_need` to link the part again, and `delete_todo` for the \
                       \"Return ...\" to-do. When `option_was_wrong` was true, also clear the \
                       rejection with `update_need_option` and choose the option again with \
                       `update_need`, sending its `chosen_reason` as `decision_reason` to keep \
                       the owner's reason; the decision date becomes today."
    )]
    async fn return_part(
        &self,
        params: Parameters<ReturnPartInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "return_part");
        let (vehicle_id, need_id, input) = p.into_domain();
        domain_result(need::return_part(&*self.db, vehicle_id, need_id, input).await)
    }

    #[tool(
        name = "add_todo",
        description = "Add a plain to-do (\"Return the HP Plus pads\", \"Ask KW to confirm the \
                       differential\"), optionally on an appointment. Tick it off with \
                       `update_todo`; it appears in `get_checklist` under `todos`. A closed or \
                       cancelled appointment takes no new to-dos and the call is an error. For a \
                       closed one, ask the owner whether to reopen it (`update_appointment` with \
                       status `planning`) and then add the to-do; for a cancelled one, add the \
                       to-do with no appointment."
    )]
    async fn add_todo(&self, params: Parameters<AddTodoInput>) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "add_todo");
        let (vehicle_id, input) = p.into_domain();
        domain_result(todo::add(&*self.db, vehicle_id, input).await)
    }

    #[tool(
        name = "update_todo",
        description = "Tick a to-do off with `done: true` (stamped with today's date) or un-tick \
                       it with `done: false`, and change its title, notes or appointment. Send \
                       only the fields to change; null clears notes or the appointment. Find \
                       to-do ids in `get_checklist`. Moving a to-do onto a closed or cancelled \
                       appointment is an error; handle it as for `add_todo`. Un-ticking a to-do \
                       on a closed appointment reopens the appointment (named in \
                       `reopened_appointment_id`), and un-ticking one on a cancelled appointment \
                       takes it off (named in `left_appointment_id`); tell the owner either way."
    )]
    async fn update_todo(
        &self,
        params: Parameters<UpdateTodoInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "update_todo");
        let (vehicle_id, todo_id, done, input) = p.into_domain();
        domain_result(todo::update_with_done(&*self.db, vehicle_id, todo_id, input, done).await)
    }

    #[tool(
        name = "delete_todo",
        description = "Delete a to-do added by mistake. Tick off one that is done with \
                       `update_todo` instead, which keeps it in the checklist's history. The \
                       reply's `undo_id` puts it back with `undo_delete` for 30 days."
    )]
    async fn delete_todo(
        &self,
        params: Parameters<DeleteTodoInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "delete_todo");
        deleted_with_undo(
            "to-do",
            p.todo_id,
            todo::delete(&*self.db, p.vehicle_id, p.todo_id)
                .await
                .map(|deleted| deleted.undo_id),
        )
    }
}
