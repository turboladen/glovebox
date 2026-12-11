//! Tools for orders: one purchase from a seller, with lines that may wait on
//! no car.

use rmcp::{ErrorData as McpError, model::CallToolResult, tool, tool_router};

use super::{GloveboxMcp, Parameters, deleted_result, domain_result};
use glovebox_shared::services::order;

use crate::schemas::{
    AddOrderLineInput, ListOrdersInput, OrderIdInput, OrderLineIdInput, RecordOrderInput,
    UpdateOrderInput, UpdateOrderLineInput,
};

#[tool_router(router = orders_router, vis = "pub(super)")]
impl GloveboxMcp {
    #[tool(
        name = "record_order",
        description = "Record one purchase as an order: the seller, its number, the day, the \
                       subtotal, tax, shipping and total, and its `lines` (name, part number, \
                       quantity, unit price). Record an order when one purchase held parts for \
                       more than one car, when a part was bought before its car is chosen, or \
                       when its totals are worth keeping; otherwise `record_part` alone is \
                       enough. Give a line `part_id` when its part is recorded (the line takes \
                       that part's car, and a part with no `order_ref` takes the order's number), \
                       `vehicle_id` when only its car is known, and neither while the owner has \
                       not chosen a car. The order and its lines are written in one transaction, \
                       so one bad id writes nothing. A seller and number already recorded return \
                       that order with `already_recorded: true` and write nothing. No cost \
                       summary counts an order, its tax or its shipping: a part's own \
                       `cost_cents` is the spend."
    )]
    async fn record_order(
        &self,
        params: Parameters<RecordOrderInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "record_order");
        let input = domain_input!(p.into_domain());
        domain_result(order::record(&*self.db, input).await)
    }

    #[tool(
        name = "list_orders",
        description = "Orders newest first, one short row each: `id`, `seller`, `order_number`, \
                       `ordered_on`, `total_cents`, and the counts `line_count`, \
                       `waiting_line_count` (lines on no car) and `linked_line_count` (lines \
                       linked to a part). `vehicle_id` keeps the orders with a line on that car, \
                       and `waiting: true` the orders with a line on no car. Read one with \
                       `get_order`."
    )]
    async fn list_orders(
        &self,
        params: Parameters<ListOrdersInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "list_orders");
        domain_result(order::list(&*self.db, p.into_domain()).await)
    }

    #[tool(
        name = "get_order",
        description = "One order with its `lines`, each with its id, name, part number, quantity, \
                       unit price, `line_total_cents`, `vehicle_id` with `vehicle_name` (null \
                       while it waits on no car) and `part_id`. `lines_total_cents` sums the \
                       priced lines, and `note` says so when the order's subtotal differs from \
                       it. A line's `note` says so when its part records an `order_ref` other \
                       than the order's number."
    )]
    async fn get_order(
        &self,
        params: Parameters<OrderIdInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "get_order");
        domain_result(order::get(&*self.db, p.order_id).await)
    }

    #[tool(
        name = "update_order",
        description = "Change an order's seller, number, day, subtotal, tax, shipping, total or \
                       notes. Absent fields are left alone and a field sent as null is cleared. A \
                       new number goes into the `order_ref` of each linked part that has none, \
                       and a part with its own reference keeps it. A seller and number another \
                       order holds are refused. The reply is the order as `get_order` reads it."
    )]
    async fn update_order(
        &self,
        params: Parameters<UpdateOrderInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "update_order");
        let (id, input) = domain_input!(p.into_domain());
        domain_result(order::update(&*self.db, id, input).await)
    }

    #[tool(
        name = "add_order_line",
        description = "Add one line to an order, as `record_order` writes each of its lines. The \
                       reply is the order as `get_order` reads it."
    )]
    async fn add_order_line(
        &self,
        params: Parameters<AddOrderLineInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "add_order_line");
        let (order_id, input) = p.into_domain();
        domain_result(order::add_line(&*self.db, order_id, input).await)
    }

    #[tool(
        name = "update_order_line",
        description = "Correct an order line, put it on a car (`vehicle_id`) or back on no car \
                       (`vehicle_id: null`), or link its part (`part_id`) or unlink it (`part_id: \
                       null`, which leaves the line on its car). Linking a part puts the line on \
                       that part's car and gives a part with no `order_ref` the order's number; a \
                       part that already has one keeps it, and the line's `note` says so when it \
                       differs. A `vehicle_id` beside a part of another car, and a part another \
                       line holds, are refused. A linked line stays on its part's car until the \
                       part is unlinked. The reply is the order as `get_order` reads it."
    )]
    async fn update_order_line(
        &self,
        params: Parameters<UpdateOrderLineInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "update_order_line");
        let (order_id, line_id, input) = p.into_domain();
        domain_result(order::update_line(&*self.db, order_id, line_id, input).await)
    }

    #[tool(
        name = "delete_order_line",
        description = "Delete one line of an order, such as one recorded twice. Its part stays as \
                       it is. It cannot be undone."
    )]
    async fn delete_order_line(
        &self,
        params: Parameters<OrderLineIdInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "delete_order_line");
        deleted_result(
            "order_line",
            p.order_line_id,
            order::delete_line(&*self.db, p.order_id, p.order_line_id).await,
        )
    }

    #[tool(
        name = "delete_order",
        description = "Delete an order with its lines. Every part stays, with its `order_ref`, \
                       and the reply's `unlinked_parts` names the parts its lines were linked to. \
                       It cannot be undone."
    )]
    async fn delete_order(
        &self,
        params: Parameters<OrderIdInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "delete_order");
        domain_result(order::delete(&*self.db, p.order_id).await.map(|unlinked| {
            serde_json::json!({ "deleted": "order", "id": p.order_id, "unlinked_parts": unlinked })
        }))
    }
}
