mod common;

use common::{connect, minimal_service, new_vehicle};
use glovebox_shared::services::{service_record as svc_svc, vehicle};
use serde_json::{Value, json};

// Every guide topic as the `guide` tool takes it. A topic's text is the file
// of the same name under `glovebox-mcp/guides/`.
const GUIDE_TOPICS: [&str; 9] = [
    "filing_an_invoice",
    "capturing_an_advisory",
    "planning_a_job",
    "whats_coming",
    "building_the_schedule",
    "fixing_mistakes",
    "looking_things_up",
    "shops",
    "importing_a_history",
];

// The instructions the owner pastes into the Claude Desktop project.
const PROJECT_PROMPT: &str = include_str!("../../docs/claude-desktop/glovebox-project-prompt.md");

// The entry of the tool called `name` in a tools list.
fn listed<'a>(tools: &'a [Value], name: &str) -> &'a Value {
    tools
        .iter()
        .find(|tool| tool["name"] == name)
        .unwrap_or_else(|| panic!("{name} must be listed"))
}

// The description of the tool called `name` in a tools list.
fn description_of<'a>(tools: &'a [Value], name: &str) -> &'a str {
    let tool = listed(tools, name);
    tool["description"]
        .as_str()
        .unwrap_or_else(|| panic!("{name} must carry a description; got: {tool}"))
}

// `text` with every run of whitespace, line breaks included, as one space, so
// a phrase is found wherever the text happens to wrap.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[tokio::test]
async fn guide_answers_every_topic_with_its_file() {
    let t = connect().await;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("guides");
    for name in GUIDE_TOPICS {
        let file = std::fs::read_to_string(dir.join(format!("{name}.md"))).unwrap();
        // The reply is the markdown itself, so a JSON string of it would not match.
        let text = t.call_text("guide", json!({ "topic": name })).await;
        assert_eq!(text, file, "guide must answer {name} with its file");
        assert!(
            text.starts_with("# ") && text.len() > 1_000,
            "the {name} guide must open with a heading and hold its steps; got {} bytes",
            text.len()
        );
    }

    // A guide in the directory that no topic serves would never be read.
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    files.sort();
    let mut topics = GUIDE_TOPICS.to_vec();
    topics.sort_unstable();
    assert_eq!(files, topics);
}

#[tokio::test]
async fn guide_refuses_a_topic_it_does_not_have_and_names_the_argument() {
    let t = connect().await;
    let err = t.call_err("guide", json!({ "topic": "nonsense" })).await;
    assert!(
        err.contains("topic: unknown variant `nonsense`") && err.contains("`filing_an_invoice`"),
        "the error must name the argument and list the topics; got: {err}"
    );

    let err = t.call_err("guide", json!({})).await;
    assert!(
        err.contains("missing field `topic`"),
        "a call with no topic must name the missing argument; got: {err}"
    );

    common::assert_unknown_field_rejected(
        &t,
        "guide",
        json!({ "topic": "shops", "vehicle_id": 1 }),
        "vehicle_id",
    )
    .await;
}

// The client shows the model an `enum` list. A doc comment on a variant
// produces a `oneOf` of constants in its place, which has no `enum` key.
#[tokio::test]
async fn guide_schema_lists_the_topics_as_a_plain_enum() {
    let t = connect().await;
    let tools = t.tools().await;
    let schema = &listed(&tools, "guide")["inputSchema"];
    let topic = &schema["properties"]["topic"];
    assert_eq!(topic["enum"], json!(GUIDE_TOPICS), "got: {topic}");
    assert_eq!(topic["type"], "string", "got: {topic}");
    assert!(
        topic["description"].as_str().is_some_and(|d| !d.is_empty()),
        "topic must carry a description; got: {topic}"
    );
    assert_eq!(schema["required"], json!(["topic"]), "got: {schema}");
}

