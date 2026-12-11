# ADR-0029: A milestone service is derived

- **Status:** Accepted
- **Date:** 2026-11-25

## Context

The owner, the dealer and the mechanic speak of "the 60k service". Glovebox tracks each schedule
item on its own interval, so the reminders list oil at 69,900, air filter at 72,000 and tire
rotation overdue at 57,000, and nothing names the trip the shop will quote. A shop's milestone
package also charges for every item the manufacturer lists at that mark, including one done a
month earlier on another visit.

CLAUDE.md asks that named milestones stay possible, and that nothing collapses schedule items
into one list or hard-codes the grouping.

## Decision

**The milestone is computed from the reminders on every read and never stored.**
`milestone::from_reminders` takes the reply `reminders::calculate_reminders_on` gives and the
day of the read.

**The mark is the last multiple of 10,000 miles the car has passed while its service is open,
else the next one.** An owner often has the 60k service done at 64,500, so a car at 64,500 whose
factory items due at or before 60,000 are not done reads `60k service` with `passed: true`. Once
a service does them it reads `70k service`, and each item counts from that service's reading, so
oil done at 64,000 is next due at 74,000. An item due just past the mark (a 5,000-mile tire
rotation due at 65,000) does not hold the mark open. `reached_around` is the day the car's
average daily mileage reaches the next mark, and none for a passed mark or a car with no rate.

**An item is in the milestone when its next due point falls by the mark**: it is overdue or due
soon now, its due mileage is at or below the mark, or its due date is on or before
`reached_around`. A car with no mileage rate still lists what is due by date now. The date
rule brings in the items with no mileage interval, such as brake fluid and wiper blades, which a
shop does on the same visit.

**The list is split by `is_factory_recommended`**, so the owner can ask for "the factory 70k
items plus the alignment". An item with no flag counts as not factory.

**`done_recently` lists the factory items the manufacturer's package at the mark includes that a
recent service did.** An item belongs to the package when its mileage interval divides the mark.
It is listed when it is not due by the mark and a service is on record for it, which means that
service did it within one interval before the mark. The owner reads this list to the shop so the
package does not charge for those items twice.

**`whats_coming` returns it as `milestone`, and the home page prints it** in a panel after the
four waiting lists and before the forecast, judged from the same reminders. The work sheet does
not print it: the sheet lists one appointment's jobs, and the milestone is a view of the schedule.

**A passed milestone reads back from the services (2026-12-02).** `milestone::retrospect`
answers, for a mark the car has reached, which items of its package a service did. The web page
`/vehicles/{id}/milestones/{mark}` prints it. The vehicle's page links the passed marks the
records can speak to, newest first and at most `milestone::PASSED_MARKS_SHOWN`. The oldest is the
first multiple of 10,000 at or above the start of the records minus 10,000. The newest is the
first multiple at or above the highest recorded reading when the car has reached it, else the
last multiple the car has reached, so a car last read at 59,900 and estimated at 81,800 lists
60k and below. A car with no recorded reading lists none, and a mark outside the list still
opens by its address. The home panel's head
carries a link to the page only while its mark is `passed`, since a coming mark has nothing to
read back. Nothing is
stored. No MCP tool reads it: the owner asked for a page, and a tool can be added over the same
read when a conversation needs it.

- **The mark** is a positive multiple of 10,000 miles the car has reached. The car has reached
  the larger of its estimated mileage and its highest recorded reading; an archived car takes
  the larger of its sale mileage (else its purchase mileage) and its highest recorded reading,
  and projects nothing. Any
  other mark is refused, and the page answers it with the not-found page.
- **The items** are the vehicle's tracked schedule items, dismissed ones left out, whose current
  mileage interval divides the mark, split by `is_factory_recommended` as the home panel splits
  them. A changed interval reads the past by the interval the item has now. An item counted
  only by time has no slot at a mileage, so it is left out and the page names it in one
  sentence.
- **The slot and its window.** An item with interval I has a slot at every multiple of I, and a
  service that did it counts toward the slot nearest its odometer. The window of the slot at
  the mark is (mark − I/2, mark + I/2]: a reading exactly halfway between two slots counts
  toward the earlier one, so oil done at 55,000 is the 50k oil change, not the 60k one. The
  services that did an item are its stored links and completed jobs, read through
  `schedule::links_to_items`, so a link to an inherited row counts toward the vehicle's copy
  (ADR-0020).
- **The odometer** is the service's mileage, else the odometer the dated readings put on its
  date, which the page marks as estimated. A service neither can place counts toward no slot,
  and the page says how many there are. An item with such a service reads `no_record` unless a
  placed service is in its window, because the unplaced one may have done it there.
