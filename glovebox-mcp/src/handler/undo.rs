//! Tools that undo the delete of a to-do, an odometer reading, a wear
//! reading, an incident followup, a need option or a need.

use rmcp::{ErrorData as McpError, model::CallToolResult, tool, tool_router};

use super::{GloveboxMcp, Parameters, domain_result};
use glovebox_shared::services::undo;

use crate::schemas::{UndoDeleteInput, VehicleParams};

#[tool_router(router = undo_router, vis = "pub(super)")]
impl GloveboxMcp {
    #[tool(
        name = "list_deleted",
        description = "The vehicle's deletes that `undo_delete` can still put back, newest first: \
                       each to-do, odometer reading, wear reading, incident followup, need option \
                       and need deleted in the last 30 days, with its `undo_id`, `kind`, \
                       `record_id`, a `label` (its title, name, summary or reading) and \
                       `deleted_at`. Use it to find the `undo_id` of a delete made in an earlier \
                       conversation. No other delete can be undone."
    )]
    async fn list_deleted(
        &self,
        params: Parameters<VehicleParams>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "list_deleted");
        domain_result(undo::list(&*self.db, p.vehicle_id).await)
    }

    #[tool(
        name = "undo_delete",
        description = "Put back a to-do, odometer reading, wear reading, incident followup, need \
                       option or need that was deleted in the last 30 days, at its own id, by the \
                       `undo_id` its delete replied with (or from `list_deleted`). A need comes \
                       back with its options and its decision. A to-do goes back on its \
                       appointment only while that appointment is open, a chosen option is chosen \
                       again only while its need is still undecided, and a wear reading whose \
                       service is gone comes back with no service; the reply's `notes` say what \
                       did not come back as it was. It is refused when the job, need or incident \
                       the record belongs to is gone. Tell the owner what came back."
    )]
    async fn undo_delete(
        &self,
        params: Parameters<UndoDeleteInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "undo_delete");
        domain_result(undo::restore(&*self.db, p.vehicle_id, p.undo_id).await)
    }
}
