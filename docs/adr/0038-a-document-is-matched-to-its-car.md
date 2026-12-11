# ADR-0038: A document is matched to its car before it is filed

- **Status:** Accepted
- **Date:** 2026-12-10

## Context

The garage can hold two cars of the same year and make, such as a 2017 Golf GTI and a 2017 Golf
Alltrack, and an invoice often prints the car as "2017 VOLKSWAGEN GOLF". Every write takes a
`vehicle_id`, so the server files a record under whichever car the client names. A service's
parts, jobs, schedule items, incidents and recalls all belong to its vehicle, so a service filed
under the wrong car is corrected only by deleting it and filing it again.

## Decision

**`list_vehicles` returns each car's VIN and license plate** beside its id, name, year, make and
model, so the client can tell the cars apart from the first call of a conversation.

**The client matches a document to a car by the VIN or plate printed on it.** The project
prompt's opening step and the `filing_an_invoice` guide state the rule: a VIN printed in part
matches the car whose VIN ends with it, the client asks the owner when the document shows neither
or matches no car, and it never picks a car by year, make or model alone.

**`record_service` and `correct_service` report an invoice number another car holds.** A new
record whose `invoice_ref` is already on a service of another vehicle is written, and its reply
lists that service in `invoice_on_other_vehicles` (the vehicle's id and name, the service's id
and date). A correction that sets an `invoice_ref` reports the same way. The key is absent when
no other vehicle holds the number, on a read, on a correction that sends no number, and when
`record_service` returned a record already filed. The `fixing_mistakes` guide gives the steps
for a service on the wrong car.

## Alternatives considered

- **Refusing an invoice number another car holds.** Two shops can print the same number, and the
  refusal would need an argument to override it. The number is also a weak sign: a wrong-car
  filing is refused only when the other car already holds that invoice.
- **A VIN argument on `record_service` that the server compares with the vehicle's.** Invoices
  print the VIN in full, in part or not at all, so the server could check only some calls, and
  the client would still need the matching rule for the rest. It can be added beside this rule.
- **A tool that moves a service to another car.** Every record the service links to belongs to
  the first car, so a move would have to delete or re-create each of them, which is what deleting
  and filing again already does with the owner's answer for each.

## Consequences

- The first filing of an invoice under the wrong car is caught only by the client's matching.
  The server reports it when the same number later reaches the other car, so the record on the
  wrong car can be the older of the two, and the guide tells the client to check both.
- A VIN is stored only in full, because a VIN printed in part matches by its ending.
- A car with no VIN and no plate on file cannot be matched by either, so the client asks.
- No stored record changes. The reply key is new and appears only when it lists a service.

## Addendum 2026-12-10: a part write reports the parts on the same order

A part can be recorded twice, once from a purchase and once from the invoice that installed it.
`record_part`, `correct_part` (when the call sets an `order_ref`), `mark_need_ordered` and the
inline parts of `record_service` list the other parts that carry the same order number in
`same_order_parts`: each one's id, vehicle, name, part number and status.

- **The lookup crosses vehicles,** because one order can hold parts for two cars, and the client
  needs to see a part on the other car to ask which car it belongs to.
- **The key reports and refuses nothing.** The write succeeds, and the client asks the owner
  whether the new part is one of the listed ones. The key is absent when no part matches and is
  read before the commit, as `invoice_on_other_vehicles` is.
- **The key sits on the write replies** (`part::WrittenPart`, `need::NeedPurchase` and
  `ServiceRecordWithLinks`) **and never on `PartView`,** which `list_parts`, the work sheet and
  other replies flatten.
- **Parts the same call wrote are left out,** so one invoice's inline parts never list each other.
- **The comparison ignores ASCII case and surrounding spaces, tabs and line breaks,** and a blank order number matches
  nothing. The stored text is not changed.
