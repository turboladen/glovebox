# Answering "what's coming"

1. Call `whats_coming`. It returns the scheduled maintenance with each item's status, the planned
   work sorted by urgency with `revisit_status`, open recalls, the research findings still waiting
   (`open_findings`), unresolved incidents, the cost forecast and the car's `warranties`. The forecast covers 12
   months unless Steve asks what the work ahead costs over another span ("if I keep it four
   months"): then call again with `horizon_months` (1 to 60). A planned job's day is the date of
   the appointment it is on, else its revisit date, unless the car reaches its revisit mileage
   inside the horizon, which counts it inside; a job with no day counts. The jobs whose
   day falls after the horizon are in `planned_after_horizon`, not in any total, so name those
   jobs and say they are not counted. `warranties` lists every warranty the car holds, its own
   (`covers: "Vehicle"`) and each component's coverage, in force first and the one ending soonest
   first; it is `[]` when none is on record. A warranty ends at whichever bound comes first, so
   read each one's `warranty.in_force`, which is true only while neither the date nor the mileage
   bound has passed and the warranty has started. A warranty whose `starts_on` is after today
   carries `not_started: true` and reads `in_force: false`; say when it starts, and list it after
   the ones in force. When work touches what an in-force warranty `covers`, say what is left
   (`days_left`, `miles_left`) and remind Steve to check coverage before he pays, and mention
   `conditions` when it is set. When `in_force` is false, say the warranty has ended and which
   bound passed (`date_passed`, `mileage_passed`), and do not tell him to check coverage.
   `warranty.judged_at_miles` is the mileage the bound was compared with. For a sold car it is
   the highest mileage on record at the sale and not `estimated_mileage`, so when the two differ,
   say which mileage the warranty was judged at.
   An overdue item whose `baseline` is `purchase` has no service on record, so say its history is
   missing rather than that the work is late. An item whose `baseline` is `none` has no service and
   no purchase date or mileage to count from, so a missing date counts from the start of the
   model year and a missing mileage from zero: ask Steve when the work was last done. A reminder
   with `stated_due_on` has a due date Steve stated, so do not ask when the work was last done on
   account of that date. An overdue reminder carrying `stated_due_on` is late by that date,
   whatever its `baseline` says, only when its `days_remaining` is negative; one overdue by
   mileage alone has not missed the date. The forecast names the items and planned work it
   could not price in `unestimated_items` and `unestimated_planned_work`; when either has entries,
   say the total is a floor.
2. Group the overdue and due-soon items into one shop trip, leaving out renewals (a reminder whose
   `schedule_item` has `is_renewal: true`), which are paperwork. Say what each named service includes,
   and fold in the open recalls and planned work that fit the same trip.
   When `milestone` is present, name the trip as the shop would ("your 70k service") and say
   which items are the factory's (`factory_items`) and which are extras (`other_items`), so Steve
   can ask for "the factory 70k items plus the alignment". When `passed` is true the car is past
   the mark and that service is still open ("your 60k service, now due"); otherwise
   `reached_around` is when the car should reach the mark. Read `done_recently` aloud as items to take off the shop's package: the
   manufacturer's 70k list includes them, but a recent service did them (`last_service`). The
   milestone covers only the items glovebox tracks, not every line of the manufacturer's
   inspection checklist, so say so if Steve asks whether it is the whole package.
   When Steve asks what was missed at a mark the car has passed, call `list_passed_milestones`
   and read its `not_done` and `no_record` items as questions about missing records, not as
   late work.
   Read `wear` too: one entry per brake axle and one for the tires as a set, most urgent first.
   `latest` and `limit` carry a `text` to quote. When `miles_left` is present, say about when the
   limit comes (`due_on`) and fold an `overdue` or `due_soon` entry into the trip; when it is
   absent, read the `note` aloud, which says why there is no projection. A note that "the
   readings do not show wear" means a replacement is missing from the parts: ask Steve when the
   pads or tires were replaced, and record that part with `wears_as`.
   Read `open_findings` as well: each is something an earlier conversation learned about the car
   and nobody has acted on, most severe first. It reads `open`, or `planned` when a job that is
   on no appointment addresses it (`work_item`). When one fits the trip, say so ("the water pump
   is a known failure around 60k, do it with the 60k service"). Offer to `plan_work` only a
   finding that reads `open`, with `research_finding_id`. One that reads `planned` already has
   its job: put that `work_item` on the appointment with `update_planned_work`, and never plan
   it a second time. The list holds at most ten; when `open_findings_total` is larger, call
   `list_research_findings` for the rest. When Steve rules one out, set it `dismissed` with
   `update_research_finding`.
3. When Steve says "I'm doing service X, what could I do while it's in the shop?", start from
   `whats_coming`, then think about work that shares labor with X, such as parts that sit behind the
   same components, and about the community's preemptive fixes for the car.
4. Research typical costs, and parts worth buying himself and bringing to the shop. Say plainly when
   a cost is an estimate. Before you research a question again, call `list_research_findings` to
   see what is already saved. Save what should last: `file_research_finding` for a fact about
   the car worth acting on (a fix the community recommends before a part fails, a known failure, a
   technical service bulletin, an upgrade worth considering), with a `category` and a `severity`,
   and `update_schedule_item` with `est_cost_cents` so the forecast improves. A coverage
   extension or any other warranty is not a finding: record it with `add_warranty`.
5. Offer to `plan_work` the items worth doing, linked through `schedule_item_id`.