// The prompt's list and the tool's description say when to read each topic in
// the same words, so a client that goes by either one reads the same guides.
#[tokio::test]
async fn the_prompt_and_the_guide_description_agree_on_when_to_read_a_topic() {
    let t = connect().await;
    let tools = t.tools().await;
    let description = description_of(&tools, "guide");
    let prompt = one_line(PROJECT_PROMPT);
    for name in GUIDE_TOPICS {
        let (_, rest) = prompt
            .split_once(&format!("- `{name}`: "))
            .unwrap_or_else(|| panic!("the prompt must list the topic {name}"));
        let (when, _) = rest
            .split_once('.')
            .expect("a list item ends with a period");
        assert!(
            description.contains(&format!("`{name}` {when}")),
            "the guide description must say when to read {name} as the prompt does ({when}); got: \
             {description}"
        );
    }
}

// Claude Desktop refuses project instructions over 16,000 characters, and the
// prompt stays within half of that so a later rule has room.
#[test]
fn the_project_prompt_fits_and_names_every_guide_topic() {
    let length = PROJECT_PROMPT.chars().count();
    assert!(
        length <= 8_000,
        "the project prompt must be at most 8,000 characters; it is {length}"
    );
    assert!(
        PROJECT_PROMPT.contains("`guide`"),
        "the prompt must name the guide tool"
    );
    for name in GUIDE_TOPICS {
        assert!(
            PROJECT_PROMPT.contains(&format!("`{name}`")),
            "the project prompt must name the guide topic {name}"
        );
    }
}

// The tool a kind of work starts with names the guide to read first, so a
// client that passed over the project prompt's list still meets the cue.
#[tokio::test]
async fn the_first_tool_of_a_workflow_names_its_guide() {
    let t = connect().await;
    let tools = t.tools().await;
    for (tool, topic) in [
        ("record_service", "filing_an_invoice"),
        ("log_incident", "capturing_an_advisory"),
        ("plan_appointment", "planning_a_job"),
        ("plan_work", "planning_a_job"),
        ("whats_coming", "whats_coming"),
        ("add_schedule_item", "building_the_schedule"),
        ("correct_service", "fixing_mistakes"),
        ("delete_service", "fixing_mistakes"),
    ] {
        let description = description_of(&tools, tool);
        assert!(
            description.contains("`guide`") && description.contains(&format!("\"{topic}\"")),
            "{tool} must say to read the {topic} guide first; got: {description}"
        );
    }
}

// The rule that a document is matched to a car by its VIN or plate is stated
// wherever a client can start filing: the prompt's opening step, the invoice
// guide and the `list_vehicles` description.
#[tokio::test]
async fn every_place_a_filing_starts_says_to_match_the_car() {
    let t = connect().await;
    let tools = t.tools().await;
    let guide = t
        .call_text("guide", json!({ "topic": "filing_an_invoice" }))
        .await;
    for (place, text, phrase) in [
        (
            "the project prompt",
            PROJECT_PROMPT,
            "Match a document to a car by the VIN or plate printed on it",
        ),
        (
            "the filing_an_invoice guide",
            guide.as_str(),
            "Match the VIN or plate to a car in `list_vehicles`",
        ),
        (
            "list_vehicles",
            description_of(&tools, "list_vehicles"),
            "match the VIN or plate printed on it to a car",
        ),
    ] {
        let text = one_line(text);
        assert!(
            text.contains(phrase),
            "{place} must say \"{phrase}\"; got: {text}"
        );
    }
}

#[tokio::test]
async fn search_records_scopes_and_rejects_bad_scope() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    svc_svc::create(
        &t.db,
        v.id,
        minimal_service("2026-05-01", "Brake pad replacement"),
    )
    .await
    .unwrap();

    let hits = t
        .call(
            "search_records",
            json!({ "query": "brake", "scope": "services" }),
        )
        .await
        .to_string();
    assert!(hits.contains("Brake pad replacement"));

    let err = t
        .call_err(
            "search_records",
            json!({ "query": "brake", "scope": "nonsense" }),
        )
        .await;
    assert!(
        err.contains("scope: unknown variant `nonsense`") && err.contains("`maintenance`"),
        "scope error must reach the LLM and list the scopes; got: {err}"
    );
}

