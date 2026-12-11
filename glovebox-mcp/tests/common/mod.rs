//! Shared harness for the integration tests: an in-process MCP client wired
//! to a [`GloveboxMcp`] over an in-memory duplex stream, backed by a fresh
//! in-memory database.

#![allow(dead_code)]

use glovebox_mcp::GloveboxMcp;
use glovebox_shared::{
    inputs::{schedule::NewScheduleItem, service_record::NewServiceRecord, vehicle::NewVehicle},
    test_support::test_db,
};
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, ReadResourceRequestParams},
    service::RunningService,
};
use sea_orm::DatabaseConnection;
use serde_json::Value;

pub struct TestClient {
    pub db: DatabaseConnection,
    client: RunningService<RoleClient, ()>,
}

/// Starts a server over a fresh in-memory database and returns a client that
/// has completed the MCP handshake with it.
pub async fn connect() -> TestClient {
    let db = test_db().await;
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let server_db = db.clone();
    tokio::spawn(async move {
        let server = GloveboxMcp::new(server_db)
            .serve(server_io)
            .await
            .expect("server handshake");
        server.waiting().await.expect("server task");
    });
    let client = ().serve(client_io).await.expect("client handshake");
    TestClient { db, client }
}

/// The first text block of a tool result, as the tool wrote it.
fn text_block(result: &Value) -> &str {
    result["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("tool result must carry a text block; got: {result}"))
}

/// A text block parsed as JSON when it is JSON and kept as a plain string
/// otherwise.
fn parsed(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned()))
}

impl TestClient {
    async fn raw_call(&self, tool: &str, args: Value) -> Result<Value, String> {
        let Value::Object(arguments) = args else {
            panic!("tool arguments must be a JSON object; got: {args}");
        };
        let params = CallToolRequestParams::new(tool.to_owned()).with_arguments(arguments);
        match self.client.call_tool(params).await {
            Ok(result) => Ok(serde_json::to_value(result).expect("serialize tool result")),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Calls a tool and returns its payload. Panics on any error.
    pub async fn call(&self, tool: &str, args: Value) -> Value {
        parsed(&self.call_text(tool, args).await)
    }

    /// Calls a tool and returns its first text block as the tool wrote it.
    /// Panics on any error.
    pub async fn call_text(&self, tool: &str, args: Value) -> String {
        match self.raw_call(tool, args).await {
            Ok(result) if result["isError"] != true => text_block(&result).to_owned(),
            Ok(result) => panic!("{tool} returned a tool error: {result}"),
            Err(e) => panic!("{tool} failed at the protocol level: {e}"),
        }
    }

    /// [`TestClient::call`] with `detail` set to `full`, for a service write
    /// whose test reads the whole service from the reply.
    pub async fn call_full(&self, tool: &str, mut args: Value) -> Value {
        args["detail"] = Value::String("full".into());
        self.call(tool, args).await
    }

    /// Calls a tool that must fail and returns the error text. Panics if the
    /// call succeeds.
    pub async fn call_err(&self, tool: &str, args: Value) -> String {
        match self.raw_call(tool, args).await {
            Ok(result) if result["isError"] == true => match parsed(text_block(&result)) {
                Value::String(s) => s,
                other => other.to_string(),
            },
            Ok(result) => panic!("{tool} was expected to fail; got: {result}"),
            Err(e) => e,
        }
    }

    pub async fn tools(&self) -> Vec<Value> {
        let tools = self.client.list_all_tools().await.expect("list tools");
        tools
            .iter()
            .map(|t| serde_json::to_value(t).expect("serialize tool"))
            .collect()
    }

    pub async fn tool_names(&self) -> Vec<String> {
        self.tools()
            .await
            .iter()
            .map(|t| t["name"].as_str().expect("tool name").to_owned())
            .collect()
    }

    pub async fn list_resources(&self) -> Vec<Value> {
        let resources = self
            .client
            .list_all_resources()
            .await
            .expect("list resources");
        resources
            .iter()
            .map(|r| serde_json::to_value(r).expect("serialize resource"))
            .collect()
    }

    /// Reads a resource and returns the text of its first content block.
    /// Panics on any error.
    pub async fn read_resource(&self, uri: &str) -> String {
        let result = self
            .client
            .read_resource(ReadResourceRequestParams::new(uri))
            .await
            .unwrap_or_else(|e| panic!("reading {uri} failed: {e}"));
        let value = serde_json::to_value(result).expect("serialize resource result");
        value["contents"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("resource must carry text; got: {value}"))
            .to_owned()
    }

    /// Reads a resource that must fail and returns the error text.
    pub async fn read_resource_err(&self, uri: &str) -> String {
        match self
            .client
            .read_resource(ReadResourceRequestParams::new(uri))
            .await
        {
            Ok(_) => panic!("reading {uri} was expected to fail"),
            Err(e) => e.to_string(),
        }
    }
}

pub fn new_vehicle(name: &str) -> NewVehicle {
    NewVehicle {
        name: name.into(),
        model_template_id: None,
        year: Some(2019),
        make: Some("Volkswagen".into()),
        model: Some("Golf R".into()),
        trim_level: None,
        body_style: None,
        engine: None,
        transmission: None,
        drivetrain: None,
        vin: None,
        license_plate: None,
        color: None,
        purchase_date: None,
        purchase_price_cents: None,
        purchase_mileage: None,
        notes: None,
    }
}

pub fn minimal_service(date: &(impl ToString + ?Sized), description: &str) -> NewServiceRecord {
    NewServiceRecord {
        service_date: glovebox_shared::test_support::date(&date.to_string()),
        mileage: None,
        description: Some(description.into()),
        parts_cost_cents: None,
        labor_cost_cents: None,
        total_cost_cents: Some(15_000),
        owner_paid_cents: None,
        document_kind: None,
        estimated_total_cents: None,
        shop: None,
        notes: None,
        paid_by: None,
        payer_note: None,
        schedule_item_ids: None,
        part_ids: None,
        fitted_parts_basis: None,
        line_items: None,
        invoice_ref: None,
        end_date: None,
        performed_by: None,
        work_item_ids: None,
        resolved_incident_ids: None,
        noticed_incident_ids: None,
        recall_finding_ids: None,
        parts: None,
        appointment_id: None,
        wear_readings: None,
    }
}

pub fn schedule_item_every_12_months(vehicle_id: i32, name: &str) -> NewScheduleItem {
    NewScheduleItem {
        platform_id: None,
        model_template_id: None,
        vehicle_id: Some(vehicle_id),
        overrides_item_id: None,
        name: name.into(),
        description: None,
        interval_miles: None,
        interval_months: Some(12),
        warning_miles: None,
        warning_days: None,
        enabled: None,
        source: None,
        notes: None,
        is_factory_recommended: None,
        labor_categories: None,
        est_cost_cents: None,
        next_due_on: None,
        is_renewal: false,
        reason: None,
    }
}

/// The reminder for the schedule item called `name` in a `whats_coming`
/// payload. Panics when there is none.
pub fn reminder<'a>(coming: &'a Value, name: &str) -> &'a Value {
    coming["reminders"]
        .as_array()
        .expect("reminders array")
        .iter()
        .find(|r| r["schedule_item"]["name"] == name)
        .unwrap_or_else(|| panic!("no reminder named {name}; got: {coming}"))
}

