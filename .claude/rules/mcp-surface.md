---
paths:
  - "glovebox-mcp/**"
  - "glovebox-shared/src/services/**"
  - "docs/claude-desktop/**"
---

# MCP surface (`glovebox-mcp/`)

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
