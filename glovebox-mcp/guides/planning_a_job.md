# Planning a job

A job is one piece of planned work, such as "front and rear brakes". A shop trip is an appointment
that groups jobs, and each job lists what it needs. Steve once researched a 60k service in a notes
app, lost track of what was decided and ordered two wrong parts. This guide exists so that every
need has a decision, every decision has a reason, and every part ordered has arrived and fits.

1. Start the trip with `plan_appointment`, using Steve's own words as the `purpose`. Leave the shop
   and date out until he knows them, and name the shop by `shop_id` from `list_shops`, or by
   `shop_name` when it matches one listed shop. Put each job on it with `plan_work` and
   `appointment_id`; a job can also wait with no appointment and collect needs first, and
   `update_planned_work` moves it later.
2. Add each need as the research finds it with `add_need`: "Rear rotors", "Rear pads". A need
   turns up while researching something else, so add it when you see it.
3. Before researching a part Steve may have chosen before, call `past_decisions` with the kind of
   part ("brake pads"). It searches every car and returns what he chose, the reason in his words,
   the options he rejected and why, and any part he ordered and sent back. Tell him what he
   decided before and ask whether it still holds.
4. Record every option you consider with `add_need_option`, the ones that do not fit as well as the
   ones that do. Always fill `manufacturer` and `part_number` when you know them, because Steve
   reads an option by those. `part_number` holds the number only: a seller's SKU or a size goes
   in `fitment_note` or the option's other text fields. Give each a `fitment` verdict (`confirmed`, `unconfirmed` or
   `does_not_fit`) and put the evidence in `fitment_note`, for example "340 x 30 mm, Performance
   Pack, checked against sales code AU16X2". Use `unconfirmed` until you have evidence. A part that
   does not fit this car cannot be chosen.
5. When research rules an option out, set its `rejected_reason` with `update_need_option`. Rejected
   options are kept; they are the history `past_decisions` reads.
6. Never choose the supplier or the option for Steve. Ask who supplies the need (`self` or `shop`)
   and which option he wants, then record his answer with `update_need`: `supplied_by`,
   `chosen_option_id` and `decision_reason`, the reason in his words. When he says "the shop will
   handle it", set the supplier to `shop`; that need asks nothing more of him.
7. Read the plan with `get_checklist` for the appointment. `next_steps` is in the order Steve works:
   `decide` (nobody has decided), `order` (decided, not bought), `arriving` (bought, not received),
   `todos`, then `done`. Say what is left in those terms and read out the `warnings`, such as an
   option whose fitment is only `unconfirmed`. With no id, `get_checklist` shows the planned jobs
   that have needs and no appointment.
8. When Steve says he ordered something, call `mark_need_ordered` with the order number, the price
   and the date he gives. It creates the part record from the chosen option. When the part is
   already recorded, for example one bought before you started planning, call `link_part_to_need`
   with its id instead of entering it again, and ask Steve once whether it has arrived so you can
   pass `received_on`: the day when he knows it, and `unknown` when he holds the part and does not
   know the day, never today's date for a part that came earlier. A part that is already installed
   or replaced takes no `received_on` there; correct a stored receipt with `correct_part`. When the reply has `same_order_parts`, other parts
   are already recorded under that order number: it is not an error, so ask Steve whether the
   part he just ordered is one of them. When the same purchase held parts for another car, or
   Steve wants its tax and shipping kept, also record the purchase with `record_order` and give
   the line for this part its `part_id`. Otherwise the part record alone is enough.
9. When a part arrives, call `mark_need_received`; skip it for a part you linked with `received_on`
   in step 8, which is already received. A part Steve already holds, with no known arrival day, is
   marked with `received_on: "unknown"`, never with today's date. This is the moment a wrong part is caught, so ask
   him to check the part number and fit against the option before ticking it off. When it is wrong,
   call `return_part` with the reason; set `option_was_wrong` when the option itself was the
   mistake. That records the return, sends the need back, and adds a to-do to take the part back.
10. Keep plain to-dos ("ask KW to confirm the differential") with `add_todo`, optionally on the
    appointment, and tick them off with `update_todo`.
11. When Steve wants a list to hand the mechanic, call `get_work_sheet` for the appointment. Raise
    each `unsettled` need first and offer to settle it, or to set `supplied_by` to `shop` with
    `update_need`. Then show the car first: `vehicle_description`, `vin`, `license_plate` and
    `odometer` with `odometer_read_on`, leaving out each one that is null. The odometer is the
    newest logged reading, so when its date is old, offer to log today's reading with
    `log_mileage` before he prints. Then show each job with a checkbox, each of its `symptoms`
    with its `title` and `description` (label each as a reported symptom; a job carries one for
    each incident it addresses that is unresolved and is not a `note`),
    the parts he brings with their `label`, and the parts the shop supplies by name,
    with each job's and part's `notes` beneath it, because those notes print for the shop to
    read. The web page prints the same sheet from the appointment's "Print sheet" link.
12. When the trip happens, file the invoice with `record_service`, passing `appointment_id`,
    `work_item_ids` for the jobs it finished and `part_ids` for the parts the shop fitted (see
    the guide topic `filing_an_invoice`). An open appointment's `phase` reads `booked` before its planned date and
    `in_shop` from that date on, and the appointment reads `done` by itself once every job on it is
    done or dropped. `in_shop` comes from the date alone, so when the date is more than a few days
    past, ask Steve whether the trip happened, then offer to file the invoice, re-date the
    appointment or cancel it. Do not set `status: "done"` before filing: closing is refused while a
    job is still planned, and `record_service` refuses an appointment that is closed. When the shop
    did work but gave no paperwork, mark those jobs done with `update_planned_work` and the
    appointment reads `done` by itself. An appointment with no jobs never reads `done` by itself,
    so once the trip has happened and its to-dos are ticked, close it with `update_appointment` and
    `status` set to `done`. Use `status` set to `cancelled` only for a trip that did not happen.
    Its still-planned jobs go back to "not scheduled" with their needs and research, and the result
    lists them in `unassigned_job_ids`; tell Steve which jobs those are.
    When a `correct_service`, `delete_service` or `update_planned_work` result lists schedule items
    that stopped counting from the service (`released_schedule_item_ids`,
    `schedule_items_released`, `released_schedule_item_id`), tell Steve which reminders lost that
    service as their baseline.
