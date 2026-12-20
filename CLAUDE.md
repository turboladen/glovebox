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

just coverage             # Line coverage summary (cargo-llvm-cov); run locally about weekly, never in CI. `just coverage-html` for the report
# The dev-workflow plugin (turboladen/selfie-packages) runs `just fmt-file` after each edit and `just ci` before `git push`
# or `gh pr create`, blocking on failure; prefix the command with SKIP_CI_HOOK=1 to bypass it once
cargo clippy --workspace --all-targets --locked -- -D warnings   # Rust lints, tests included (the CI gate; pedantic is set in Cargo.toml)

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

The detailed architecture lives in path-scoped rules, which Claude Code loads when it reads a file
under their paths:

- `.claude/rules/domain-library.md`: `glovebox-shared` (database, entities, services, migrations)
- `.claude/rules/mcp-surface.md`: `glovebox-mcp`, and the shared services its tools call
- `.claude/rules/web-page.md`: `glovebox-web`, and how to check a page by eye

Merging, stacked PRs, worktree agents and `/code-review` rounds are in the `ship-prs` skill. Put a
new lesson in the file for its area rather than here, so this file stays small.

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
