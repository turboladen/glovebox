# ADR-0042: A service states the owner's share

- **Status:** Accepted
- **Date:** 2026-12-10

## Context

The owner's share of a service is judged line by line: a self-paid service is the owner's except
for the lines someone else paid, and a service someone else paid is the owner's only for the
lines marked `self` (`service_record::effective_payer`, `costs::out_of_pocket_per_service`).

An insurer or a service contract pays a bill less a flat deductible, and a flat amount belongs to
no line. Filing such an invoice means making up a line for the payer's portion or the
deductible, so the lines do not match the paperwork and `by_work_kind` reports amounts no
invoice shows. The owner's rule is that no number is invented.

## Decision

**The figure lives on the service.** `service_records.owner_paid_cents` is nullable. When it is
set, the owner paid exactly that much of the service's total, whatever the lines and the
service's `paid_by` say, and the rest of the total is covered. A CHECK keeps it at zero or more,
requires a total, and keeps it at or below `total_cost_cents`. The service layer checks the final
state of a write first and answers `Invalid` on `owner_paid_cents`, so a correction that lowers or
clears the total under a stored share is refused until the share changes with it.

The figure is stored on the service, not on an incident. A service-contract claim has no
accident, and one service can resolve two incidents, so an incident has no single deductible to
read. An insurer's claim details still go on the accident incident, which the service names in
`resolved_incident_ids`.

**Every reader of the owner's share goes through one function.** `costs::out_of_pocket_per_service`
returns the stated share for such a service. The summary's figures, the monthly buckets, a
shop's history and a service's page all read it, so a stated share is what each reports.
`covered_work` lists a service whose stated share is below its total, with empty `lines`, because
a flat share fits no line, and each entry carries `owner_paid_cents`. A service page prints no
payer on the lines of such a service.

**`by_work_kind` leaves the lines of such a service unsplit.** A kind's `line_count` and
`cost_cents` count every line. Its `out_of_pocket_cents` and `covered_cents` leave out
the lines of a service that states a share, and `unsplit_cents` holds those lines' amounts, so
`cost_cents` is the sum of the three. `CostSummary::services_with_owner_share` names the counted
services that state a share, oldest first, so a client can say which lines are in no split.

## Alternatives

- **Read the deductible from the incident.** A service-contract claim has no incident, a service
  can name two, and the deductible is a fact of the invoice, not of the accident.
- **Split the share across the lines in proportion to their amounts.** The result would put a
  payer on each line that the invoice does not show, which is the invented number the owner
  refuses.
- **Keep inventing a line for the payer's portion.** It makes the lines add up and makes every
  per-kind figure wrong.

## Consequences

- Every stored service reads as before: the column is NULL, and the line-by-line rule applies.
- The owner's share and `by_work_kind` do not agree for a service with a stated share, as
  they do not for a service with no total. The guides tell a client to say so
  and never to split those lines itself.
- Filing, correcting and reading the figure is documented in the `filing_an_invoice`,
  `importing_a_history`, `fixing_mistakes` and `looking_things_up` guides. The project prompt
  does not change.
