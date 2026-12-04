# ADR-0032: A renewal is a schedule item with a stated due date

- **Status:** Accepted
- **Date:** 2026-12-02

## Context

Registration, a state inspection and insurance renewal recur on dates that are not maintenance,
and the owner wants them in the same "what is coming" answer. A time-only schedule item (smog
check every 24 months) already recurs, and a service with a `fee` or `inspection` line that names
the item resets it. What it cannot say is "due on 2027-03-31" before its first recorded renewal:
with no linked service the reminder counts from the purchase date, which rarely matches the date
on the registration card.

## Decision

**A schedule item may be marked a renewal, `is_renewal`: paperwork such as registration, an
inspection sticker or insurance, not work on the car.** `add_schedule_item` and
`update_schedule_item` take it as `renewal`, and only a vehicle's own item can be one;
`fill_from_inherited` and `copy_for_vehicle` never set it from an inherited row. A renewal stays in
the reminders, the budget forecast and the home page's waiting list, but `calculate_bundles` leaves
it out of the one-shop-trip suggestion and `milestone::from_reminders` leaves it out of all three
of a milestone's lists, since no shop does it.

**Any of a vehicle's own items, renewal or not, may hold `next_due_on`, a due date the owner
states.** `add_schedule_item` and `update_schedule_item` take it (`null` clears it on update). A
platform or template item never holds one, and `fill_from_inherited` does not copy it, since the
date belongs to one car.

**The item also stores the day the date was stated, `next_due_stated_on`, and the stated date is
the item's time due date until a service that satisfies the item (one naming it, or completing a
job filed for it) is dated after that day.** While
it applies, `due_at_date` is `next_due_on` and the reminder carries it as `stated_due_on` (left
out of the JSON otherwise). `baseline` keeps saying what the item counts from (`last_service`,
`purchase` or `none`), so an item with a mileage interval and no history still reads `none`.
After such a service the item reads like any other and counts from its latest service by its
interval, so an item with no time interval then has no due date. `reminders::stated_due_on` holds
the rule.

- A service dated on the stated day cancels the date only when the date falls no later than half
  the item's `interval_months` after the service (the service's date plus `warning_days` for an
  item with no time interval; half of an odd number of months is the whole months and 15 days). Such a date is the expiry the service renewed: the owner added the
  item with the current card's date and recorded today's renewal in the same session. A later
  date is the new expiry the owner stated beside the renewal, and it holds. Half an interval sits
  midway between the two, so a renewal a few weeks early or late still reads right.
- A service dated before it, such as an old invoice recorded later, never cancels it.
- A stated date in the past with no later service reads overdue.
- `due_at_miles` keeps counting from the latest linked service, else the purchase, so an item with
  a mileage interval too keeps its mileage judgment.

**The two columns describe one fact and have one writer**, `schedule::StatedDue` (ADR-0016). A
call that sends `next_due_on`, on create or update, states it as of the day the write was given,
whether or not the item already holds that date; an absent key leaves both columns alone, and
`null` clears both. Sending the held date again is the same as keeping it while the date is in
force, and brings it back into force after a service took it out. The tool descriptions therefore
tell the client to send `next_due_on` only to state a date, never to echo one back from a read.

**CHECK constraints hold the rules in the database**: the two dates are NULL together or set together, and
`next_due_on` and `is_renewal` sit only on a row with a `vehicle_id`. The entity and the JSON stay
flat, and `list_schedule` shows all three columns.

## Alternatives

- **Ending the date at the start of the cycle it closes** (`next_due_on` less `interval_months`,
  less `warning_days` with no interval), judged from the stored rows alone. A date the owner
  states after a late renewal falls in the same cycle as that renewal: renewing on 2027-04-05 and
  then stating the new expiry 2028-03-31 makes the renewal cancel the new date, so the item reads
  due 2028-04-05 and silently ignores what the owner said. For an item with no time interval the
  cycle start is a guess borrowed from the warning window.
- **Breaking a same-day tie by comparing the service's `created_at` with a stored stamp of when
  the date was stated.** It would need a third column for one fact, and it would compare a UTC
  stamp with a local calendar day, which disagree for part of every day.
- **Keeping the stated day when the same date is sent again.** A date a later service took out of
  force could then not be stated again, while the reply showed it as held.
- **Clearing `next_due_on` when a service that satisfies the item is recorded.** A service
  satisfies an item through a stored link or through a completed job's schedule item, which is
  read from the job and never stored (ADR-0017), and the row the vehicle tracks under a name is
  resolved when read (ADR-0020). Every write that completes a job, changes a job's item, links a
  service or corrects a service would have to clear it, and undoing such a write could not bring
  the date back.
- **A separate renewals table with its own tools and reminder path.** It would duplicate the
  schedule item's interval, warning window, estimate and service links, and a second reminder path
  would have to be merged into `whats_coming`, the forecast and the home page.
- **A to-do with a due date.** To-dos belong to appointments and do not recur.
- **Workflow guidance only.** Without a stored date, a renewal not yet recorded reads due from the
  purchase date, which is wrong for most cars.

## Consequences

- After an early renewal the item counts from the renewal by the interval until the owner states
  the new expiry, so a renewal recorded weeks early reads due a little early until then. The
  `building_the_schedule` workflow guide tells the client to send the new expiry after recording
  a renewal when the paperwork gives one.
- After recording an item's newest renewal the client states the new expiry or, when that is not
  known yet, clears `next_due_on` with `null` so the item counts from the renewal. A renewal filed
  for an earlier period, with a later renewal or a later stated expiry on record, leaves
  `next_due_on` alone, so backfilling history never replaces the current expiry. `record_service`,
  `update_schedule_item` and the `building_the_schedule` workflow guide say so. Without that, a
  date stated before the renewal stays in force only while the renewal is dated on or before the
  stated day and the date lies more than half an interval after it.
- A reminder's `schedule_item` carries `is_renewal: true` for a renewal, so the client can leave it
  out of a shop trip, and an overdue reminder with `stated_due_on` is late by that date, whatever
  `baseline` says, only when its `days_remaining` is negative, because a reminder can be overdue
  by mileage alone while the date is still ahead.
- Renewals appear in the reminders and the home page's waiting list like maintenance, and in the
  budget forecast at the stated date (then every `interval_months`) when they carry
  `est_cost_cents`. They never appear in `bundle_suggestions` or a milestone.
- `whats_coming`'s description tells the client that a reminder with `stated_due_on` has a date the
  owner stated, so it does not ask when the work was last done on account of the date.
