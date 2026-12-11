//! Full-text search across vehicle, event, planning, checklist, part and shop
//! text — one domain operation over the FTS5 indexes, plus a spacing-free
//! comparison of part numbers.
//!
//! Each FTS5 table is external-content (index only), so every subquery joins
//! back to its content table to produce domain-shaped hits: `vehicle_id` is
//! derived through parents where needed (line item → service record,
//! followup → incident, finding → report, schedule item → owning
//! platform/template/vehicle, kit item → part, need and option → job), and
//! line-item, kit-item, need and option hits fold into their parent record so
//! callers think in domain records, not rows. A shop belongs to no vehicle,
//! so its hit carries no `vehicle_id`.

use std::collections::{HashMap, HashSet};

use sea_orm::*;

use crate::error::{DomainError, DomainResult};

/// Overall result cap across all scopes.
const LIMIT: usize = 50;

crate::vocab::vocabulary! {
    /// The kind of record a search covers; `all` covers every kind.
    pub enum SearchScope {
        All => "all",
        Vehicles => "vehicles",
        Services => "services",
        Incidents => "incidents",
        Research => "research",
        Maintenance => "maintenance",
        Todo => "todo",
        Parts => "parts",
        Shops => "shops",
    }
}

impl SearchScope {
    /// True when this scope includes the records of `kind`; `all` includes
    /// every kind.
    fn covers(self, kind: SearchScope) -> bool {
        self == SearchScope::All || self == kind
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SearchHit {
    /// Domain record kind: `vehicle`, `service`, `incident`,
    /// `incident_followup`, `research_finding`, `recall`,
    /// `schedule_item`, `work_item`, `appointment`, `todo`, `part` or `shop`.
    /// A finding whose category is `recall` is a `recall` hit, and its `id` is
    /// the recall's finding id. A match on a job's need or researched option
    /// is a `work_item` hit on that job.
    pub kind: String,
    pub id: i32,
    /// The vehicle the record belongs to; null on a `shop` hit.
    pub vehicle_id: Option<i32>,
    pub title: String,
    /// The matching text. A hit found by a number carries the stored number.
    pub snippet: String,
    /// Relevance — lower (more negative) is a better match. Scores are bm25
    /// per-FTS-table statistics, so ranks are only strictly comparable within a
    /// `kind`; cross-kind ordering in `all`-scope results is heuristic. A part
    /// found by its number, and then a job whose researched option carries
    /// the number, rank ahead of every text match.
    pub rank: f64,
    /// The appointment a `todo` hit's to-do is on. The key is absent on a
    /// to-do on no appointment and on every other kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appointment_id: Option<i32>,
}

// A part found by its number leads the results: the owner who types a number
// wants that part first, and bm25 scores are small negatives that cannot compete.
const NUMBER_MATCH_RANK: f64 = -1_000_000.0;

/// A run of words is read as a part number only when its key has at least this
/// many characters, which admits numbers such as `G 13` but not `N9`.
const MIN_NUMBER_KEY_LEN: usize = 3;

// A query of n words has n(n+1)/2 runs. Capping a run's length keeps the work
// linear in n, because a part number never spans more than a few words.
const MAX_NUMBER_RUN_WORDS: usize = 6;

/// The text's letters and digits, upper-cased. Stored numbers and queries
/// reduce through this one rule, so spacing and punctuation never matter.
fn number_key(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_uppercase)
        .collect()
}

/// The keys of every run of consecutive query words that is long enough and
/// holds a digit, so `oil filter 06K 115 562 LM` yields `06K115562LM`.
fn query_number_keys(query: &str) -> HashSet<String> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut keys = HashSet::new();
    for start in 0..words.len() {
        let mut key = String::new();
        for word in words[start..].iter().take(MAX_NUMBER_RUN_WORDS) {
            key.push_str(&number_key(word));
            if key.chars().count() >= MIN_NUMBER_KEY_LEN && key.chars().any(char::is_numeric) {
                keys.insert(key.clone());
            }
        }
    }
    keys
}

/// UNION ALL arms for the records whose number equals one of the query's
/// keys: parts when `scope` covers parts, and the jobs whose researched
/// options carry the number when it covers the planning records.
async fn number_arms(
    db: &impl ConnectionTrait,
    query: &str,
    scope: SearchScope,
    vehicle_id: Option<i32>,
) -> DomainResult<Vec<String>> {
    // The FTS tokenizer splits a number at its spaces and punctuation, so
    // `06K 115 562 LM` and `06K115562LM` share no token. The parts and
    // options tables are small, so the stored numbers are compared in Rust
    // instead.
    let keys = query_number_keys(query);
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let mut arms = Vec::new();
    if scope.covers(SearchScope::Parts) {
        arms.extend(part_number_arms(db, &keys, vehicle_id).await?);
    }
    if scope.covers(SearchScope::Todo) {
        arms.extend(option_number_arm(db, &keys, vehicle_id).await?);
    }
    Ok(arms)
}

/// True when the stored number reduces to one of the query's keys.
fn number_matches(keys: &HashSet<String>, number: Option<&str>) -> bool {
    number.is_some_and(|n| keys.contains(&number_key(n)))
}

/// The record a number hit names: its kind, the alias of the table that
/// holds its `id` and `vehicle_id`, and the expression for its title.
struct NumberHit {
    kind: &'static str,
    record: &'static str,
    title: &'static str,
}

const PART_HIT: NumberHit = NumberHit {
    kind: "part",
    record: "p",
    title: "p.name",
};

const JOB_HIT: NumberHit = NumberHit {
    kind: "work_item",
    record: "wi",
    title: "wi.title",
};

/// One arm that returns the records `hit` describes for the rows of `from`
/// whose `id_col` is one of `ids`, each with `snippet` as its matching text.
//
// The ids were read from the database, already limited to the vehicle, and
// are integers, so formatting them into the SQL is safe.
fn number_arm(
    hit: &NumberHit,
    snippet: &str,
    from: &str,
    id_col: &str,
    ids: &[i32],
    rank: f64,
) -> String {
    let NumberHit {
        kind,
        record,
        title,
    } = hit;
    let list = ids
        .iter()
        .map(i32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "SELECT '{kind}' AS kind, {record}.id AS id, {record}.vehicle_id AS vehicle_id, {title} \
         AS title, {snippet} AS snippet, {rank:.1} AS rank FROM {from} WHERE {id_col} IN ({list})"
    )
}

/// The arm for the jobs whose researched option carries one of the keys as
/// its part number, or `None` when no option does.
async fn option_number_arm(
    db: &impl ConnectionTrait,
    keys: &HashSet<String>,
    vehicle_id: Option<i32>,
) -> DomainResult<Option<String>> {
    use crate::entities::{job_need, need_option, work_item};

    let mut options = need_option::Entity::find()
        .select_only()
        .columns([need_option::Column::Id, need_option::Column::PartNumber])
        .filter(need_option::Column::PartNumber.is_not_null());
    if let Some(v) = vehicle_id {
        options = options
            .join(JoinType::InnerJoin, need_option::Relation::Need.def())
            .join(JoinType::InnerJoin, job_need::Relation::WorkItem.def())
            .filter(work_item::Column::VehicleId.eq(v));
    }
    let ids: Vec<i32> = options
        .into_tuple::<(i32, Option<String>)>()
        .all(db)
        .await?
        .into_iter()
        .filter(|(_, number)| number_matches(keys, number.as_deref()))
        .map(|(id, _)| id)
        .collect();
    if ids.is_empty() {
        return Ok(None);
    }
    // An option's number ranks after every number a part records, so a part
    // already bought leads the job that researched it.
    Ok(Some(number_arm(
        &JOB_HIT,
        "o.part_number",
        "need_options o JOIN job_needs n ON n.id = o.need_id JOIN work_items wi ON wi.id = \
         n.work_item_id",
        "o.id",
        &ids,
        NUMBER_MATCH_RANK + 3.0,
    )))
}

/// The arms for the parts whose number, replaced OE number or kit item's
/// number equals one of the keys.
async fn part_number_arms(
    db: &impl ConnectionTrait,
    keys: &HashSet<String>,
    vehicle_id: Option<i32>,
) -> DomainResult<Vec<String>> {
    use crate::entities::{part, part_content};

    let mut parts = part::Entity::find()
        .select_only()
        .columns([
            part::Column::Id,
            part::Column::PartNumber,
            part::Column::OePartNumberReplaced,
        ])
        .filter(
            Condition::any()
                .add(part::Column::PartNumber.is_not_null())
                .add(part::Column::OePartNumberReplaced.is_not_null()),
        );
    let mut contents = part_content::Entity::find()
        .select_only()
        .columns([part_content::Column::Id, part_content::Column::PartNumber])
        .filter(part_content::Column::PartNumber.is_not_null());
    if let Some(v) = vehicle_id {
        parts = parts.filter(part::Column::VehicleId.eq(v));
        contents = contents
            .join(JoinType::InnerJoin, part_content::Relation::Part.def())
            .filter(part::Column::VehicleId.eq(v));
    }

    let (mut by_number, mut by_oe, mut by_item) = (Vec::new(), Vec::new(), Vec::new());
    for (id, number, oe) in parts
        .into_tuple::<(i32, Option<String>, Option<String>)>()
        .all(db)
        .await?
    {
        if number_matches(keys, number.as_deref()) {
            by_number.push(id);
        } else if number_matches(keys, oe.as_deref()) {
            by_oe.push(id);
        }
    }
    for (id, number) in contents
        .into_tuple::<(i32, Option<String>)>()
        .all(db)
        .await?
    {
        if number_matches(keys, number.as_deref()) {
            by_item.push(id);
        }
    }

    // The ranks differ so that a part found several ways shows its own number
    // before its replaced number before a kit item's number.
    let arm = |snippet: &str, from: &str, id_col: &str, ids: &[i32], rank: f64| {
        number_arm(&PART_HIT, snippet, from, id_col, ids, rank)
    };
    let mut arms = Vec::new();
    if !by_number.is_empty() {
        arms.push(arm(
            "p.part_number",
            "parts p",
            "p.id",
            &by_number,
            NUMBER_MATCH_RANK,
        ));
    }
    if !by_oe.is_empty() {
        arms.push(arm(
            "p.oe_part_number_replaced",
            "parts p",
            "p.id",
            &by_oe,
            NUMBER_MATCH_RANK + 1.0,
        ));
    }
    if !by_item.is_empty() {
        arms.push(arm(
            "pc.part_number",
            "part_contents pc JOIN parts p ON p.id = pc.part_id",
            "pc.id",
            &by_item,
            NUMBER_MATCH_RANK + 2.0,
        ));
    }
    Ok(arms)
}

