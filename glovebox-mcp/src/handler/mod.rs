//! MCP tool + resource handlers. Every tool body is arg-struct →
//! `glovebox_shared::services::*` call → serialize; the single
//! [`domain_error`] helper maps `DomainError` onto the MCP error model.
//! Anything smarter than that belongs in `glovebox-shared`.
//!
//! Each area module defines its tools in its own `#[tool_router]` block;
//! [`GloveboxMcp::tool_router`] adds those routers together.

use std::sync::Arc;

use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    handler::server::{common::FromContextPart, router::tool::ToolRouter, tool::ToolCallContext},
    model::{
        CallToolResult, ContentBlock, Implementation, ListResourcesResult, PaginatedRequestParams,
        ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
        ResourceContents, ResourcesCapability, ServerCapabilities, ServerConfig, ToolsCapability,
    },
    service::RequestContext,
    tool_handler,
};
use schemars::JsonSchema;
use sea_orm::DatabaseConnection;
use serde::{Serialize, de::DeserializeOwned};

use glovebox_shared::{
    error::{DomainError, DomainResult},
    services::{activity, vehicle},
};

use crate::schemas::VehicleBrief;

/// Unwraps a tool's [`Parameters`], returning the tool-level error
/// result from the enclosing tool when the arguments did not deserialize.
macro_rules! tool_input {
    ($params:expr, $name:literal) => {
        match $params.into_tool_input($name) {
            Ok(v) => v,
            Err(e) => return Ok(e),
        }
    };
}

/// Unwraps a `DomainResult` built from a tool's arguments, returning the
/// refusal from the enclosing tool the way [`domain_error`] reports it.
macro_rules! domain_input {
    ($result:expr) => {
        match $result {
            Ok(v) => v,
            Err(e) => return super::domain_error(e),
        }
    };
}

mod checklist;
mod incidents;
mod orders;
mod parts;
mod planning;
mod reads;
mod recalls;
mod schedule;
mod services;
mod shops;
mod undo;
mod vehicles;
mod wear;

pub const VEHICLES_URI: &str = "glovebox://vehicles";

#[derive(Clone)]
pub struct GloveboxMcp {
    db: Arc<DatabaseConnection>,
}

impl GloveboxMcp {
    #[must_use]
    pub fn new(db: DatabaseConnection) -> Self {
        Self { db: Arc::new(db) }
    }

    /// Every tool the server offers, combined from the per-area routers.
    fn tool_router() -> ToolRouter<Self> {
        Self::vehicles_router()
            + Self::services_router()
            + Self::parts_router()
            + Self::orders_router()
            + Self::incidents_router()
            + Self::planning_router()
            + Self::checklist_router()
            + Self::schedule_router()
            + Self::recalls_router()
            + Self::shops_router()
            + Self::reads_router()
            + Self::wear_router()
            + Self::undo_router()
    }
}

