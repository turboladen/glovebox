# Building out the schedule

The seeded maintenance schedule is thin. Early in the project, research the manufacturer's real
schedule for each car and bring `list_schedule` in line with it.

- `add_schedule_item` creates a recurring item for one car, with its mileage interval, month
  interval and `est_cost_cents`. A biennial smog check and a community-recommended preemptive
  replacement are both schedule items.
  A name that matches an inherited item (ignoring case) replaces it for this car, with the
  inherited item's spelling, notes, source, labor categories and any interval or cost you leave out.
  `list_schedule` shows such an item with `overrides`, the id of the item it replaces.
- `update_schedule_item` changes an item's interval or estimated cost. It works on every item
  `list_schedule` shows, including the ones inherited from the template: the first change to an
  inherited item gives this car its own copy with a new id, and the services and planned work
  already linked to it carry over. Send only the fields to change, and send `null` to clear one.
  Use `add_schedule_item` only for a job the schedule does not have yet.
- When the owner changes an interval (a shorter oil interval after a tune, say), send `reason` with
  the new interval. The change is kept, dated today, with the old and new intervals, and
  `list_schedule` shows it in `interval_changes`. A `reason` sent without an interval change is
  an error. Adding the car's own version of an inherited item with different intervals is kept
  the same way, so send `reason` with `add_schedule_item` then. Reminders always use the current
  interval.
- File registration, a state inspection sticker and insurance as the car's own schedule items
  with `renewal: true`, an `interval_months` and, when the owner knows the next date,
  `next_due_on`. Never bundle a renewal into a shop trip; it is paperwork. A stated date is the
  item's due date (`stated_due_on` in `whats_coming`) until a service that satisfies the item (one
  naming it, or completing a job filed for it) dated after the day the date was stated is
  recorded; from then on the item counts from that service by `interval_months`. A renewal dated
  the same day as the stated date counts only when the date falls within half an
  `interval_months` of it, since that date is the expiry it renewed; a later date is the new
  expiry and holds.
  Send `next_due_on` only to state a date, never to echo one back from a read: each send states
  it as of today. Record a renewal with `record_service` naming the item in `schedule_item_ids`,
  with a `fee` line for registration and insurance and an `inspection` line for an inspection.
  When it is the item's newest renewal, then send the new expiry the paperwork gives as
  `next_due_on` with `update_schedule_item`, or, when it is not known yet, send
  `next_due_on: null` so the item counts from the renewal. When Steve is filing an old renewal
  and a later renewal or a later stated expiry is already on record, leave `next_due_on` alone.
- `dismiss_schedule_item` waives an item that does not apply to this car, and
  `restore_schedule_item` brings it back. `list_schedule` with `include_dismissed: true` shows the
  dismissed items.
- Set `is_factory_recommended` to true only for items the manufacturer's own schedule lists.
