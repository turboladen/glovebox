//! Tools for the incidents area.

use rmcp::{ErrorData as McpError, model::CallToolResult, tool, tool_router};

use super::{GloveboxMcp, Parameters, deleted_result, deleted_with_undo, domain_result};
use glovebox_shared::{inputs::incident::IncidentFilter, services::incident};

use crate::schemas::{
    AddIncidentFollowupInput, DeleteIncidentFollowupInput, DeleteIncidentInput, ListIncidentsInput,
    LogIncidentInput, SaveNoteInput, UpdateIncidentFollowupInput, UpdateIncidentInput,
};

#[tool_router(router = incidents_router, vis = "pub(super)")]
impl GloveboxMcp {
    #[tool(
        name = "log_incident",
        description = "Log something that happened to a vehicle that isn't a completed repair: a \
                       noise, a leak, a warning light, an OBD code, damage, a collision. Before \
                       logging the first incident of a conversation, read `guide` with `topic: \
                       \"capturing_an_advisory\"`. `occurred_at` is required: a day or a date and \
                       time, a month (`2025-10`) or a year (`2025`) when that is all the owner \
                       knows, or `unknown` when nobody knows. A problem noticed in this \
                       conversation sends today's date; an old problem never does, because the \
                       date orders the incident and decides which services can have fixed it. \
                       Collisions/crashes with another party go here with category `accident`. If \
                       it's the same problem coming back, set `recurrence_of_id` to the earlier \
                       incident. Use `shop_observation` with `noticed_during_service_id` for \
                       anything a shop flagged but did not fix, then `plan_work` the fix with a \
                       revisit-by. Use `record_service` for work that was actually done (pass \
                       `resolved_incident_ids` to close incidents it fixed), and `save_note` for \
                       plain facts to remember."
    )]
    async fn log_incident(
        &self,
        params: Parameters<LogIncidentInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "log_incident");
        let (vehicle_id, input) = domain_input!(p.into_domain());
        domain_result(incident::create(&*self.db, vehicle_id, input).await)
    }

    #[tool(
        name = "save_note",
        description = "Remember something about this vehicle — a fact, a preference, a memory. \
                       Saved as a note incident, searchable later via `search_records`."
    )]
    async fn save_note(
        &self,
        params: Parameters<SaveNoteInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "save_note");
        let (vehicle_id, input) = p.into_domain();
        domain_result(incident::create(&*self.db, vehicle_id, input).await)
    }

    #[tool(
        name = "list_incidents",
        description = "The vehicle's incidents (noises, leaks, warning lights, damage, accidents, \
                       shop observations, notes), newest first (an incident dated only to the day \
                       counts as the end of that day, one dated to a month or a year as the end \
                       of that month or year, one with no date (`occurred_at: null`) after every \
                       dated one, and the later-logged of two at the same moment comes first), \
                       each with its followups and the services that noticed or fixed it. Pass \
                       `resolved: false` for what is still open and `category` for one kind. \
                       `limit` keeps that many from the top of the list, after the other filters, \
                       and must be at least 1. Use `get_incident` for one in full and this tool \
                       to find an `incident_id` for `update_incident`."
    )]
    async fn list_incidents(
        &self,
        params: Parameters<ListIncidentsInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "list_incidents");
        let filter = IncidentFilter {
            resolved: p.resolved,
            category: p.category,
            limit: p.limit,
        };
        domain_result(incident::list_filtered(&*self.db, p.vehicle_id, filter).await)
    }

    #[tool(
        name = "update_incident",
        description = "Correct or progress an incident: title, category, when it happened \
                       (`occurred_at` takes a day, a date and time, a month, a year, or \
                       `unknown`, which records that nobody knows), description, odometer, codes, \
                       notes, accident and insurance details, repair cost, deductible, payout, \
                       recurrence link, and `noticed_during_service_id` (the service during which \
                       it was noticed). Send only the fields to change; null clears a field, and \
                       a field left out is untouched. Set `resolved` to close it by hand (e.g. \
                       fixed without an invoice), which is remembered in `resolved_by_hand`, or \
                       reopen it. Undoing a service's work later leaves an incident resolved by \
                       hand resolved. `resolved_by_service_ids` REPLACES the services that fixed \
                       it: a non-empty list marks it resolved and an empty list marks it \
                       unresolved (unless `resolved` is sent too or the owner resolved it by \
                       hand). The list cannot remove a service that completed a job filed from \
                       the incident, and naming such a service changes nothing: send `resolved`, \
                       or take the job off with `correct_service`. For a fix that has paperwork, \
                       prefer `record_service` with `resolved_incident_ids`. To note a phone call \
                       or email about it, use `add_incident_followup`."
    )]
    async fn update_incident(
        &self,
        params: Parameters<UpdateIncidentInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "update_incident");
        let (vehicle_id, incident_id, input) = domain_input!(p.into_domain());
        domain_result(incident::update(&*self.db, vehicle_id, incident_id, input).await)
    }

    #[tool(
        name = "add_incident_followup",
        description = "Add a dated followup to an incident: a call with the adjuster, an email to \
                       the shop, what was learned. Give `occurred_at`, a `summary` (blank text is \
                       an error), and optionally `contact_method`, `contact_with` and `notes`, \
                       where blank text is stored as none. Use `update_incident` to change the \
                       incident's own fields, and `update_incident_followup` or \
                       `delete_incident_followup` to correct or remove a followup already added."
    )]
    async fn add_incident_followup(
        &self,
        params: Parameters<AddIncidentFollowupInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "add_incident_followup");
        let (vehicle_id, incident_id, input) = domain_input!(p.into_domain());
        domain_result(incident::create_followup(&*self.db, vehicle_id, incident_id, input).await)
    }

    #[tool(
        name = "update_incident_followup",
        description = "Correct a followup already on an incident: when it happened, the summary, \
                       `contact_method`, `contact_with` or `notes`. Send only the fields to \
                       change; null or blank text clears `contact_method`, `contact_with` or \
                       `notes`, a blank `summary` is an error, and a field left out is untouched. \
                       `followup_id` comes from the incident's `followups` in `list_incidents` or \
                       `get_incident`, and `incident_id` must be the incident that followup \
                       belongs to. Returns the followup as stored. Use `add_incident_followup` \
                       for a new contact."
    )]
    async fn update_incident_followup(
        &self,
        params: Parameters<UpdateIncidentFollowupInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "update_incident_followup");
        let (vehicle_id, incident_id, followup_id, input) = domain_input!(p.into_domain());
        domain_result(
            incident::update_followup(&*self.db, vehicle_id, incident_id, followup_id, input).await,
        )
    }

    #[tool(
        name = "delete_incident_followup",
        description = "Delete one followup that was added to an incident by mistake. The incident \
                       and its other followups stay. `followup_id` comes from the incident's \
                       `followups` in `list_incidents` or `get_incident`, and `incident_id` must \
                       be the incident that followup belongs to. To fix a detail of a followup, \
                       use `update_incident_followup`. The reply's `undo_id` puts it back with \
                       `undo_delete` for 30 days."
    )]
    async fn delete_incident_followup(
        &self,
        params: Parameters<DeleteIncidentFollowupInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "delete_incident_followup");
        deleted_with_undo(
            "incident_followup",
            p.followup_id,
            incident::delete_followup(&*self.db, p.vehicle_id, p.incident_id, p.followup_id).await,
        )
    }

    #[tool(
        name = "delete_incident",
        description = "Permanently delete an incident that was logged by mistake, with its \
                       followups and service links. Incidents that recurred from it are unlinked, \
                       and planned work pointing at it is detached. To close an incident that was \
                       really fixed, use `update_incident` with `resolved: true` or \
                       `record_service` with `resolved_incident_ids`, which keep the history."
    )]
    async fn delete_incident(
        &self,
        params: Parameters<DeleteIncidentInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "delete_incident");
        deleted_result(
            "incident",
            p.incident_id,
            incident::delete(&*self.db, p.vehicle_id, p.incident_id).await,
        )
    }
}
