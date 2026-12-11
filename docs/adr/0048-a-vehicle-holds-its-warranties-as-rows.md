# ADR-0048: A vehicle holds its warranties as rows

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

A vehicle held one warranty in two columns, `warranty_expires_on` and `warranty_expires_miles`,
and `whats_coming` reported it as `warranty`, a `reminders::WarrantyStatus` that carried the two
bounds, the reading `warranty::read` gives (ADR-0026) and `possibly_covered`, true while either
bound still held.

A manufacturer extended the coverage of two components of one car, each to its own age and
mileage. One car can hold several warranties at once (its factory coverage, a powertrain
coverage, a component's extension, an emissions warranty, an extended-warranty contract), and the
two columns hold one. The extensions were filed as research findings with the category `other`,
which no read judges, so nothing said that one of them was close to its mileage bound.

## Decision

**Every warranty of a vehicle is a row of `vehicle_warranties`, the car's own included.** The
owner chose one table as the one home for them on 2026-12-11. A row holds `covers` (what is
covered, required and not blank; `Vehicle` for the car's own coverage), `granted_by`, `starts_on`,
`expires_on`, `expires_miles`, `conditions` and `notes`, and cascades with its vehicle. CHECK
constraints hold that a row has at least one bound, that `expires_miles` is above zero, and that
`starts_on` is not after `expires_on`. A warranty with no bound cannot be judged, so the table
refuses one. `warranty::create` and `warranty::update` check the same rules first and refuse with
`Invalid`; an update is judged on the fields as they stand after it, so clearing the only bound is
refused.

**The bounds are the absolute end.** `expires_on` is a day and `expires_miles` an odometer
reading. A coverage counted from an in-service date ("10 years or 100,000 miles") is entered as its
computed end, with the terms as written in `conditions`. No tool computes an end from a start and
a term: the in-service date is often not the purchase date, and the owner or the document knows it.

**`m20261211_000003_vehicle_warranties` moves the stored warranty and drops the two columns.** For
each vehicle with either column set it writes one row with `covers = 'Vehicle'` and the vehicle's
stamps, then drops both columns with `ALTER TABLE … DROP COLUMN` as ADR-0027 describes. No
constraint, index or trigger names either column (the full-text index of vehicles covers only its
text columns), so no stored definition is edited. The copy and the drop share one transaction, so
a rerun finds the columns gone and adds no row. A stored mileage of zero or less, which no write
refused, is no bound, and the copy treats it as not set: a vehicle with a date and such a mileage
gets a row with the date only, and a vehicle with only such a mileage gets no row. The upgrade does
not stop over one, because every upgraded program refuses to open the old schema and no tool sets
the column, so the owner could not carry out an instruction to correct it. `down` leaves the tables as `up` made them, as the other column-dropping migrations do.

**One judgment per warranty.** `warranty::list_on` returns each row as a `warranty::ListedWarranty`,
the stored fields with `warranty`, the reading `warranty::read` gives at `warranty::odometer_on`.
A listed part's `warranty` is the same reading, so a part's warranty and a vehicle's read alike.
No row carries a `possibly_covered` flag: it would say nearly what `in_force` says, and the guides
told a client never to report the one `WarrantyStatus` carried.

**A warranty that has not started is not in force.** A contract can be bought before the factory
coverage ends and start later. A row whose `starts_on` is after the list's day reads
`in_force: false` and carries `not_started: true`, a key present only then, and the History tab
reads it as `Starts 2028-01-01`. The listing applies the rule, not `warranty::read`, which parts
share and which judges only the two bounds; a part has no start.

**The list puts the warranties in force first,** the one expected to end soonest first: by the
earlier of its expiry date and the day the car's daily mileage reaches its expiry reading, then the
ones whose end cannot be told (a mileage bound alone on a car with no daily rate). The warranties
that have not started follow by start day, and then the ones that have ended, the latest expiry
date first and those with no expiry date last. The id breaks a tie. A sold car is driven at no
rate, so its mileage bounds give no end day. `warranty::odometer_on` gives the odometer and the
rate together, so the reading and the order cannot judge at different mileages, and
`warranty::list_for` takes the mileage and rate a caller has already estimated.

**Reads carry the list.** `whats_coming` carries `warranties` in place of `warranty`, always
serialized and `[]` for a car with none. `get_vehicle` and the `glovebox://vehicles/{id}` resource
carry it too, through `vehicle::get_on`. `add_warranty`, `list_warranties`, `update_warranty` and
`delete_warranty` write and read the rows, and `add_vehicle` and `update_vehicle` take no warranty
argument and refuse `warranty_expires_on` and `warranty_expires_miles` as unknown. `delete_vehicle`
refuses a car that holds a warranty, as it refuses one with a service: the warranty would cascade
with the car, and its delete cannot be undone. The History tab prints a Warranties section (what is covered, the
bounds, the `warranty::text` reading, who grants it, and the conditions beneath) on an archived
car's page too, and a car with none shows no section.

## Alternatives

- **Keeping the two columns for the car's own warranty and a table for the rest.** Two homes for
  one kind of record means two writers, two readers and two answers to "what covers this car", and
  a factory powertrain coverage would still have nowhere to go.
- **Filing coverage extensions as research findings with a category of their own.** A finding has
  no bounds, so no read could judge it, and the finding lifecycle (open, planned, done) does not
  describe a coverage.
- **Storing a term (years and miles from a start).** Every read would compute the end, and the
  start a term counts from differs between documents. The computed end is what the reading needs.
- **Keeping `possibly_covered` on each row.** It is derivable from the per-bound facts every
  reading carries, and the guides only ever said not to report it.

## Consequences

- The `whats_coming` reply carries `warranties` and no `warranty` key. Each entry has the row's
  keys (`id`, `vehicle_id`, `covers`, `granted_by`, `starts_on`, `expires_on`, `expires_miles`,
  `conditions`, `notes`, `created_at`, `updated_at`), `warranty` with `in_force`, `date_passed`,
  `mileage_passed`, `days_left`, `miles_left` and `judged_at_miles`, and `not_started` for a
  warranty that starts after today. No reply carries `possibly_covered`. `get_vehicle` carries
  `warranties` and neither `warranty_expires_on` nor `warranty_expires_miles`.
- After the upgrade a vehicle that stored a warranty lists one row covering `Vehicle` with the
  same bounds, so `whats_coming` judges it as it did, and a vehicle that stored neither lists none.
  A stored mileage of zero or less, which judged as already passed, is copied as no bound, so a
  row with a date and such a mileage reads by its date alone.
  The research findings that describe a coverage extension stay findings until the owner records
  each as a warranty and dismisses the finding in a conversation.
- `search_records` does not cover warranties: no full-text index is built over the table, so a
  search for a covered component finds no warranty. `list_warranties` lists them all.
- A deleted warranty cannot be undone.