// The `#[tool_handler]` expansion generates async trait methods that contain no `.await`.
#[allow(clippy::unused_async_trait_impl)]
#[tool_handler]
impl ServerHandler for GloveboxMcp {
    fn get_info(&self) -> ServerConfig {
        let mut capabilities = ServerCapabilities::default();
        capabilities.tools = Some(ToolsCapability::default());
        capabilities.resources = Some(ResourcesCapability::default());
        ServerConfig::new(capabilities)
            .with_server_info(Implementation::new(
                "glovebox-mcp",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                "glovebox MCP: car maintenance tracking, driven entirely through these tools. \
                 Start with `list_vehicles` for ids (`add_vehicle` for a new car, \
                 `list_model_templates` to give it an inherited schedule). Before the first task \
                 of a kind in a conversation, call `guide` with its `topic` and follow the steps \
                 it returns. Four loops cover almost everything. (1) FILE AN INVOICE: \
                 `record_service` once per invoice, with `invoice_ref`, `line_items` (each with a \
                 `work_kind`), `parts`, the brake and tire `wear_readings`, and the ids of \
                 anything the work closes: `schedule_item_ids` from `whats_coming`, \
                 `work_item_ids` from `list_planned_work`, `resolved_incident_ids`, \
                 `recall_finding_ids` from the `recalls` in `whats_coming`. Filing the same \
                 `invoice_ref` again returns the existing record; fix a record with \
                 `correct_service`, remove one with `delete_service` (when it recorded work as \
                 done, ask the owner whether that work did not happen or was done another way). \
                 (2) CAPTURE AN ADVISORY: when a shop flags something it did not fix, \
                 `log_incident` with category `shop_observation` and `noticed_during_service_id`, \
                 then `plan_work` the fix with `revisit_by_date` or `revisit_by_miles`; progress \
                 it with `update_incident`, `add_incident_followup` and `update_planned_work`. \
                 (3) ANSWER \"WHAT'S COMING?\": call `whats_coming` before recommending any work; \
                 it covers the schedule, brake and tire wear, planned work, open recalls, \
                 unresolved incidents, the 12-month forecast and the warranties. Tune the \
                 schedule with `list_schedule`, `update_schedule_item` (any item, inherited ones \
                 included; history carries over), `add_schedule_item` for a job the schedule \
                 lacks, and `dismiss_schedule_item` / `restore_schedule_item`. (4) PLAN A JOB: \
                 `plan_appointment` for a shop trip, `plan_work` with its `appointment_id` for \
                 each job, `add_need` for each thing a job needs, `add_need_option` for every \
                 option researched with its fitment verdict and evidence, and `get_checklist` to \
                 read what is left. Ask the owner for the supplier and the choice, then record \
                 their answer and reason with `update_need`; never decide for them. Then \
                 `mark_need_ordered` (or `link_part_to_need` for a part already recorded), \
                 `mark_need_received`, and `return_part` for a wrong part; `add_todo` and \
                 `update_todo` for plain to-dos; `past_decisions` for what was chosen before. \
                 When the invoice arrives, pass `appointment_id` to `record_service` and ask \
                 about every entry in its `unfitted_needs`. After a `record_service` that wrote a \
                 record, name each incident it resolved and ask whether the work fixed any in \
                 `open_incidents`. Also: `log_mileage` whenever the user mentions an odometer \
                 reading (`list_mileage` / `delete_mileage` fix a typo, `delete_vehicle` undoes a \
                 mistaken `add_vehicle`), `record_part` and `list_parts` / `correct_part` / \
                 `delete_part` for parts, `record_order` for a purchase that held parts for more \
                 than one car or for a car not yet chosen (read with `list_orders` and \
                 `get_order`, fixed with `update_order` and the order line tools), `save_note` \
                 for facts worth keeping, `file_research_finding` for research worth keeping \
                 (read back with `list_research_findings`, which shows what was done about each; \
                 `update_research_finding` and `delete_research_finding` fix one; never a recall, \
                 which comes only from `check_recalls`), `search_records` and `cost_summary` to \
                 look things up, `check_recalls` (once per conversation; a failed lookup still \
                 lists the known recalls) and `set_recall_status` for recalls, and `list_shops`, \
                 `add_shop`, `get_shop` (a shop's history), `update_shop`, `merge_shops` (after \
                 the owner confirms two entries are one shop) and `delete_shop` for the shop \
                 directory. Services, parts, incidents, wear readings and planned work can each \
                 be listed, corrected and deleted; a correct or update tool leaves absent fields \
                 alone and clears a field sent as null, and an argument a tool does not define is \
                 an error. All money is integer cents; all dates are YYYY-MM-DD, and a malformed \
                 date is an error naming the field.",
            )
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        fn json_resource(uri: String, name: String, description: String) -> Resource {
            Resource::new(uri, name)
                .with_description(description)
                .with_mime_type("application/json")
        }

        let vehicles = vehicle::list(&*self.db, true)
            .await
            .map_err(resource_error)?;

        let mut resources: Vec<Resource> = vec![json_resource(
            VEHICLES_URI.to_string(),
            "vehicles".to_string(),
            "Every vehicle, archived ones included (id, name, year, make, model, archived)."
                .to_string(),
        )];
        for v in &vehicles {
            resources.push(json_resource(
                format!("{VEHICLES_URI}/{}", v.id),
                v.name.clone(),
                format!("Full vehicle record for {}.", v.name),
            ));
            resources.push(json_resource(
                format!("{VEHICLES_URI}/{}/activity", v.id),
                format!("{} — recent activity", v.name),
                format!(
                    "Recent services, incidents, and odometer readings for {}, newest first.",
                    v.name
                ),
            ));
        }
        Ok(ListResourcesResult::with_all_items(resources))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let uri = request.uri.as_str();
        let Some(parsed) = parse_resource_uri(uri) else {
            return Err(McpError::invalid_params(
                format!(
                    "unknown resource uri: {uri}. Known forms: {VEHICLES_URI}, \
                     {VEHICLES_URI}/{{id}}, {VEHICLES_URI}/{{id}}/activity. Call resources/list \
                     to enumerate them."
                ),
                None,
            ));
        };

        let json = match parsed {
            ResourceRef::Vehicles => {
                let vehicles = vehicle::list(&*self.db, true)
                    .await
                    .map_err(resource_error)?;
                let briefs: Vec<VehicleBrief> = vehicles.iter().map(VehicleBrief::from).collect();
                resource_json(&briefs)?
            }
            ResourceRef::Vehicle(id) => {
                let v = vehicle::get_on(&*self.db, id, glovebox_shared::services::today())
                    .await
                    .map_err(resource_error)?;
                resource_json(&v)?
            }
            ResourceRef::Activity(id) => {
                let feed = activity::recent(&*self.db, id, activity::DEFAULT_LIMIT)
                    .await
                    .map_err(resource_error)?;
                resource_json(&feed)?
            }
        };
        Ok(ReadResourceResult::new(vec![
            ResourceContents::text(json, &request.uri).with_mime_type("application/json"),
        ])
        .into())
    }
}

// ─── Resource URI parsing ───────────────────────────────────────

enum ResourceRef {
    Vehicles,
    Vehicle(i32),
    Activity(i32),
}

/// Parse a `glovebox://vehicles[/…]` URI. `None` means the shape is unknown
/// (the caller reports the known forms); existence checks happen later.
fn parse_resource_uri(uri: &str) -> Option<ResourceRef> {
    let rest = uri.strip_prefix(VEHICLES_URI)?;
    if rest.is_empty() {
        return Some(ResourceRef::Vehicles);
    }
    let mut parts = rest.strip_prefix('/')?.split('/');
    let vehicle_id: i32 = parts.next()?.parse().ok()?;
    match (parts.next(), parts.next(), parts.next()) {
        (None, ..) => Some(ResourceRef::Vehicle(vehicle_id)),
        (Some("activity"), None, _) => Some(ResourceRef::Activity(vehicle_id)),
        _ => None,
    }
}

// ─── Error mapping & result helpers ─────────────────────────────

/// THE `DomainError` → MCP mapping for tools; every tool routes its service
/// errors through here (no per-tool matching). LLM-recoverable failures
/// (`NotFound`, `Invalid`, `BadRequest`) become tool-level error results so
/// the actionable message reaches the model; `Db`/`Internal` become opaque
/// JSON-RPC internal errors with the detail kept server-side in tracing.
fn domain_error(err: DomainError) -> Result<CallToolResult, McpError> {
    match err {
        DomainError::NotFound(_) | DomainError::Invalid { .. } | DomainError::BadRequest(_) => {
            Ok(tool_user_error(err.to_string()))
        }
        DomainError::Db(e) => Err(db_error(&e)),
        DomainError::Internal(detail) => Err(internal_error(&detail)),
    }
}

/// Serialize a service result or route its error through [`domain_error`].
fn domain_result<T: Serialize>(result: DomainResult<T>) -> Result<CallToolResult, McpError> {
    match result {
        Ok(v) => tool_json_result(&v),
        Err(e) => domain_error(e),
    }
}

/// [`domain_error`]'s counterpart for the resource handlers, where there is
/// no tool-level error channel: `NotFound` maps to the MCP
/// `resource_not_found` error, other client-correctable failures to
/// `invalid_params`, and `Db`/`Internal` stay opaque.
fn resource_error(err: DomainError) -> McpError {
    match err {
        DomainError::NotFound(msg) => McpError::resource_not_found(msg, None),
        DomainError::Invalid { .. } | DomainError::BadRequest(_) => {
            McpError::invalid_params(err.to_string(), None)
        }
        DomainError::Db(e) => db_error(&e),
        DomainError::Internal(detail) => internal_error(&detail),
    }
}

fn tool_json_result<T: Serialize>(value: &T) -> Result<CallToolResult, McpError> {
    let json = serde_json::to_string_pretty(value).map_err(|err| {
        tracing::error!(?err, "MCP tool: failed to serialize result");
        McpError::internal_error("failed to serialize result", None)
    })?;
    Ok(CallToolResult::success(vec![ContentBlock::text(json)]))
}

/// Serializes the result of a delete as `{"deleted": "<kind>", "id": <id>}`,
/// or routes the service error through [`domain_error`].
fn deleted_result(
    kind: &str,
    id: i32,
    result: DomainResult<()>,
) -> Result<CallToolResult, McpError> {
    domain_result(result.map(|()| serde_json::json!({ "deleted": kind, "id": id })))
}

// The reply of a delete `undo_delete` can put back: `result` holds its undo id.
fn deleted_with_undo(
    kind: &str,
    id: i32,
    result: DomainResult<i32>,
) -> Result<CallToolResult, McpError> {
    domain_result(
        result.map(|undo_id| serde_json::json!({ "deleted": kind, "id": id, "undo_id": undo_id })),
    )
}

fn resource_json<T: Serialize>(value: &T) -> Result<String, McpError> {
    serde_json::to_string_pretty(value).map_err(|err| {
        tracing::error!(?err, "MCP resource: failed to serialize");
        McpError::internal_error("failed to serialize resource", None)
    })
}

// `db_error` / `internal_error` return a fixed wire message: SeaORM's `DbErr`
// Display embeds SQLite detail (column/constraint names, sometimes values)
// and `Internal` carries formatted internal state. The verbose detail goes
// to tracing (operator side); the JSON-RPC client sees the opaque label.
fn db_error(err: &sea_orm::DbErr) -> McpError {
    tracing::error!(?err, "MCP tool: database error");
    McpError::internal_error("database error", None)
}

fn internal_error(detail: &str) -> McpError {
    tracing::error!(%detail, "MCP tool: internal error");
    McpError::internal_error("internal server error", None)
}

/// Build a tool-level error result so the actionable message reaches the
/// LLM (protocol-level `Err(McpError)` is rendered by most clients as a
/// generic "tool failed" with the message dropped).
fn tool_user_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

/// A tool's arguments, deserialized into `T`. A failure to deserialize is kept
/// and surfaces from [`Parameters::into_tool_input`] as a tool-level error that
/// names the tool, rather than as a bare JSON-RPC `-32602`.
///
/// The `#[tool]` macro recognizes this wrapper by its name and advertises the
/// schema of `T`, with every nested type written out in place, so a tool needs
/// no `input_schema` attribute.
pub(crate) struct Parameters<T>(Result<T, String>);

impl<T> Parameters<T> {
    /// Unwrap into the deserialized value or a tool-level error naming the
    /// tool. Handlers call it through `tool_input!`.
    pub(crate) fn into_tool_input(self, tool_name: &'static str) -> Result<T, CallToolResult> {
        self.0.map_err(|e| {
            tool_user_error(format!("{tool_name}: {e}. Check the tool's input schema."))
        })
    }
}

impl<T: JsonSchema> JsonSchema for Parameters<T> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        T::schema_name()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        // Claude Desktop hides the fields behind a `$ref` from the model and sends such an
        // object parameter as a JSON string, so subschemas are inlined instead of collected
        // under `$defs`. The settings are the caller's, so the draft stays whatever rmcp
        // chose. A type that refers to itself would still get a `$ref`; no input type does.
        let mut settings = generator.settings().clone();
        settings.inline_subschemas = true;
        settings.meta_schema = None;
        settings.into_generator().root_schema_for::<T>()
    }
}

