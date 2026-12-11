# ADR-0046: A job addresses several incidents

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

A job (`work_items`) held one `incident_id`. One diagnostic visit can address two complaints, such
as a rattle and a pull to one side, and the column could name only one of them. The other was
named only in the job's notes, so the work sheet printed one reported symptom, the Open work tab
listed the second incident as open with no job, and the service that completed the job did not
resolve it.

## Decision

**A job lists the incidents it addresses in `work_item_incidents`, which replaces the column.** A
row holds a job id and an incident id, the pair is the key, and both keys cascade on delete, so
deleting a job or an incident removes only its links. `m20261211_000002_job_incidents` creates the
table, copies every stored `work_items.incident_id` into it, and drops the column with its index
and its foreign key, editing the stored definition as ADR-0027 describes.

**Every rule of ADR-0018 holds per incident.** A service resolves every incident of each job it
completes (`incident::resolvers_of_services` and `resolvers_of_incidents` read the junction), and
no link is stored for any of them. Taking a job off a service releases each of its incidents that
the invoice does not name and no other job of the service addresses; `did_not_happen` reopens
those and no other. Deleting a completed job keeps its service as a stored resolver of each
incident. Giving a completed job an incident resolves that incident, and taking one off it
releases the service from that incident only.

**Reads and writes carry a list.** Every job read carries `incident_ids` in ascending order.
`plan_work` takes `incident_ids`, and `update_planned_work` takes `incident_ids` as a list that
REPLACES the stored one: an absent key or `null` leaves it, and `[]` clears it, as
`correct_service`'s replacing lists do. `update_planned_work` names every incident the service
stopped resolving in `released_incident_ids`. Each incident id is checked against the vehicle, and
an incident of another vehicle is the same `NotFound` as a missing one, with nothing written.

**The work sheet prints a symptom per incident.** A sheet job carries `incident_ids` and
`symptoms`, one for each of its incidents that is unresolved and not a note, in id order. The
waiting list counts an incident as covered by any planned job that addresses it, and a service
reply's `open_incidents` lists every planned job that addresses each incident.

## Alternatives considered

- **Keep the column beside a junction for the further incidents.** Every reader would read two
  places, a job could name one incident twice, and "the first incident" would carry a meaning no
  rule needs.
- **A typed link between incidents (related to, caused by).** It says something different: that
  two complaints are one fault. The owner knows that only after the diagnosis, and a job still
  addresses both. Such a link can be added later without changing this table.
- **Name the second incident in the job's notes.** That is what the column forced, and no rule
  reads notes.

## Consequences

- After the upgrade a job that named an incident lists that one incident, and a job that named
  none lists none. Each incident is resolved by the same services before and after, because the
  junction holds the same pairs the column did. No `resolved` flag changes.
- The reply key `released_incident_id` of `update_planned_work` becomes `released_incident_ids`,
  and the work sheet's `incident_id`, `symptom` and `symptom_description` become `incident_ids`
  and `symptoms`. A client built on the old keys reads nothing there.
- `down` changes nothing, because one column cannot hold a job's several incidents.
- Every migration still runs again over the finished schema. The ones that read
  `work_items.incident_id` (`m20261114_000003_work_item_link_foreign_keys`,
  `m20261120_000002_job_incident_links` and `m20261120_000003_incident_resolved_by_hand`) skip
  that step once the column is gone.
- A program built before the migration refuses to open a migrated database, and its queries name
  the dropped column, so every program is rebuilt before a new one opens the database, in the
  order `docs/claude-desktop/README.md` gives under "Upgrading".