#[tokio::test]
async fn search_records_finds_a_kit_by_an_items_number() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let kit = t
        .call(
            "record_part",
            json!({
                "vehicle_id": v.id,
                "name": "Oil change kit",
                "contents": [{ "name": "Oil filter", "manufacturer": "Mann", "part_number": "HU 7020 z" }]
            }),
        )
        .await;

    let hits = t
        .call(
            "search_records",
            json!({ "query": "HU 7020 z", "scope": "parts" }),
        )
        .await;

    assert_eq!(hits.as_array().unwrap().len(), 1, "got: {hits}");
    assert_eq!(hits[0]["kind"], "part");
    assert_eq!(hits[0]["id"], kit["id"]);
    assert_eq!(hits[0]["title"], "Oil change kit");
}

#[tokio::test]
async fn search_records_finds_a_part_number_however_it_is_spaced() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let packed = t
        .call(
            "record_part",
            json!({ "vehicle_id": v.id, "name": "Oil filter", "part_number": "06K115562LM" }),
        )
        .await;
    let spaced = t
        .call(
            "record_part",
            json!({ "vehicle_id": v.id, "name": "Air filter", "part_number": "5Q0 129 620 B" }),
        )
        .await;

    for (query, want) in [("06K 115 562 LM", &packed), ("5Q0129620B", &spaced)] {
        let hits = t
            .call(
                "search_records",
                json!({ "query": query, "scope": "parts" }),
            )
            .await;
        assert_eq!(hits.as_array().unwrap().len(), 1, "query {query}: {hits}");
        assert_eq!(hits[0]["id"], want["id"]);
    }
}

#[tokio::test]
async fn search_records_finds_a_part_by_its_order_number() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let part = t
        .call(
            "record_part",
            json!({ "vehicle_id": v.id, "name": "Brake pads", "order_ref": "ORD-48213" }),
        )
        .await;
    t.call(
        "record_part",
        json!({ "vehicle_id": v.id, "name": "Wiper blades", "order_ref": "ORD-90007" }),
    )
    .await;

    let hits = t
        .call(
            "search_records",
            json!({ "query": "ORD-48213", "scope": "parts" }),
        )
        .await;
    assert_eq!(hits.as_array().unwrap().len(), 1, "got: {hits}");
    assert_eq!(hits[0]["id"], part["id"]);
}

#[tokio::test]
#[expect(clippy::too_many_lines, reason = "one search through every new kind")]
async fn search_records_finds_the_checklist_and_shops() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let shop = t.call("add_shop", json!({ "name": "Alpine Motors" })).await;
    let job = t
        .call(
            "plan_work",
            json!({ "vehicle_id": v.id, "title": "Engine mounts" }),
        )
        .await;
    let need = t
        .call(
            "add_need",
            json!({ "vehicle_id": v.id, "work_item_id": job["id"], "name": "Alpine insert" }),
        )
        .await;
    t.call(
        "add_need_option",
        json!({
            "vehicle_id": v.id,
            "need_id": need["id"],
            "description": "Dogbone insert",
            "part_number": "5Q0 199 855 AJ"
        }),
    )
    .await;
    let visit = t
        .call(
            "plan_appointment",
            json!({ "vehicle_id": v.id, "purpose": "Alpine trip check", "shop_id": shop["id"] }),
        )
        .await;
    let todo = t
        .call(
            "add_todo",
            json!({
                "vehicle_id": v.id,
                "title": "Pack the Alpine chains",
                "appointment_id": visit["id"]
            }),
        )
        .await;

    let kinds = |hits: &serde_json::Value| {
        let mut found: Vec<(String, serde_json::Value)> = hits
            .as_array()
            .unwrap()
            .iter()
            .map(|h| (h["kind"].as_str().unwrap().to_owned(), h["id"].clone()))
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    };
    let hits = t
        .call(
            "search_records",
            json!({ "query": "alpine", "vehicle_id": v.id }),
        )
        .await;
    assert_eq!(
        kinds(&hits),
        [
            ("appointment".to_owned(), visit["id"].clone()),
            ("shop".to_owned(), shop["id"].clone()),
            ("todo".to_owned(), todo["id"].clone()),
            ("work_item".to_owned(), job["id"].clone()),
        ],
        "got: {hits}"
    );
    let shop_hit = hits
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["kind"] == "shop")
        .unwrap();
    assert_eq!(shop_hit["vehicle_id"], json!(null));
    assert_eq!(shop_hit["title"], "Alpine Motors");
    // Only the to-do's hit names an appointment.
    for hit in hits.as_array().unwrap() {
        let named = (hit["kind"] == "todo").then_some(&visit["id"]);
        assert_eq!(hit.get("appointment_id"), named, "{hit}");
    }

    let shops = t
        .call(
            "search_records",
            json!({ "query": "alpine", "scope": "shops" }),
        )
        .await;
    assert_eq!(
        kinds(&shops),
        [("shop".to_owned(), shop["id"].clone())],
        "got: {shops}"
    );

    // An option's number finds its job, however the number is spaced.
    let by_number = t
        .call(
            "search_records",
            json!({ "query": "5Q0199855AJ", "scope": "todo" }),
        )
        .await;
    assert_eq!(
        kinds(&by_number),
        [("work_item".to_owned(), job["id"].clone())],
        "got: {by_number}"
    );
    assert_eq!(by_number[0]["title"], "Engine mounts");
    assert_eq!(by_number[0]["snippet"], "5Q0 199 855 AJ");
}