/// Sanitize free text into an FTS5 MATCH expression.
///
/// Each whitespace token becomes a double-quoted phrase (internal `"` doubled),
/// joined by spaces (implicit AND) — so user text like `brake "pad` or bare
/// `AND`/`NOT` can never be parsed as FTS5 syntax. Tokens with no alphanumeric
/// content (pure punctuation like `(`) produce no searchable terms and are
/// dropped; `None` means nothing searchable remains.
fn fts_match_expr(query: &str) -> Option<String> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .filter(|t| t.chars().any(char::is_alphanumeric))
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

/// One UNION ALL arm: a `kind`-tagged SELECT over one FTS table joined back to
/// its content table. `?1` is the MATCH expression; when `vehicle_filter` is
/// set, `?2` is the vehicle id compared against `vehicle_col`.
fn subquery(
    kind: &str,
    fts: &str,
    joins: &str,
    id_col: &str,
    vehicle_col: &str,
    title_expr: &str,
    vehicle_filter: bool,
) -> String {
    let condition = vehicle_filter.then(|| format!("{vehicle_col} = ?2"));
    match_arm(
        kind,
        fts,
        joins,
        id_col,
        vehicle_col,
        title_expr,
        condition.as_deref(),
    )
}

/// The arm [`subquery`] builds, with the vehicle condition written by the
/// caller: `vehicle_expr` is the hit's `vehicle_id`, and `condition`, when
/// given, is what a hit must also meet, with `?2` as the vehicle id.
fn match_arm(
    kind: &str,
    fts: &str,
    joins: &str,
    id_col: &str,
    vehicle_expr: &str,
    title_expr: &str,
    condition: Option<&str>,
) -> String {
    let filter = condition.map_or_else(String::new, |c| format!(" AND {c}"));
    format!(
        "SELECT '{kind}' AS kind, {id_col} AS id, {vehicle_expr} AS vehicle_id, {title_expr} AS \
         title, COALESCE(snippet({fts}, -1, '[', ']', '\u{2026}', 16), '') AS snippet, \
         bm25({fts}) AS rank FROM {fts} {joins} WHERE {fts} MATCH ?1{filter}"
    )
}

/// Ranked full-text search across the domain.
///
/// `vehicle_id: Some(v)` verifies the vehicle exists (`NotFound` otherwise) and
/// restricts hits to it. Empty/whitespace-only queries are a `BadRequest`;
/// queries with no searchable terms (pure punctuation) return no hits. When
/// parts are in scope (`parts` or `all`), a run of query words that equals a
/// part's number, its replaced OE number or a kit item's number, ignoring case,
/// spacing and punctuation, also finds that part, and such a hit ranks ahead of
/// every text match. When the planning records are in scope (`todo` or
/// `all`), a researched option's part number finds its job the same way,
/// ranked after the parts. With the vehicle filter, a shop is found only when
/// a service or an appointment of that vehicle names it.
pub async fn search(
    db: &impl ConnectionTrait,
    query: &str,
    scope: SearchScope,
    vehicle_id: Option<i32>,
) -> DomainResult<Vec<SearchHit>> {
    if query.trim().is_empty() {
        return Err(DomainError::BadRequest("query must not be empty".into()));
    }
    if let Some(v) = vehicle_id {
        super::vehicle::require(db, v).await?;
    }
    let Some(match_expr) = fts_match_expr(query) else {
        return Ok(Vec::new());
    };

    let mut subs = text_arms(scope, vehicle_id.is_some());
    subs.extend(number_arms(db, query, scope, vehicle_id).await?);
    let mut hits = ranked_hits(db, &subs, match_expr, vehicle_id).await?;
    name_todo_appointments(db, &mut hits).await?;
    Ok(hits)
}

/// Sets `appointment_id` on each `todo` hit whose to-do is on an appointment.
async fn name_todo_appointments(
    db: &impl ConnectionTrait,
    hits: &mut [SearchHit],
) -> DomainResult<()> {
    use crate::entities::todo;

    // A to-do's appointment is the only way to read it, and no tool maps a
    // to-do's id to one, so the hit carries it.
    let is_todo = |hit: &SearchHit| hit.kind == "todo";
    let ids: Vec<i32> = hits.iter().filter(|h| is_todo(h)).map(|h| h.id).collect();
    if ids.is_empty() {
        return Ok(());
    }
    let appointments: HashMap<i32, i32> = todo::Entity::find()
        .select_only()
        .columns([todo::Column::Id, todo::Column::AppointmentId])
        .filter(todo::Column::Id.is_in(ids))
        .filter(todo::Column::AppointmentId.is_not_null())
        .into_tuple::<(i32, i32)>()
        .all(db)
        .await?
        .into_iter()
        .collect();
    for hit in hits.iter_mut().filter(|h| is_todo(h)) {
        hit.appointment_id = appointments.get(&hit.id).copied();
    }
    Ok(())
}

/// The text-match UNION ALL arms of every kind `scope` covers; `filt` adds the
/// vehicle filter to each.
fn text_arms(scope: SearchScope, filt: bool) -> Vec<String> {
    let want = |kind: SearchScope| scope.covers(kind);
    let mut subs: Vec<String> = Vec::new();

    if want(SearchScope::Vehicles) {
        subs.push(subquery(
            "vehicle",
            "fts_vehicles",
            "JOIN vehicles v ON v.id = fts_vehicles.rowid",
            "v.id",
            "v.id",
            "v.name",
            filt,
        ));
    }
    if want(SearchScope::Services) {
        subs.extend(service_arms(filt));
    }
    if want(SearchScope::Incidents) {
        subs.push(subquery(
            "incident",
            "fts_incidents",
            "JOIN incidents i ON i.id = fts_incidents.rowid",
            "i.id",
            "i.vehicle_id",
            "i.title",
            filt,
        ));
        subs.push(subquery(
            "incident_followup",
            "fts_incident_followups",
            "JOIN incident_followups f ON f.id = fts_incident_followups.rowid JOIN incidents i ON \
             i.id = f.incident_id",
            "f.id",
            "i.vehicle_id",
            "f.summary",
            filt,
        ));
    }
    if want(SearchScope::Research) {
        subs.extend(finding_arms(filt));
    }
    if want(SearchScope::Maintenance) {
        subs.push(schedule_item_arm(filt));
    }
    if want(SearchScope::Todo) {
        subs.extend(checklist_arms(filt));
    }
    if want(SearchScope::Parts) {
        subs.extend(part_text_arms(filt));
    }
    if want(SearchScope::Shops) {
        subs.push(shop_arm(filt));
    }
    subs
}

/// The arms that find a job by its own text, a need's or a researched
/// option's, an appointment and a to-do.
fn checklist_arms(filt: bool) -> Vec<String> {
    let job = |fts: &str, joins: &str| {
        subquery(
            "work_item",
            fts,
            joins,
            "wi.id",
            "wi.vehicle_id",
            "wi.title",
            filt,
        )
    };
    vec![
        job(
            "fts_work_items",
            "JOIN work_items wi ON wi.id = fts_work_items.rowid",
        ),
        // A need's and an option's hits fold into their job, as a line
        // item's does into its service: no tool reads a single need.
        job(
            "fts_job_needs",
            "JOIN job_needs n ON n.id = fts_job_needs.rowid JOIN work_items wi ON wi.id = \
             n.work_item_id",
        ),
        job(
            "fts_need_options",
            "JOIN need_options o ON o.id = fts_need_options.rowid JOIN job_needs n ON n.id = \
             o.need_id JOIN work_items wi ON wi.id = n.work_item_id",
        ),
        subquery(
            "appointment",
            "fts_appointments",
            "JOIN appointments a ON a.id = fts_appointments.rowid",
            "a.id",
            "a.vehicle_id",
            "a.purpose",
            filt,
        ),
        subquery(
            "todo",
            "fts_todos",
            "JOIN todos t ON t.id = fts_todos.rowid",
            "t.id",
            "t.vehicle_id",
            "t.title",
            filt,
        ),
    ]
}

