# ADR-0043: A discount is its own line kind

- **Status:** Accepted
- **Date:** 2026-12-10

## Context

A coupon, a dealer discount or a labor credit takes money off an invoice. A service line has no
kind for that, so a discount is filed as a negative `fee` line, and `by_work_kind` nets it into
the fees. A reader of the fee figure then sees tax and shop supplies reduced by a coupon, which
the invoice does not say.

## Decision

**A new line kind, `discount`.** `WorkKind::Discount` is stored, serialized and printed as
`discount`. A discount line carries the negative amount the invoice shows, and the service's
total stays the invoice's own total, so the lines still add up to it.

**Only that kind's sign is checked.** A `discount` line whose `cost_cents` or `unit_cost_cents` is
above zero is `Invalid` and names the line, on a new service and on a correction. The kinds other
than `discount` stay free: a negative `fee` line that is stored keeps reading, and a refund line
on any other kind is not refused. The `service_record_line_items.work_kind` column has no CHECK,
so the sign rule lives in the service layer and no migration is needed.

**`by_work_kind` reports the kind on its own.** It lists every kind of `WorkKind::ALL` that has a
line, so a discount appears beside the fees instead of inside them. `list_services` accepts the
kind as its `work_kind` filter.

## Alternatives

- **Keep negative fee lines.** The fee figure stays wrong, and a client cannot tell a coupon from
  a refund of a charge.
- **Check the sign of every kind.** A refunded part on a repair line is a real invoice line, and
  refusing a negative amount on the other kinds would refuse stored lines on a rewrite.
- **Rewrite stored negative fee lines to `discount` in a migration.** A negative fee is not always
  a coupon, so the owner moves each one with `correct_service`, as the `fixing_mistakes` guide
  says.

## Consequences

- Every program must be rebuilt with the new value, because an older binary cannot read a row
  that holds it (ADR-0004). `just install` rebuilds the MCP server, and the web page is served
  from the checkout.
- Stored lines read as before. A stored negative fee line keeps its kind until the owner corrects
  it.
- The vocabulary migration `m20261115_000001_vocabulary_values` holds the list of values allowed
  when it was written and is not edited. It refuses a database that holds `discount` only when it
  runs again over a finished schema, which happens when the stored migration versions are
  cleared, and a database that has yet to run it cannot hold the new value.
- The `filing_an_invoice` guide says how to file a discount, and `fixing_mistakes` says how to
  move a stored negative fee.
