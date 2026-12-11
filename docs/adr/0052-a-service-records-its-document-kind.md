# ADR-0052: A service records its document kind

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

Two services were filed from work orders that print an estimate and no final total. A service had
nowhere to say what kind of document it came from, so the client put a `WO ` prefix on
`invoice_ref`. That column is also the key `record_service` uses to recognize a repeated document,
so a prefix on it makes the same document file twice under two spellings. The estimate had no
column either, and filing it as `total_cost_cents` would have put an unbilled figure into every
cost sum. The owner decided on 2026-12-11 that a service records the kind of document it came from
and the estimated total that document prints, and that no sum counts an estimated total.

## Decision

**A service may carry a document kind.** `service_records.document_kind` is a nullable vocabulary,
`service_record::DocumentKind`, with three values: `invoice`, `work_order` and `receipt`. NULL means
the kind is not recorded, and a client leaves it out when it cannot tell. A CHECK holds the column
to the list.

**There is no `estimate` kind.** An estimate for work that was not done is planned work with a
quote (ADR-0012), so a document that is only a quote is not a service. A work order that was
carried out is a service, and its printed estimate is a figure on it.

**A service may carry an estimated total.** `service_records.estimated_total_cents` is nullable
integer cents, zero or more (a CHECK and an `Invalid` on `estimated_total_cents`).

**The estimate and the total are independent.** A service may hold both, and no write refuses or
clears one because of the other. A work order's estimate stays what the document said after the
final total arrives.

**No sum counts an estimated total.** Not `total_cost_cents` of a service read, `lines_total_cents`
or a service's `note`; not the owner's share; not the cost summary's totals, `by_work_kind`,
`covered_work` or cost per 1,000 miles; not the budget forecast. The figure is stored and shown
beside the service.

**The cost summary lists it with the services that have no total.** Each entry of
`services_without_total` carries `document_kind` and `estimated_total_cents` when set, and
`CostSummary::without_total_note` says how many listed services have an estimate and that no total
counts it. A service that has a total is not listed, whatever else it holds.

**`invoice_ref` holds the document's own number whatever its kind**, and never a word or prefix
that names the kind. The repeated-document check is by `(vehicle, invoice_ref)` as before.

**Where it shows.** Every service read carries both values, and the short reply of `record_service`
and `correct_service` carries each when set. A service's page prints the kind as "Document" and the
estimate as "Estimated total", an entry of its own beside "Total". No other page changes.

## Alternatives considered

- **A kind prefix on `invoice_ref`.** It is what the client did. It breaks the repeated-document
  check and cannot be queried.
- **An `estimate` kind.** A document that is only an estimate is planned work, and a second place
  for it would let a service stand for work nobody did.
- **Counting the estimate until a final total arrives.** The money figures would then change when
  a bill arrives for reasons no record shows, and a service with an estimate would look billed.
- **Storing the estimate in `notes`.** Free text cannot be listed or kept out of the sums.

## Consequences

- The migration sets nothing on stored services, so every stored service reads with no kind and no
  estimate.
- A new vocabulary value needs a migration that rewrites the CHECK, and every program must be
  rebuilt with it.
- A `list_services` filter on the kind, search over it and the demo seed are not part of this
  decision.