- **Each item reads one of three results.** `done` names the service nearest the mark inside the
  window, how far from the mark it read, and how many other services in the window also did the
  item. `not_done` means the records reach both edges of the window and no service in it did the
  item: the earliest dated recorded reading is at or below the lower edge, and the highest is at or
  past the upper edge. `no_record` means no service in the window did it and the records miss
  an edge or hold an unplaced service of the item. The records are the service mileages, the
  logged readings and the purchase reading when the car has both a purchase date and a purchase
  mileage, as the mileage estimate counts them, each dated on or before the day asked about; a
  projected mileage does not count, and neither does a service dated after that day. The
  records start at the earliest dated of them, so a lower reading dated later, which is a
  mistyped one, does not stretch them back. `costs` leaves the purchase reading out, because it divides
  money by the miles since the first record, while a car owned since new has records from its
  purchase. A window that straddles the
  start of the records, or runs past their last reading, reads `no_record`, never `not_done`,
  and the page's head says where the records start or end when that explains a row.

## Alternatives

- **Storing milestones as rows that a service completes.** A car drifts off the 10,000-mile grid:
  oil done at 61,000 is next due at 71,000, and a stored "70k service" would either disagree with
  the reminders or have to be rewritten by every service. Which items a service did is already
  stored in the schedule links, so a stored milestone would be a second copy of them that could
  go stale.
- **Seeding VW's milestone checklists.** The seed holds only items with real intervals, not the
  manufacturer's inspection checklist ("inspect brake pads", "check tire pressure"), and copying
  that list into a migration would invent intervals for items that have none. The milestone means
  "the tracked items due by 70k", and the `whats_coming` workflow guide tells Claude to say so.
- **Always naming the next mark.** A car at 64,500 that has not had its 60k service would read
  `70k service`, with the overdue 60k items under it, while the owner and the shop call the visit
  the 60k service.
- **Marking by miles only.** Brake fluid and wipers, which count only time, would never appear,
  and the shop would still do them on the visit.
- **Counting an item done recently when its last service falls within some fixed window.** A
  window is one more number to choose, and the interval already says what "recently" means for
  that item.

## Consequences

- The milestone moves as the estimate moves. A car that drives faster than its readings say
  reaches its mark sooner than `reached_around`.
- A car that drives little reaches its mark years out, so every item counted by time falls due
  before it and is listed, including one done recently. The milestone says what is due by the
  time the car gets there, not what one visit at the mark would cover.
- The milestone lists an item whether or not a job is planned for it or that job is on an
  appointment, since it shows what the shop's package covers. The waiting lists and
  `planned_work` say what is already planned.
- A renewal (`is_renewal`: registration, an inspection sticker, insurance) is paperwork, so it is
  in none of the milestone's lists, never keeps a passed mark as the milestone, and is left off a
  passed milestone's page (ADR-0032).
- An item whose interval does not divide the mark (a 20,000-mile air filter at 70k) is never in
  `done_recently`, even when the shop's 70k package happens to include it.
- The home panel and a passed mark's page can disagree, because the panel counts each item
  from its last service and the page counts each service toward its nearest slot. Oil done at
  54,000 is due at 64,000, so the panel lists it under the 60k service as done recently, while
  the page counts that service toward the 50k slot and reads the 60k oil change `not_done`.
- A window that runs past the last recorded reading reads `no_record` until a reading or a
  service reaches its upper edge. A 5,000-mile tire rotation at a car last read at 59,900 reads
  `no_record` at 60k, because the slot's window runs to 62,500; a mark the car reached only by
  the projected mileage reads `no_record` throughout.
- Only the two ends of the records are compared with a window. A long gap in the middle of the
  records, such as no service or reading between 45,000 and 75,000, is not detected, and a
  skipped item in that gap reads `not_done`.
- A car whose records start late reads its early marks as `no_record` throughout, and a mark
  with a 60,000-mile item reads that item `no_record` unless the records reach back 30,000
  miles before it.

## Addendum 2026-12-11: the read is available over MCP

`list_passed_milestones` returns the passed marks `milestone::passed_marks` lists, newest first,
each as `milestone::retrospect` reads it, so the tool and the page never disagree about an item.
The car's records are loaded once and each mark is judged from them. By default a mark lists only
its `not_done` and `no_record` items, because the gaps are what a client reports, and its `counts`
cover all three results; `include_done: true` adds the `done` items with the services that
counted. The list holds every mark from the first multiple at or above the start of the records
minus one step up to the newest, without the History tab's cut to the newest ten, so a gap low
in a long history is reported. `no_record` is not evidence the work was skipped, so a client asks about a missing record
and does not report late work. A `mark` argument reads one mark, and `retrospect`'s refusal of a
mark off the grid or not reached reaches the client as an `Invalid` error.
