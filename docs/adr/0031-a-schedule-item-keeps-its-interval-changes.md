# ADR-0031: A schedule item keeps its interval changes

- **Status:** Accepted
- **Date:** 2026-12-02

## Context

`update_schedule_item` writes a new `interval_miles` or `interval_months` over the old one. After a
Stage 1 tune the owner shortens the oil interval from 10,000 to 5,000 miles, and a year later
nothing says what the interval was, when it changed or why. The owner wants that record, to read
it back and to show a buyer or a mechanic.

## Decision

**Each change to either interval stores one row in `schedule_interval_changes`**: the schedule
item, the day it changed, the mileage and month intervals before and after, and an optional
`reason`. `schedule::update_for_vehicle` takes a snapshot of the target row's intervals just
before it updates the row and, in the same `begin_write` transaction, stores a row when either
interval differs afterwards. A call that sets the same values writes no row. A `reason` sent with
no change to either interval is `Invalid` and the whole call writes nothing, so a reason never
lands on a call that changed only the notes. A blank reason is stored as absent. The day comes from
`update_for_vehicle_on`'s `today`, which the tool fills with `services::today()`.

**Two other writes change the interval the car tracks under a name, and record it the same way.**
`create_for_vehicle_on` making the car's own version of an inherited item, and a rename of an own
item onto an inherited item's name, each store a row in the same transaction when the own item's
intervals differ from the inherited item's, with the inherited intervals as the ones before.
`add_schedule_item` takes `reason` for it, refused as `Invalid` when the call changes no interval
the car tracks.

**The row is keyed on the row the vehicle owns.** An inherited item is never edited: the first
change gives the vehicle its own copy, so the snapshot is taken after `copy_for_vehicle` and the
first change records the inherited interval as the one before. `schedule::effective_ids` maps every
id to the vehicle's own row when it has one ("the vehicle's own row is the one it tracks"), so the
row a change names is the row `list_schedule` and the reminders read, and no reader maps ids.
The key cascades on delete with the item.

**The history is a record only.** Reminders, the budget forecast and the milestone use the
current interval and count from the last service, and never read the history.
`list_schedule` shows each item's `interval_changes` (`schedule::list_for_vehicle`), newest first,
read for every item in one query and left out of the JSON when empty. The vehicle's page lists every change of its own items under "Schedule changes" (item,
old and new interval as `schedule::interval_label` writes them, the day and the reason), from
`schedule::interval_changes_for_vehicle`, and leaves the section out when there is none.

## Alternatives

- **Judging past reminders on the interval in force at the time.** A reminder answers "when is it
  next due", which only the current interval decides. Rebuilding which services were "on time"
  under an older interval would add a second judgment that nothing reads and that changes whenever
  a past service is corrected.
- **Appending the change to the item's `notes`.** Notes are free text the owner and Claude also
  edit, so the old interval and the day could not be read back reliably, and the web page could
  not list them.
- **Storing every field of every update.** Only the intervals change when an item comes due, so
  only they need a history; a renamed item or a new estimate does not.

## Consequences

- An item's interval history survives later edits and appears both in `list_schedule` and on the
  vehicle's page.
- Changing an interval in a mistaken call leaves a row; there is no tool that deletes one. A second
  change back to the old interval records the correction.
- Deleting a vehicle-owned item deletes its history with it. An inherited item never holds
  history, since it is never edited.
