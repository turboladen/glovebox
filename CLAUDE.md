# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What Is This

Car maintenance tracker, used through Claude Desktop and a local web page. A Rust cargo workspace
with four crates: `glovebox-shared` (the domain library: SeaORM 2.0 + SQLite), `glovebox-mcp` (an rmcp stdio
server with domain-verb tools and read-only `glovebox://` resources), `glovebox-cli` (the
`glovebox` command the owner runs by hand) and `glovebox-web` (a local page for working a job
checklist). Claude Desktop launches the `glovebox-mcp` binary itself, so that server needs no
babysitting; the web page runs only while the owner serves it with `just web`. The question the
app answers: given what has been done to the car, its mileage and its age, what maintenance is
coming, when, how much will it cost, and what parts are worth buying and bringing to the shop, and
for each job, whether every part it needs has been decided, ordered and received.
The design is in `docs/adr/0006-claude-desktop-over-mcp-is-the-main-interface.md` and
`docs/adr/0007-a-jobs-checklist-tracks-every-need.md`, and the Desktop
setup and project prompt are in `docs/claude-desktop/`.

## Commands

```bash
just install              # Install the MCP server as ~/.cargo/bin/glovebox-mcp, where Claude Desktop runs it (`cargo install --path glovebox-mcp --locked --force`)
                          # it refuses a checkout that is not `main` or has uncommitted changes outside `.beads/` (docs/adr/0036-claude-desktop-runs-an-installed-server.md)
cargo build --workspace
cargo test --workspace    # Unit tests live in glovebox-shared services; MCP tests in glovebox-mcp/tests
cargo test -p glovebox-shared test_name           # One service-level test
cargo test -p glovebox-mcp --test rehearsal       # One MCP integration test file

just ci                   # Everything CI runs: nightly fmt-check, layering, typos, audit, clippy, docs, build, test
                          # (often over 2 minutes: give the Bash call a 600000 ms timeout)
                          # the docs step denies warnings: a public doc linking to a private item fails it
just ci > target/ci.log 2>&1; echo exit=$?   # keep the real exit code; a pipe reports the last command's
cargo test --workspace --locked 2>&1 | rg 'test result' | awk '{p+=$4; f+=$6} END{print p, f}'   # passed and failed totals
rg 'test result' target/ci.log | awk '{p+=$4; f+=$6} END{print p, f}'   # the same totals from the CI log; a second test run in one Bash call passes the 600 s limit
just fmt                  # cargo +nightly fmt — rustfmt.toml uses nightly-only options (it also rewraps `///` text, so run it after editing docs); plain `cargo fmt` passes locally but CI's format job will fail
                          # it rewraps long string literals too (`format_strings`): re-read a tool `description` before editing it again
                          # to script an edit of a `description`: join the literal (drop each ` \`-newline and the indent after it), edit, write it back on one line, run `just fmt`
                          # to prove a `description` changed by one sentence only, compare the joined text of `git show main:<file>` and the working file; `--word-diff` is unreadable there
                          # it runs `cargo +$GLOVEBOX_NIGHTLY` (plain `nightly` when unset); CI sets a dated nightly in ci.yml and installs it
                          # through dtolnay/rust-toolchain@master with a `toolchain:` input, because that action has no dated ref
just check-layering       # Layering gate only (scripts/check-layering.sh)
just audit                # RustSec advisories for the locked dependencies; .cargo/audit.toml lists the accepted ones
                          # it denies a yanked crate, on `main` too: `cargo update -p <crate>`, land that as its own PR first,
                          # and cherry-pick it onto a branch that needs a green audit meanwhile
                          # `just ci` runs it before clippy and the tests, so a new advisory ends the run there with no test totals
just backup               # Copy the current environment's database to data/backups/ now (glovebox backup)
just reset-env test       # Delete the named non-live environment's database files (glovebox reset --env test)
just seed test            # Fill the named non-live environment with made-up demo data (glovebox seed --env test)
                          # it refuses an environment that already holds a vehicle: `just reset-env <name>` first
just web                  # Serve the live page on 127.0.0.1:4827 and open it; `just web test` serves data/glovebox-test.db on 4828
                          # live, or any environment with `GLOVEBOX_DB_PATH` set, is refused off `main`, because the page migrates the database it opens
# Visual checks: `just seed <name>` then `just web <name>`; Playwright screenshots must go under .playwright-mcp/ (git-ignored), not the scratchpad
# For an agent's check, serve without opening a tab: `GLOVEBOX_ENV=test cargo run --quiet --release -p glovebox-web` in the background,
# and stop it with `kill $(lsof -tiTCP:4828 -sTCP:LISTEN)`
# "Address already in use" from `just web <name>` is an earlier server: `lsof -nP -iTCP:4828 -sTCP:LISTEN` names it
# To preview beside the owner's `just web test`, seed another environment and serve it with `GLOVEBOX_WEB_PORT=4829`
# The templates and the stylesheet are compiled in: rebuild and restart the server to see a change to either
# A size or alignment bug is settled by measuring (`getBoundingClientRect` through `browser_evaluate`) at 1200 and 1500 wide
# The content security policy blocks `fetch` inside `browser_evaluate`: navigate to each page and measure it there
# To see how a page reads with the owner's own records (the demo seed's two cars are made up), copy the newest backup to the scratchpad, serve it with
# `GLOVEBOX_ENV=test GLOVEBOX_DB_PATH=<copy> target/release/glovebox-web`, and delete the copy afterwards
# The column layout starts above 1200 px: screenshot at 1500 wide for it, and at 1200 for the stacked rows
# In a worktree, `just seed <name>` writes that worktree's own data/, and screenshots still land in the main checkout's .playwright-mcp/

cargo clippy --workspace --all-targets --locked -- -D warnings   # Rust lints, tests included (the CI gate; pedantic is set in Cargo.toml)