/// The arm that finds a shop by its name, address or notes. A shop belongs
/// to no vehicle, so its hit's `vehicle_id` is null; with the vehicle filter
/// on, a shop is found only when a service or an appointment of that vehicle
/// names it.
fn shop_arm(filt: bool) -> String {
    // A shop has no vehicle column to compare, so the condition asks whether
    // a record of the vehicle names the shop.
    let used_by_vehicle = "(EXISTS (SELECT 1 FROM service_records r WHERE r.shop_id = sh.id AND \
                           r.vehicle_id = ?2) OR EXISTS (SELECT 1 FROM appointments ap WHERE \
                           ap.shop_id = sh.id AND ap.vehicle_id = ?2))";
    match_arm(
        "shop",
        "fts_shops",
        "JOIN shops sh ON sh.id = fts_shops.rowid",
        "sh.id",
        "NULL",
        "sh.name",
        filt.then_some(used_by_vehicle),
    )
}

/// The arms that find a research finding and a recall. Both are rows of one
/// table and one index, and each kind has its own readers, so a hit says
/// which of the two it is.
fn finding_arms(filt: bool) -> Vec<String> {
    use crate::entities::research_finding::FindingCategory;

    let recall = FindingCategory::Recall.as_str();
    [("research_finding", "<>"), ("recall", "=")]
        .into_iter()
        .map(|(kind, is)| {
            subquery(
                kind,
                "fts_research_findings",
                &format!(
                    "JOIN research_findings rf ON rf.id = fts_research_findings.rowid AND \
                     rf.category {is} '{recall}' JOIN research_reports rr ON rr.id = rf.report_id"
                ),
                "rf.id",
                "rr.vehicle_id",
                "rf.title",
                filt,
            )
        })
        .collect()
}

/// The arms that find a service by its own text, a line item's or its shop's.
fn service_arms(filt: bool) -> Vec<String> {
    let mut subs: Vec<String> = Vec::new();
    let service_title = "COALESCE(s.description, 'Service on ' || s.service_date)";
    subs.push(subquery(
        "service",
        "fts_service_records",
        "JOIN service_records s ON s.id = fts_service_records.rowid",
        "s.id",
        "s.vehicle_id",
        service_title,
        filt,
    ));
    // Line-item hits fold into their parent service record.
    subs.push(subquery(
        "service",
        "fts_service_record_line_items",
        "JOIN service_record_line_items li ON li.id = fts_service_record_line_items.rowid JOIN \
         service_records s ON s.id = li.service_record_id",
        "s.id",
        "s.vehicle_id",
        service_title,
        filt,
    ));
    // A hit on a shop's name, address or notes finds the newest services
    // it did. Every one of them shares the shop's rank, so a shop with a
    // long history would otherwise fill the results.
    // The vehicle filter goes inside the cap, so it picks that car's newest.
    let shop_services = format!(
        "JOIN service_records s ON s.shop_id = fts_shops.rowid AND s.id IN (SELECT r.id FROM \
         service_records r WHERE r.shop_id = fts_shops.rowid{} ORDER BY r.service_date DESC, r.id \
         DESC LIMIT 5)",
        if filt { " AND r.vehicle_id = ?2" } else { "" }
    );
    subs.push(subquery(
        "service",
        "fts_shops",
        &shop_services,
        "s.id",
        "s.vehicle_id",
        service_title,
        filt,
    ));
    subs
}

/// The arm that finds a schedule item, once for each vehicle it applies to.
fn schedule_item_arm(filt: bool) -> String {
    // A schedule item is owned by exactly one of platform, model template or
    // vehicle, and applies to every vehicle that resolves it, so the join
    // fans out to one hit per applicable vehicle. Override and dismissal
    // are not resolved here: an overridden or dismissed item is still
    // found, and `list_schedule` with `include_dismissed` shows it. Items
    // whose platform or template has no vehicles drop out of the inner join.
    subquery(
        "schedule_item",
        "fts_maintenance_schedule_items",
        "JOIN maintenance_schedule_items msi ON msi.id = fts_maintenance_schedule_items.rowid \
         JOIN vehicles v ON v.id = msi.vehicle_id OR (msi.model_template_id IS NOT NULL AND \
         v.model_template_id = msi.model_template_id) OR (msi.platform_id IS NOT NULL AND \
         msi.platform_id = (SELECT mt.platform_id FROM model_templates mt WHERE mt.id = \
         v.model_template_id))",
        "msi.id",
        "v.id",
        "msi.name",
        filt,
    )
}

/// The arms that find a part by its own text or a kit item's.
fn part_text_arms(filt: bool) -> Vec<String> {
    vec![
        subquery(
            "part",
            "fts_parts",
            "JOIN parts p ON p.id = fts_parts.rowid",
            "p.id",
            "p.vehicle_id",
            "p.name",
            filt,
        ),
        // A kit item's hit folds into its kit, as a line item's does into its
        // service.
        subquery(
            "part",
            "fts_part_contents",
            "JOIN part_contents pc ON pc.id = fts_part_contents.rowid JOIN parts p ON p.id = \
             pc.part_id",
            "p.id",
            "p.vehicle_id",
            "p.name",
            filt,
        ),
    ]
}

