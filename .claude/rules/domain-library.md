---
paths:
  - "glovebox-shared/**"
---

# Domain library (`glovebox-shared/src/`)

**`db.rs`**: `db::connect(path)` is the only place a SQLite connection is opened. It creates the
parent directory, uses WAL mode with foreign keys enforced and a 5-second busy timeout (the MCP
server and the web page open the same file at once), and runs `Migrator::up()`. It refuses to open
a database that records a migration this binary does not contain, with a message to rebuild. Each
binary opens through `db::connect_as` with its `db::Program`, so the message names that program's
rebuild step. The check runs only at start, so the upgrade order in `docs/claude-desktop/README.md`
matters.

**`backup.rs`**: `db::connect` copies a database that already holds data to `backups/` beside it
(`VACUUM INTO`, so the copy is consistent while another process writes) before any pending
migration runs. Otherwise it copies once per calendar day, at open and from an hourly task
(`backup::spawn_daily`) so a server that runs for weeks is covered, and only when the database
holds a vehicle. `prune` keeps the newest 14, the newest of every month and the largest file, so
copies of an emptied database cannot push out the last good one. A backup that fails stops the
open only when a migration is pending. To restore: quit Claude Desktop, move the current
`data/glovebox.db`, `-wal` and `-shm` files somewhere outside `data/backups/`, and copy a backup
to `data/glovebox.db`. The backups share a disk with the database, so they do not protect against
losing the directory or the machine.

**The database holds the owner's real records and there is no recipe that deletes it.** Never
delete, reset or overwrite `data/glovebox.db`, and never run a command against it to see what the
command does. Tests use `test_db()` or a temporary directory.

**Entities** (`entities/`): Hand-written `DeriveEntityModel` structs. Parent entities declare
`has_many` relations; junction tables have `via()` impls.

**Inputs** (`inputs/`): Plain domain input structs (`New*`/`Update*`) consumed by service
functions.

