//! Tools for the reads area.

use rmcp::{
    ErrorData as McpError,
    model::{CallToolResult, ContentBlock},
    tool, tool_router,
};

use super::{GloveboxMcp, Parameters, domain_result};
use glovebox_shared::services::{
    activity, costs, incident,
    search::{self, SearchScope},
    service_record,
};

use crate::schemas::{
    CostSummaryInput, GetIncidentInput, GetServiceInput, GuideInput, SearchRecordsInput,
    SummarizeActivityInput,
};

#[tool_router(router = reads_router, vis = "pub(super)")]
impl GloveboxMcp {
    #[tool(
        name = "guide",
        description = "The workflow guide for one kind of work, as markdown: the steps to follow, \
                       what to ask the owner and how to read each reply. Read a topic before the \
                       first task of that kind in a conversation, and follow it as you follow the \
                       project instructions; one read per conversation is enough. It reads no \
                       record and takes no vehicle. The topics: `filing_an_invoice` before the \
                       first `record_service`, for an invoice, a repair order or self-performed \
                       work; `capturing_an_advisory` when a shop flagged something it did not \
                       fix, and before logging an incident, linking a job to one or logging a \
                       followup; `planning_a_job` before planning an appointment or a job, adding \
                       needs and options, recording a decision, an order, a received or returned \
                       part or a to-do, and before showing a work sheet; `whats_coming` before \
                       answering what the car needs, what to do while it is in the shop, what the \
                       work may cost or whether the car's warranty still covers it, and before \
                       saving a research finding; `building_the_schedule` before adding, changing \
                       or dismissing a schedule item, changing an interval, or filing a renewal \
                       such as registration, an inspection sticker or insurance; \
                       `fixing_mistakes` before correcting or deleting any record, archiving a \
                       sold car, setting a recall's or a research finding's status, filing a \
                       quote for work that was not done, or marking planned work done without an \
                       invoice; `looking_things_up` before searching, listing records, reading \
                       what a part's warranty covers or reporting what the car has cost; `shops` \
                       before adding, merging, correcting or deleting a shop, and before \
                       answering from a shop's history; `importing_a_history` before filing a \
                       car's back history from a stack of old documents."
    )]
    fn guide(params: Parameters<GuideInput>) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "guide");
        Ok(CallToolResult::success(vec![ContentBlock::text(
            p.topic.text(),
        )]))
    }

    #[tool(
        name = "summarize_recent_activity",
        description = "The vehicle's recent history in one call: services, incidents, and \
                       odometer readings merged newest-first, at most 200. Call at conversation \
                       start to get context before answering questions about the car."
    )]
    async fn summarize_recent_activity(
        &self,
        params: Parameters<SummarizeActivityInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "summarize_recent_activity");
        let limit = p.limit.map_or(activity::DEFAULT_LIMIT, |l| l as usize);
        domain_result(activity::recent(&*self.db, p.vehicle_id, limit).await)
    }

    #[tool(
        name = "search_records",
        description = "Full-text search across everything: vehicles, service history, incidents \
                       (and their followups), research findings, maintenance schedule items, \
                       planned work with its needs and researched options, appointments, to-dos, \
                       parts and shops. A part is found by its own name, numbers and order number \
                       or by an item inside it when it is a kit, such as a filter's number in an \
                       oil change kit; the hit is the part. A part number in the query finds the \
                       part or kit that carries it however the number is spaced or punctuated, \
                       and is listed first even when the query's other words do not match it; the \
                       whole stored number must match, and a number written in a note or an \
                       invoice line matches as typed. The same number also finds the job whose \
                       researched option carries it, listed after the parts. Returns ranked hits \
                       with snippets, each with a `kind` and an `id`. A match on a need or an \
                       option is a `work_item` hit on its job, with the matching text as the \
                       snippet. A `work_item` hit is read with `get_checklist` and \
                       `work_item_id`, and an `appointment` hit with `get_checklist` and \
                       `appointment_id`; a `todo` hit carries `appointment_id` when the to-do is \
                       on an appointment and shows in that appointment's `get_checklist`, or with \
                       neither id when the hit carries none. A `shop` hit is read with `get_shop` \
                       and has a null `vehicle_id`; a shop's name also finds its five newest \
                       services as `service` hits, listed after the shop. A `research_finding` \
                       hit is read with `get_research_finding`; a `recall` hit is a recall, whose \
                       `id` is the `finding_id` that `list_recalls` shows and `set_recall_status` \
                       takes, and the finding tools do not find it. The `research` scope covers \
                       both kinds. Narrow with `scope` and/or `vehicle_id`; with `vehicle_id`, a \
                       shop is found only when a service or an appointment of that vehicle names \
                       it."
    )]
    async fn search_records(
        &self,
        params: Parameters<SearchRecordsInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "search_records");
        let scope = p.scope.unwrap_or(SearchScope::All);
        domain_result(search::search(&*self.db, &p.query, scope, p.vehicle_id).await)
    }

    #[tool(
        name = "cost_summary",
        description = "What the vehicle has cost, as integer cents. `total_cost_cents` is \
                       `service_totals_cents` (the sum of every service's total; parts the shop \
                       supplied are already inside those invoices) plus \
                       `self_supplied_parts_cents` (parts the owner bought outside any invoice). \
                       `out_of_pocket_cents` and `covered_cents` add up to the total. A service's \
                       total is the invoice's grand total including covered lines; the owner's \
                       share is the total minus the lines someone else paid. Payment is judged \
                       per line: on a self-paid service, lines paid by someone else are covered; \
                       on a service someone else paid, only lines marked `self` are out of \
                       pocket; a line without its own `paid_by` follows its service. A service \
                       that states `owner_paid_cents` is out of pocket by exactly that figure, \
                       whatever its lines and payer say, and the rest of its total is covered. A \
                       service with no total adds nothing to either figure, and one that someone \
                       else performed is listed in `services_without_total` (id, date, \
                       description; a service the owner performed is never listed, as it has no \
                       invoice), so while that list has entries the totals are a floor and the \
                       reply says which services are missing from them. Each entry also carries \
                       the service's `document_kind` and `estimated_total_cents` when set. No \
                       figure counts an estimate, so report one only as an estimate. \
                       `covered_work` is where to look for what warranty, a recall or insurance \
                       covered: one entry per service that someone else paid, that has such a \
                       line or that states an owner's share below its total, newest first, with \
                       its id, date, description, `paid_by`, `payer_note`, \
                       `covered_by_others_cents` and `out_of_pocket_cents` for that service (and \
                       `owner_paid_cents` when it states one; both 0 when it has no total; across \
                       the entries the covered figures add up to `covered_cents`), the recalls it \
                       performed and its covered `lines` (description, `work_kind`, payer and \
                       `cost_cents`, null when the line has no amount; empty for a service that \
                       states `owner_paid_cents`, whose lines are unsplit); `covered_work_count` \
                       counts the entries. `labor_subtotals_cents` and `parts_subtotals_cents` \
                       sum the subtotals entered on services and are null when none was entered. \
                       `cost_per_1000_miles_cents` divides the total by `miles_covered`, the \
                       miles the records cover: the highest odometer reading on record minus the \
                       mileage of the earliest-dated service or reading, which \
                       `history_starts_on` dates. The purchase mileage is not used. Costs \
                       recorded for only part of the car's life are spread over only those miles, \
                       so say when `history_starts_on` is recent. `miles_covered` is null when \
                       the records cover no miles. `cost_per_1000_miles_cents` is withheld (null) \
                       until the records cover at least 1,000 miles; `miles_covered` and \
                       `history_starts_on` are still reported. `monthly_costs` plus \
                       `unbucketed_parts_cents` (self-supplied parts with neither a purchase nor \
                       an install date) add up to the total. `by_work_kind` splits the counted \
                       services' lines by kind (`maintenance`, `mod`, `repair`, `inspection`, \
                       `recall`, `fee`, `discount`, the last holding coupons and credits as \
                       negative amounts): `line_count`, `cost_cents`, and that amount split into \
                       `out_of_pocket_cents` and `covered_cents` by each line's payer, except \
                       that a line of a service that states `owner_paid_cents` is in \
                       `unsplit_cents` instead, because a flat share fits no line, so \
                       `cost_cents` is the sum of the three. `services_with_owner_share` lists \
                       those services (id, date, description, `owner_paid_cents`), oldest first; \
                       say that their lines are in no payer split and never split them yourself. \
                       A kind with no line is left out, and the figures are the lines' own \
                       amounts, so they add up to the service totals only when every invoice's \
                       lines do. The per-kind split is by line and is not comparable with the \
                       top-level `out_of_pocket_cents` and `covered_cents`, which leave out a \
                       service with no total and hold each service's split inside its total, so \
                       never present the per-kind figures as shares of those. `from` and `to` \
                       (`YYYY-MM-DD`, inclusive; `from` after `to` is an error) restrict every \
                       figure to one span, such as a calendar year: the services dated inside it, \
                       and the parts bought inside it (by install date when a part has no \
                       purchase date; a part with neither is left out of a ranged summary). With \
                       a range, `miles_covered` ends at the highest odometer reading dated on or \
                       before `to`. With a `from`, it starts at the latest reading (a service's \
                       mileage or a logged one) dated on or before `from`, so the miles driven \
                       before the first reading inside the range count; when no reading is that \
                       early it starts at the earliest reading inside the range. \
                       `history_starts_on` is the date of the starting reading, so it can be \
                       before `from`, and a date after `from` means the miles from `from` up to \
                       it are missing and the rate reads high: say so. \
                       `cost_per_1000_miles_cents` is the range's cost over those miles and is \
                       null when they are under 1,000. The reply repeats `from` and `to`, null \
                       for an open end."
    )]
    async fn cost_summary(
        &self,
        params: Parameters<CostSummaryInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "cost_summary");
        let (vehicle_id, range) = domain_input!(p.into_domain());
        domain_result(costs::summary_in(&*self.db, vehicle_id, range).await)
    }

    #[tool(
        name = "get_service",
        description = "One service record in full: line items, parts (a kit with its `contents`), \
                       schedule links, the recalls it performed, the to-do items it completed, \
                       the planned jobs whose quote came with it (`quoted_work_items`, work not \
                       done on this visit), and the incidents it noticed or fixed. Each noticed \
                       incident names the service that later fixed it (if any), and each fixed \
                       incident names the service where it was first noticed. On a service that \
                       states `owner_paid_cents` a line's payer does not split the total: the \
                       split is the share and the rest."
    )]
    async fn get_service(
        &self,
        params: Parameters<GetServiceInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "get_service");
        domain_result(service_record::get(&*self.db, p.vehicle_id, p.service_id).await)
    }

    #[tool(
        name = "get_incident",
        description = "One incident in full: followups, the service during which it was noticed, \
                       and the services that fixed it."
    )]
    async fn get_incident(
        &self,
        params: Parameters<GetIncidentInput>,
    ) -> Result<CallToolResult, McpError> {
        let p = tool_input!(params, "get_incident");
        domain_result(incident::get(&*self.db, p.vehicle_id, p.incident_id).await)
    }
}