impl<S, T> FromContextPart<ToolCallContext<'_, S>> for Parameters<T>
where
    T: DeserializeOwned,
{
    fn from_context_part(context: &mut ToolCallContext<S>) -> Result<Self, McpError> {
        let arguments = context.arguments.take().unwrap_or_default();
        // The path names the argument at fault, such as `line_items[0].paid_by`, which
        // serde's own message for a value outside an enum leaves out.
        let parsed = serde_path_to_error::deserialize(serde_json::Value::Object(arguments))
            .map_err(|e| e.to_string());
        Ok(Self(parsed))
    }
}

#[cfg(test)]
mod tests {
    use super::{ResourceRef, parse_resource_uri};

    #[test]
    fn parses_all_known_uri_shapes() {
        assert!(matches!(
            parse_resource_uri("glovebox://vehicles"),
            Some(ResourceRef::Vehicles)
        ));
        assert!(matches!(
            parse_resource_uri("glovebox://vehicles/7"),
            Some(ResourceRef::Vehicle(7))
        ));
        assert!(matches!(
            parse_resource_uri("glovebox://vehicles/7/activity"),
            Some(ResourceRef::Activity(7))
        ));
    }

    #[test]
    fn rejects_unknown_shapes() {
        for uri in [
            "glovebox://garage",
            "glovebox://vehicles/",
            "glovebox://vehicles/abc",
            "glovebox://vehicles/7/services",
            "glovebox://vehicles/7/activity/extra",
            "fewd://vehicles",
        ] {
            assert!(parse_resource_uri(uri).is_none(), "must reject {uri}");
        }
    }
}