# Merging PRs: gate on parsed `gh pr checks` output showing zero pending/failed —
# `--watch` exits 0 when it races a run that hasn't registered yet
# After `gh run watch` exits, `all-checks` can still read pending for a few seconds: poll `gh pr checks` until nothing is pending
# Run `gh pr merge <N> --squash --delete-branch` as its own command; from inside the branch's
# worktree it leaves the local branch, so remove the worktree and `git branch -D` from the main checkout
# Run from another checkout, it removes the branch's worktree and local branch itself: join cleanup steps with `;`, not `&&`
# Agent worktrees live in .claude/worktrees/ and stay locked while the agent's process lives:
# `git worktree unlock <path>` before `git worktree remove --force <path>`
# Review fixes go back to the worktree agent that wrote the branch (a message to its name resumes it with its context),
# as a numbered list that says which commit of the stack each fix folds into
# A branch stacked on a squash-merged PR: `git rebase --onto origin/main origin/<merged-branch>`
# `/code-review <branch>` can leave that branch's worktree on a detached HEAD: check it out again
# A forked `/code-review <branch>` runs in the session's current directory: start it from that branch's worktree so it can run the tests
# A forked `/code-review` that answers `(none)` found nothing
# Parallel agent branches: cherry-pick each onto a branch from main, merge one at a time, rebase the next and
# rerun `just ci`; a struct that gained a field on one branch breaks a full struct literal on another
# Tell a worktree agent to build with `--locked` and leave `Cargo.lock` alone; a lockfile bump rides into a feature commit otherwise
# After review fixes that add a section or move a judgment into shared code, run a second, lighter `/code-review` round
# Conflicts use diff3 markers (`merge.conflictstyle=diff3`): a scripted resolution must drop the `|||||||` base section too
# PRs from one session that share files (`base.html`, `view.rs`, `vehicle_detail.rs`, CLAUDE.md) go up as a stack, not as
# independent PRs: build each branch on the one below, then `gh stack init <lower> <upper>`, `gh stack link <lower-pr> <upper-pr>`
# and `gh stack merge <top-pr> --yes --squash`; the merge leaves the remote branches, so `git push origin --delete` them after
# Merging the bottom PR of a registered stack makes GitHub rebase the upper branches onto `main` and retarget the next PR:
# `git fetch`, then move each local branch to its remote head before committing to it
# After rebasing one branch onto another, a read one adds meets the data the other adds (a renewal on the milestone page):
# `just ci` runs the seed tests that catch it, so read a failure there as a rule to decide and not as a count to update
# A conflict inside a tool `description` is a rewrapped string: take one side, add the other side's sentence, and run `just fmt`
# A new key on a serialized read fails the tests that pin the whole reply (`serde_json::json!({...})`); update them with the key
# A script that inserts a function above another inserts it above that function's `///` lines, or the doc attaches to the new function
# An agent that amends after a forked `/code-review` can commit on the detached HEAD the review left, off its branch: before trusting
# its hand-back, run `git grep <a name the fix adds> refs/heads/<branch>`, and carry a stranded fix over with
# `git diff <branch> <stranded-commit> | git apply --3way`
# While several agents build at once, `just ci` passes the 600 s foreground limit: start it in the background and read target/ci.log
# A stack of more than two PRs: list every PR number bottom to top in one `gh stack link --remote origin <n>...`; sending the
# list again with new numbers at its end appends them
# Rebasing a branch that adds a migration onto another that adds one: give it the next number, raise its test's `BEFORE` count,
# and keep both branches' sentences in this file's Migrations paragraph and one "new migrations go after" line
# A branch that adds an MCP tool adds its name to `EXPECTED_TOOLS` in `glovebox-mcp/tests/reads.rs`; a rebase onto another
# such branch keeps both sets of names
# Read an implementer's commit message before pushing its branch: the comment rules apply to it, and a message says what the
# code does, never what it did before
# After a whole stack is squash-merged, `git diff --quiet origin/main <top-branch>` proves `main` holds the tree that was reviewed
# When that diff is not empty, read `git diff --stat`: a dependency bump merged meanwhile changes only `Cargo.lock`
# `gh run watch` on `main` after a stack merge can outlast the 600 s foreground limit: start it in the background
# To check what a Desktop session wrote today, the owner runs `just backup` (the daily copy predates the day's writes);
# read the new file with `sqlite3 "file:<backup>?mode=ro&immutable=1"`, which needs no scratch copy and writes nothing
# To assess a Desktop reply the owner pastes, recompute each sum and day count it states before reading the records
```

## Environment

`GLOVEBOX_ENV` names the environment (`live` by default). `live` uses `data/glovebox.db`, and any
other name such as `test` uses `data/glovebox-<name>.db` (`glovebox_shared::env::resolve`).
`GLOVEBOX_DB_PATH` overrides the path only, and `GLOVEBOX_WEB_PORT` overrides the web port (4827 for
`live`, 4828 otherwise). `RUST_LOG` sets the tracing filter (default `info`). The Claude Desktop
config snippets set an absolute `GLOVEBOX_DB_PATH`. No command deletes the live database;
`glovebox reset` and `glovebox seed` refuse `live`. `glovebox-web` reads the same variables as the
MCP server, and its `--open` flag opens the browser.

## Architecture

### Workspace layout

- **`glovebox-shared/`** (lib crate `glovebox_shared`) — the transport-agnostic domain:
  `src/{db.rs,backup.rs,env.rs,dates.rs,money.rs,units.rs,vocab.rs,seed.rs,entities,migration,services,inputs,error.rs,test_support.rs}`. All SQL, validation
  and business logic live here. It never depends on axum or rmcp.
- **`glovebox-mcp/`** (lib crate `glovebox_mcp` plus the `glovebox-mcp` binary) — the thin MCP
  surface. Every tool body is argument struct → shared-service call → serialize, with one
  `DomainError → MCP` mapping helper. `src/main.rs` serves `GloveboxMcp` over stdio.
- **`glovebox-cli/`** (lib crate `glovebox_cli` plus the `glovebox` binary) — `backup`,
  `reset --env <name>` and `seed --env <name>`, with `run` callable in process from tests. The
  last two refuse `live` and build the file name themselves.
- **`glovebox-web/`** (lib crate `glovebox_web` plus the `glovebox-web` binary) — an axum and askama
  server that renders the checklist. `src/pages.rs` holds the fifteen page handlers (the Garage page, a car's five tabs, its printable service history, its printable disclosures, a passed milestone, appointment, job, work sheet, a service's page, the shops list and a shop's page), `src/actions.rs`
  the form posts, `src/view.rs` the view structs, `src/guard.rs` the request guard and the content
  security policy, and `templates/` the askama templates.
- `scripts/check-layering.sh` (run by CI and `just ci`) keeps axum and rmcp out of `glovebox-shared`
  and SeaORM out of `glovebox-web`, refuses a transaction in `glovebox-shared/src/services`
  opened any way but `services::begin_write`, and refuses a query or an `ActiveModel` in
  `glovebox-mcp/src/handler`.

### Domain library (`glovebox-shared/src/`)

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

### MCP surface (`glovebox-mcp/`)

**Transport:** stdio only. **Stdout carries only protocol frames**, so every diagnostic goes to
stderr (`tracing_subscriber` is installed with a stderr writer before anything else runs).
`tests/stdio.rs` spawns the binary and fails if stdout carries anything but JSON-RPC frames. Never
add a `println!` to this crate or to code it calls.

**Tools** (`src/handler/*.rs`, one `#[tool_router]` impl per area, combined in `handler/mod.rs`),
named as things a person would say:

- `vehicles.rs`: `list_vehicles`, `get_vehicle`, `add_vehicle`, `update_vehicle`, `delete_vehicle`,
  `archive_vehicle`, `unarchive_vehicle`, `log_mileage`, `list_mileage`, `delete_mileage`,
  `list_model_templates`, `list_vehicle_attributes`, `decode_vin`, `add_warranty`,
  `list_warranties`, `update_warranty`, `delete_warranty`
- `services.rs`: `record_service`, `link_service_to_maintenance`, `list_services`,
  `correct_service`, `delete_service`
- `parts.rs`: `record_part`, `list_parts`, `correct_part`, `delete_part`
- `orders.rs`: `record_order`, `list_orders`, `get_order`, `update_order`, `add_order_line`,
  `update_order_line`, `delete_order_line`, `delete_order`
- `incidents.rs`: `log_incident`, `save_note`, `list_incidents`, `update_incident`,
  `add_incident_followup`, `update_incident_followup`, `delete_incident_followup`,
  `delete_incident`
- `planning.rs`: `plan_work`, `list_planned_work`, `whats_coming`, `update_planned_work`,
  `delete_planned_work`
- `checklist.rs`: `plan_appointment`, `update_appointment`, `list_appointments`,
  `delete_appointment`, `get_checklist`, `get_work_sheet`, `past_decisions`, `add_need`, `update_need`, `delete_need`,
  `add_need_option`, `update_need_option`, `delete_need_option`, `mark_need_ordered`,
  `link_part_to_need`, `mark_need_received`, `return_part`, `add_todo`, `update_todo`,
  `delete_todo`
- `schedule.rs`: `list_schedule`, `list_passed_milestones`, `add_schedule_item`,
  `update_schedule_item`, `dismiss_schedule_item`, `restore_schedule_item`
- `recalls.rs`: `check_recalls`, `list_recalls`, `set_recall_status`, `file_research_finding`,
  `list_research_findings`, `get_research_finding`, `update_research_finding`,
  `delete_research_finding`
- `reads.rs`: `guide`, `summarize_recent_activity`, `search_records`, `cost_summary`,
  `get_service`, `get_incident`
- `shops.rs`: `list_shops`, `add_shop`, `get_shop`, `update_shop`, `merge_shops`, `delete_shop`
- `wear.rs`: `record_wear_reading`, `list_wear_readings`, `correct_wear_reading`,
  `delete_wear_reading`
- `undo.rs`: `list_deleted`, `undo_delete`

A change to what a tool asks or refuses updates every copy of the rule: the tool `description`, the
field docs in `src/schemas*`, the guide topic under `glovebox-mcp/guides/` (which restates them for
Desktop), the project prompt for a rule of its opening steps, and the ADR that decided it. `rg` the
rule's key phrase across `glovebox-mcp` and `docs/` to find them. The `guide` tool serves each
topic's text (`src/guide.rs`, compiled in with `include_str!`), and the tool a kind of work starts
with names the topic to read first; the prompt's topic list and the `guide` description say when to
read each topic in the same words. `docs/claude-desktop/glovebox-project-prompt.md` holds only the
role, the opening steps, the topic list and the ground rules, within 8,000 characters, because
Desktop caps project instructions at 16,000 (`tests/reads.rs` checks the length and the topics;
`docs/adr/0035-the-server-serves-its-workflow-guides.md`). A conversation reads only the guide for
its task, so a rule two kinds of work need is stated in both guides, as the quote rule is in
`filing_an_invoice` and `fixing_mistakes`. The `importing_a_history` topic covers a stack of old
documents and sends the client to `filing_an_invoice` for each one.

Inputs are schemars-derived structs in `src/schemas/`, one module per handler file with the same
name (`schemas/vehicles.rs` holds the inputs `handler/vehicles.rs` uses), and `src/schemas.rs`
holds what more than one area uses (`EmptyParams`, `VehicleParams`, `PartContentInput`, the
`nullable` deserializer and the shop argument helpers) and re-exports every module; their doc
comments become the LLM-visible field descriptions. `Parameters<T>` defers deserialize errors
so malformed arguments come back as actionable tool errors, not bare JSON-RPC `-32602`s, and
reads them through `serde_path_to_error`, so the error names the argument at fault. The
wrapper is named `Parameters` so the `#[tool]` macro derives the input schema from it; do not add
an `input_schema` attribute. The wrapper's `JsonSchema` impl inlines every subschema, because Claude
Desktop does not resolve `$ref` (it hides the nested fields from the model and sends the object as
a JSON string); the tools-list test fails if a reference survives. A `Parameters` type must not
refer to itself. A `correct_*` or
`update_*` input uses `Option<Option<T>>`: an absent key leaves the field alone, and an explicit
`null` clears it. An argument that edits a list by item, such as `correct_part`'s `add_contents`
and `remove_contents`, is a plain `Option<Vec<T>>`, and `null` there changes nothing. Every input struct, nested ones included, carries
`#[serde(deny_unknown_fields)]`, so an argument the tool does not define is a tool error that names
it. Serde does not support it together with `#[serde(flatten)]`, so input structs never flatten.
A reply list the client is told to ask the owner about (`open_incidents`) is an `Option<Vec<T>>`:
`[]` when the call looked and found none, and absent when it did not look. A description or guide
that tells the client to add to a list an update REPLACES says to send every stored value plus the
new one. A guide step that deletes the records a reply lists says which of them: `kept_part_ids`
also holds parts recorded before the service.

**`record_service` is transactional.** One call writes the service, its lines, its parts and every
link (schedule items, work items, recalls, incidents) in one transaction. One bad id fails the call
and commits nothing. Re-recording an existing `invoice_ref` for the vehicle returns the stored
record with `already_recorded: true` and a `message` and writes nothing (both keys appear only
on that path). That check is per vehicle: a new record whose `invoice_ref` a service of
another vehicle holds is written, and its reply lists that service in `invoice_on_other_vehicles`
(absent otherwise), as does a `correct_service` reply when the call sets an `invoice_ref`. Both replies answer a short form by default (`service_record::ShortServiceReply`, built from the
full read by `ServiceRecordWithLinks::into_reply` with a `detail::Detail`): the headline figures, a
`line_item_count`, the ids of the parts, jobs, schedule items, incidents, recalls and wear readings
it holds, and every follow-up key of the full read with the same presence rule. `detail: "full"`
answers the whole read, and `get_service` reads it later. A key added to the full read's follow-ups
goes into the short form too: `ShortServiceReply::KEYS` and the test in `service_record/reply.rs`
fail otherwise (`docs/adr/0044-a-service-write-answers-in-a-short-form.md`). A part write that stores an `order_ref` other parts hold, on any vehicle and compared without ASCII case or surrounding spaces, tabs and line breaks, lists them in `same_order_parts` (`part::SameOrderPart`; `record_part`, `correct_part` when it sets the reference, `mark_need_ordered` and the inline parts of `record_service`, which leave out the parts the call created): it is not an error and the client asks the owner whether the new part is one of them
(`docs/adr/0038-a-document-is-matched-to-its-car.md`). `list_vehicles` carries each car's VIN and plate, and the prompt's opening
step and the `filing_an_invoice` guide tell the client to match a document to a car by them
(`docs/adr/0038-a-document-is-matched-to-its-car.md`). Completing planned work happens by naming
`work_item_ids` in `record_service`, or in `correct_service` for a service already recorded.
A service satisfies the schedule items its `service_schedule_links` rows name (the ones an invoice
named) and the schedule item of each job it completes, which is read from the job and never
stored as a link. Every reader goes through `schedule::links_of_services` or
`schedule::links_to_items`, and a write that stores a link, completes a job or changes a completed
job's schedule item ends with `schedule::drop_links_jobs_bring`, so an item named beside its job
follows the job; deleting a completed job keeps the item as a stored link
(`docs/adr/0017-a-jobs-schedule-item-is-read-from-the-job.md`).
A job lists the incidents it addresses in `work_item_incidents`, and every job read carries
`incident_ids` (`work_item::Job`; `work_item::incidents_by_job` loads them in one query). A job's
incidents are read from the job the same way, each on its own (`incident::resolvers_of_services`,
`incident::resolvers_of_incidents`; `docs/adr/0046-a-job-addresses-several-incidents.md`), but a
stored `resolved` link means the invoice named the incident and stays when the job is taken off,
so that incident stays resolved; `update_incident`
stores no link for a service only a job brings, and `correct_service` stores the invoice's naming
through `resolved_incident_ids`, with `named_by_invoice` on each resolved incident of a service read
(`docs/adr/0018-a-jobs-incident-is-read-from-the-job.md`).
An incident the owner marked resolved by hand carries `resolved_by_hand`, so `did_not_happen`
leaves it resolved and the refusal never names it (`incident::set_resolution` is the one writer, and `done_another_way` marks an incident too;
`docs/adr/0019-an-incident-records-a-resolution-by-hand.md`).
The refusal also leaves out an incident another service still resolves, since neither answer
changes it (`incident::resolved_by_service` drops both kinds).
Every service read carries `lines_total_cents`, and a `note` when the total differs from it (the
kinds are `maintenance`, `mod`, `repair`, `inspection`, `recall`, `fee` and `discount`; payers
are `self`, `insurance`, `third_party` and `manufacturer`). A `discount` line (a coupon, a dealer
discount or a labor credit) never has an amount above zero, and no other kind is checked for sign
(`docs/adr/0043-a-discount-is-its-own-line-kind.md`). A line may carry its own `paid_by`
(`service_record::effective_payer` gives the line's own value, else the service's), and
`cost_summary` judges out-of-pocket and covered amounts per line. Every line in a service read also
carries `effective_paid_by` (its own `paid_by`, else the service's; the stored `paid_by` stays
null when inherited). `total_cost_cents` is the invoice's grand total across all lines, including
lines someone else paid for, and a covered line's `cost_cents` is the value the invoice shows for
that work (zero or omitted when it shows none); the owner's share is the total minus the covered
lines. A service may instead state the owner's share (`owner_paid_cents`, for an insurer or a
service contract that paid less a flat deductible): `costs::out_of_pocket_per_service` returns
that figure whatever the lines say, `covered_work` lists a service whose share is below its
total, and `by_work_kind` leaves the lines of such a service in `unsplit_cents`, naming the
service in `services_with_owner_share`
(`docs/adr/0042-a-service-states-the-owners-share.md`). A service records the kind of
document it came from (`document_kind`: `invoice`, `work_order` or `receipt`, NULL when not
recorded) and the total that document prints as an estimate (`estimated_total_cents`, zero or
more). The two figures are independent: a service may hold an estimate and a total, and no write
clears one because of the other. No sum counts an estimate (not a total, `lines_total_cents`, the
owner's share, the cost summary or the forecast); each entry of `services_without_total` carries
the kind and the estimate when set, and `without_total_note` says how many listed services have
an estimate. `invoice_ref` holds the document's number and never a word that names its kind
(`docs/adr/0052-a-service-records-its-document-kind.md`). `cost_summary`'s `covered_work` lists the services with covered work, each with
`covered_by_others_cents` and `out_of_pocket_cents` (the covered figures sum to the summary's
`covered_cents`). A service with no total adds nothing to those figures and, when someone else performed it, is listed in
`services_without_total` (a service the owner performed has no invoice and is never listed;
`CostSummary::without_total_note` words the floor). `miles_covered` (the highest odometer reading minus the earliest service or
reading, dated by `history_starts_on`) is the base of the per-1,000-miles figure, which stays null
until the records cover 1,000 miles (`costs::MIN_MILES_FOR_COST_PER_1000`).

`list_services`, `list_parts` and `list_incidents` answer with a bare array, newest first
(service date, `created_at` and `occurred_at`, each with the id as the tiebreak), and take
`limit`, which is applied after the other filters and refused at zero (`services::validate_limit`).
`list_parts` answers a `part::ShortPart` row by default (`id`, `name`, `part_number`, `status`,
`status_on`, `order_ref` and `warranty`, each left out when empty) and the whole `ListedPart` for
`detail: "full"` (`part::list_detail_on`, `detail::Detail`); `PartFilter` also takes
`installed_service_id` and `order_ref` (the `same_order_parts` comparison), both applied in SQL
(`docs/adr/0040-a-list-of-parts-answers-with-a-short-row.md`).
Incidents are ordered and cut in memory by `dates::newest_first_key` (a date counts as the end
of its day, month or year, and an unknown date comes last), because the stored text of a bare day
sorts below every time on that day, a month's below its days and NULL below every date; the
activity feed loads them the same way. Their filters are `inputs` structs
(`ServiceFilter`, `PartFilter`, `IncidentFilter`); `ServiceFilter::work_kind` keeps a service with
any line of that kind, and a `shop_id` that names no shop is `NotFound`. `cost_summary` takes an
inclusive `from` and `to` (`costs::summary_in` with a `costs::CostRange`; `from` after `to` is
`Invalid`). A ranged summary counts the services dated inside the range and the parts whose
purchase date, else install date, falls inside it. Its `miles_covered` runs from the latest
reading dated on or before `from` (the earliest reading inside the range when none is that early)
to the highest reading dated on or before `to`, so a year's costs are not divided by only the
miles between that year's readings. `by_work_kind` sums the counted lines per `WorkKind`, each
line judged by `service_record::effective_payer`; its split by payer is by line and is not
comparable with the summary's top-level split.

An incident's followups are added, corrected and deleted one at a time (`incident::create_followup`,
`update_followup`, `delete_followup`). A correction or a delete names the vehicle, the incident and
the followup, and a followup of another incident or another vehicle is the same `NotFound` as one
that does not exist. A blank summary is `Invalid` on both writes, and a blank `contact_method`,
`contact_with` or `notes` is stored as absent. A followup has no `updated_at`, and the `fts_incident_followups` triggers keep
search in step with both writes.

**Job checklist.** An appointment groups jobs (`work_items`) and to-dos for one shop trip, a job
lists needs, and a need lists researched options. A need's stage (`undecided`, `to_order`,
`shop_supplies`, `ordered`, `received`, `installed`) is derived by `need::stage` and never stored;
the first matching row wins, so a linked part decides the stage, and a part that is installed or
replaced reads `installed`. An appointment reads `done` when
it has jobs and every one is done or dropped. Only `cancelled` and a hand-closed date are stored,
never both, and `appointment::Ending` writes them (reopening hand-closed appointments in bulk
only clears `closed_on`). Closing is refused while a job is still planned, and cancelling
unassigns them. A closed or cancelled
appointment therefore never holds a planned job: when a job on one returns to `planned` (its
service is deleted, or its status is set back), a hand-closed appointment opens again and a
cancelled one lets the job go to the unscheduled pool (`appointment::settle_reopened_jobs`).
The `delete_service`, `correct_service` and `update_planned_work` replies name the appointment that
reopened, the jobs that left a cancelled one and the schedule items that stopped counting from the
service. A quote for work not done is a planned job with
`quote_service_id` naming the invoice it came with, which lists it in `quoted_work_items`;
`delete_service` keeps such a quote and names it in `quotes_unlinked`
(`docs/adr/0012-a-quote-is-planned-work.md`). Re-recording the service does not close the appointment again.
Beside the status, `appointment::phase` reads an open appointment as `planning` (no date),
`booked` (before its date) or `in_shop` (from its date on). Every summary carries it and the web
pills show it, but no rule keys on it. The readers that build summaries take `today` for it
(`docs/adr/0015-an-appointment-shows-its-phase.md`).
Deleting a service, or correcting its `part_ids` as work that did not happen, also unlinks from its
need every shop-supplied part the service stops installing that goes back to purchased; a part a later service replaced
keeps its status and its need. `correct_part` setting an installed or replaced part to
`purchased` clears its install and replace details and fills an empty `received_on` from the
install date, so its need reads received; it refuses a shop-supplied part, install or
replacement details sent in the same call, and a cleared receipt. A part's status and its
install, replacement and return columns are written only through `part::PartState`, which
`part::Fitting` (a correction) and `part::NewFitting` (a new part) move: install details need
`installed` or `replaced`, replacement details need `replaced`, a replaced part goes back to
`installed` only when the same call clears its replacement date and odometer, and a service that
installs a replaced part clears them. How the owner knows an installed or replaced part is on the car is one fact, `part::HowKnown`
(`NotRecorded`, `InvoiceListsPart`, `InvoiceMentionsCustomerParts` or `OwnerVerified` on an optional
day), a field of `Install` that `PartState::write` stores as `parts.install_basis` and
`install_verified_on`, so a part that comes off the car loses it and a replaced part keeps it. A basis
on a part that is not on the car is `Invalid` on `install_basis`, and a verified day with another
basis is `Invalid` on `install_verified_on`. `correct_part` and `record_part` take both keys;
`record_service` takes `install_basis` on each inline part and `fitted_parts_basis` for `part_ids`,
and `correct_service` takes `fitted_parts_basis`, never `owner_verified`, which only `correct_part`
stores. No tool chooses a basis for the owner (`docs/adr/0050-a-part-records-how-its-install-is-known.md`).
Whether a part has arrived is one fact, `part::Receipt`
(`NotReceived`, or `Received` on a day or on `Arrival::UnknownDay`), which only `Receipt::write`
stores, as `parts.received` beside `received_on`: a part the owner holds with no known arrival day is
received with no day, and `need::stage` and every other reader of the fact go through
`Receipt::of`. An unknown day never replaces a known one in `mark_need_received` or
`link_part_to_need`; only `correct_part` does. `mark_need_received` and `link_part_to_need` take `received_on` as a day or
`unknown`, left out it is today, and `correct_part` takes a day, `unknown` or null (not
received); every part read carries `received` beside `received_on`
(`docs/adr/0045-a-part-can-be-received-on-an-unknown-day.md`). No write sets `received_on` before
`purchase_date`. `delete_service` refuses a service that recorded work as done
(jobs, installed parts, resolved incidents, recalls) until `completed_work` says whether that
work did not happen, which undoes it, or was done another way, which keeps it and drops only the
invoice. `correct_service` asks the same when its `work_item_ids`, `part_ids` or
`recall_finding_ids` leave out a completed job, a fitted part or a performed recall, and a job
added to `work_item_ids` must be planned. `docs/adr/0005-deleting-a-service-asks-what-happened.md`
records why. A need is
open when `need::counts_as_open` says so (an open stage on a planned job); every open-needs count
uses it. Rejecting or ruling out a chosen option keeps the need's reason and date on the option as
`chosen_reason` and `chosen_on` until the option is chosen again, and `past_decisions` lists both
kinds under `rejected`, so it still reports them. Choosing the option a need
already has keeps `decided_on`. A need's chosen option, decision date and reason are written only
through `need::Decision` (`supplied_by` stays its own column): a choice always carries its date, and a need with no chosen option holds
a `decision_reason` only while the shop supplies it. `need::update` refuses a new reason otherwise,
and moving the need off `shop` drops the stored one, even when the same call sends it back.
Clearing a choice the need does not have keeps its reason. The database refuses to delete an
option a need has chosen, so `delete_option` clears the choice first. The web
decision form sends back the reason it showed, so with no option chosen an unedited reason counts
as none sent, and the form goes through `need::update_with_choice` like `update_need`.
`mark_ordered` claims the need with a conditional write as the first statement of its transaction,
so two orders at once create one part, and its default cost
is the option's unit price times the need's quantity (`need::order_cost_cents`). `update_need` and
`update_appointment` apply an edit together with a choice or a status change in one transaction
(`need::update_with_choice`, `appointment::update_with_status`), so a refused choice or status
leaves the other fields unchanged. An option that is `does_not_fit` or rejected cannot be chosen,
and no tool chooses a supplier or an option for the owner. `return_part` is the only way a part
becomes `returned`, and its to-do goes on the job's appointment only while that appointment is
open (no list shows the to-dos of a closed or cancelled one), and `add_todo` and `update_todo`
refuse to put a to-do on a closed or cancelled appointment (`appointment::require_assignable`).
Open to-dos follow the same rule as planned jobs: closing is refused while one is open,
cancelling takes them off, and un-ticking a to-do reopens a hand-closed appointment or takes the
to-do off a cancelled one (`appointment::settle_reopened_todo`). Naming an appointment in `record_service` installs and completes nothing; the
result's `unfitted_needs` lists the linked parts the invoice did not install. The `record_service` reply, and a
`correct_service` reply that changes `work_item_ids` or `resolved_incident_ids`, lists in `open_incidents` the
unresolved incidents the service could have fixed (with no date or a date whose first day is no
later than its last day, not noticed during it,
not brought by one of its jobs, each with the planned jobs that address it), so the client asks
whether the work fixed one. The key is absent when the call did not look. `need_id` is accepted
on the inline parts of `record_service` only, and `get_checklist` takes at most one of
`appointment_id` and `work_item_id`.
A part bought as a kit lists its items in `contents`. `record_part`, `mark_need_ordered` and the
inline parts of `record_service` take them, and `correct_part`
edits them by item (`add_contents` appends, `remove_contents` names ids; an id not of the part is
`NotFound` and writes nothing). Every reply that returns a part returns a `part::PartView`, the
part with its contents (`part::views` loads them for many parts in one query), and the job and
appointment pages list a kit's items in the need's row.
`docs/adr/0014-a-kit-lists-its-contents.md` records why. `part::record` and `part::correct` return a
`part::WrittenPart`, a `PartView` plus `same_order_parts`; the key never sits on `PartView`, which
other replies flatten. A part's `part_number` holds the number only, and the field docs send a
seller's SKU or a size to the notes.
A warranty ends at whichever bound comes first (`warranty::read` judges an expiry date and an
expiry odometer reading against `today` and `reminders::estimate_mileage`; the date and the
reading themselves are still inside it). The full `list_parts` goes through `part::list_on`, which takes
`today` and returns each `part::ListedPart`: the `PartView` plus a derived `warranty` when the part
has a bound, judged at `warranty::odometer_on` (the estimate, or for a sold car, an archived
vehicle that records a sale, the highest of its sale reading, its newest logged reading and its
purchase mileage; a reading with a mileage bound names that odometer in `judged_at_miles`). No other reply that returns a part carries it. `under_warranty: true` keeps the
purchased and installed parts whose warranty is in force (`part::is_under_warranty`).
`docs/adr/0026-a-warranty-ends-at-its-first-bound.md` records why.
A vehicle holds every warranty, its own included (`covers: "Vehicle"`), as a row of
`vehicle_warranties`; no vehicle column holds one. `warranty::create`, `update` and `delete` write
them (a row keeps at least one bound, an expiry reading above zero and a start not after its end,
an update judged on the merged fields; one of another vehicle is the same `NotFound` as a missing
one), and `warranty::list_on` reads them as `warranty::ListedWarranty`, each row with its
`warranty` reading at the same odometer. A row whose `starts_on` is after `today` carries
`not_started` and reads not in force; the listing applies that rule, so `warranty::read`, which
parts share, judges only the two bounds. The order is in force by expected end (unknown last),
then not started by start day, then ended, latest expiry date first and no date last, with the id
breaking a tie. `warranty::list_for` takes the vehicle and the mileage and daily rate a caller
already holds, as `whats_coming`, the History tab and `vehicle::get_on` do. The bounds are the absolute end, a date and an
odometer reading, and no tool computes one from a term. `whats_coming` carries the list as
`warranties` (always present, `[]` for none), and so do `get_vehicle` and the vehicle resource
(`vehicle::get_on`). Search does not cover warranties
(`docs/adr/0048-a-vehicle-holds-its-warranties-as-rows.md`).

**Undo** (`services::undo`, `docs/adr/0037-leaf-deletes-can-be-undone.md`): the deletes of a
to-do, an odometer reading, a wear reading, an incident followup, a need option and a need keep
the removed rows (`undo::Snapshot`) in `deleted_records` for `undo::KEEP_DAYS` days through
`undo::record` inside their own transaction, and the MCP reply carries the row's id as `undo_id`.
`undo::restore` puts the rows back at their own ids through each owning service's `put_back`
under the rules the record meets today, names in `notes` what did not come back as it was, and
refuses a record whose job, need or incident is gone. No other delete can be undone. A new leaf
delete adds a `Snapshot` variant, a `DeletedKind` value (a migration rewriting the CHECK) and a
`put_back`.

**Orders** (`services::order`, `docs/adr/0053-an-order-is-its-own-record.md`): an order is one
purchase (seller, number, day, subtotal, tax, shipping, total) with lines of its own, and each
line waits on no car, is on a vehicle, or is linked to a part of a vehicle (`order::Assignment`,
the one writer of `vehicle_id` and `part_id`). Linking a part gives the line the part's vehicle
and fills the part's blank `order_ref` from the order's number, never overwriting one, as does
`update_order` setting a number for every linked part; a line
whose part records another reference carries a `note` on every read. A vehicle beside a part of
another vehicle and a part another line holds are `Invalid`. `record_order` with a seller and
number a stored order holds (compared by `part::order_ref_key`) returns it with
`already_recorded` and writes nothing, and `update_order` refuses a seller and number another
order holds. No cost summary counts an order, its lines, its tax or its
shipping. `delete_vehicle` refuses a car an order line is on, `delete_order` keeps every part
and names those it unlinked, and neither order delete goes through `undo`. No page shows an
order and `search_records` does not index orders.

**Wear readings** (`services::wear`, `docs/adr/0030-wear-is-read-from-typed-readings.md`): a
brake series is one component on one axle, and the tires are one series judged by the lowest
reading of each visit. The newest install of a part tagged `wears_as` (`inputs::wear::WearTag`,
written only by `part::write_wear_tag`) starts its series; readings dated on or before its install day are history. The limit
is the newest one a shop stated in the series, else `wear::default_limit` (none for rotors), and
`wear::outlook` fits thickness over odometer by least squares, needs two readings, and projects
nothing from a flat or rising series, saying why in `note`. `record_service` writes inline
`wear_readings` with its date and mileage (`correct_service` moves the ones that took them,
`wear::follow_service`), every service read lists them, and `delete_service`
deletes them unless the work was done another way, and its reply names them
(`wear_readings_deleted`, `wear_readings_kept`). Readings do not count as work done.

**Schedule names** compare through `schedule::name_key` (ASCII case and surrounding spaces do not
matter), so a vehicle's "Cabin air filter" shadows the inherited "Cabin Air Filter". A new item that shadows an inherited one takes that
item's spelling of the name and, for every field the caller leaves out, its value
(`schedule::fill_from_inherited`, shared with the copy `update_schedule_item` makes), and
`list_schedule` shows it with `overrides` (the replaced item's id and `inherited_from`). A stored
schedule item id names a row and counts toward the item the vehicle tracks under that row's name,
so a reader that compares one with a tracked item maps it through `schedule::effective_ids`
first, and no write moves links when a vehicle gets its own copy or changes its template; the
planned-work list (`work_item::list_with_status`) shows the tracked id and other job reads print
the id as stored (`docs/adr/0020-schedule-links-resolve-when-read.md`).
`schedule::update_for_vehicle` stores a `schedule_interval_changes` row, dated `today`, when
either interval changes (after `copy_for_vehicle`, so the first change to an inherited item
records the inherited interval), keyed on the vehicle's own row; `create_for_vehicle_on` making
the car's own version of an inherited item and a rename onto an inherited name store one too when
the tracked intervals differ, with the inherited intervals as the old ones. A `reason` with no
change to a tracked interval is `Invalid` and writes nothing. `list_schedule` shows `interval_changes`
(`schedule::list_for_vehicle`; `resolve` and `effective_ids` never load them) and leaves the key
out of an item with none, so a test asserts `is_null()` there and not `[]`, and reminders use
only the current interval (`docs/adr/0031-a-schedule-item-keeps-its-interval-changes.md`).
A vehicle's own item may hold `next_due_on` (never a platform or template item, and
`fill_from_inherited` does not copy it) with `next_due_stated_on`, the `today` the write was
given; `schedule::StatedDue` is their one writer, and every send states the date that day.
`reminders::stated_due_on` makes the stated date in force the time due date, which the reminder
also carries as `stated_due_on`, until a service that satisfies the item (one naming it, or
completing a job filed for it) is dated after the stated day; a service before that day never
cancels it, and one on that day cancels it only when the date falls within half the item's
`interval_months` of the service (its `warning_days` with no time interval). A reminder's
`schedule_item` carries `is_renewal` when true. A vehicle's own item may be a
renewal (`is_renewal`: registration, an inspection sticker, insurance), which
`calculate_bundles` and `milestone::from_reminders` leave out and the reminders, forecast and
waiting list keep (`docs/adr/0032-a-renewal-is-a-schedule-item-with-a-stated-due-date.md`). A vehicle
created with a `model_template_id` takes the template's year, make, model, trim, body style, engine,
transmission and drivetrain for each one left empty, with the precedence caller, then template,
then VIN decode; `update_vehicle` setting a template fills only the empty ones.
`vehicle::create_with_vin` decodes a new car's VIN and `vin_decode::decode_for_vehicle` (the
`decode_vin` tool) decodes a stored one: it fills only the empty ones of those fields and replaces
the stored `vehicle_attributes`, which `vin_decode::list_attributes` reads. Both make the NHTSA
request before their transaction opens, take the lookup as a closure in their `pub(crate)` form
so a test needs no network, and report a failed lookup as `vin_decode_error` in an `Ok` reply
(`docs/adr/0024-vin-attributes-are-readable.md`). Each reminder
carries a `baseline`, what it counts from (`last_service`, `purchase` or `none`, even while a
stated date in force is the time due date; with no purchase date a time-based
item counts from the model year, a purchase date after today is refused, and the mileage estimate ignores a reading dated after today:
`docs/adr/0022-a-reminder-with-no-purchase-date-counts-from-the-model-year.md`), the forecast names the schedule items
and planned work it left unpriced (its horizon is a `budget::Horizon` of 1 to 60 months, twelve by
default, which `whats_coming` takes as `horizon_months` and the web page leaves at the default; a
planned job whose day (its open appointment's planned date, else its revisit date, unless the
car reaches its revisit mileage inside the horizon) falls on or after the horizon's end, a
calendar day from `Horizon::end`, is listed in `planned_after_horizon` and left out of every
total, though it still stands in for its schedule item's first occurrence, and a job with no day
counts; the Coming up panel says how many such jobs it leaves out
(`BudgetForecast::after_horizon_note`) and the Garage card prints the total alone:
`docs/adr/0047-the-forecast-takes-its-horizon.md`), `bundle_suggestions` is one entry listing every overdue or
due-soon item that is not a renewal when there are two or more, and a stored recall title is the NHTSA component in title
case. `milestone::from_reminders` names the 10,000-mile mark the car is due for (`70k service`):
the last mark passed while a factory item due by it is not done (`passed`), else the next one. It
lists the items due by it, due now, by mileage or by the day the mileage rate reaches it, split by
`is_factory_recommended`, with the factory items whose interval divides the mark that a recent
service did in `done_recently`. It is derived on every read and never stored; `whats_coming` and
the Coming up tab show it (`docs/adr/0029-a-milestone-service-is-derived.md`).
Each `ReminderStatus` carries its schedule item in `item` (not serialized), so a reader that
needs an interval, estimate or factory flag reads it there and never reloads the items.
A research finding and a recall are rows of one table, told apart by
`research_finding::FindingCategory`. Recalls come only from the NHTSA check: `finding::file` and
`finding::update` refuse the category `recall`, and every function of `services::finding` reads a
recall's id as the byte-identical `NotFound` a missing id gives, so the finding tools and the
recall tools never touch each other's rows. A finding reads `open`, `planned`, `done` or
`dismissed` (`finding::ShownFindingStatus`): a mark the owner set wins, then a planned job, then
a done job with none planned. A status sent back as read stores no mark, and `open` clears a
mark; `recall::set_status` follows both rules, and refuses every change to a recall a service
link holds at `done`. Releasing a service's recall after `did_not_happen` resets a stored `done`
mark to open and leaves `not_applicable` stored (`recall::ReleasedRecalls::kept_not_applicable`).
A released recall that still reads `done` is listed by what holds it: `still_done_elsewhere` for
a service, `still_done_by_job` for a done job filed from it with none planned; `delete_service`
and `correct_service` both report them (`recalls_still_done_elsewhere`, `recalls_done_by_a_job`).
A search hit on a recall has the kind `recall`
and one on a finding `research_finding`. Every read shows the job filed from it and the service that
completed that job. `finding::delete` keeps the jobs, clears their link and names them, and
deletes a report left with no finding. `whats_coming` lists in `open_findings` the findings that
read `open`, or `planned` with the job on no appointment, by severity and then newest, at most
`finding::OPEN_FINDINGS_SHOWN`, with `open_findings_total` counting them all
(`docs/adr/0028-recalls-come-only-from-nhtsa.md`).
Platforms and model templates are written only by migrations; `model_template::list` and
`list_with_platform` are the only template services
(`docs/adr/0013-templates-come-from-migrations.md`). The shop directory (`shop::create`,
`update`, `merge`, `delete`, `history`) holds one record per shop: a second shop of the same
name (ASCII case and surrounding spaces aside) is refused unless both carry different
addresses, `merge` moves every service and appointment to the kept shop and reports in
`discarded` each detail it did not take, and `delete` refuses a shop any record names. A shop
may name the shop that ran the same premises before it (`predecessor_shop_id`; `shop::create` and
`update` refuse a missing shop and a link that would make a shop come before itself through any
chain, and two shops may share a predecessor). `merge` refuses a merge when any two of its
shops (the kept one included) are joined through the predecessor chain at any distance, unless it
is given `SuccessiveOwners::Merge`; a merge then runs one sequence: shops outside it that named a
merged shop name the kept one, and the kept shop takes the first of its own and each merged
shop's predecessors, in order, that lies outside the merge and makes no loop, with every other
one in `discarded`, so no insisted merge is refused and none holds a loop or a self-link.
`delete` leaves a shop that is only a predecessor deletable, and the key clears the link.
`list_shops`, `get_shop` and `shop::history` carry `predecessor_shop_id` with
`predecessor_shop_name` and `successors` (`{shop_id, shop_name}` objects, left out when empty), as
`shop::ShopLinks`
(`docs/adr/0049-a-shop-names-the-shop-before-it.md`). A
service or appointment names its shop only by `shop_id`: neither table stores a name, and every
read prints the shop's name from the directory under `shop_name`
(`shop::refs`). A read struct holds its shop as one `Option<shop::ShopRef>` (the id with the
name), which serializes to the flat `shop_id` and `shop_name` keys (the work sheet prints the
name under `shop`), and the web page builds a `ShopLink` from it in `ShopLink::of`. A write takes a `ShopChoice`, and `shop::resolve` turns a name into the one shop
it matches or refuses it, so a new spelling never creates a shop; a self-performed service names
no shop. `docs/adr/0021-a-shop-is-one-record.md` records why.
A `search_records` hit (`search::SearchHit`) is a `vehicle`, `service`, `incident`,
`incident_followup`, `research_finding`, `recall`, `schedule_item`, `work_item`, `appointment`,
`todo`, `part` or `shop`. A need's or option's match folds into its job's `work_item` hit, a
`todo` hit names its appointment in `appointment_id`, and a shop's hit, with a null `vehicle_id`,
leads its five newest `service` hits
(`docs/adr/0034-search-covers-the-checklist-and-shops.md`). A new hit kind carries the keys a
tool reads its record by, since a hit with only its own id can be a dead end (no tool reads a
to-do by id). Two arms over one FTS table tie on rank, so `ranked_hits` orders the tie itself and
the 50-hit cap cannot drop the one that must stay.

**Resources**: `glovebox://vehicles`, `glovebox://vehicles/{id}` and `…/{id}/activity`.
`list_resources` enumerates concrete URIs from the database and `read_resource` parses them.

**Error mapping**: one helper (`domain_error`) used by every tool. `NotFound`, `Invalid` and
`BadRequest` become tool-level error results whose message reaches the LLM; `Db` and `Internal`
become opaque JSON-RPC internal errors with the detail kept in tracing.

**Tests** (`glovebox-mcp/tests/`): `common/mod.rs` is the harness (an in-process client over an
in-memory duplex stream and an in-memory database). One file per handler area (`vehicles`,
`services`, `parts`, `incidents`, `planning`, `checklist`, `schedule`, `recalls`, `reads`, `shops`, `wear`, `undo`, `orders`), plus
`stdio.rs` (the binary's stdout) and `rehearsal.rs` (a new owner's whole first session through
tool calls only). Add coverage for a new tool to its area's file.

### Web page (`glovebox-web/`)

A page is a view of the shared library, and a future page follows the same rules:

- **No queries.** The crate holds `glovebox_shared::db::DatabaseConnection` and calls shared
  services. It never names SeaORM, and the layering gate fails if a manifest, source or test file
  does. The one piece of page state outside the database is `AppState::deleted_todo`, the undo
  slot for the last to-do deleted on the page. It holds only a row this server deleted, and it
  does not make the page a store of records, so a future page keeps its records in the database.
  Its accepted limits: one slot serves every vehicle and tab, a double-clicked Delete or Undo can
  answer with an error page although the action worked, and a failed undo keeps its row without
  showing the banner again.
- **No script.** Every action is an HTML form post followed by a redirect back to the page, and a
  failed write renders the page again with the domain error beside the row. That page is served
  at the form's address, so every link on a page names the page's own path. The content security
  policy allows no scripts and no external resources (the page's font files and its icon are all it
  loads, from this server), so a script would not run.
- **Every count and sentence about the records comes from a tested shared function** (stage,
  step sentences, open counts, option notes, warnings, errors). `src/view.rs` picks labels and
  nouns for those values, such as "× 2" or "Price for 2", and decides which forms a row shows;
  templates print what `view.rs` built.
- **Local only.** The server binds `127.0.0.1` on `GLOVEBOX_WEB_PORT` (4827 for `live`, 4828
  otherwise) and refuses a request whose Host or Origin is not local. Every page shows the
  environment's name in the header, `live` included, and the database file's name when
  `GLOVEBOX_DB_PATH` chose the file. An option's link is shown only for an `http` or `https`
  address.
- **Tests** drive the router in process over an in-memory database with a fixed clock
  (`AppState::today`, `common::today()` = 2026-11-13); date fixtures by `common::today()`, not
  `services::today()`. Askama escapes only `{{ }}` values, so assert literal template text as
  written (`I'm`) and rendered values escaped (`&#39;bogus&#39;`). Askama writes `<` and `>` as
  `&#60;` and `&#62;`. CSS changes case only on screen (the `cap` class), so assert the text as
  the template or `view.rs` writes it.
  Need-row and linked-part tests live in `tests/actions.rs`; its `need_summary` helper reads only
  the row's `<summary>`, so markup a test checks there must sit inside it.
  A page test reads a heading with `h2_text`, a list's rows with `section_rows` and a forecast
  row with `figure_row` or `figure_note` (`tests/pages.rs`), and does not paste the markup.
  A template that matches on a view enum needs the enum imported in `src/pages.rs`, where the
  template is derived.
- **The pages are organized by car** (`docs/adr/0039-the-web-page-is-organized-by-car.md`). The
  site header links Garage, each car that is not archived (`vehicle::list`, read once per page
  by `pages::Chrome`) and Shops. Every page under `/vehicles/{vid}/` shows the car's strip under
  the header (`view::CarStrip` from `vehicle_detail::head`): the name, the year, make, model and
  trim, and the VIN, plate, last logged odometer reading with its day and the estimate for
  today, each only when the car has it, then the car's five tabs. Only a tab's own page marks
  one with `aria-current="page"`, the name in the strip is no heading, and a page that prints
  leaves the strip off with the header. A tab's `<h1>` and title name the car and the tab
  (`Demo GTI: Open work`): the strip builds the heading for the tab it marks
  (`CarStrip::heading`), so a tab's template prints `chrome.heading()` and its handler names
  the tab once. Every other page of a car puts the car's name first in its title in the same
  form (`Demo GTI: Brakes - Glovebox`, `Demo GTI: Work sheet - Glovebox`). Outside the site
  header a page of one car links and posts to no other car's page; `tests/accessibility.rs`
  follows every link of the two-car demo to check it, checks that each page under a vehicle
  carries one strip that marks at most one tab and a title that opens with the car's name, and
  checks that no page of the first car prints `seed::SECOND_CAR_WORD`. An archived
  car's strip links only History, Parts and Costs (`view::Tab::shown_for`), and
  `pages::car_chrome` answers a tab the strip does not list with a redirect to the History tab,
  so its Open work and Coming up addresses lead there.
- **The Garage page is four tables** (`/` from `checklist::home`, one `view::CarCard` per car
  that is not archived; `docs/adr/0056-the-garage-page-is-one-table-per-kind-of-thing.md`). Each
  table holds one kind of thing over every car, in the cars' order, and a row names its car and
  carries `data-car`. Cars: the name, linked to its Open work tab, its description, the mileage
  its lists are judged at, and the milestone and the forecast total, each linked to its Coming
  up panel and shown under the rule that shows that panel. Appointments: the open appointments
  (`row--card`: purpose, car, phase, date, shop, needs open; one gray sentence for a car with
  none). Maintenance due: the rows of the car's `#maintenance` list (`CarCard::due`, built by
  `WaitingRows`), each linked to it, with the list's `waiting::booked_note` as a row. Not on an
  appointment: a count per car for jobs not scheduled, open recalls, open incidents, to-dos on
  no appointment and the wear series that are overdue or due soon (`wear::due_count`, linked to
  `coming-up#wear` and left out for a car with no series), each a link to the list it counts,
  boxed in orange above zero, with a list's note under its count. The page holds no forms.
  Archived cars (`vehicle::list_archived`) are listed by name under "Archived", each linked to
  its History tab, and a garage with no vehicle gets a sentence.
- **Open work leads with what is waiting** (`/vehicles/{vid}` from `checklist::open_work`). It
  lists the maintenance that is overdue or due soon, every planned job on no appointment, the
  open recalls and the open incidents (`waiting::waiting`), then the open appointments and the
  to-dos on no appointment. Those four lists hold no forms. An item a planned job covers links
  to the job, and an item whose job is on an appointment is left out. Each list carries its
  `id` (`maintenance`, `jobs`, `recalls`, `incidents`, `appointments`, `todos`), on its section
  or, for a list with no row, on its row of the closing table: `view::empty_lists` names the
  empty lists there, a sentence each, with the note of a list whose items are all on an
  appointment. The to-do list always shows, because it holds the add form.
  `docs/adr/0002-home-page-shows-waiting-work.md` records what the lists hold.
- **Coming up is read-only** (`/vehicles/{vid}/coming-up` from `checklist::coming_up`). The next
  milestone's panel lists the items due by it and the factory items done recently, and a car
  with none shows no panel. A wear panel prints one row per series of `wear::outlook` (status,
  latest reading, limit, how far, due day, and the `note` when the series is not judged,
  `WearOutlook::is_judged`), and a car whose outlook has no series shows none. The last panel
  prints the 12-month forecast (`budget::BudgetForecast`, whose `total_text` writes a floor while `unestimated_note` names
  unpriced items, with a `Dated later` row from `after_horizon_note`), and a car with nothing to
  forecast (`is_empty`: no cost, nothing unpriced and no job after the horizon) shows none. A car with none of the three
  gets a sentence. Each section carries its `id` (`milestone`, `wear`, `forecast`), which the
  Garage page links to. `checklist::home` reads a vehicle's reminders and planned jobs once and
  judges the waiting lists, the milestone and the forecast from them (`waiting::from_parts`,
  `milestone::from_reminders`, `budget::forecast_from`), and its entry for a vehicle holds an
  `OpenWork` and a `ComingUp`, what the two tabs read; the wear outlook reads the readings and
  takes only the estimated mileage and the daily rate from the reminders.
- **The work sheet** (`/vehicles/{vid}/appointments/{id}/print`, `work_sheet::for_appointment`)
  opens with the car: its name, the shop and the date, then the year, make, model and trim on
  one line, and the VIN, plate and odometer for each one the vehicle has. The odometer is the
  newest logged reading with its day (`reminders::last_reading`), never the estimate. A job
  prints the title and description of each incident it addresses as a reported symptom, but only
  while the incident is unresolved and its category is not `note`.
  The sheet lists each planned job with the owner's parts (received or ordered, with the name, manufacturer
  and part number the linked part records, never a researched option's, and a kit's contents
  beneath it, each with a tick box) and the shop's parts by the need's name. A job's notes print
  under its title and a linked part's notes under its line.
  Undecided and to-order needs are left off and shown in an on-screen "Before you print" box,
  whose "Ask the shop" posts the existing supplier form without an approach, which leaves the
  stored approach alone. A link or control meant only for the screen goes in the sheet's
  `noprint` strip, so the printed sheet stays unchanged.
  `docs/adr/0009-the-work-sheet-prints-plain.md` records why.
- **The shop pages are read-only** (`/shops` from `shop::list`, `/shops/{id}` from
  `shop::history`). The directory changes only through Claude Desktop, and every shop name a page
  prints links to the shop's page. A shop's head prints "Before it" with its predecessor and
  "After it" with its successors, each linked, and prints neither for a shop with no link.
- **A service's page is read-only** (`/vehicles/{vid}/services/{id}` from `service_detail::get`,
  which wraps the read `get_service` returns). It heads with the date, shop, odometer, invoice
  reference and totals, then lists the lines, the jobs completed, the quotes, the parts installed
  (a kit's items beneath), the schedule items, the recalls, the incidents and the wear readings
  it took, and leaves out a
  section that is empty. Its lists reuse the waiting columns (`row--wait`). A shop
  page's service row links to it, as does the page of a job it completed
  (`JobView::completed_by`), and a service is corrected only through Claude Desktop.
- **History is read-only** (`/vehicles/{vid}/history` from `vehicle_detail::history`). Its head
  prints the purchase and the color, says so when the car is archived and shows its sale, and
  links the printable history and the printable disclosures. A Warranties section lists each warranty in `warranty::list_on`
  order (what it covers, the bounds, the `warranty::text` reading, who grants it, and the
  conditions beneath), on an archived car's page too. It then lists the latest 20 records
  (`activity::recent`), each service linking to its page; an odometer reading's row prints its
  notes (`ActivityItem::reading_notes`, which is not serialized) or a gray "No note". Then it lists every appointment whatever its status (`appointment::history`: undated ones that still take work first, whether or not their jobs are done, then newest first by `AppointmentSummary::history_day`, which for a put-away one is the earlier of its planned date and the day it was put away, and its Date cell prints `history_when`, such as `Cancelled 2026-11-05` when the put-away day is the one used) in the shop page's appointment ledger (`row--appts`) with the shop in place of the vehicle, so a closed or cancelled appointment is reachable from here. Then come the passed milestones, every wear reading, newest day first and a day's readings in the order recorded, and the "Schedule changes" of its own schedule items (`schedule::interval_changes_for_vehicle`, each interval written by `schedule::interval_label`), newest first. A section with nothing in it is left
  out. A car's name on a service, job, appointment, milestone or shop page links to its Open
  work tab (`view::VehicleLink`).
- **Costs is read-only** (`/vehicles/{vid}/costs` from `costs::summary`). It prints the cost
  summary's figures (`view::cost_rows`), with `CostSummary::records_cover` beside the figure per
  1,000 miles, a sentence under them while a service someone else performed has no total
  (`CostSummary::without_total_note`), and a car with no service and no part gets a sentence.
- **A passed milestone's page is read-only** (`/vehicles/{vid}/milestones/{mark}` from
  `milestone::retrospect`). It heads with the vehicle, the mark, when the car passed it and the
  results counted on one line, then lists the factory items and the other items whose current
  mileage interval divides the mark, each `done` (linking to the service nearest the mark in the
  item's window), `not_done` (the recorded readings reach both edges of the window) or
  `no_record`, and the head says where the records start or end when that explains a
  `no_record` row. A mark off the 10,000-mile grid or not reached yet is the not-found page, and
  `list_passed_milestones` refuses it as `Invalid`. The
  History tab links the passed marks newest first (`milestone::passed_marks`), from the
  first multiple of 10,000 at or above the start of the records minus 10,000 up to the first
  multiple at or above the highest recorded reading when the car has reached it, else the last
  one it has reached. The records include the purchase reading when it has a date, and leave out
  a point dated after today. The Coming up panel's head links to the page only while the
  milestone is `passed`. The slot, window and tie rules are in
  `docs/adr/0029-a-milestone-service-is-derived.md`.
- **A vehicle's service history prints plain** (`/vehicles/{vid}/history/print` from
  `history::for_vehicle`, linked from the History tab). It lists every service oldest first (date, description, odometer, shop
  or "Self-performed", total, and each line's description and kind), then the parts whose status
  is `installed`. Its head names the car, the VIN, the day it was printed (the page's clock) and
  the span of the services. It reuses the work sheet's `ws` classes and print rules; the links
  out sit in the site header and the car's strip, which paper leaves out, and a link inside the
  history prints as plain text.
  `docs/adr/0025-a-vehicle-has-a-printable-history.md` records what it includes and why.
- **A vehicle's disclosures print plain** (`/vehicles/{vid}/disclosures/print` from
  `disclosures::for_vehicle`, linked from the History tab beside the printable history, an
  archived car's included). It lists every incident of the category `accident` (resolved ones
  too, with the repair's date and shop when a service resolved it), every other unresolved
  incident that is not a note, and every recall that reads `open` or `planned`, each oldest
  first, and prints a sentence for a list with nothing in it. The read's types hold only the
  fields the page prints (date, title, description, whether it is resolved, the repair's date and
  shop, a recall's campaign number and line note), so an incident's notes, fault, OBD codes,
  other party, insurer, claim number and costs cannot reach the template. It reuses the work
  sheet's `ws` classes and print rules. The printable history lists services and installed parts
  and no incident or recall (`docs/adr/0051-a-car-has-a-printable-disclosures-page.md`).
- **A vehicle's parts page is read-only** (the Parts tab, `/vehicles/{vid}/parts` from
  `parts_history::for_vehicle`). It groups every part
  by status in the order purchased, installed, replaced and returned, newest first by the day
  that status records (else the install day, else the purchase day), and leaves out an empty
  group. A part installed at a service with no install day of its own takes that service's date
  (`HistoryPart::installed_on`, one batched query). A row prints the name, `part::label`, the
  seller, the cost, the days the part records (the install entry links to its service, and reads
  `at a service` only when the service's date cannot be read), the `warranty::text` reading on a
  purchased or installed part only, and beneath it the return reason, the job it was bought for
  (unlinked on a returned part, since the job page lists only the parts its needs hold), how the install is known (`HowKnown::text`, one sentence, only for a part with a basis), a kit's items and its notes. Its head counts the parts and sums the ones bought outside an invoice
  by `costs::is_spend_beyond_invoices`, the rule the cost summary counts them by. Its rows use the one parts grid (`row--parts`), and a vehicle with no part
  gets a sentence. `docs/adr/0033-the-web-page-shows-past-appointments-and-parts.md` records why.
- **An appointment's page reads jobs, then parts by stage, then to-dos**
  (`/vehicles/{vid}/appointments/{id}` from `checklist`, `view::steps`;
  `docs/adr/0055-an-appointments-page-groups-its-parts-by-stage.md`). Jobs is one table, a row per
  job linked to its page with its status, its count of needs and its open needs. Parts holds a
  panel per stage that has a need, in the order a part moves (`view::StagePanel`: To decide, To
  order, Arriving, Ready for the shop, Fitted, from `Checklist::next_steps`, with the done group
  split by each need's stage and its job's status, so a need of a done job whose part is not on
  the car sits in a last panel, On finished jobs), under a Check panel when the checklist has
  warnings. A stage's
  row is `need_row.html` with `NeedCard::staged` filled: it names the job where a job's ledger
  shows the stage (the stage cell stays in the markup for a screen reader), shows its memo only
  while open, opens with the step's sentence, and ends with a link that opens the row at the
  form its next action needs (`view::Go`). The job's own page keeps the ledger by job.
- **A closed or cancelled appointment's page keeps its forms.** No need write looks at the
  appointment, so every need form a stage shows posts and leaves it put away, and un-ticking a
  to-do reopens a hand-closed one by design (`tests/actions.rs` pins both).
- **Marking a need ordered has no undo**, because it creates a purchase record. A to-do tick, a
  received mark (a day, or "In hand, day unknown" from the second button of the same form) and a
  deleted to-do show a banner with an undo form. The undo of a delete puts
  the row back through `todo::restore` and lasts until the next delete or a restart of the server.
  It is one of the two posts that do not return to their page: a to-do whose appointment has
  closed comes back on no appointment, so its undo redirects to the car's Open work tab, which
  lists it, as does the un-tick that takes a to-do off a cancelled appointment. A post whose
  `back` names no path on this site returns there too. A failed write shows its page again only
  when `back` names the Open work tab, an appointment, a job or a work sheet of the post's own
  vehicle (`actions::page_of`); any other, the Garage page included, gets the failure page, as
  does a failed write whose page cannot be built, because its record is gone or the car is
  archived (`pages::respond` holds that rule for every page). The page's
  delete also keeps the row in `deleted_records`, and its undo drops the kept row holding the same to-do
  (`undo::forget_todo`).

- **A page reads the same to a screen reader at every width.** A ledger cell that shows its
  column's name only on a narrow window (`data-l`) starts with the same name in a `.vh` span,
  inside the `if` when the value is optional, so a cell with no value stays empty and the narrow
  layout hides it. A need's `<summary>` is named by its name and stage (`aria-labelledby`) and
  described by the whole row (`aria-describedby` naming itself). A page has one `<h1>`, a
  panel's heading is the next level down, a field sits inside its `<label>`, and a pointer
  target is at least 24 by 24 CSS pixels. `tests/accessibility.rs` follows every link from the
  home page over the demo seed and checks these on each page, so a new template is covered
  once the seed reaches it.

- **Below 76rem a `[data-l]` cell is a subgrid**, so a boxed child (a pill, an `n--todo` count)
  stretches across the value column unless the narrow rule gives it `justify-self: start`.

The look lives in one inline stylesheet in `templates/base.html`, with the two typefaces served by
`src/assets.rs` beside the site's icon (one route, `/assets/{name}`, over the `ASSETS` table).
`docs/adr/0008-the-web-page-reads-as-a-ledger.md` states the layout rules: panels on a tinted
ground, one sticky header line per job, gray labels and dark values, five pill kinds each with a
mark (`view::PillKind`), boxed outlines on form fields only, one role per control style, and
`YYYY-MM-DD` dates. `docs/adr/0054-the-web-page-wears-a-navy-header-and-two-typefaces.md` states
the colors and type: a navy header over a powder blue ground, orange only on what waits on the
owner with navy text on it, a pill as a mark and a word in an outlined capsule, Barlow for names
and sentences, JetBrains Mono for a need's row and a part number, and inline SVG icons from
`templates/icons/` that a screen reader skips.
`docs/adr/0057-every-page-is-headed-tables.md` states how a page is built: a list is a
`section page` with its heading, icon and count on the ground and one table under it (`sheet card`, or a
bare `sheet` where the rows open, as a job's needs and the to-dos do), a group of rows sits under a navy strip (`sheet stage`), a value from a fixed list is a pill,
and a part's row and an invoice's line are set in the mono (`itemized`).

## Conventions

### Layering (enforced by `scripts/check-layering.sh` in CI)

- Domain inputs, validation and SQL live in `glovebox-shared::{inputs,services}`. MCP handlers only
  map tool arguments to domain inputs and rely on `domain_error` for failures. No SeaORM queries,
  `ActiveModel`s or business logic in `glovebox-mcp/src/handler/`.
- `glovebox-shared` never imports axum or rmcp, and `glovebox-web` never names SeaORM.
- Service functions take the database as the first parameter, never a server type. A service
  that checks and then writes opens its own transaction and takes `db: &C` with
  `C: ConnectionTrait + TransactionTrait`; a call made inside a caller's transaction becomes a
  savepoint. `db: &impl ConnectionTrait` is for a read, a single statement that needs no check, or a step only ever run inside a caller's transaction, which is
  `pub(crate)` when nothing outside the crate calls it.
  `glovebox-mcp/tests` call shared services directly as fixtures (`schedule_svc::create`), so
  search that directory before narrowing a `pub` service function to `pub(crate)`. A function
  only fixtures call is `pub` under `#[cfg(any(test, feature = "test-support"))]`, as
  `schedule::create` is.
- **A list an update REPLACES holds only stored values.** When a read lists derived values beside
  stored ones (a service's `schedule_item_ids` includes its jobs' items), a caller will send the
  read back, so the write ignores the derived ones (`schedule::drop_links_jobs_bring`).
- **Error model**: services return `DomainResult<T>`. `Invalid` renders as `"{field}: {message}"`;
  `BadRequest` renders its message verbatim; `Db` and `Internal` are opaque to the client.
  A service's message reads correctly on both the web page and in a tool result, so it carries no
  argument syntax such as "send null". The MCP tool and field descriptions carry the wire syntax.
- **A write that refuses a day after today calls `services::refuse_after_today`**, which gives
  the one message (`must not be after today`). A new test of the refusal sends a fixed far date
  such as `2999-01-01`: tomorrow counted from `services::today()` is no longer after today when
  midnight passes between the test's read of the clock and the service's.
- **A transaction that writes opens with `services::begin_write`.** It issues `BEGIN IMMEDIATE`,
  so the transaction holds SQLite's write lock before its first read, and the reads and checks
  that follow see the committed state. A transaction from plain `begin` holds a snapshot from its
  first read, and when the other program commits before its first write, SQLite fails it with a
  busy-snapshot error at once. A no-op `UPDATE` as the first statement does not fix that on the
  fifteen tables with an FTS5 trigger, which fail with "database is locked" without waiting out the
  busy timeout. A race test opens several pools on one file (`test_support::race_pools`) and
  fails when the transaction opens with plain `begin`.
- **Stamps are set by code, never by the database.** No stamp column has a default. An entity
  fills `created_at` and `updated_at` on insert (`stamp_on_insert!` in `entities/mod.rs`), and
  every update function sets `active.updated_at = Set(services::now())`, because SeaORM
  `ActiveModel::update()` does not set it. A bulk insert (`insert_many`) or raw SQL bypasses the
  entity and sets both stamps itself.
- **A column left `NotSet` on insert takes its SQL default.** `parts.cost_currency` defaults to
  `'USD'`, so `insert_part` sets it to NULL explicitly. Check the column's definition in the
  migrations before removing a `Set(None)`.
- A filter or input struct that derives `Default` is built with `..Default::default()` unless
  every field is set on purpose.
- **A reply key that reports what a write found is read before the commit.** A call that fails
  after the commit is sent again, and the repeat takes the already-recorded path, which carries
  no report (`invoice_on_other_vehicles` in `service_record::create`).
- **A refactor that must not change a reply proves it.** Dump the tools list, or the affected
  tool replies with stamps masked, from a throwaway test before and after, and `cmp` them. Then
  pin the keys with a committed test.
- New domain logic gets service-level unit tests in `glovebox-shared` (via `test_support::test_db()`)
  and MCP coverage in `glovebox-mcp/tests`.
- A test of a recall's stored mark sets the mark before a service names the recall:
  `recall::set_status` stores nothing for a status the recall already reads, and a linked recall
  reads `done`.
- **A bead that proposes a check against an NHTSA API**: request the API for a Golf GTI and for
  the case the bead names before writing code, and note on the bead what it returned.
- **A page section that links to another page** needs that page to show the linked record (a
  wear reading's service link needs the service page's wear section).
- A test that compares an incident's date with a service's sets `occurred_at` explicitly; it
  defaults to the current time, which a fixed `service_date` may fall before.
- **Columns that describe one fact** (a part's status and its install, replace and return
  details; a need's choice, date and reason; an appointment's two ending dates) get one enum with
  data in its variants, in the owning service, and only the function that writes the enum back
  sets them. Entities and serialized output stay flat, an input is a command such as
  `StatusChange`, and a converted area adds CHECK constraints to its table. An area keeps its
  hand-written guards until it converts, and a new table starts with its enum.
  `docs/adr/0016-a-state-whose-fields-depend-on-each-other-is-one-enum.md` lists the areas in
  order.
- **Cross-reference guards**: services guard every foreign id they accept (schedule items, work
  items, incidents, recall findings, services, parts). MCP calls services directly with no
  pre-checks. A wrong-parent id must produce the byte-identical `NotFound` that a nonexistent id
  produces, so there is no ownership oracle, and each link has a wrong-parent regression test.
- **Future feature to leave room for**: named milestone services (VW's 10k to 60k checklists as
  first-class objects) are wanted. Maintenance is tracked per schedule item on its own interval, and
  `milestone` derives the next one from the reminders without storing it. Nothing should make named
  milestones harder to add, such as collapsing schedule items into a single list or hard-coding the
  grouping.

### General

- **`git rm --cached` on a tracked file deletes it from every other checkout** when that checkout
  pulls the change. Restore with `git show <commit-before>:<path>` if the files are still wanted.
- **Issue tracking**: Use `bd` (beads), never markdown TODOs.
- **Design decisions**: a design or architecture decision is recorded as an ADR in `docs/adr/`
  (`NNNN-short-name.md`: status, date, context, decision, alternatives, consequences). Brainstorming
  specs and task plans under `docs/superpowers/` are working files that git ignores, so new
  text points at the ADR and never at one of them.
- **Currency**: Stored as integer cents (`i32`). Tool inputs and outputs are cents. Use integer
  division for formatting, not `as f64 / 100.0`.
- **Dates**: a calendar date is `chrono::NaiveDate` and an event time
  (`incident_followups.occurred_at`, `mileage_log.recorded_at`) is `dates::DayOrTime`, a day or a
  local date and time. Both are stored as SQLite TEXT (`YYYY-MM-DD`, `YYYY-MM-DD HH:MM:SS`).
  `incidents.occurred_at` is an `Option<dates::EventDate>`: a `DayOrTime`, a month (`YYYY-MM`) or
  a year (`YYYY`), and NULL when nobody knows; `log_incident` requires the date or `unknown`
  (`docs/adr/0041-an-incidents-date-can-be-coarse-or-unknown.md`). Text the owner types is read
  only by `dates::parse_date`, `dates::parse_day_or_time` and `dates::parse_event_date`, which the
  MCP `into_domain` conversions and the web forms call, so shared inputs and services never see a
  date as a string. A bookkeeping stamp (`created_at`,
  `updated_at`, `archived_at`, `generated_at`) is `DateTime<Utc>`, stored as RFC 3339 with whole
  seconds (`2026-11-14T12:00:00+00:00`) and printed in tool output as `2026-11-14T12:00:00Z`.
  `docs/adr/0001-typed-dates-and-timestamps.md` records why.
- **Vocabularies**: a value from a fixed list is an enum made by `vocabulary!` (`vocab.rs`) in
  the entity module that owns its column, such as `work_item::JobStatus` and
  `service_record::Payer`. The enum is stored, serialized and printed as one text; `Payer`,
  `Performer` and `Supplier` name the stored text `self` as the variant `Owner`. A tool argument
  names the enum, so its schema lists the values, and a web form reads text through
  `vocab::parse`. Explain a variant in a `//` comment or in the argument's description: the
  macro refuses a doc comment on a variant, because one turns the schema's `enum` list into
  `oneOf`. A query filter takes a variant (`Column::Status.eq(JobStatus::Planned)`), never a
  string literal. Adding a value is one line in the macro call (and, for
  `research_finding::FindingStatus`, `FindingCategory` and `FindingSeverity`,
  `research_report::ReportType`, `part::InstallBasis` and `service_record::DocumentKind`, a migration that rewrites its CHECK), and every program must be
  rebuilt with it, because an older binary cannot read a row that holds the new value. Removing
  or renaming one needs a migration that rewrites the rows, placed after
  `m20261115_000001_vocabulary_values`, whose lists stay as written.
  An enum that no column stores lives in the service that uses it. Nine of them are derived
  values (`milestone::SlotResult`, `wear::LimitSource`, `recall::ShownRecallStatus`, `finding::ShownFindingStatus`, `appointment::AppointmentStatus`,
  `appointment::AppointmentPhase`, `reminders::DueStatus`, which reminders and planned work's
  revisit share, `reminders::Trigger` and `activity::ActivityKind`). The other six are
  arguments: `detail::Detail`, `recall::RecallStatus` and `finding::FiledFindingStatus`, which their services map
  to and from the stored `research_finding::FindingStatus`, `service_record::CompletedWork`,
  `schedule::LinkMode` and `search::SearchScope`. A
  filter on a column never takes one of these.
  `docs/adr/0004-typed-vocabularies.md` records why.
- **Migrations**: new migrations go after `m20261211_000007_orders`; the
  `new-migration` skill has the templates. Use `Expr::cust()` for expressions inside builder queries; raw
  `execute_unprepared` only where no builder form exists (FTS5 DDL, cross-table copies). A delete
  by a correlated subquery has one: `Query::delete().cond_where(Expr::exists(subquery))`, as
  `m20261120_000001_job_schedule_links` shows.
- **Migrations are not transactional on SQLite** (sea-orm-migration only wraps Postgres), so write
  them rerun-safe: `IF NOT EXISTS` DDL, `INSERT OR IGNORE` or `NOT EXISTS`-gated DML,
  pragma-guarded ALTERs. `db::tests::migrations_rerun_without_duplicating_the_seed` runs every
  migration again over the finished schema (`migration_is_rerun_safe` runs every one after the
  seed), so a migration that drops a column also makes each earlier migration that names the
  column skip when it is gone; `schema::has_column` is the test for one.
- **Migration tests** start from `schema::testing::migrated_to(N)` (the N migrations before the one
  under test), insert rows, then run `Migrator::up`; `count` and `fts_integrity` live there too.
- **A migration test that reads rows through an entity** selects only the columns it checks
  (`select_only().column(..).into_tuple()`), because a later migration may add a column the
  entity names and the test runs only up to its own migration.
- **A change to a shared builder in `migration/schema.rs`** must leave the SQL of migrations that
  already ran unchanged: compare `sqlite_schema` from a fresh database with a backup's.
- **SQLite cannot `DROP COLUMN` a column that a foreign key, CHECK, index or trigger names.**
  Take the constraint out of the stored definition with `schema::edit_definitions` and drop the
  triggers, then `ALTER TABLE … DROP COLUMN`, as `m20261124_000001_drop_unused_columns` does;
  a table with children is never rebuilt, because `DROP TABLE` runs each key's action
  (`docs/adr/0027-unused-columns-are-dropped.md`). To add a
  foreign key to an existing column, edit the stored table definition as
  `docs/adr/0003-foreign-keys-by-editing-the-table-definition.md` describes. For FTS5,
  build the index and its triggers with `schema::create_fts` (and `drop_fts` in `down`), then fill
  it from stored rows with `INSERT INTO fts_x(fts_x) VALUES ('rebuild')`; aggregating over `bm25()`
  arms needs a `MATERIALIZED` CTE because query flattening breaks `bm25`.
- **To add a CHECK**, list `schema::Check { table, name, holds }` and call `schema::add_checks` on a
  `begin_write` transaction (`m20261119_000004_single_row_checks` is the template); it refuses
  breaking rows first. A CHECK passes on NULL, so compare a nullable column with `IS`
  (`source IS 'service'`), not `=`.
- **Verify data-moving migrations against a populated copy of `data/glovebox.db`**, not just
  `test_db()`. To migrate a copy, build with `cargo build --release --locked -p glovebox-mcp` and run
  `GLOVEBOX_DB_PATH=<copy> target/release/glovebox-mcp < /dev/null`
  (it migrates at start and exits at end of input; `glovebox backup` does not migrate). The newest
  `data/backups/glovebox-<date>-<time>.db` is a ready populated copy; copy it to a scratch
  directory first, because opening it writes a `backups/` directory beside it. Compare
  `sqlite_schema` and `.dump` output from `main`'s build and the branch's on a pre-migration backup.
  The `sqlite3` CLI starts with foreign keys off: run `PRAGMA foreign_keys = ON` before testing a
  key's action on a copy.
- **Verify a migration again with the binary built from the rebased tree**, and compare every
  content table (`select * from "<t>" order by rowid | shasum`) between `main`'s build and the
  branch's on scratch copies of a backup. To build `main`'s binary, run
  `git worktree add --detach <scratch>/main-tree origin/main`, then
  `CARGO_TARGET_DIR=<scratch>/main-target cargo build --release -p glovebox-mcp` there, and
  `git worktree remove --force` after.
- **A migration on a stacked branch is compared with the build of the branch below it**, not
  `main`'s, so the diff shows only its own tables and columns. Probe each new CHECK on the
  scratch copy with a bad row inside a transaction that is rolled back.
- **When a read starts deriving a value from existing rows**, query a backup copy for the rows
  the new derivation counts that the stored data did not (a completed job with an incident and
  no `resolved` link), and state in the ADR how those records read after the upgrade.
- **A change that moves prose between files proves no sentence was lost**: collapse the whitespace
  of the old text and of the new files, and list every 12-word run of the old text the new files
  lack. Only runs across a section boundary and the edits made on purpose may be missing.
- **`Justfile` recipes**: `just --list` shows only the last comment line above a recipe, so that
  line is a full sentence and the reasons go in comments inside the body. In a shebang recipe,
  assign a command substitution to a variable before testing it: `set -e` ignores a command that
  fails inside `[ … ]`, and the empty output then reads as a pass. Try a guard in a scratch clone
  with `git checkout -B main <branch>`, a scratch `CARGO_INSTALL_ROOT` and a scratch `HOME`.
- **Claude Desktop runs the installed `~/.cargo/bin/glovebox-mcp`**, so a prompt run there
  before the merge and `just install` exercises the build installed last. To check a branch against
  the owner's records, drive its `target/debug/glovebox-mcp` over stdio (`initialize`, then
  `tools/call`) with `GLOVEBOX_DB_PATH` naming a scratch copy of a backup. Pick the words of a
  check prompt by querying the backup for text only the new code can find.
- **`tokio::fs::File` buffers**: always `.flush().await` before the handle drops, or a pending write
  can be silently lost under load.
- **Entity field order**: must match physical DB column order. ALTER TABLE appends columns to the
  end, so new fields go after `created_at`/`updated_at` in the entity struct. A dropped column
  leaves the others in place.
- **N+1 queries**: List functions that load related data must batch with `is_in()` queries, not
  query per record in a loop.
- **Imports**: Use `sea_orm::*` glob imports. Explicit imports create unused-import churn.
  The glob brings `ExprTrait::max` and `min` into scope, so `x.max(0)` on an integer is ambiguous
  there: write `Ord::max(x, 0)`.

## Clippy

Crate-level `#![allow]`s in `glovebox-shared/src/lib.rs` suppress intentional pedantic lints:
- `clippy::option_option`: the double-option convention for update inputs
- `clippy::struct_field_names`: entity fields map to DB column names
- `clippy::wildcard_imports`: `sea_orm::*` is idiomatic
- `clippy::missing_errors_doc`, `clippy::missing_panics_doc`, `clippy::must_use_candidate` and
  `clippy::implicit_hasher`: these target public-API surface, and the rationale is in a comment in
  `lib.rs`

`glovebox-mcp/src/schemas.rs` allows `clippy::option_option` on each module that holds a correct
or update input (every one but `reads` and `recalls`) for the same reason. `[workspace.lints.clippy]` in the root `Cargo.toml` denies the pedantic group for every
crate. Run `cargo clippy --workspace --all-targets --locked -- -D warnings` to verify zero
warnings; it lints test code too. Add a per-function `#[expect(..., reason = "...")]` for
unavoidable cases, such as a test that tells one long story. A test checks a list is empty with
`test_support::assert_empty`, which prints the list when it is not, in preference to a bare
`assert!(… .is_empty())`. Clippy refuses `assert!(!x.is_empty())` in a test as well: write
`assert_ne!(x.len(), 0)`.
Pedantic caps a function at 100 lines (`too_many_lines`), and `work_item::update`,
`vehicle::update` and `budget::forecast_from` sit near it: move a new step into a helper. No
service function carries an `#[allow]` for it; `service_record::update` and `incident::update`
are a sequence of named steps, and a new step is a new helper.

## Non-Interactive Shell Commands

**ALWAYS use non-interactive flags** with file operations to avoid hanging on confirmation prompts.

Shell commands like `cp`, `mv`, and `rm` may be aliased to include `-i` (interactive) mode on some systems, causing the agent to hang indefinitely waiting for y/n input.

**Use these forms instead:**
```bash
# Force overwrite without prompting
cp -f source dest           # NOT: cp source dest
mv -f source dest           # NOT: mv source dest
rm -f file                  # NOT: rm file

# For recursive operations
rm -rf directory            # NOT: rm -r directory
cp -rf source dest          # NOT: cp -r source dest
```

**Other commands that may prompt:**
- `scp` - use `-o BatchMode=yes` for non-interactive
- `ssh` - use `-o BatchMode=yes` to fail instead of prompting
- `apt-get` - use `-y` flag
- `brew` - use `HOMEBREW_NO_AUTO_UPDATE=1` env var

<!-- BEGIN BEADS INTEGRATION v:1 profile:minimal hash:ca08a54f -->
## Beads Issue Tracker

This project uses **bd (beads)** for issue tracking. Run `bd prime` to see full workflow context and commands.

### Quick Reference

```bash
bd ready              # Find available work
bd show <id>          # View issue details
bd update <id> --claim  # Claim work
bd close <id>         # Complete work
```

### Rules

- Use `bd` for ALL task tracking — do NOT use TodoWrite, TaskCreate, or markdown TODO lists
- Run `bd prime` for detailed command reference and session close protocol
- Use `bd remember` for persistent knowledge — do NOT use MEMORY.md files
- Git ignores `.beads/issues.jsonl` (the top-level `.gitignore`), so a bead change makes no
  commit: make the `bd` writes, then run `bd dolt push`. The Dolt database is the record, and
  `bd init` rebuilds it from `refs/dolt/data` on the GitHub remote.
- "database schema is at vN; this bd requires vM" means a newer `bd` was installed: copy
  `.beads/embeddeddolt` aside, run `bd migrate schema`, then `bd dolt push`. The upgrade is
  one-way for every clone, so ask the owner before the push.
- That remote is public, so a bead names a record by its id and never carries a VIN, a claim
  number, an order number or a file path. A commit message and a PR body follow the same rule.

## Session Completion

**When ending a work session**, you MUST complete ALL steps below. Work is NOT complete until `git push` succeeds.

**MANDATORY WORKFLOW:**

1. **File issues for remaining work** - Create issues for anything that needs follow-up
2. **Run quality gates** (if code changed) - Tests, linters, builds
3. **Update issue status** - Close finished work, update in-progress items
4. **PUSH TO REMOTE** - This is MANDATORY:
   ```bash
   git pull --rebase
   bd dolt push
   git push
   git status  # MUST show "up to date with origin"
   ```
5. **Clean up** - Clear stashes, prune remote branches
6. **Verify** - All changes committed AND pushed
7. **Hand off** - Provide context for next session

**CRITICAL RULES:**
- Work is NOT complete until `git push` succeeds
- NEVER stop before pushing - that leaves work stranded locally
- NEVER say "ready to push when you are" - YOU must push
- If push fails, resolve and retry until it succeeds
<!-- END BEADS INTEGRATION -->
