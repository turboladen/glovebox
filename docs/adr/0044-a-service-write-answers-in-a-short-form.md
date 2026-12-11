# ADR-0044: A service write answers in a short form

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

`record_service` and `correct_service` answered with the whole service read: every line, every
part with its kit contents and every link. An import files one document per call, so twenty calls
put twenty full reads into one conversation, and the client then reads the rows it just sent. The
client needs the reply for what the server found: the follow-up keys that ask it to question the
owner (`unfitted_needs`, `open_incidents`, `same_order_parts`, `invoice_on_other_vehicles`) and
the keys a correction reports.

`list_parts` has the same shape of problem, and ADR 0040 answered it with a short row by default
and `detail: "full"` for the whole record.

## Decision

**Both tools answer a short form by default and `detail: "full"` answers the whole read.** The
argument is `detail::Detail`, the enum `list_parts` takes, so one schema value and one default
serve both. The shared functions `service_record::create` and `update` return the full read.
`ServiceRecordWithLinks::into_reply` builds the short form from it in the shared crate, and the
handler only picks the form by `detail`.

**The short form holds** the service's `id`, `vehicle_id`, `service_date`, `description`,
`appointment_id`, `total_cost_cents`, `owner_paid_cents`, `lines_total_cents` and `note`; a
`line_item_count`; the ids of what the call wrote or linked (`part_ids`, `schedule_item_ids`,
`completed_work_item_ids`, `resolved_incident_ids`, `noticed_incident_ids`,
`performed_recall_ids`, `wear_reading_ids`); and every follow-up key of the full read with the
same name, value and presence rule: `already_recorded`, `message`, `possible_duplicates`,
`invoice_on_other_vehicles`, `same_order_parts`, `unfitted_needs`, `open_incidents`,
`quoted_work_items` and each key a correction reports. `get_service` reads the lines, parts and
links.

**A test keeps the two forms in step.** It fills every follow-up of a full read, names every field
of the read in an exhaustive destructuring, and requires the short form to carry each key of the
full read except the ones listed as full-only. A field added to the read fails the build of that
test until the short form accounts for it. A second test requires every reply key a guide names
for these tools to be a key of the short form, and the invoice of ten lines and four parts, one a
kit, answers in under 4,000 characters.

**The guides send the client to `get_service`** where a step needs a row, such as the titles of the
incidents a service resolved.

## Alternatives considered

- **Omit the argument and always answer short.** A caller that wants the rows right after a write
  would need a second call, and `list_parts` already offers `full`.
- **Build the short form in the handler.** The handler would then know which keys are follow-ups,
  and the layering rule keeps domain decisions in the shared crate.
- **A flattened struct of follow-ups shared by both forms.** It would remove the repeated field
  list, but every reader of the full read would name the field through the group, a change to a
  reply that the tests pin.

## Consequences

- A client or test that read `line_items`, `parts`, `resolved_incidents`, `performed_recalls`,
  `completed_work_items`, `noticed_incidents`, `wear_readings` or a record column such as
  `invoice_ref` from these replies sends `detail: "full"` or reads `get_service`.
- A reply for an invoice of ten lines and four parts is under 4,000 characters.
- No stored record changes, and the web page, which calls the shared functions, is unchanged.
