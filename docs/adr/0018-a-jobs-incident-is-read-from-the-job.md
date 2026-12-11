# ADR-0018: A job's incident is read from the job

- **Status:** Accepted
- **Date:** 2026-11-19

## Context

A service resolves an incident in two ways. The invoice can name the incident
(`resolved_incident_ids` on `record_service`, or `resolved_by_service_ids` on `update_incident`),
which stores a `resolved` row in `incident_service_links`. Or the service can complete a planned
job that was filed from the incident (`work_items.incident_id`).

A stored link holds an incident id, a service id and a role. A link written for a completed job
would be the same row as a link the invoice named, so nothing could tell them apart when
`correct_service` takes the job off the service. ADR-0017 met the same shape for schedule items.

## Decision

**A job's incident is read from the job and never stored as a link.** A service resolved the
incidents its stored `resolved` links name and the incident of each job it completes.
`incident::resolvers_of_services` and `incident::resolvers_of_incidents` return that union, and
every reader goes through one of them: a service's `resolved_incidents`, an incident's
`resolved_by`, the work a correction or a delete would undo, and the check for another service
that also resolved the incident. Completing a job marks its incident resolved
(`incident::mark_resolved`) and stores nothing.

**A stored link means the invoice named the incident, and it stays when the job leaves.** A
service can hold both: the stored link beside a job filed from the same incident. Taking the job
off then changes nothing about the incident, because the invoice still says the service fixed
it.

This is where incidents differ from ADR-0017, in which an item named beside its job follows the
job. A schedule item named beside its job is usually a read sent back, and the reminder is
derived, so dropping the link loses nothing the owner cannot see. An incident's `resolved` flag
is stored, and reopening an incident the invoice names is a wrong record.

## Alternatives considered

- **The rule of ADR-0017: drop a stored link that repeats a job's incident.** One rule for both
  link kinds, but taking the job off would reopen an incident the invoice resolved.
- **A column on the link that names the job.** The link's primary key is the incident, the
  service and the role, so one row cannot say that the invoice named the incident and a job also
  brought it.
- **Storing the link and removing it when the job is taken off.** The stored row cannot say
  whether the invoice also named the incident.

## Consequences

- `correct_service` taking a job off releases the job's incident only when no other job of the
  service came from it and the invoice did not name it. After `did_not_happen` the incident
  reads unresolved unless another service resolved it. After `done_another_way` it stays
  resolved and the service stops being one of its resolvers. No link is written or removed.
- `update_incident` replaces the stored links of the services no job brings. A service that a
  job brings stays in `resolved_by` whatever the list says and keeps the link it has: a stored
  one stays, and a list sent back from a read stores none. An empty list leaves the incident
  resolved while a job still resolves it.
- Deleting a completed job removes the job's record and says nothing about the work, so the
  service keeps the incident as a stored link (`incident::keep_resolver`), as it keeps the
  schedule item. No link is stored while another job of the service came from the incident.
- Setting a completed job back to planned or dropped, or giving it another incident, with
  `update_planned_work` takes the service out of the incident's resolvers and leaves the
  `resolved` flag alone. Only a correction of the service says whether the work happened, and a
  later correction or delete of that service does not reopen the incident, because the service
  is not one of its resolvers. Giving a completed job an incident marks that incident resolved.
- A service that a job brings is ignored in the list `update_incident` replaces, so a list that
  names only such services leaves the `resolved` flag alone. The owner sets the flag with
  `resolved`. `update_planned_work` names the incident and the service in
  `released_incident_id` and `released_from_service_id` when a job edit takes the service out of
  the incident's resolvers.
- `correct_service` stores that the invoice named an incident. Its `resolved_incident_ids`
  REPLACES the service's stored `resolved` links, and a service read flags each resolved incident
  with `named_by_invoice`, because the list a read shows also holds the incidents only a job
  brings. A list sent back whole would store those as named, so the argument's description says
  to send only the flagged ones, and a name stored by mistake comes off with another call.
  Taking a name off releases the incident as taking its job off does, unless a job of the service
  still brings it. `update_incident` takes a service a job brings as a read sent back. A link
  the migration removes is stored by naming the incident here.
- `named_by_invoice` reads true for every stored `resolved` link of the service. Besides the
  links an invoice named, that covers a link `log_incident` or `update_incident` stored from
  `resolved_by_service_ids` and the one kept when a completed job is deleted. An id sent in
  `resolved_incident_ids` with the call that takes its job off is ignored unless it is stored
  already, as `schedule_item_ids` ignores the item of a job taken off.
- `m20261120_000002_job_incident_links` removes the stored `resolved` links that repeat a
  completed job's incident. Such a row cannot say whether the invoice named the incident, so it
  is taken as the job's: each incident reads resolved by the same services before and after, and
  taking such a job off reopens its incident.
- A job completed before this decision whose service held no `resolved` link to the job's
  incident (the owner removed it, or the job was given the incident afterwards) reads as a
  resolver of that incident from the upgrade on, whatever the incident's `resolved` flag says.
  The flag is not changed. Clearing the job's incident takes the service off again.
- An incident the owner marked resolved by hand carries `resolved_by_hand`, and `did_not_happen`
  leaves it resolved (ADR-0019).

## Addendum 2026-12-11: a job addresses several incidents

A job lists the incidents it addresses in `work_item_incidents` (ADR-0046), and every rule above
holds for each incident of the list. A service that completes the job resolves each of them and
stores no link for any. Taking the job off releases each one that the invoice does not name and no
other job of the service addresses, deleting the completed job keeps a stored link for each one no
other job brings. Every job read carries the list as `incident_ids`, and `update_planned_work`
names every incident the service stopped resolving in `released_incident_ids`, which takes the
place of the `released_incident_id` named above. The work sheet prints one entry of `symptoms` for
each incident of a planned job that is unresolved and not a note.