/// Status of one named reminder out of a `whats_coming` call.
pub async fn reminder_status(client: &TestClient, vehicle_id: i32, name: &str) -> String {
    let payload = client
        .call(
            "whats_coming",
            serde_json::json!({ "vehicle_id": vehicle_id }),
        )
        .await;
    reminder(&payload, name)["status"]
        .as_str()
        .expect("status string")
        .to_string()
}

/// Calls `tool` with `args` and asserts the call fails as a tool error that
/// names `field` as unknown.
pub async fn assert_unknown_field_rejected(
    client: &TestClient,
    tool: &str,
    args: Value,
    field: &str,
) {
    let err = client.call_err(tool, args).await;
    assert!(
        err.contains("unknown field") && err.contains(&format!("`{field}`")),
        "{tool} must reject the unknown field {field}; got: {err}"
    );
}

/// Stores a recall with the given NHTSA campaign number the way a recall
/// check does, and returns its finding id.
pub async fn seed_recall(db: &DatabaseConnection, vehicle_id: i32, campaign: &str) -> i32 {
    glovebox_shared::test_support::seed_recall(db, vehicle_id, campaign, "Suction Jet Pump").await
}

/// [`seed_recall`] for a recall NHTSA listed under the model line `line`.
pub async fn seed_recall_under(
    db: &DatabaseConnection,
    vehicle_id: i32,
    campaign: &str,
    line: &str,
) -> i32 {
    glovebox_shared::test_support::seed_recall_under(
        db,
        vehicle_id,
        campaign,
        "Suction Jet Pump",
        Some(line),
    )
    .await
}

/// Today's date on the server's clock as a tool argument takes it, for an
/// incident noticed in the conversation.
pub fn today_text() -> String {
    glovebox_shared::services::today().to_string()
}

/// The `id` of a tool's payload. Panics when it carries none.
pub fn id(value: &Value) -> i64 {
    value["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("payload must carry an id; got: {value}"))
}

/// Adds a vehicle named `name` through `add_vehicle` and returns its id.
pub async fn add_vehicle(t: &TestClient, name: &str) -> i64 {
    id(&t
        .call("add_vehicle", serde_json::json!({ "name": name }))
        .await)
}
