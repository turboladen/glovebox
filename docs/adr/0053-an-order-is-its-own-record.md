# ADR-0053: An order is its own record

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

A part is a row of one vehicle, and the purchase it came in is known only by the `order_ref` each
part carries. One purchase held parts for two cars, so each part was recorded on its car with a
copy of the order number, and nothing held what the order itself stated: its subtotal, tax,
shipping and total. A part bought before the owner chose its car had no row to go in, because a
part needs a vehicle.

## Decision

**An order is a record of its own.** `orders` holds the seller (required, not blank), the order
number (a blank one is stored as absent), the day it was ordered (refused after today), the
subtotal, tax, shipping and total in whole cents (each optional and never negative) and notes.
`order_lines` holds its items: a name, the part number alone, a quantity of at least 1 and an
optional unit price. A line cascades with its order.

**A line's assignment is one value.** A line waits on no car, is assigned to a vehicle, or is
linked to a part of a vehicle (`order::Assignment`, the rule of
`0016-a-state-whose-fields-depend-on-each-other-is-one-enum.md`). `Assignment::write` is the one
writer of `vehicle_id` and `part_id`, and a CHECK refuses a part with no vehicle. Linking a part
gives the line that part's vehicle; a vehicle sent beside a part of another vehicle, and a part
another line holds, are `Invalid`, and the second message names the order that holds it. A part
belongs to at most one line, which a unique index also holds. A linked line stays on its part's
vehicle until the part is unlinked, and unlinking leaves the line on that vehicle.

**An order's number fills an empty `order_ref`, and never overwrites one.** A linked part whose
`order_ref` is blank takes the order's number, as a VIN decode fills only empty fields. The rule
applies at both moments the two meet: when a part is linked, and when `update_order` sets or
changes the number, which fills the blank reference of every part the order's lines link. A part
that records another reference keeps it, and every read of the order gives that line a `note`
naming both, compared as order references compare (ASCII case and surrounding spaces aside).
Clearing the number changes no part. So a part linked before its order had a number is still
found by a search for that number.

**An order is recorded once.** `record_order` with a seller and number a stored order holds
returns that order with `already_recorded: true` and a `message` and writes nothing, as
`record_service` does for an `invoice_ref`. An order with no number is always written. A
correction that changes the seller or the number refuses the pair another stored order holds,
with `Invalid` on `order_number` naming that order, because the second of the two would never be
found by `record_order` again. Both checks run inside the write's transaction. The
order and its lines are written in one transaction, so one refused line writes nothing.

**No cost summary counts an order.** A part's own `cost_cents` is the spend `costs` counts. The
order's lines, tax and shipping are kept for the record and counted by nothing, so recording an
order never changes a car's costs. Every order read carries `lines_total_cents` (quantity times
unit price over the priced lines) and a `note` when the order's subtotal differs from it, and no
write refuses totals that disagree.

**Deletes keep parts.** `delete_vehicle` refuses a vehicle an order line is on, and the database
refuses it too, because the line's vehicle key has no delete action. Deleting a linked part
leaves its line on the part's vehicle with no part. `delete_order` removes the order with its
lines, keeps every part and its `order_ref`, and names the parts it unlinked. Neither delete is
kept for `undo_delete`.

**Orders are reached through their own tools.** No web page shows an order, and
`search_records` does not index orders. A linked part carries the order's number as its
`order_ref`, which is how a search finds an order's parts.

## Alternatives

- **An order table with parts pointing at it.** A part could carry an `order_id`. That leaves a
  part bought before its car is chosen with no row, which is the case orders exist for, and it
  changes the parts table and every part reply.
- **A part with no vehicle.** Letting `parts.vehicle_id` be null would hold the waiting part, but
  every read of a car's parts, the warranty judgment and the cost summary assume a part is on a
  car.
- **Spreading tax and shipping over the parts.** Dividing them into each part's cost would make
  the cost summary count them, but the split is a guess the owner did not make, and the cost
  summary would change whenever an order was recorded.

## Consequences

- `record_part` alone stays enough for a purchase of parts for one car whose totals are not worth
  keeping. The guides say to record an order for a purchase for more than one car, a part bought
  before its car is chosen, or totals worth keeping.
- A line waiting on no car is found with `list_orders` and `waiting: true`.
- A part whose `order_ref` differs from its order's number keeps it; the line's `note` says
  so, and nothing reconciles them.
