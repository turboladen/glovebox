# ADR-0034: Search covers the checklist and shops

- **Status:** Accepted
- **Date:** 2026-12-04

## Context

`search_records` searches the FTS5 indexes over vehicles, services and their lines, incidents and
their followups, research findings, schedule items, jobs, parts and their kit items, and shops.
Much of what the owner writes while planning a shop visit sits in tables with no index: a job's
needs and the reasons for their decisions, the options researched for each need with their
sellers, numbers and rejection reasons, appointments and to-dos. A question such as "which job was
the Bilstein shock for" or "when did I plan the alignment" finds nothing. A match on a shop finds
the shop's five newest services (ADR-0021) and never the shop, so a client that wants the shop
calls `list_shops` and matches the name itself.

## Decision

**Four new indexes cover the checklist**: `fts_job_needs` (name, decision reason),
`fts_need_options` (description, manufacturer, part number, seller, fitment note, rejected reason,
chosen reason), `fts_appointments` (purpose, notes) and `fts_todos` (title, notes). The migration
`m20261204_000001_checklist_search` adds them with their triggers and fills them from the stored
rows. It changes no row.

**A need's or an option's match is a hit on its job.** The hit is a `work_item` with the job's id,
vehicle and title, and the need's or option's matching text as the snippet. A service folds its
line items and a kit its items the same way, so one job matched by its title, a need and two
options is one hit. `get_checklist` with `work_item_id` reads the job with its needs.

**An appointment and a to-do are their own kinds**, `appointment` (titled by its purpose) and
`todo` (titled by its title), each with its vehicle. `get_checklist` with `appointment_id` reads
an appointment, and a to-do shows in its appointment's checklist, or in the unscheduled one when it
is on no appointment. No tool maps a to-do's id to its appointment, so a `todo` hit names it in
`appointment_id`, a key no other kind carries and a to-do on no appointment leaves out.

**A shop is a `shop` hit beside its services.** A match on a shop's name, address or notes returns
the shop, with a null `vehicle_id`, and its five newest services as `service` hits (ADR-0021).
The shop and those services share one rank, and the shop is listed first.
`get_shop` reads the shop. With a vehicle filter, a shop is a hit only when a service or an
appointment of that vehicle names it, and the hit's `vehicle_id` stays null, because a shop belongs
to no car.

**An option's part number matches without its spacing**, as a part's does: a run of query words
equal to the stored number under the same key (letters and digits, case ignored) finds the job.
That hit ranks after the three part-number ranks and ahead of every text match, so a part already
bought leads the job that researched it.

**The scopes follow the kinds.** `todo` covers the planning records: jobs with their needs and
options, appointments and to-dos. The scope `shops` covers the `shop` kind only. `services`
finds a shop's services by its name and returns no `shop` hit. `all` covers everything.

**An appointment is not found by its shop's name.** `get_shop` lists a shop's appointments, so the
shop hit leads to them.

## Alternatives considered

- **Needs and options as kinds of their own.** No tool reads a single need or option: the client
  reads them through the job's checklist. A `job_need` hit would send the client looking for its
  job first, and a job with several matching needs would fill the results with rows of one record.
- **The shop hit alone, without its services.** It would change ADR-0021's rule that a shop's name
  finds the services it did, and a question such as "what did Autohaus do" would take a second
  call.
- **Finding an appointment by its shop's name**, as a service is. A shop's appointments are few and
  `get_shop` lists them, so the shop hit is enough, and the services already take the shop's rank
  five times over.
- **A separate scope for appointments and to-dos.** The owner thinks of jobs, appointments and
  to-dos as one plan, and the `todo` scope names that plan.

## Consequences

- The migration is additive and indexes the stored rows, so a need, option, appointment or to-do
  recorded before the upgrade is found after it.
- The triggers live in the database, so every program keeps the indexes in step once the
  migration has run. The upgrade order in `docs/claude-desktop/README.md` applies as for any
  migration.
- A search that matches a shop returns one more hit than its services. A client that counts a
  shop's services from a search reads the `service` hits only.
- Fifteen tables carry an FTS5 trigger. A transaction that writes to one opens with
  `services::begin_write`, because a no-op first write does not take the lock on those tables.