/// Runs the arms as one query and returns the best-ranked hit of each record,
/// capped at [`LIMIT`].
async fn ranked_hits(
    db: &impl ConnectionTrait,
    subs: &[String],
    match_expr: String,
    vehicle_id: Option<i32>,
) -> DomainResult<Vec<SearchHit>> {
    // Dedupe by (kind, id, vehicle_id) in SQL, before the LIMIT: a service
    // matching in its own text and in several line items is one record, and
    // duplicate raw rows must not starve other records out of the capped
    // result. vehicle_id is in the key for the schedule-item arm, where one
    // inherited item fans out to one hit per vehicle. SQLite's
    // bare-columns-with-MIN semantics take title and snippet from the
    // best-ranked row of each group.

    // The CTE must be MATERIALIZED: if SQLite flattens the arms into the
    // aggregate query, bm25() lands outside its FTS cursor and fails with
    // "unable to use function bm25 in the requested context".

    // A shop and the services found through it share one rank, because both
    // arms score the same `fts_shops` row. The shop sorts first among them,
    // so the cap never keeps those services and drops the shop.
    let sql = format!(
        "WITH raw AS MATERIALIZED ({}) SELECT kind, id, vehicle_id, title, snippet, MIN(rank) AS \
         rank FROM raw GROUP BY kind, id, vehicle_id ORDER BY rank ASC, kind = 'shop' DESC, kind \
         ASC, id ASC, vehicle_id ASC LIMIT {LIMIT}",
        subs.join(" UNION ALL ")
    );
    let values: Vec<Value> = match vehicle_id {
        Some(v) => vec![match_expr.into(), v.into()],
        None => vec![match_expr.into()],
    };
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DatabaseBackend::Sqlite,
            &sql,
            values,
        ))
        .await?;

    let mut hits = Vec::new();
    for row in rows {
        hits.push(SearchHit {
            kind: row.try_get("", "kind")?,
            id: row.try_get("", "id")?,
            vehicle_id: row.try_get("", "vehicle_id")?,
            title: row.try_get("", "title")?,
            snippet: row.try_get("", "snippet")?,
            rank: row.try_get("", "rank")?,
            appointment_id: None,
        });
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entities,
        entities::{
            incident::IncidentCategory, service_record_line_item::WorkKind, work_item::JobStatus,
        },
        inputs::part::{NewPart, NewPartContent, PartFilter, UpdatePart},
        services::part,
        test_support::{VehicleFixture, assert_empty, date, test_db},
    };

    async fn seed_vehicle(db: &impl ConnectionTrait, name: &str) -> i32 {
        VehicleFixture::new().name(name).insert_id(db).await
    }

    async fn seed_service(db: &impl ConnectionTrait, vehicle_id: i32, notes: &str) -> i32 {
        entities::service_record::ActiveModel {
            vehicle_id: Set(vehicle_id),
            service_date: Set(date("2026-01-15")),
            description: Set(Some("Front brake job".into())),
            notes: Set(Some(notes.into())),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap()
        .id
    }

    #[tokio::test]
    async fn finds_service_notes_across_all_scopes() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        let sid = seed_service(&db, vid, "replaced brake pads and rotors").await;

        let hits = search(&db, "brake pads", SearchScope::All, None)
            .await
            .unwrap();
        assert!(!hits.is_empty());
        let hit = hits.iter().find(|h| h.kind == "service").unwrap();
        assert_eq!(hit.id, sid);
        assert_eq!(hit.vehicle_id, Some(vid));
        assert_eq!(hit.title, "Front brake job");
        assert!(hit.snippet.contains("brake"));
    }

    #[tokio::test]
    async fn a_shops_name_finds_the_services_it_did() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        let shop_id = crate::test_support::add_shop(&db, "Clovis Volkswagen").await;
        let sid = seed_service(&db, vid, "oil change").await;
        entities::service_record::Entity::update_many()
            .col_expr(
                entities::service_record::Column::ShopId,
                sea_orm::sea_query::Expr::value(shop_id),
            )
            .exec(&db)
            .await
            .unwrap();
        seed_service(&db, vid, "elsewhere").await;

        let hits = search(&db, "clovis", SearchScope::Services, Some(vid))
            .await
            .unwrap();
        assert_eq!(
            hits.iter()
                .map(|h| (h.kind.as_str(), h.id))
                .collect::<Vec<_>>(),
            [("service", sid)]
        );

        // A shop with a long history finds only its newest five services.
        let mut newest = Vec::new();
        for _ in 0..6 {
            let id = seed_service(&db, vid, "another visit").await;
            entities::service_record::Entity::update_many()
                .col_expr(
                    entities::service_record::Column::ShopId,
                    sea_orm::sea_query::Expr::value(shop_id),
                )
                .filter(entities::service_record::Column::Id.eq(id))
                .exec(&db)
                .await
                .unwrap();
            newest.push(id);
        }
        let mut found: Vec<i32> = search(&db, "clovis", SearchScope::Services, Some(vid))
            .await
            .unwrap()
            .iter()
            .map(|h| h.id)
            .collect();
        found.sort_unstable();
        assert_eq!(found, newest[1..]);

        // The cap counts only the searched car's services at the shop.
        let other = seed_vehicle(&db, "Alltrack").await;
        let theirs = seed_service(&db, other, "older visit").await;
        entities::service_record::Entity::update_many()
            .col_expr(
                entities::service_record::Column::ShopId,
                sea_orm::sea_query::Expr::value(shop_id),
            )
            .col_expr(
                entities::service_record::Column::ServiceDate,
                sea_orm::sea_query::Expr::value(date::<chrono::NaiveDate>("2020-01-01")),
            )
            .filter(entities::service_record::Column::Id.eq(theirs))
            .exec(&db)
            .await
            .unwrap();
        let hits = search(&db, "clovis", SearchScope::Services, Some(other))
            .await
            .unwrap();
        assert_eq!(hits.iter().map(|h| h.id).collect::<Vec<_>>(), [theirs]);
    }

    #[tokio::test]
    async fn results_are_rank_ordered() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        seed_service(&db, vid, "replaced brake pads").await;
        seed_service(
            &db,
            vid,
            "brake brake brake pads pads brake fluid flush brake",
        )
        .await;
        entities::incident::ActiveModel {
            vehicle_id: Set(vid),
            occurred_at: Set(Some(crate::dates::local_now().into())),
            category: Set(IncidentCategory::Noise),
            title: Set("Brake squeal".into()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();

        let hits = search(&db, "brake", SearchScope::All, None).await.unwrap();
        assert!(hits.len() >= 3);
        assert!(
            hits.windows(2).all(|w| w[0].rank <= w[1].rank),
            "hits must be ordered by ascending bm25 rank: {hits:?}"
        );
    }

    #[tokio::test]
    async fn vehicle_filter_excludes_other_vehicles() {
        let db = test_db().await;
        let mine = seed_vehicle(&db, "Golf R").await;
        let other = seed_vehicle(&db, "Jetta").await;
        let mine_svc = seed_service(&db, mine, "replaced brake pads").await;
        seed_service(&db, other, "replaced brake pads too").await;

        let hits = search(&db, "brake", SearchScope::All, Some(mine))
            .await
            .unwrap();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|h| h.vehicle_id == Some(mine)));
        assert!(hits.iter().any(|h| h.kind == "service" && h.id == mine_svc));
    }

    #[tokio::test]
    async fn scope_filter_restricts_kinds() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        seed_service(&db, vid, "replaced brake pads").await;
        entities::incident::ActiveModel {
            vehicle_id: Set(vid),
            occurred_at: Set(Some(crate::dates::local_now().into())),
            category: Set(IncidentCategory::Noise),
            title: Set("Brake squeal".into()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();

        let hits = search(&db, "brake", SearchScope::Incidents, None)
            .await
            .unwrap();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|h| h.kind == "incident"));

        let hits = search(&db, "brake", SearchScope::Services, None)
            .await
            .unwrap();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|h| h.kind == "service"));
    }

    #[tokio::test]
    async fn update_trigger_keeps_index_in_sync() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        let sid = seed_service(&db, vid, "flushed coolant").await;

        let mut active: entities::service_record::ActiveModel =
            entities::service_record::Entity::find_by_id(sid)
                .one(&db)
                .await
                .unwrap()
                .unwrap()
                .into();
        active.notes = Set(Some("replaced serpentine belt".into()));
        active.update(&db).await.unwrap();

        let new_hits = search(&db, "serpentine", SearchScope::All, None)
            .await
            .unwrap();
        assert!(new_hits.iter().any(|h| h.kind == "service" && h.id == sid));
        let old_hits = search(&db, "coolant", SearchScope::All, None)
            .await
            .unwrap();
        assert!(!old_hits.iter().any(|h| h.kind == "service" && h.id == sid));
    }

    #[tokio::test]
    async fn delete_removes_from_index() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        let sid = seed_service(&db, vid, "flushed coolant").await;
        entities::service_record::Entity::delete_by_id(sid)
            .exec(&db)
            .await
            .unwrap();
        let hits = search(&db, "coolant", SearchScope::All, None)
            .await
            .unwrap();
        assert!(hits.is_empty());
    }

    #[tokio::test]
    async fn line_item_hits_fold_into_parent_service() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        // Parent notes also match "brake" so the fold must dedupe to one hit.
        let sid = seed_service(&db, vid, "brake service").await;
        entities::service_record_line_item::ActiveModel {
            service_record_id: Set(sid),
            description: Set("OEM brake pad set".into()),
            work_kind: Set(WorkKind::Maintenance),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        entities::service_record_line_item::ActiveModel {
            service_record_id: Set(sid),
            description: Set("brake rotor pair".into()),
            work_kind: Set(WorkKind::Maintenance),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();

        let hits = search(&db, "brake", SearchScope::Services, None)
            .await
            .unwrap();
        let service_hits: Vec<_> = hits
            .iter()
            .filter(|h| h.kind == "service" && h.id == sid)
            .collect();
        assert_eq!(service_hits.len(), 1, "folded hits must dedupe: {hits:?}");
    }

    #[tokio::test]
    async fn every_line_item_of_a_recorded_service_is_searchable() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        let words = ["haldex", "intercooler", "wastegate"];
        let created = crate::services::service_record::create(
            &db,
            vid,
            crate::inputs::service_record::NewServiceRecord {
                service_date: date("2026-03-01"),
                line_items: Some(
                    words
                        .iter()
                        .map(|w| crate::inputs::service_record::NewLineItem {
                            paid_by: None,
                            description: format!("{w} work"),
                            work_kind: WorkKind::Maintenance,
                            quantity: None,
                            unit_cost_cents: None,
                            cost_cents: None,
                        })
                        .collect(),
                ),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        for word in words {
            let hits = search(&db, word, SearchScope::Services, None)
                .await
                .unwrap();
            assert!(
                hits.iter()
                    .any(|h| h.kind == "service" && h.id == created.record.id),
                "no hit for {word}: {hits:?}"
            );
        }
    }

    #[tokio::test]
    async fn duplicate_raw_rows_cannot_starve_other_records_out_of_the_limit() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        // Service A: more matching line items than the whole result cap.
        let sid_a = seed_service(&db, vid, "brake overhaul").await;
        for i in 0..55 {
            entities::service_record_line_item::ActiveModel {
                service_record_id: Set(sid_a),
                description: Set(format!("brake part {i}")),
                work_kind: Set(WorkKind::Maintenance),
                ..Default::default()
            }
            .insert(&db)
            .await
            .unwrap();
        }
        // Service B: a single weak match — must still appear (dedupe happens
        // before the LIMIT, so A's 56 raw rows are one hit, not the whole cap).
        let sid_b = seed_service(&db, vid, "also touched the brake line").await;

        let hits = search(&db, "brake", SearchScope::Services, None)
            .await
            .unwrap();
        assert_eq!(hits.len(), 2, "expected exactly two folded hits: {hits:?}");
        assert!(hits.iter().any(|h| h.id == sid_a));
        assert!(hits.iter().any(|h| h.id == sid_b));
    }

    #[tokio::test]
    async fn finds_vehicle_incident_followup_and_research() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R with unicorn paint").await;
        entities::incident::ActiveModel {
            vehicle_id: Set(vid),
            occurred_at: Set(Some(crate::dates::local_now().into())),
            category: Set(IncidentCategory::Noise),
            title: Set("Turbo whistle".into()),
            description: Set(Some("whistle under boost".into())),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        let crash = entities::incident::ActiveModel {
            vehicle_id: Set(vid),
            category: Set(IncidentCategory::Accident),
            title: Set("rear-ended at a stoplight".into()),
            description: Set(Some("rear-ended at a stoplight".into())),
            occurred_at: Set(Some(date("2026-02-01"))),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        entities::incident_followup::ActiveModel {
            incident_id: Set(crash.id),
            occurred_at: Set(date("2026-02-02")),
            summary: Set("Adjuster approved bumper repair".into()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        let report = entities::research_report::ActiveModel {
            vehicle_id: Set(vid),
            generated_at: Set(date("2026-02-03T00:00:00Z")),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        entities::research_finding::ActiveModel {
            report_id: Set(report.id),
            category: Set(entities::research_finding::FindingCategory::KnownIssue),
            title: Set("Water pump failure".into()),
            description: Set(Some("plastic impeller cracks".into())),
            status: Set(entities::research_finding::FindingStatus::New),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();

        let assert_kind = |hits: &[SearchHit], kind: &str, vid: i32| {
            assert!(
                hits.iter()
                    .any(|h| h.kind == kind && h.vehicle_id == Some(vid)),
                "expected a {kind} hit for vehicle {vid}: {hits:?}"
            );
        };
        let hits = search(&db, "unicorn", SearchScope::All, None)
            .await
            .unwrap();
        assert_kind(&hits, "vehicle", vid);
        let hits = search(&db, "whistle", SearchScope::All, None)
            .await
            .unwrap();
        assert_kind(&hits, "incident", vid);
        let hits = search(&db, "stoplight", SearchScope::All, None)
            .await
            .unwrap();
        assert_kind(&hits, "incident", vid);
        let hits = search(&db, "adjuster bumper", SearchScope::Incidents, None)
            .await
            .unwrap();
        assert_kind(&hits, "incident_followup", vid);
        let hits = search(&db, "impeller", SearchScope::Research, None)
            .await
            .unwrap();
        assert_kind(&hits, "research_finding", vid);
    }

    // A recall and a finding share a table, and each id works only in its
    // own service, so a hit must say which one it found.
    #[tokio::test]
    async fn a_recall_hit_and_a_finding_hit_carry_different_kinds() {
        use crate::{
            entities::research_finding::FindingCategory,
            inputs::finding::NewFinding,
            services::{finding, recall},
            test_support::{seed_recall, seed_vehicle},
        };

        let db = test_db().await;
        let vid = seed_vehicle(&db).await;
        let recall_id = seed_recall(&db, vid, "24V110000", "Fuel pump module").await;
        let finding_id = finding::file(
            &db,
            vid,
            NewFinding {
                category: FindingCategory::KnownIssue,
                title: "Water pump housing leaks".into(),
                description: None,
                source_url: None,
                severity: None,
            },
        )
        .await
        .unwrap()
        .id;

        for scope in [SearchScope::All, SearchScope::Research] {
            let hits = search(&db, "pump", scope, Some(vid)).await.unwrap();
            let mut found: Vec<(&str, i32)> =
                hits.iter().map(|h| (h.kind.as_str(), h.id)).collect();
            found.sort_unstable();
            assert_eq!(
                found,
                vec![("recall", recall_id), ("research_finding", finding_id)]
            );
        }

        // Each kind's id is read by its own service and by no other.
        assert_eq!(
            finding::get(&db, vid, finding_id).await.unwrap().id,
            finding_id
        );
        assert!(finding::get(&db, vid, recall_id).await.is_err());
        let recalls = recall::list(&db, vid).await.unwrap();
        let recall_ids: Vec<i32> = recalls.iter().map(|r| r.finding_id).collect();
        assert_eq!(recall_ids, vec![recall_id]);
    }

    async fn seed_schedule_item(db: &impl ConnectionTrait, vehicle_id: i32, name: &str) -> i32 {
        entities::maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(vehicle_id)),
            name: Set(name.into()),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap()
        .id
    }

    async fn seed_work_item(db: &impl ConnectionTrait, vehicle_id: i32, title: &str) -> i32 {
        entities::work_item::ActiveModel {
            vehicle_id: Set(vehicle_id),
            title: Set(title.into()),
            status: Set(JobStatus::Planned),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap()
        .id
    }

    #[tokio::test]
    async fn finds_schedule_item_by_name() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        let item = seed_schedule_item(&db, vid, "Engine air filter").await;

        let hits = search(&db, "air filter", SearchScope::All, None)
            .await
            .unwrap();
        let hit = hits.iter().find(|h| h.kind == "schedule_item").unwrap();
        assert_eq!(hit.id, item);
        assert_eq!(hit.vehicle_id, Some(vid));
        assert_eq!(hit.title, "Engine air filter");

        // The dedicated scope returns only schedule items.
        let hits = search(&db, "air filter", SearchScope::Maintenance, None)
            .await
            .unwrap();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|h| h.kind == "schedule_item"));
    }

    #[tokio::test]
    async fn inherited_schedule_items_fan_out_per_applicable_vehicle() {
        let db = test_db().await;
        // Platform → template → two vehicles; the platform-level item must
        // surface once per car (each is a distinct Plan → Due destination).
        let platform = entities::platform::ActiveModel {
            name: Set("MQB".into()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        let template = entities::model_template::ActiveModel {
            platform_id: Set(Some(platform.id)),
            model: Set(Some("Golf".into())),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        let mut vids = Vec::new();
        for name in ["Golf R", "GTI"] {
            let id = VehicleFixture::new()
                .name(name)
                .model_template_id(template.id)
                .insert_id(&db)
                .await;
            vids.push(id);
        }
        let item = entities::maintenance_schedule_item::ActiveModel {
            platform_id: Set(Some(platform.id)),
            name: Set("Haldex fluid change".into()),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap()
        .id;

        let hits = search(&db, "haldex", SearchScope::Maintenance, None)
            .await
            .unwrap();
        let mut hit_vids: Vec<_> = hits
            .iter()
            .filter(|h| h.kind == "schedule_item" && h.id == item)
            .map(|h| h.vehicle_id)
            .collect();
        hit_vids.sort_unstable();
        assert_eq!(
            hit_vids,
            vec![Some(vids[0]), Some(vids[1])],
            "one hit per applicable vehicle: {hits:?}"
        );

        // Vehicle-scoped: the same inherited item resolves to just that car.
        let hits = search(&db, "haldex", SearchScope::All, Some(vids[1]))
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].vehicle_id, Some(vids[1]));
    }

    #[tokio::test]
    async fn finds_work_item_by_title() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        let wid = seed_work_item(&db, vid, "Install dogbone insert").await;

        let hits = search(&db, "dogbone", SearchScope::All, None)
            .await
            .unwrap();
        let hit = hits.iter().find(|h| h.kind == "work_item").unwrap();
        assert_eq!(hit.id, wid);
        assert_eq!(hit.vehicle_id, Some(vid));
        assert_eq!(hit.title, "Install dogbone insert");

        let hits = search(&db, "dogbone", SearchScope::Todo, None)
            .await
            .unwrap();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|h| h.kind == "work_item"));
    }

    #[tokio::test]
    async fn vehicle_filter_excludes_planning_hits_of_other_vehicles() {
        let db = test_db().await;
        let mine = seed_vehicle(&db, "Golf R").await;
        let other = seed_vehicle(&db, "Jetta").await;
        let my_item = seed_schedule_item(&db, mine, "Cabin air filter").await;
        seed_schedule_item(&db, other, "Cabin air filter too").await;
        let my_work = seed_work_item(&db, mine, "air ride install").await;
        seed_work_item(&db, other, "air suspension quote").await;

        let hits = search(&db, "air", SearchScope::All, Some(mine))
            .await
            .unwrap();
        assert!(hits.iter().all(|h| h.vehicle_id == Some(mine)));
        assert!(
            hits.iter()
                .any(|h| h.kind == "schedule_item" && h.id == my_item)
        );
        assert!(
            hits.iter()
                .any(|h| h.kind == "work_item" && h.id == my_work)
        );
    }

    #[tokio::test]
    async fn operator_and_quote_injection_never_errors() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, "Golf R").await;
        seed_service(&db, vid, "replaced brake pads").await;

        for query in [
            "brake \"pad",
            "NOT AND (",
            "\"",
            "((( )))",
            "brake OR pads",
            "col:brake",
            "brake*",
            "-brake +pads",
            "\"06K 115\" 562 OR LM*",
            "NOT 06K-115 (562)",
        ] {
            let result = search(&db, query, SearchScope::All, None).await;
            assert!(result.is_ok(), "query {query:?} must not error: {result:?}");
        }
        // Bare operators quoted as terms: matches nothing rather than parsing as syntax.
        assert_empty(
            &search(&db, "NOT AND (", SearchScope::All, None)
                .await
                .unwrap(),
        );
        // "OR" is quoted into a literal term (implicit AND), so this cannot be
        // parsed as an OR-expression: no row contains the token "or" -> empty.
        let hits = search(&db, "brake OR pads", SearchScope::All, None)
            .await
            .unwrap();
        assert!(
            hits.is_empty(),
            "quoted 'OR' must be a literal term, not an operator"
        );
    }

    #[tokio::test]
    async fn empty_query_is_bad_request() {
        let db = test_db().await;
        for q in ["", "   ", "\t\n"] {
            assert!(matches!(
                search(&db, q, SearchScope::All, None).await.unwrap_err(),
                DomainError::BadRequest(_)
            ));
        }
    }

    #[tokio::test]
    async fn missing_vehicle_is_not_found() {
        let db = test_db().await;
        assert!(matches!(
            search(&db, "brake", SearchScope::All, Some(999))
                .await
                .unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    async fn seed_kit(
        db: &DatabaseConnection,
        vehicle_id: i32,
        name: &str,
        item_number: &str,
    ) -> i32 {
        part::record(
            db,
            vehicle_id,
            NewPart {
                name: name.into(),
                part_number: Some("06K115562LM".into()),
                contents: vec![
                    NewPartContent {
                        name: "Oil filter".into(),
                        part_number: Some(item_number.into()),
                        ..Default::default()
                    },
                    NewPartContent {
                        name: "Drain plug".into(),
                        part_number: Some(format!("{item_number} plug")),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .view
        .part
        .id
    }

    #[tokio::test]
    async fn a_part_is_found_by_its_number_and_a_kit_by_its_items() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        let kit = seed_kit(&db, v, "Oil change kit", "HU 7020 z").await;

        let by_number = search(&db, "06K115562LM", SearchScope::All, None)
            .await
            .unwrap();
        assert_eq!(by_number.len(), 1, "{by_number:?}");
        assert_eq!((by_number[0].kind.as_str(), by_number[0].id), ("part", kit));

        // Both items match, and the kit is still one hit.
        let by_item = search(&db, "HU 7020", SearchScope::Parts, None)
            .await
            .unwrap();
        assert_eq!(by_item.len(), 1, "{by_item:?}");
        assert_eq!(by_item[0].id, kit);
        assert_eq!(by_item[0].title, "Oil change kit");
        assert_eq!(by_item[0].vehicle_id, Some(v));

        // Terms must all match within one row, so the kit's name and an
        // item's number together find nothing, as with a service's line items.
        let across = search(&db, "kit 7020", SearchScope::Parts, None)
            .await
            .unwrap();
        assert_empty(&across);
    }

    #[tokio::test]
    async fn the_parts_scope_and_a_vehicle_filter_narrow_the_hits() {
        let db = test_db().await;
        let mine = seed_vehicle(&db, "Daily").await;
        let other = seed_vehicle(&db, "Other").await;
        seed_kit(&db, mine, "Oil change kit", "HU 7020 z").await;
        seed_kit(&db, other, "Oil change kit", "HU 7020 z").await;
        seed_work_item(&db, mine, "Oil change kit for spring").await;

        let parts = search(&db, "kit", SearchScope::Parts, None).await.unwrap();
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!(parts.iter().all(|h| h.kind == "part"));
        let filtered = search(&db, "7020", SearchScope::Parts, Some(mine))
            .await
            .unwrap();
        assert_eq!(filtered.len(), 1, "{filtered:?}");
        assert_eq!(filtered[0].vehicle_id, Some(mine));
    }

    #[tokio::test]
    async fn editing_a_kit_changes_what_finds_it() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        let kit = seed_kit(&db, v, "Oil change kit", "HU 7020 z").await;
        let items: Vec<i32> = part::list(&db, v, PartFilter::default()).await.unwrap()[0]
            .contents
            .iter()
            .map(|c| c.id)
            .collect();

        part::correct(
            &db,
            v,
            kit,
            UpdatePart {
                add_contents: vec![NewPartContent {
                    name: "Crush washer".into(),
                    part_number: Some("N0138157".into()),
                    ..Default::default()
                }],
                remove_contents: items,
                ..Default::default()
            },
        )
        .await
        .unwrap();

        assert_empty(&search(&db, "7020", SearchScope::Parts, None).await.unwrap());
        let added = search(&db, "N0138157", SearchScope::Parts, None)
            .await
            .unwrap();
        assert_eq!(added.len(), 1, "{added:?}");

        part::delete(&db, v, kit).await.unwrap();
        assert_empty(&search(&db, "kit", SearchScope::Parts, None).await.unwrap());
        assert_empty(
            &search(&db, "N0138157", SearchScope::Parts, None)
                .await
                .unwrap(),
        );
    }

    #[test]
    fn number_key_keeps_only_upper_case_letters_and_digits() {
        assert_eq!(number_key("06k 115-562.lm"), "06K115562LM");
        assert_eq!(number_key("5Q0\u{a0}129\u{2013}620 (b)#"), "5Q0129620B");
        assert_eq!(number_key("- . /"), "");
        // A letter with a diacritic is a different letter.
        assert_ne!(number_key("\u{d6}123"), number_key("123"));
        assert_eq!(number_key("\u{f6}123"), "\u{d6}123");
    }

    #[test]
    fn query_number_keys_covers_every_run_of_words_that_has_a_digit() {
        let keys = query_number_keys("oil filter 06K 115 562 LM");
        assert!(keys.contains("06K115562LM"), "{keys:?}");
        assert!(keys.contains("115562"), "{keys:?}");
        assert!(!keys.contains("OILFILTER"), "{keys:?}");

        assert_eq!(query_number_keys("G 13"), HashSet::from(["G13".to_owned()]));
        // Two characters, or no digit: nothing is compared as a number.
        assert!(query_number_keys("N9").is_empty());
        assert!(query_number_keys("brake pads").is_empty());
        assert!(query_number_keys("- . /").is_empty());

        // A number after many other words is still read.
        let late = format!("{} 06K 115562LM", vec!["oil"; 20].join(" "));
        assert!(query_number_keys(&late).contains("06K115562LM"));

        // A run is at most MAX_NUMBER_RUN_WORDS words long.
        let spread = ["1"; MAX_NUMBER_RUN_WORDS + 2].join(" ");
        let longest = query_number_keys(&spread)
            .iter()
            .map(String::len)
            .max()
            .unwrap();
        assert_eq!(longest, MAX_NUMBER_RUN_WORDS);
    }

    async fn seed_part(
        db: &DatabaseConnection,
        vehicle_id: i32,
        name: &str,
        number: &str,
        oe_number: Option<&str>,
    ) -> i32 {
        part::record(
            db,
            vehicle_id,
            NewPart {
                name: name.into(),
                part_number: Some(number.into()),
                oe_part_number_replaced: oe_number.map(Into::into),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .view
        .part
        .id
    }

    #[tokio::test]
    async fn a_part_number_matches_however_it_is_spaced() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        let packed = seed_part(&db, v, "Oil filter", "06K115562LM", None).await;
        let spaced = seed_part(&db, v, "Air filter", "5Q0 129 620 B", None).await;
        let dotted = seed_part(&db, v, "Pads", "13.0460-2788.2", None).await;

        let ids = |hits: &[SearchHit]| hits.iter().map(|h| h.id).collect::<Vec<_>>();
        for (query, want) in [
            ("06K 115 562 LM", packed),
            ("06k-115-562-lm", packed),
            ("5Q0129620B", spaced),
            ("5q0.129.620.b", spaced),
            ("13046027882", dotted),
            ("13.0460 2788.2", dotted),
            ("\"06K115562LM\"", packed),
        ] {
            let hits = search(&db, query, SearchScope::Parts, None).await.unwrap();
            assert_eq!(ids(&hits), vec![want], "query {query:?}: {hits:?}");
        }
    }

    #[tokio::test]
    async fn the_replaced_oe_number_and_a_kit_item_match_however_spaced() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        let oe = seed_part(&db, v, "Aftermarket pads", "BP1234", Some("1K0 698 151 A")).await;
        let kit = seed_kit(&db, v, "Oil change kit", "HU 7020 z").await;

        let by_oe = search(&db, "1K0698151A", SearchScope::Parts, None)
            .await
            .unwrap();
        assert_eq!(by_oe.len(), 1, "{by_oe:?}");
        assert_eq!(by_oe[0].id, oe);

        let by_item = search(&db, "HU7020z", SearchScope::Parts, None)
            .await
            .unwrap();
        assert_eq!(by_item.len(), 1, "{by_item:?}");
        assert_eq!(
            (by_item[0].id, by_item[0].title.as_str()),
            (kit, "Oil change kit")
        );
        assert_eq!(by_item[0].vehicle_id, Some(v));
    }

    #[tokio::test]
    async fn a_number_hit_leads_and_a_part_found_twice_is_one_hit() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        let kit = seed_kit(&db, v, "Oil change kit", "HU 7020 z").await;

        // The exact text matches through FTS and through the number arm.
        let hits = search(&db, "06K115562LM", SearchScope::All, None)
            .await
            .unwrap();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].id, kit);
        assert_eq!(hits[0].rank, NUMBER_MATCH_RANK);
    }

    #[tokio::test]
    async fn a_kit_found_by_its_own_number_and_an_item_shows_its_own_number() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        // The kit's number and its first item's number are the same part number.
        let kit = seed_kit(&db, v, "Oil change kit", "06K 115 562 LM").await;

        let hits = search(&db, "06K115562LM", SearchScope::Parts, None)
            .await
            .unwrap();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].id, kit);
        assert_eq!(hits[0].snippet, "06K115562LM");
    }

    #[tokio::test]
    async fn a_part_found_by_number_leads_even_when_other_words_match_nothing() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        seed_kit(&db, v, "Oil change kit", "HU 7020 z").await;
        let coolant = seed_part(&db, v, "Coolant", "G 13", None).await;

        let hits = search(&db, "drain plug G 13", SearchScope::All, None)
            .await
            .unwrap();
        assert_eq!(hits[0].id, coolant, "{hits:?}");
        assert_eq!(hits[0].snippet, "G 13");
    }

    #[tokio::test]
    async fn a_number_query_respects_the_vehicle_filter_and_scope() {
        let db = test_db().await;
        let mine = seed_vehicle(&db, "Daily").await;
        let other = seed_vehicle(&db, "Other").await;
        let own = seed_part(&db, mine, "Oil filter", "06K115562LM", None).await;
        seed_part(&db, other, "Oil filter", "06K115562LM", None).await;
        seed_service(&db, mine, "fitted 06K 115 562 LM").await;

        let filtered = search(&db, "06K 115 562 LM", SearchScope::Parts, Some(mine))
            .await
            .unwrap();
        assert_eq!(filtered.len(), 1, "{filtered:?}");
        assert_eq!((filtered[0].id, filtered[0].vehicle_id), (own, Some(mine)));

        let both = search(&db, "06K 115 562 LM", SearchScope::Parts, None)
            .await
            .unwrap();
        assert_eq!(both.len(), 2, "{both:?}");

        let services = search(&db, "06K115562LM", SearchScope::Services, None)
            .await
            .unwrap();
        assert!(services.iter().all(|h| h.kind != "part"), "{services:?}");
    }

    #[tokio::test]
    async fn stored_numbers_with_any_separator_are_found_by_the_packed_form() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        let nbsp = seed_part(&db, v, "Air filter", "5Q0\u{a0}129\u{a0}620\u{a0}B", None).await;
        let dash = seed_part(&db, v, "Pads", "1K0\u{2013}698\u{2013}151 (A)", None).await;
        let short = seed_part(&db, v, "Coolant", "G 13", None).await;

        for (query, want) in [("5Q0129620B", nbsp), ("1K0698151A", dash), ("G13", short)] {
            let hits = search(&db, query, SearchScope::Parts, None).await.unwrap();
            assert_eq!(hits.len(), 1, "query {query:?}: {hits:?}");
            assert_eq!(hits[0].id, want);
        }
    }

    #[tokio::test]
    async fn a_number_inside_a_longer_query_finds_the_part_or_kit() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        let part = seed_part(&db, v, "Oil filter", "06K115562LM", None).await;
        let kit = seed_kit(&db, v, "Oil change kit", "HU 7020 z").await;

        let by_part = search(&db, "oil filter 06K 115 562 LM", SearchScope::Parts, None)
            .await
            .unwrap();
        assert!(by_part.iter().any(|h| h.id == part), "{by_part:?}");
        let by_item = search(&db, "Mann HU7020z", SearchScope::Parts, None)
            .await
            .unwrap();
        assert_eq!(by_item.len(), 1, "{by_item:?}");
        assert_eq!(by_item[0].id, kit);
    }

    #[tokio::test]
    async fn a_kit_item_number_respects_the_vehicle_filter() {
        let db = test_db().await;
        let mine = seed_vehicle(&db, "Daily").await;
        let other = seed_vehicle(&db, "Other").await;
        let kit = seed_kit(&db, mine, "Oil change kit", "HU 7020 z").await;
        seed_kit(&db, other, "Oil change kit", "HU 7020 z").await;

        let hits = search(&db, "HU7020z", SearchScope::Parts, Some(mine))
            .await
            .unwrap();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!((hits[0].id, hits[0].vehicle_id), (kit, Some(mine)));
    }

    #[tokio::test]
    async fn a_short_or_digitless_query_does_not_match_by_number() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        seed_part(&db, v, "Oil filter", "ABC123", None).await;
        seed_part(&db, v, "Wipers", "WIPER", None).await;

        // "A1 2 3" keys to A123, which is not ABC123.
        assert_empty(
            &search(&db, "A1 2 3", SearchScope::Parts, None)
                .await
                .unwrap(),
        );
        // No digit, so "wi per" is not read as the number WIPER.
        assert_empty(
            &search(&db, "wi per", SearchScope::Parts, None)
                .await
                .unwrap(),
        );
    }

    async fn seed_need(db: &DatabaseConnection, vehicle_id: i32, job: i32, name: &str) -> i32 {
        crate::services::need::add(
            db,
            vehicle_id,
            job,
            crate::inputs::need::NewNeed {
                name: name.into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id
    }

    async fn seed_option(
        db: &DatabaseConnection,
        vehicle_id: i32,
        need: i32,
        description: &str,
        number: Option<&str>,
    ) -> i32 {
        crate::services::need::add_option(
            db,
            vehicle_id,
            need,
            crate::inputs::need::NewOption {
                description: description.into(),
                part_number: number.map(Into::into),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id
    }

    async fn seed_appointment(
        db: &DatabaseConnection,
        vehicle_id: i32,
        purpose: &str,
        notes: Option<&str>,
        shop: Option<i32>,
    ) -> i32 {
        crate::services::appointment::create(
            db,
            vehicle_id,
            crate::inputs::appointment::NewAppointment {
                purpose: purpose.into(),
                notes: notes.map(Into::into),
                shop: shop.map(crate::inputs::shop::ShopChoice::Id),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id
    }

    async fn seed_todo(db: &DatabaseConnection, vehicle_id: i32, title: &str) -> i32 {
        crate::services::todo::add(
            db,
            vehicle_id,
            crate::inputs::todo::NewTodo {
                title: title.into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id
    }

    async fn seed_shop_service(db: &DatabaseConnection, vehicle_id: i32, shop: i32) -> i32 {
        let id = seed_service(db, vehicle_id, "visit").await;
        entities::service_record::Entity::update_many()
            .col_expr(
                entities::service_record::Column::ShopId,
                sea_orm::sea_query::Expr::value(shop),
            )
            .filter(entities::service_record::Column::Id.eq(id))
            .exec(db)
            .await
            .unwrap();
        id
    }

    // The pairs are sorted, so a test compares two sets of records whatever
    // order they come in.
    fn records(list: &[(&str, i32)]) -> Vec<(String, i32)> {
        let mut found: Vec<(String, i32)> =
            list.iter().map(|(k, i)| ((*k).to_owned(), *i)).collect();
        found.sort_unstable();
        found
    }

    fn kinds_and_ids(hits: &[SearchHit]) -> Vec<(String, i32)> {
        let found: Vec<(&str, i32)> = hits.iter().map(|h| (h.kind.as_str(), h.id)).collect();
        records(&found)
    }

    #[tokio::test]
    async fn a_needs_name_its_reason_and_an_options_text_find_the_job() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Golf R").await;
        let job = seed_work_item(&db, v, "Engine mounts").await;
        let need = seed_need(&db, v, job, "Dogbone insert").await;
        crate::services::need::update(
            &db,
            v,
            need,
            crate::inputs::need::UpdateNeed {
                supplied_by: Some(Some(entities::part::Supplier::Shop)),
                decision_reason: Some(Some("the shop keeps it in stock".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        seed_option(&db, v, need, "Motorsport dogbone insert", None).await;

        for query in ["dogbone", "stock", "motorsport"] {
            let hits = search(&db, query, SearchScope::All, None).await.unwrap();
            assert_eq!(hits.len(), 1, "query {query:?}: {hits:?}");
            assert_eq!(
                (hits[0].kind.as_str(), hits[0].id, hits[0].vehicle_id),
                ("work_item", job, Some(v))
            );
            assert_eq!(hits[0].title, "Engine mounts");
            assert!(
                hits[0].snippet.to_lowercase().contains(query),
                "query {query:?}: {hits:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_appointment_is_found_by_its_purpose_and_notes_and_a_todo_by_its_title() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Golf R").await;
        let visit =
            seed_appointment(&db, v, "Spring service", Some("drop off Saturday"), None).await;
        let todo = seed_todo(&db, v, "Bring the spare key").await;

        for query in ["spring", "saturday"] {
            let hits = search(&db, query, SearchScope::All, None).await.unwrap();
            assert_eq!(
                kinds_and_ids(&hits),
                records(&[("appointment", visit)]),
                "{query:?}"
            );
            assert_eq!(hits[0].title, "Spring service");
            assert_eq!(hits[0].vehicle_id, Some(v));
        }
        let hits = search(&db, "spare key", SearchScope::All, None)
            .await
            .unwrap();
        assert_eq!(kinds_and_ids(&hits), records(&[("todo", todo)]));
        assert_eq!(hits[0].title, "Bring the spare key");
        assert_eq!(hits[0].vehicle_id, Some(v));
    }

    #[tokio::test]
    async fn a_shops_name_finds_the_shop_beside_its_services() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Golf R").await;
        let shop = crate::test_support::add_shop(&db, "Clovis Volkswagen").await;
        let service = seed_shop_service(&db, v, shop).await;

        let hits = search(&db, "clovis", SearchScope::All, None).await.unwrap();
        assert_eq!(
            kinds_and_ids(&hits),
            records(&[("service", service), ("shop", shop)])
        );
        // The shop and its service share one rank, and the shop leads.
        let hit = &hits[0];
        assert_eq!(hit.kind, "shop");
        assert_eq!(hit.vehicle_id, None);
        assert_eq!(hit.title, "Clovis Volkswagen");
    }

    #[tokio::test]
    async fn a_todo_hit_names_its_appointment() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Golf R").await;
        let visit = seed_appointment(&db, v, "Spring service", None, None).await;
        let on_visit = crate::services::todo::add(
            &db,
            v,
            crate::inputs::todo::NewTodo {
                title: "Bring the spare key".into(),
                appointment_id: Some(visit),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id;
        let loose = seed_todo(&db, v, "Find the spare wheel lock").await;

        let hits = search(&db, "spare", SearchScope::Todo, None).await.unwrap();
        let appointment_of = |id| hits.iter().find(|h| h.id == id).unwrap().appointment_id;
        assert_eq!(appointment_of(on_visit), Some(visit));
        assert_eq!(appointment_of(loose), None);
        // Only a to-do on an appointment serializes the key.
        let keyed: Vec<bool> = [on_visit, loose]
            .into_iter()
            .map(|id| {
                let hit = hits.iter().find(|h| h.id == id).unwrap();
                serde_json::to_value(hit)
                    .unwrap()
                    .get("appointment_id")
                    .is_some()
            })
            .collect();
        assert_eq!(keyed, [true, false]);

        // An appointment hit is not a to-do and carries no such key.
        let hits = search(&db, "spring", SearchScope::Todo, None)
            .await
            .unwrap();
        assert_eq!(kinds_and_ids(&hits), records(&[("appointment", visit)]));
        assert_eq!(hits[0].appointment_id, None);
    }

    // The update triggers keep each index in step: the old words leave it and
    // the new ones enter.
    #[tokio::test]
    async fn an_edited_option_appointment_or_todo_is_found_by_its_new_text() {
        use sea_orm::sea_query::Expr;

        let db = test_db().await;
        let v = seed_vehicle(&db, "Golf R").await;
        let job = seed_work_item(&db, v, "Mounts").await;
        let need = seed_need(&db, v, job, "Insert").await;
        let option = seed_option(&db, v, need, "Motorsport puck", None).await;
        let visit = seed_appointment(&db, v, "Service", Some("Drop off Saturday"), None).await;
        let todo = seed_todo(&db, v, "Bring the receipt").await;

        entities::need_option::Entity::update_many()
            .col_expr(
                entities::need_option::Column::Description,
                Expr::value("Billet bushing"),
            )
            .filter(entities::need_option::Column::Id.eq(option))
            .exec(&db)
            .await
            .unwrap();
        entities::appointment::Entity::update_many()
            .col_expr(
                entities::appointment::Column::Notes,
                Expr::value("Collect on Tuesday"),
            )
            .filter(entities::appointment::Column::Id.eq(visit))
            .exec(&db)
            .await
            .unwrap();
        entities::todo::Entity::update_many()
            .col_expr(
                entities::todo::Column::Title,
                Expr::value("Bring the voucher"),
            )
            .filter(entities::todo::Column::Id.eq(todo))
            .exec(&db)
            .await
            .unwrap();

        for gone in ["motorsport", "saturday", "receipt"] {
            assert_empty(&search(&db, gone, SearchScope::All, None).await.unwrap());
        }
        for (word, record) in [
            ("billet", ("work_item", job)),
            ("tuesday", ("appointment", visit)),
            ("voucher", ("todo", todo)),
        ] {
            let hits = search(&db, word, SearchScope::All, None).await.unwrap();
            assert_eq!(kinds_and_ids(&hits), records(&[record]), "{word}");
        }
    }

    #[tokio::test]
    async fn each_scope_keeps_its_own_kinds_of_the_checklist_and_shops() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Golf R").await;
        let shop = crate::test_support::add_shop(&db, "Alpine Motors").await;
        let service = seed_shop_service(&db, v, shop).await;
        let job = seed_work_item(&db, v, "Alpine trip prep").await;
        let visit = seed_appointment(&db, v, "Alpine trip check", None, Some(shop)).await;
        let todo = seed_todo(&db, v, "Alpine chains").await;

        for (scope, want) in [
            (SearchScope::Shops, records(&[("shop", shop)])),
            (
                SearchScope::Todo,
                records(&[("appointment", visit), ("todo", todo), ("work_item", job)]),
            ),
            (SearchScope::Services, records(&[("service", service)])),
            (
                SearchScope::All,
                records(&[
                    ("appointment", visit),
                    ("service", service),
                    ("shop", shop),
                    ("todo", todo),
                    ("work_item", job),
                ]),
            ),
        ] {
            let hits = search(&db, "alpine", scope, None).await.unwrap();
            assert_eq!(kinds_and_ids(&hits), want, "scope {scope:?}");
        }
    }

    #[tokio::test]
    async fn the_vehicle_filter_keeps_another_cars_checklist_out() {
        let db = test_db().await;
        let mine = seed_vehicle(&db, "Golf R").await;
        let other = seed_vehicle(&db, "Jetta").await;
        for v in [mine, other] {
            let job = seed_work_item(&db, v, "Mounts").await;
            let need = seed_need(&db, v, job, "Dogbone insert").await;
            seed_option(&db, v, need, "Motorsport insert", None).await;
            seed_appointment(&db, v, "Dogbone visit", None, None).await;
            seed_todo(&db, v, "Order the dogbone").await;
        }

        for query in ["dogbone", "motorsport"] {
            let hits = search(&db, query, SearchScope::All, Some(mine))
                .await
                .unwrap();
            assert!(!hits.is_empty(), "{query:?}");
            assert!(
                hits.iter().all(|h| h.vehicle_id == Some(mine)),
                "{query:?}: {hits:?}"
            );
        }
        let hits = search(&db, "dogbone", SearchScope::Todo, Some(mine))
            .await
            .unwrap();
        let mut kinds: Vec<&str> = hits.iter().map(|h| h.kind.as_str()).collect();
        kinds.sort_unstable();
        assert_eq!(kinds, ["appointment", "todo", "work_item"]);
    }

    #[tokio::test]
    async fn with_a_vehicle_filter_a_shop_is_found_only_through_that_cars_records() {
        let db = test_db().await;
        let mine = seed_vehicle(&db, "Golf R").await;
        let other = seed_vehicle(&db, "Jetta").await;
        let serviced = crate::test_support::add_shop(&db, "Garage Serviced").await;
        let booked = crate::test_support::add_shop(&db, "Garage Booked").await;
        let theirs = crate::test_support::add_shop(&db, "Garage Theirs").await;
        seed_shop_service(&db, mine, serviced).await;
        seed_appointment(&db, mine, "Inspection", None, Some(booked)).await;
        seed_shop_service(&db, other, theirs).await;
        seed_appointment(&db, other, "Inspection", None, Some(theirs)).await;

        let hits = search(&db, "garage", SearchScope::Shops, Some(mine))
            .await
            .unwrap();
        assert_eq!(
            kinds_and_ids(&hits),
            records(&[("shop", serviced), ("shop", booked)])
        );
        assert!(hits.iter().all(|h| h.vehicle_id.is_none()), "{hits:?}");

        let hits = search(&db, "garage", SearchScope::Shops, Some(other))
            .await
            .unwrap();
        assert_eq!(kinds_and_ids(&hits), records(&[("shop", theirs)]));

        let hits = search(&db, "garage", SearchScope::Shops, None)
            .await
            .unwrap();
        assert_eq!(hits.len(), 3, "{hits:?}");
    }

    #[tokio::test]
    async fn an_options_number_finds_the_job_after_a_part_and_ahead_of_text() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Daily").await;
        let part = seed_part(&db, v, "Oil filter", "06K115562LM", None).await;
        let job = seed_work_item(&db, v, "Oil change").await;
        let need = seed_need(&db, v, job, "Filter").await;
        seed_option(&db, v, need, "OEM filter", Some("06K 115 562 LM")).await;
        let service = seed_service(&db, v, "fitted 06K115562LM").await;

        let hits = search(&db, "06K115562LM", SearchScope::All, None)
            .await
            .unwrap();
        assert_eq!(
            hits.iter()
                .map(|h| (h.kind.as_str(), h.id))
                .collect::<Vec<_>>(),
            [("part", part), ("work_item", job), ("service", service)],
            "{hits:?}"
        );
        assert!((hits[1].rank - (NUMBER_MATCH_RANK + 3.0)).abs() < f64::EPSILON);
        assert_eq!(hits[1].snippet, "06K 115 562 LM");
        assert_eq!(hits[1].title, "Oil change");

        // The todo scope finds the job by the number, and the parts scope
        // does not.
        let todo = search(&db, "06K115562LM", SearchScope::Todo, None)
            .await
            .unwrap();
        assert_eq!(kinds_and_ids(&todo), records(&[("work_item", job)]));
        let parts = search(&db, "06K115562LM", SearchScope::Parts, None)
            .await
            .unwrap();
        assert_eq!(kinds_and_ids(&parts), records(&[("part", part)]));
    }

    #[tokio::test]
    async fn an_options_number_respects_the_vehicle_filter() {
        let db = test_db().await;
        let mine = seed_vehicle(&db, "Daily").await;
        let other = seed_vehicle(&db, "Other").await;
        let mut jobs = Vec::new();
        for v in [mine, other] {
            let job = seed_work_item(&db, v, "Oil change").await;
            let need = seed_need(&db, v, job, "Filter").await;
            seed_option(&db, v, need, "OEM filter", Some("06K 115 562 LM")).await;
            jobs.push(job);
        }

        let hits = search(&db, "06K115562LM", SearchScope::Todo, Some(mine))
            .await
            .unwrap();
        assert_eq!(kinds_and_ids(&hits), records(&[("work_item", jobs[0])]));
        assert_eq!(hits[0].vehicle_id, Some(mine));
    }

    #[tokio::test]
    async fn a_deleted_need_or_todo_leaves_the_index() {
        let db = test_db().await;
        let v = seed_vehicle(&db, "Golf R").await;
        let job = seed_work_item(&db, v, "Mounts").await;
        let need = seed_need(&db, v, job, "Dogbone insert").await;
        seed_option(&db, v, need, "Motorsport insert", None).await;
        let todo = seed_todo(&db, v, "Bring the spare key").await;

        crate::services::need::delete(&db, v, need).await.unwrap();
        crate::services::todo::delete(&db, v, todo).await.unwrap();
        for query in ["dogbone", "motorsport", "spare"] {
            assert_empty(&search(&db, query, SearchScope::All, None).await.unwrap());
        }
    }
}
