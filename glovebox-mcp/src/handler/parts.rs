//! Tools for the parts area.

use rmcp::{ErrorData as McpError, model::CallToolResult, tool, tool_router};

use super::{GloveboxMcp, Parameters, deleted_result, domain_result};
use glovebox_shared::{
    inputs::part::PartFilter,
    services::{
        part::{self},
        today,
    },
};

use crate::schemas::{CorrectPartInput, DeletePartInput, ListPartsInput, RecordPartInput};

#[tool_router(router = parts_router, vis = "pub(super)")]
impl GloveboxMcp {
    #[tool(
        name = "record_part",
        description = "Record a part you bought or installed for this vehicle — purchase info, \
                       cost (integer cents), who supplied it (`supplied_by`: `self` or `shop`), \
                       where it goes (location), and an optional link to the installing service. \
                       For parts listed on an invoice, pass them in `parts` on `record_service` \
                       instead; use this tool for a part bought ahead of the install, and give \
                       the seller's order number as `order_ref`. To attach it to a need without \
                       entering it twice, call `link_part_to_need`; for a need's own purchase, \
                       `mark_need_ordered` creates the part. Status is `purchased`, `installed` \
                       or `replaced`; a return is made with `return_part`. For a kit, list each \
                       item inside it in `contents` with the number on its own packaging, because \
                       the work sheet prints those for the owner to check against what they \
                       gather. A part recorded as `installed` or `replaced` may say how the owner \
                       knows it is on the car: `install_basis` is `invoice_lists_part`, \
                       `invoice_mentions_customer_parts` or `owner_verified` (with \
                       `install_verified_on`, the day the owner looked, when known). Leave it out \
                       when nobody has said; never pick one for the owner. If the reply has \
                       `same_order_parts`, it lists parts already recorded from the same order, \
                       on this car or another; it is not an error, so ask Steve whether the new \
                       part is one of them."
    )]
    async fn record_part(
        &self,
        params: Parameters<RecordPartInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "record_part");
        let (vehicle_id, input) = domain_input!(p.into_domain());
        domain_result(part::record(&*self.db, vehicle_id, input).await)
    }

    #[tool(
        name = "list_parts",
        description = "The vehicle's parts, the most recently recorded first: what was bought, \
                       what is installed, and what has been replaced. Each part is a short row by \
                       default: `id`, `name`, `part_number`, `status`, `status_on` (the day that \
                       status records), `order_ref` and `warranty`, each left out when the part \
                       has no value. For the rest of a part (the installing service, the cost, \
                       the seller, the notes, a kit's `contents` and the links) pass `detail: \
                       \"full\"`. To find one part, use `search_records` with its name, number, \
                       seller or order number; to list some, filter with `status` (`purchased`, \
                       `installed`, `replaced`, `returned`), `order_ref` (the order number, \
                       ignoring capitals and surrounding spaces, tabs and line breaks) or \
                       `installed_service_id` (the parts one service installed) or \
                       `install_basis` (how the owner knows the part is on the car; the full row \
                       shows `install_basis` and `install_verified_on` when set, and the short \
                       row leaves them out). A part with a warranty expiry date or expiry \
                       odometer reading also carries `warranty`: `in_force` (true while none of \
                       its bounds has passed, because a warranty ends at whichever comes first), \
                       `date_passed` and `days_left`, `mileage_passed` and `miles_left` (each \
                       null when the part has no such bound; the mileage is compared with the \
                       vehicle's estimated mileage today, or for a sold car, an archived vehicle \
                       that records a sale, with the highest of its sale reading, its newest \
                       logged reading and its purchase mileage; `judged_at_miles` names the \
                       mileage used). `warranty` reads the bounds alone, whatever the part's \
                       status. Pass `under_warranty: true` for the parts a warranty claim could \
                       still cover, which are the purchased and installed ones whose warranty is \
                       in force. `limit` keeps that many from the top of the list, after the \
                       other filters, and must be at least 1. Use this to find the `part_id` for \
                       `correct_part` or `delete_part`."
    )]
    async fn list_parts(
        &self,
        params: Parameters<ListPartsInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "list_parts");
        let filter = PartFilter {
            status: p.status,
            under_warranty: p.under_warranty,
            installed_service_id: p.installed_service_id,
            order_ref: p.order_ref,
            install_basis: p.install_basis,
            limit: p.limit,
        };
        let detail = p.detail.unwrap_or_default();
        domain_result(part::list_detail_on(&*self.db, p.vehicle_id, filter, detail, today()).await)
    }

    #[tool(
        name = "correct_part",
        description = "Fix a part record: name, maker, part number, seller, cost, status, where \
                       it goes, install or replacement details, warranty. Send only the fields to \
                       change; null clears a field, and a field left out is untouched. Use this \
                       to mark a part `replaced` or to link it to the service that installed it. \
                       Status `returned` cannot be set here (a return is made with \
                       `return_part`); setting a returned part back to `purchased` is how a \
                       mistaken return is undone, and it clears the return details. Install \
                       details go with `installed` or `replaced` and replacement details with \
                       `replaced`, as `status` describes. `order_ref` and `received_on` correct \
                       the order number and the arrival: a day, `unknown` for a part the owner \
                       holds when nobody knows the day, or null for a part that has not arrived. \
                       For a kit, `add_contents` adds items after the ones it holds and \
                       `remove_contents` removes items by the `id` every part reply shows in \
                       `contents`; items not named stay. `install_basis` records how the owner \
                       knows an installed or replaced part is on the car (`invoice_lists_part`, \
                       `invoice_mentions_customer_parts` or `owner_verified`), and \
                       `install_verified_on` is the day the owner looked, with `owner_verified` \
                       only; `owner_verified` with no day stores no day, and null clears the \
                       basis and its day. A part that comes off the car loses its basis. To \
                       remove a part that should never have been recorded, use `delete_part`. \
                       When the call sets `order_ref` to an order other parts carry, the reply \
                       has `same_order_parts`, which lists parts already recorded from the same \
                       order, on this car or another; it is not an error, so ask Steve whether \
                       the new part is one of them."
    )]
    async fn correct_part(
        &self,
        params: Parameters<CorrectPartInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "correct_part");
        let (vehicle_id, part_id, input) = domain_input!(p.into_domain());
        domain_result(part::correct(&*self.db, vehicle_id, part_id, input).await)
    }

    #[tool(
        name = "delete_part",
        description = "Permanently delete a part record that was entered by mistake or is a \
                       duplicate. A part that was only replaced or is no longer on the car should \
                       be marked `replaced` with `correct_part`, which keeps the history. \
                       Deleting a service keeps the parts it installed (reverted to purchased), \
                       so use this tool to remove them as well."
    )]
    async fn delete_part(
        &self,
        params: Parameters<DeletePartInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "delete_part");
        deleted_result(
            "part",
            p.part_id,
            part::delete(&*self.db, p.vehicle_id, p.part_id).await,
        )
    }
}