#[tokio::test]
async fn cost_summary_reports_integer_cents() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    svc_svc::create(&t.db, v.id, minimal_service("2026-05-01", "Brakes"))
        .await
        .unwrap();

    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(summary["total_cost_cents"], 15_000);
}

#[tokio::test]
async fn cost_summary_lists_a_covered_service_that_has_no_total() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    let covered = t
        .call(
            "record_service",
            json!({
                "vehicle_id": v.id,
                "service_date": "2026-11-09",
                "description": "Fuel pump recall",
                "paid_by": "manufacturer",
                "payer_note": "Recall 26V001"
            }),
        )
        .await;
    let service_id = covered["id"].clone();

    let summary = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(summary["covered_cents"], 0);
    assert_eq!(summary["covered_work_count"], 1);
    let listed = &summary["covered_work"][0];
    assert_eq!(listed["service_id"], service_id);
    assert_eq!(listed["paid_by"], "manufacturer");
    assert_eq!(listed["payer_note"], "Recall 26V001");
    assert!(listed.get("total_cost_cents").is_none());
    assert_eq!(listed["covered_by_others_cents"], 0);
    assert_eq!(listed["out_of_pocket_cents"], 0);
}

#[tokio::test]
async fn cost_summary_does_not_list_a_service_the_owner_performed() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    t.call(
        "record_service",
        json!({
            "vehicle_id": v.id, "service_date": "2026-03-01", "performed_by": "self",
            "description": "Oil change"
        }),
    )
    .await;
    let own = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(own["service_count"], 1);
    assert_eq!(own["services_without_total"], json!([]));

    let shop = t
        .call(
            "record_service",
            json!({ "vehicle_id": v.id, "service_date": "2026-04-01", "description": "Estimate" }),
        )
        .await;
    let both = t.call("cost_summary", json!({ "vehicle_id": v.id })).await;
    assert_eq!(
        both["services_without_total"],
        json!([{ "service_id": shop["id"], "service_date": "2026-04-01", "description": "Estimate" }])
    );
}