**Services** (`services/`): One module per domain (`vehicle`, `service_record`, `part`, `incident`,
`work_item`, `appointment`, `need`, `todo`, `undo`, `order`, `schedule`, `recall`, `research`, `finding`, `shop`, `wear`, ...) of free functions taking `db: &impl
ConnectionTrait` first and returning `DomainResult<T>`. Composite reads: `upcoming` (the
`whats_coming` answer: reminders, warranties, budget, milestone, wear, planned work, recalls, open findings, open incidents), `reminders`,
`budget`, `milestone` (the 10,000-mile service the car is due for and the items due by it, and `milestone::retrospect`, a passed mark read back from the services, for its page and, through `milestone::passed_milestones` and `milestone::list_passed`, for the `list_passed_milestones` tool, which loads the car's records once and judges each mark from them, over every mark `all_passed_marks` lists and not the newest `PASSED_MARKS_SHOWN` the History tab links), `costs`, `activity`, `search`, `work_sheet` (an appointment's sheet for the mechanic), `service_detail` (one service with its schedule items' names and the split of its total, for its page), `vehicle_detail` (`head`: one vehicle with its last odometer reading and the estimate for today, for the strip every page of a car shows; `history`: its recent activity, its wear readings, its schedule's interval changes, its passed milestones and every appointment in `appointment::history` order, for its History tab), `history` (every service of a vehicle oldest first and the parts installed on it, for the printable history), `disclosures` (a vehicle's accidents, open incidents and open recalls, with only the fields its page prints, for the printable disclosures), `parts_history` (every part of a vehicle grouped by status, each with the job it was bought for, for the parts page), and `checklist` (the checklist for an appointment, an
unscheduled job or one job, the past decisions across vehicles, and a car's Open work and Coming
up tabs, `open_work` and `coming_up`, which `home` returns together for every car that is not
archived; the MCP tools and the web page both render it), and `waiting` (what is not yet on an
appointment: due maintenance, planned jobs, open recalls and open incidents, for the Open work
tab). `whats_coming` lists each open appointment.
`seed::demo` fills an empty database with made-up data for two cars. The first, `Demo GTI`,
exercises every need stage and every
section of the pages: a purchase date and a year of odometer readings (so reminders are a mix and
the mileage is an estimate), a shop invoice with a covered line, open and resolved incidents
(one dated to a month and one with no date), a note, an open recall, a year of brake and tire wear readings, a hand-closed appointment with a
done job, a cancelled one, a replaced battery, its own warranty ended at its mileage bound and a
water pump's coverage in force about 950 miles short of its bound. The second, `Demo Alltrack`, has a VIN, a
plate, odometer readings, a service at the same shop with a fitted part, an open appointment whose
job has two needs, a planned job, a to-do and an open incident on no appointment, and two front
pad readings. It is created after every record of the first, so the first car's ids do not depend
on it. The text of its records carries the word `wagon` (`seed::SECOND_CAR_WORD`), which no record of the first
car and neither car's own fields hold, so a test finds a record shown on the wrong car's page by
searching for it; only the odometer reading its service logs has no text. `seed::demo(db, today)` counts
every date from the day it is given (`need::decide_on` and `need::return_part_on` take the day
too), so the CLI passes `services::today()` and a web test passes `common::today()`. A write
whose day, counted from `today`, falls after the machine's day is refused, as it is for any
caller.
`vin_decode` and `nhtsa` make the only network calls, through one shared client
(`nhtsa::get`). A recall lookup drops the model's last word until NHTSA lists the name, within
one time budget for the whole lookup, and `check_recalls` names a broader line it asked about in
`searched_model`. Each recall stores the line it was last found under
(`research_findings.searched_model`, NULL for the car's own model and on recalls only), every
read built from `recall::RecallWithStatus`, `RecallRef` or `WaitingRecall` carries it (a search
hit does not), and the web page prints `recall::line_note` under such a recall
(`docs/adr/0023-recalls-are-looked-up-by-model-line.md`).

**Units** (`units.rs`): `units::Measure` is a length as the shop wrote it (a value and a
`wear_reading::LengthUnit`: `mm`, `in_32`, `in`). It compares through `Measure::mm`, the
length in millimeters, and serializes as `value`, `unit` and `text` (`7/32 in`). `units.rs` holds
the only conversion factors; a units crate waits until a second kind of quantity is recorded.

**Money** (`money.rs`): `money::parse_dollars` reads a dollar amount the owner typed into whole
cents, and `money::format_cents` prints cents as dollars. The web forms and the checklist's
sentences use them.

**Errors** (`error.rs`): `DomainError::{NotFound, Invalid{field,message}, BadRequest, Db, Internal}`
with the `DomainResult<T>` alias.

**Migrations** (`migration/`): one squashed schema migration (`m20261112_000001_initial_schema`),
one seed migration (`m20261112_000002_seed_vw_mqb`: the VW MQB platform, the Golf GTI and
Alltrack templates and their schedule items), the job checklist migration
(`m20261113_000001_job_checklist`: appointments, needs, options and to-dos, additive only),
`m20261113_000002_option_choice_history` (an option's `chosen_reason` and `chosen_on`),
`m20261114_000001_typed_dates`, which refuses to finish while a date column holds a value that is
not a real `YYYY-MM-DD`, because such a row could not be read,
`m20261114_000002_utc_timestamps`, which rewrites every stamp as RFC 3339 and removes the
`datetime('now')` column defaults by editing the stored table definitions, and
`m20261114_000003_work_item_link_foreign_keys`, which gives a job's `schedule_item_id`,
`research_finding_id` and `incident_id` an `ON DELETE SET NULL` foreign key the same way, after
clearing any id that names a missing row, and `m20261115_000001_vocabulary_values`, which changes
nothing and refuses to finish while a vocabulary column holds a value outside its list, and
`m20261117_000001_work_item_quotes`, which gives a job `quoted_by`, `quoted_on` and
`quote_service_id` (an `ON DELETE SET NULL` key added with the column), and
`m20261118_000001_part_contents`, which adds a kit's items (`part_contents`, cascading with the
part), and `m20261118_000002_parts_search`, which adds the FTS5 indexes `fts_parts` and
`fts_part_contents` and fills them from the stored rows, and
`m20261119_000001_part_life_cycle_checks`, which refuses to finish while a part's install,
replacement or return details do not fit its status or it was received before it was bought, and
then adds those rules to `parts` as CHECK constraints (`schema::add_checks`), and
`m20261119_000002_need_decision_checks`, which does the same for a need's choice, date and reason
and an option's rejection and kept choice, and makes the chosen option's key `ON DELETE
RESTRICT`, and `m20261119_000003_appointment_ending_check`, which refuses to finish while an
appointment is both closed and cancelled and then adds that rule as a CHECK, and
`m20261119_000004_single_row_checks`, which does the same for a job's completing service, a
service's dates and shop, a service reading's source, a schedule item's override and a research
finding's status, and `m20261120_000001_job_schedule_links`, which removes each stored schedule
link that repeats the schedule item of a job the same service completes, and
`m20261120_000002_job_incident_links`, which does the same for a stored `resolved` incident link
that repeats a completed job's incident, and `m20261120_000003_incident_resolved_by_hand`, which
adds `incidents.resolved_by_hand`, marks each resolved incident that no service resolves and adds a
CHECK that only a resolved incident carries it, and `m20261121_000001_shops_search`, which adds
the FTS5 index `fts_shops`, and `m20261121_000002_shops_from_names`, which moves every stored
`shop_name` into the shop directory (a trailing `(…)` holding a digit is the address), sets each row's `shop_id`
and adds a CHECK that `shop_name` stays NULL on services and appointments, and
`m20261124_000001_drop_unused_columns`, which drops both `shop_name` columns with those checks,
`research_reports.summary`, `raw_data` and `notes`, and `vehicle_attributes.superseded_by` with
its foreign key, builds `fts_service_records` again over `description` and `notes`, and adds
`idx_service_records_shop`, and `m20261124_000002_finding_vocabularies`, which rewrites a
finding's category or severity or a report's type that differs from a listed value only by ASCII
case or surrounding spaces, turns a blank severity or report type into NULL, refuses to finish
while a column holds any other value, and adds a CHECK per column, and `m20261125_000001_recall_model_line`, which adds
`research_findings.searched_model` with a CHECK that only a recall carries it, and
`m20261126_000001_wear_readings`, which adds `wear_readings` (component, axle, the value and unit
as written, an optional stated limit) and the part tag `parts.wears_component` and
`parts.wears_axle` with a CHECK that a brake tag names an axle and a tire tag none, and
`m20261202_000001_schedule_interval_changes`, which adds `schedule_interval_changes` (a schedule
item's old and new intervals, the day and a reason, cascading with the item) and
`maintenance_schedule_items.next_due_on`, `next_due_stated_on` and `is_renewal`, with CHECK constraints that
both dates are set or both NULL and that a date or the renewal flag sits only on a vehicle's own
item, and `m20261204_000001_checklist_search`, which adds the FTS5 indexes `fts_job_needs`,
`fts_need_options`, `fts_appointments` and `fts_todos` and fills them from the stored rows, and
`m20261204_000002_deleted_records`, which adds `deleted_records` (a kept delete's vehicle, kind,
record id and rows as JSON, cascading with the vehicle), and
`m20261210_000001_incident_date_unknown`, which drops NOT NULL from `incidents.occurred_at` by
editing the stored table definition, and `m20261210_000002_service_owner_share`, which adds
`service_records.owner_paid_cents` with a CHECK that it is at least zero, needs a total and stays
at or below it, and `m20261211_000001_part_received_flag`, which adds `parts.received` (NOT NULL,
false), sets it where `received_on` is stored and adds a CHECK that a day sits only on a received
part, and `m20261211_000002_job_incidents`, which adds `work_item_incidents` (the incidents a job
addresses, cascading with either side), copies every `work_items.incident_id` into it and drops
that column, and `m20261211_000003_vehicle_warranties`, which adds `vehicle_warranties` (one row
per warranty, cascading with the vehicle, with CHECK constraints that a row has a bound, a mileage above zero
and a start not after its end), copies each vehicle's stored warranty into a row covering
`Vehicle`, a stored mileage of zero or less copied as no bound, and drops `vehicles.warranty_expires_on`
and `warranty_expires_miles`, and `m20261211_000004_shop_predecessor`, which adds `shops.predecessor_shop_id`
(`ON DELETE SET NULL`, with an index and a CHECK that a shop is not its own predecessor).
`m20261211_000005_part_install_basis` adds `parts.install_basis` and `parts.install_verified_on`
with CHECK constraints that the basis is one of three values, sits only on an installed or replaced part, and
that a verified day goes only with `owner_verified`, and sets nothing on stored parts, and
`m20261211_000006_service_document_kind`, which adds `service_records.document_kind` and
`service_records.estimated_total_cents` with CHECK constraints that the kind is one of three
values and the estimate is at least zero, and sets nothing on stored services,
and `m20261211_000007_orders`, which adds `orders` (seller, number, day, subtotal,
tax, shipping and total) and `order_lines` (cascading with the order, with a vehicle key that has
no delete action, a part key that is `ON DELETE SET NULL` and unique where set, and a CHECK that
a line with a part has a vehicle). They run on startup.

**Test harness** (`test_support.rs`): `test_db()` is an in-memory SQLite database with migrations
applied. It is compiled under `#[cfg(any(test, feature = "test-support"))]`; `glovebox-mcp` uses it
through a dev-dependency with the `test-support` feature.
`race_pools()` and `race(&pools, |i, db| ...)` run an operation twice on each of three pools; a
race test must fail when `services::begin_write` is swapped for a plain `BEGIN`.
