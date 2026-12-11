# ADR-0050: A part records how its install is known

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

A part is recorded as installed on the strength of an invoice, or because the owner says it is on
the car. An invoice that says the shop used the customer's parts and names none leaves the owner
choosing which recorded parts went on. Nothing on the part says which of these happened, and a
buyer or a warranty claim may ask how the owner knows the part is on the car. The owner decided
on 2026-12-11 to record it.

## Decision

**A part may carry the basis for its install.** `parts.install_basis` is a nullable vocabulary,
`part::InstallBasis`, with three values:

- `invoice_lists_part`: the invoice names this part.
- `invoice_mentions_customer_parts`: the invoice says the shop fitted the customer's parts and
  names none.
- `owner_verified`: the owner looked at the car and the part is on it.

`parts.install_verified_on` is the day the owner looked, and it goes only with `owner_verified`.

**NULL means nobody has said.** A stored part has no basis after the migration, because nothing
records how any of them was known, and a part written without one stays NULL. A client never fills
the column in to look complete: no tool chooses a basis for the owner.

**The pair is one fact with data**, as ADR-0016 describes for a state whose fields depend on each
other. `part::HowKnown` is `NotRecorded`, `InvoiceListsPart`, `InvoiceMentionsCustomerParts` or
`OwnerVerified(Option<NaiveDate>)`. It is a field of `Install`, so `PartState::write` is the only
function that stores it, with the other install details. A part that stops being installed, by
going back to `purchased` or being returned, loses its basis as it loses its install details. A
part that goes from `installed` to `replaced` keeps it.

**Storage stays flat.** The migration `m20261211_000005_part_install_basis` adds the two columns
and three CHECK constraints: the basis is one of the three values, a basis sits only on a part whose status
is `installed` or `replaced`, and a verified day sits only with `owner_verified`. Reads carry
`install_basis` and `install_verified_on`, each left out when not set. `list_parts` answers its
short row without them and its `detail: "full"` row with them, and takes an `install_basis` filter.

**Refusals.** A basis on a part that is not installed or replaced is `Invalid` on `install_basis`.
A verified day with any other basis is `Invalid` on `install_verified_on`, and a day after today is
refused as every write of a day is.

**Who writes it.**

- `correct_part` takes `install_basis` and `install_verified_on`, each absent to leave it, null to
  clear it. Changing the basis drops the stored day, so clearing the basis clears the day, and
  `owner_verified` with no day stores no day. This is the only tool that records `owner_verified`.
- `record_part` takes both for a part recorded as already installed or replaced.
- `record_service` takes `install_basis` on each inline part and `fitted_parts_basis` for every id
  in `part_ids`, and `correct_service` takes `fitted_parts_basis` for the parts its `part_ids` add.
  Only the two invoice values are accepted there, because a service's invoice cannot verify that a
  part is on the car. A basis sent without `part_ids` is `Invalid` on `fitted_parts_basis`. The
  basis reaches only a part the service does not install yet: a part it installs keeps what it has,
  and the owner's own check stands whatever is sent. A part another service installed loses an
  invoice basis, which describes one invoice, and keeps the owner's own check. `correct_part` moving
  a part to another service or off every service does the same unless it sends a basis. One
  function, `HowKnown::without_invoice`, decides what survives leaving a service.
- `delete_service` with `done_another_way` drops the invoice from the part, so an invoice basis
  goes with it and an owner check stays. `did_not_happen` takes an installed part off the car, which
  clears its basis; a replaced part keeps only the owner's check.
- `mark_need_received`, `link_part_to_need` and the web forms do not touch it.

**The parts page prints one line** beneath an installed or replaced part that has a basis, from
`HowKnown::text`: "The invoice lists this part.", "The invoice says the shop fitted the customer's
parts and names none.", "The owner checked it on the car on 2026-12-11." or, with no day, "The
owner checked it on the car." The printable history does not change.

**The guides carry the rule.** `filing_an_invoice` tells the client to send
`fitted_parts_basis: "invoice_mentions_customer_parts"` with the ids Steve says went on when the
invoice says the shop used the customer's parts and names none, and `fixing_mistakes` tells it to
record `owner_verified` when Steve says he looked.

## Alternatives considered

- **A note on the part.** Free text cannot be filtered, cannot be refused when it contradicts the
  status, and reads differently each time it is written.
- **One column holding a sentence or a boolean "verified".** A boolean loses which kind of
  evidence stands behind the install, which is the question a buyer asks.
- **A basis for parts that are not installed.** No question about how the owner knows a part is on
  the car applies to a part that is not.
- **Defaulting the basis from the invoice.** An invoice that names no parts says nothing about
  which recorded part went on, so a default would assert a fact nobody stated.
- **A verified day that is always required.** The owner often knows a part is on the car and not
  the day, and an invented day is a false record, as ADR-0045 describes for a received part.

## Consequences

- A part read has two more keys, present only when set.
- Existing parts carry no basis; each needs a `correct_part` to gain a basis.
- A new install basis is a new value in the macro call and a migration that rewrites the CHECK.
- Every program must be rebuilt with the migration, because an older binary cannot read a row
  that holds the new columns' values.