#[tokio::test]
async fn resources_list_and_read_cover_all_uri_forms() {
    let t = connect().await;
    let v = vehicle::create(&t.db, new_vehicle("Daily")).await.unwrap();
    svc_svc::create(&t.db, v.id, minimal_service("2026-05-01", "Oil change"))
        .await
        .unwrap();

    let resources = t.list_resources().await;
    let uris: Vec<&str> = resources
        .iter()
        .map(|r| r["uri"].as_str().expect("resource uri"))
        .collect();
    for uri in [
        "glovebox://vehicles".to_string(),
        format!("glovebox://vehicles/{}", v.id),
        format!("glovebox://vehicles/{}/activity", v.id),
    ] {
        assert!(
            uris.contains(&uri.as_str()),
            "must advertise {uri}; got: {uris:?}"
        );
    }
    assert!(
        !uris.iter().any(|u| u.contains("builds")),
        "no builds resource remains; got: {uris:?}"
    );

    // Pin the serialized Resource wire shape so a future rmcp bump that
    // renames or drops a field turns into a red test.
    let r0 = &resources[0];
    assert_eq!(
        r0["uri"], "glovebox://vehicles",
        "resources[0] must deterministically be the vehicles list resource"
    );
    assert_eq!(r0["mimeType"], "application/json");
    assert!(r0["description"].is_string());
    assert!(r0.get("annotations").is_none());

    let list = t.read_resource("glovebox://vehicles").await;
    assert!(list.contains("Daily"), "vehicle list resource; got: {list}");

    let record = t
        .read_resource(&format!("glovebox://vehicles/{}", v.id))
        .await;
    assert!(
        record.contains("Volkswagen") && record.contains("Golf R"),
        "full vehicle record resource; got: {record}"
    );

    let feed = t
        .read_resource(&format!("glovebox://vehicles/{}/activity", v.id))
        .await;
    assert!(
        feed.contains("Oil change"),
        "activity resource; got: {feed}"
    );
}

#[tokio::test]
async fn read_resource_unknown_uri_and_missing_record_are_clean_errors() {
    let t = connect().await;

    // An unknown shape is invalid_params naming the way to enumerate URIs.
    let err = t.read_resource_err("glovebox://garage").await;
    assert!(
        err.contains("-32602") && err.contains("resources/list"),
        "unknown uri must be invalid_params with a recovery hint; got: {err}"
    );

    // A well-formed but nonexistent id is resource_not_found.
    let err = t.read_resource_err("glovebox://vehicles/999").await;
    assert!(err.contains("not found"), "got: {err}");
}

#[tokio::test]
async fn the_server_offers_exactly_the_expected_tools() {
    let t = connect().await;
    let mut names = t.tool_names().await;
    names.sort();
    assert_eq!(
        names,
        [
            "add_incident_followup",
            "add_need",
            "add_need_option",
            "add_schedule_item",
            "add_shop",
            "add_todo",
            "add_vehicle",
            "add_warranty",
            "archive_vehicle",
            "check_recalls",
            "correct_part",
            "correct_service",
            "correct_wear_reading",
            "cost_summary",
            "decode_vin",
            "delete_appointment",
            "delete_incident",
            "delete_incident_followup",
            "delete_mileage",
            "delete_need",
            "delete_need_option",
            "delete_part",
            "delete_planned_work",
            "delete_research_finding",
            "delete_service",
            "delete_shop",
            "delete_todo",
            "delete_vehicle",
            "delete_warranty",
            "delete_wear_reading",
            "dismiss_schedule_item",
            "file_research_finding",
            "get_checklist",
            "get_incident",
            "get_research_finding",
            "get_service",
            "get_shop",
            "get_vehicle",
            "get_work_sheet",
            "guide",
            "link_part_to_need",
            "link_service_to_maintenance",
            "list_appointments",
            "list_deleted",
            "list_incidents",
            "list_mileage",
            "list_model_templates",
            "list_parts",
            "list_passed_milestones",
            "list_planned_work",
            "list_recalls",
            "list_research_findings",
            "list_schedule",
            "list_services",
            "list_shops",
            "list_vehicle_attributes",
            "list_vehicles",
            "list_warranties",
            "list_wear_readings",
            "log_incident",
            "log_mileage",
            "mark_need_ordered",
            "mark_need_received",
            "merge_shops",
            "past_decisions",
            "plan_appointment",
            "plan_work",
            "record_part",
            "record_service",
            "record_wear_reading",
            "restore_schedule_item",
            "return_part",
            "save_note",
            "search_records",
            "set_recall_status",
            "summarize_recent_activity",
            "unarchive_vehicle",
            "undo_delete",
            "update_appointment",
            "update_incident",
            "update_incident_followup",
            "update_need",
            "update_need_option",
            "update_planned_work",
            "update_research_finding",
            "update_schedule_item",
            "update_shop",
            "update_todo",
            "update_vehicle",
            "update_warranty",
            "whats_coming",
        ]
    );
}

