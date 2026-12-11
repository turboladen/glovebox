# ADR-0033: The web page shows past appointments and parts

- **Status:** Accepted
- **Where it shows:** ADR-0039 puts the list of every appointment on the car's History tab and the parts page on its Parts tab.
- **Date:** 2026-12-02

## Context

The web page has no route for a closed or cancelled appointment or for parts. The home page lists
only open appointments, so a hand-closed or cancelled one is reachable only from its shop's page,
and one with no shop is not reachable at all. No page lists the parts the owner bought and has
not fitted, the parts that came off the car or the parts sent back. The printable history lists
only the parts on the car, because it is written for a buyer. The owner answers "what did I do
with that battery?" or "where did the last appointment end up?" only through Claude Desktop.

## Decision

**The vehicle's page lists every appointment, whatever its status.** `appointment::history`
orders them for reading back: an appointment with no date that still takes work first, because
it is still being planned, even when every job on it is done and it reads done. The rest follow
newest first by `AppointmentSummary::history_day`. For an appointment closed or cancelled by hand
that is the earlier of its planned date and the day it was put away, because one planned for a
later day and called off before it never went ahead on that day; for any other it is the planned
date. Its Date cell prints the day the list is ordered by
(`AppointmentSummary::history_when`, `Closed <day>` or `Cancelled <day>` whenever the put-away
day is the one used), so a row's date never
disagrees with its place. The shop page orders by planned date and keeps printing `not booked`
for an undated row. The rows reuse the shop page's appointment ledger (purpose, shop in place of
the vehicle, date and phase pill), and each links to the appointment's page. The home page's open-needs and open-to-dos counts are left
out, because they read zero on every closed or cancelled appointment. The section is left out
when the vehicle has no appointment.

**Each vehicle has a parts page at `/vehicles/{vid}/parts`,** linked as "Parts" beside "Service
history". `parts_history::for_vehicle` wraps `part::list_on` and groups the parts by status in
the order purchased, installed, replaced and returned, which is the order a part moves through.
Each group reads newest first by the day its status records (the purchase, install, replacement
or return day), so the most recent change leads; a part that records no such day is placed by its
install day, else its purchase day. A part installed at a service with no install day of its
own takes the service's date, read for all such parts in one query. A group with no part is left out. A row shows the days the
part records, the warranty reading (`warranty::text`) on a purchased or installed part only,
because only those can be claimed (`part::is_under_warranty`), a kit's items, the notes, the
return reason, a link to the service that installed it (worded `at a service` only when neither
an install day, a reading nor the service's date can be read) and the job whose need it fills or was returned from. That job
is linked except on a returned part, because the job page lists only the parts its needs hold. A
mileage bound on a sold car is judged at the highest mileage its records hold, as
`list_parts` judges it (ADR 0026). The jobs come from two batched queries, so the page makes no query
per part. The head shows the number of parts and what the parts bought outside an invoice cost,
counted by `costs::is_spend_beyond_invoices`, so it agrees with the vehicle's cost summary.

**A closed or cancelled appointment's page keeps its forms.** No need write looks at the
appointment, so a decision, an order, an arrival, a cleared arrival and a return all post and
leave the appointment put away; a return's to-do goes on the vehicle. Un-ticking a done to-do
reopens a hand-closed appointment, as it does from any page. Tests pin both, and no form is
hidden.

## Alternatives considered

- **Appointments only.** The past appointments would be reachable, but a part bought and never
  fitted, or one sent back, would still be invisible outside Claude Desktop.
- **Parts only.** The parts page alone leaves a dateless closed appointment with no shop
  unreachable.
- **A separate history page that mixes both.** One page per vehicle with appointments, parts
  and records interleaved by date repeats the vehicle page's recent activity and buries the
  parts' status, which is what the owner looks a part up for.

## Consequences

- The demo seed holds a hand-closed and a cancelled appointment and a replaced part, so the
  accessibility crawl reaches every new page and the closed appointment pages.
- The parts page adds one column template, `row--parts`, recorded in ADR 0008.
- A future status of a part needs a place in the group order; `PartStatus::ALL` sets it.