#[tokio::test]
async fn reads_tools_reject_unknown_arguments() {
    let t = connect().await;
    common::assert_unknown_field_rejected(
        &t,
        "search_records",
        json!({ "query": "brake", "limit": 5 }),
        "limit",
    )
    .await;
}

#[tokio::test]
async fn cost_summary_takes_a_date_range_and_splits_lines_by_work_kind() {
    let t = connect().await;
    let v = common::add_vehicle(&t, "Daily").await;
    for (day, mileage, total, lines) in [
        (
            "2025-03-01",
            20_000,
            12_900,
            json!([{ "description": "Oil", "work_kind": "maintenance", "cost_cents": 12_900 }]),
        ),
        (
            "2026-03-01",
            23_000,
            59_000,
            json!([
                { "description": "Water pump", "work_kind": "repair", "cost_cents": 45_000,
                  "paid_by": "manufacturer" },
                { "description": "Oil", "work_kind": "maintenance", "cost_cents": 12_900 },
                { "description": "Shop supplies", "work_kind": "fee", "cost_cents": 1_100 }
            ]),
        ),
        (
            "2026-09-01",
            26_000,
            8_000,
            json!([{ "description": "Alignment", "work_kind": "maintenance", "cost_cents": 8_000 }]),
        ),
    ] {
        t.call(
            "record_service",
            json!({
                "vehicle_id": v,
                "service_date": day,
                "mileage": mileage,
                "total_cost_cents": total,
                "line_items": lines
            }),
        )
        .await;
    }

    let all = t.call("cost_summary", json!({ "vehicle_id": v })).await;
    assert_eq!(all["total_cost_cents"], 79_900);
    assert!(all["from"].is_null() && all["to"].is_null(), "{all}");
    assert_eq!(all["miles_covered"], 6_000);

    let year = t
        .call(
            "cost_summary",
            json!({ "vehicle_id": v, "from": "2026-01-01", "to": "2026-12-31" }),
        )
        .await;
    assert_eq!(year["from"], "2026-01-01");
    assert_eq!(year["to"], "2026-12-31");
    assert_eq!(year["service_count"], 2);
    assert_eq!(year["total_cost_cents"], 67_000);
    assert_eq!(year["covered_cents"], 45_000);
    assert_eq!(year["out_of_pocket_cents"], 22_000);
    // The miles start at the 2025 service, the latest reading on or before
    // the range's start, and end at the September 2026 service.
    assert_eq!(year["miles_covered"], 6_000);
    assert_eq!(year["history_starts_on"], "2025-03-01");
    assert_eq!(year["cost_per_1000_miles_cents"], 11_167);
    assert_eq!(
        year["by_work_kind"],
        json!([
            { "work_kind": "maintenance", "line_count": 2, "cost_cents": 20_900,
              "out_of_pocket_cents": 20_900, "covered_cents": 0, "unsplit_cents": 0 },
            { "work_kind": "repair", "line_count": 1, "cost_cents": 45_000,
              "out_of_pocket_cents": 0, "covered_cents": 45_000, "unsplit_cents": 0 },
            { "work_kind": "fee", "line_count": 1, "cost_cents": 1_100,
              "out_of_pocket_cents": 1_100, "covered_cents": 0, "unsplit_cents": 0 }
        ])
    );

    let err = t
        .call_err(
            "cost_summary",
            json!({ "vehicle_id": v, "from": "2026-12-31", "to": "2026-01-01" }),
        )
        .await;
    assert!(err.starts_with("from:"), "got: {err}");
    let err = t
        .call_err(
            "cost_summary",
            json!({ "vehicle_id": v, "from": "last year" }),
        )
        .await;
    assert!(err.contains("from"), "got: {err}");
    common::assert_unknown_field_rejected(
        &t,
        "cost_summary",
        json!({ "vehicle_id": v, "since": "2026-01-01" }),
        "since",
    )
    .await;
}
