# Fixing mistakes

An import mistake is fixed in the same conversation, with the tools meant for it. Never record a
second service to patch the first.

- `correct_service`, `correct_part`, `update_incident`, `update_planned_work`, `update_vehicle` and
  `update_schedule_item` change a record. A field you leave out is untouched, and a field you send
  as `null` is cleared.
- `correct_service` answers short, like `record_service`: the service's figures, the ids of what
  it holds and the keys that report what the correction did. Call `get_service` for the lines,
  parts and links, or send `detail: "full"`.
- `correct_service` also fixes the `invoice_ref` and replaces the recalls a service performed
  (`recall_finding_ids`). `update_incident` sets, changes or clears `noticed_during_service_id`.
- A coupon, a dealer discount or a labor credit filed as a negative `fee` line is corrected to
  kind `discount`. Read the service with `get_service` and call `correct_service` with
  `line_items` holding every stored line with its amounts and payer, unchanged except that the
  credit's `work_kind` is `discount` and its amount stays negative (the list replaces the stored
  one, so a line left out is deleted). The total does not change. A `discount` line with an amount
  above zero is refused.
- A service filed with invented lines for an insurer's or a service contract's portion, or for a
  deductible, is corrected to the invoice's real lines, with the service's `paid_by` and
  `owner_paid_cents` stating what Steve paid. Send `line_items` with every real line (the list
  replaces the stored one) and `owner_paid_cents` in one `correct_service` call. The share needs
  `total_cost_cents` and is never above it, so a correction that lowers or clears the total sends
  the share with it. Send `owner_paid_cents` as `null` to return the service to the line-by-line
  reading.
- A work order's estimate filed as the service's total, or a kind written into `invoice_ref`
  (`WO 10442`), is corrected with one `correct_service` call: send the printed estimate as
  `estimated_total_cents`, clear `total_cost_cents` with `null` unless the document prints a final
  total, set `document_kind` (`invoice`, `work_order` or `receipt`), and send `invoice_ref` as the
  number alone. The estimate and the total are independent: changing one never changes the other,
  and `null` clears only the key it is sent on. When the correction is refused with `Invoice ref
  '...' already belongs to service N on this vehicle`, the same document is filed twice, under
  the prefixed and the bare number, and the refusal applies none of the call's other changes.
  Ask Steve which record to keep, delete the other with `delete_service`, and then send the
  correction.
- A `correct_part` that sets `order_ref` returns `same_order_parts` when other parts carry that
  order number. It is not an error: ask Steve whether the part is a duplicate of one listed,
  and delete or correct the duplicate only after he says which record is right.
- An order is corrected with `update_order`, and its lines with `add_order_line`,
  `update_order_line` and `delete_order_line`. A line on the wrong car moves with
  `update_order_line`; a line linked to a part stays on that part's car, so unlink the part
  (`part_id: null`) first. A new order number goes into the `order_ref` of each linked part that
  has none and overwrites no other: a line's `note` names a part whose `order_ref` differs, and
  `correct_part` fixes it when Steve wants them to match. `update_order` refuses a seller and
  number another order holds; when the two are one purchase, move the lines to one order and
  delete the other. `delete_order` removes the order and its lines and keeps every part. Neither
  delete can be undone.
- `delete_appointment`, `delete_need`, `delete_need_option` and `delete_todo` remove a checklist
  record made by mistake. Deleting an appointment leaves its jobs, to-dos and services in place
  with no appointment. To put an appointment away use `update_appointment` with a `status`, to
  rule an option out use `update_need_option` with a `rejected_reason`, and to finish a to-do
  tick it with `update_todo`, because each of those keeps the history.
- `link_service_to_maintenance` links a service already on file to the schedule items it
  performed, so their reminders clear. Use it when a service was recorded without
  `schedule_item_ids`.
- `delete_service`, `delete_part`, `delete_incident` and `delete_planned_work` remove a record.
  A service that recorded work as done (jobs, installed parts, resolved incidents, recalls) is
  refused until you pass `completed_work`. Ask the owner what happened and never choose for them:
  `did_not_happen` undoes that work, and `done_another_way` keeps it done and drops only the
  invoice. After `did_not_happen` a recall reads open again, except one Steve marked not applicable,
  which reads not applicable again (`recalls_kept_not_applicable`). A recall that still reads done
  is listed in `recalls_still_done_elsewhere` when another service performed it and in
  `recalls_done_by_a_job` when a job filed from it is done; a `correct_service` reply
  carries each of the two keys only when it lists a recall. For one in `recalls_done_by_a_job`,
  tell Steve which job holds it done and ask whether that job's work was done. The recall stops
  reading done once the job is planned again (it then reads planned), dropped or deleted; when
  another invoice completed the job, correct that invoice instead of changing the job. When the owner has the invoice that really did the work, delete with
  `did_not_happen` and then record that invoice with the same jobs, parts, schedule items and wear
  readings. The
  parts are kept and listed in `kept_part_ids`: when you file the invoice again, attach the ones
  that read purchased with `part_ids`; otherwise delete them with `delete_part`. The service's wear
  readings are deleted with it (`wear_readings_deleted`), or kept with no service after
  `done_another_way` (`wear_readings_kept`). Both keys list ids only, so read the service with
  `get_service` before you delete it, tell Steve which readings went, and send them again in
  `wear_readings` when you file the invoice again.
- A service filed under the wrong car cannot be moved, because its parts, jobs, schedule items,
  incidents and recalls all belong to that car. Tell Steve, read the service with `get_service`,
  and with his agreement delete it with `delete_service` and `completed_work: "did_not_happen"`,
  since the work did not happen on that car. The reply lists every part the service installed in
  `kept_part_ids`. Delete with `delete_part` only the ones that invoice created, which are the
  parts printed on it. A part recorded before the filing, or one a job's need holds, was bought
  for that car and stays, so ask Steve about any part you cannot place. The quotes filed from that invoice (`quoted_work_items` in the read,
  `quotes_unlinked` in the delete's reply) and the incidents it noticed (`noticed_incidents`)
  stay on the wrong car too: with Steve's agreement delete each with `delete_planned_work` or
  `delete_incident`. Then file the invoice under the right car, matched by the VIN or plate
  printed on it, with its quotes and advisories. `correct_service` reports the same sign as
  `record_service`: a number another car holds is listed in `invoice_on_other_vehicles`, and
  either of the two records may be the one on the wrong car.
- `correct_service` with `resolved_incident_ids` replaces the incidents the invoice itself names as
  fixed. A service read marks those with `named_by_invoice: true`; an incident marked `false` is
  listed only because a job addressing it was completed, so leave it out of the list unless the
  invoice names it. A named incident stays resolved when its job is taken off the service.
- An incident the owner resolved by hand (`resolved_by_hand`) stays resolved when a service's work
  is undone, and is never named in the refusal. `done_another_way` marks an incident that way too.
  The owner reopens one with `update_incident` and `resolved: false`.
- An incident another service also resolves is never named in the refusal either, and stays
  resolved when one of its services is corrected or deleted.
- When Steve says he looked at the car and a part is on it, record that with `correct_part`:
  `install_basis: "owner_verified"` and, when he gives the day he looked, `install_verified_on`. Only
  an installed or replaced part takes a basis, and a part that comes off the car loses it. Send
  `install_basis: null` to clear a basis, which clears its day too. Never choose a basis for him: a
  part with none recorded means nobody has said how it is known to be on the car.
- A part marked received with a day that was a guess is corrected with `correct_part` and
  `received_on`: the real day, `unknown` when nobody knows it, or null when the part has not
  arrived. Never mark a part Steve already holds as received today.
- A mistyped odometer reading is found with `list_mileage` and removed with `delete_mileage`. A
  reading that came from a service is fixed with `correct_service` instead.
- A deleted to-do, odometer reading, wear reading, incident followup, need option or need can be
  put back for 30 days. Its delete replies with an `undo_id`; `undo_delete` with that id puts the
  record back at its own id, a need with its options and its decision. For a delete made in an
  earlier conversation, find the id with `list_deleted`. The reply's `notes` say what did not
  come back as it was, such as a to-do whose appointment has closed; tell Steve. No other delete
  can be undone, so read a service, part, incident, job, appointment, finding or shop before you
  delete it.
- `delete_vehicle` removes a car added by mistake. It refuses once the car has any history or a
  warranty; delete a warranty recorded on the wrong car with `delete_warranty` first.
- When the owner sells a car, use `archive_vehicle` with the sale date, price and mileage they
  give. Its records stay and can still be read by its id, but `list_vehicles` leaves it out unless
  `include_archived` is true, so do not plan work for it. `unarchive_vehicle` undoes a mistake.
- `set_recall_status` marks a recall `done` when the work left no paperwork, `not_applicable` when
  it does not apply to this car, or `open` to undo either. After `open` the recall reads what its
  jobs say, which can be `planned` or `done`. A job filed from a recall and set to done makes the
  recall read done while no other job from it is planned, and `done` sent for such a recall
  stores no mark.
- A research finding is corrected with `update_research_finding` (title, description, category,
  severity, source URL) and read with `list_research_findings` or `get_research_finding`, which
  show its status, the job planned from it and the service that completed that job. Set its
  status to `done` when it was acted on and no job records that, `dismissed` when Steve decided
  against it, or `open` to undo either; `planned` comes from a planned job and is never set.
  Undoing a mark returns the finding to what its jobs say, so it may then read `planned` or
  `done`.
  `delete_research_finding` removes one filed by mistake: the jobs planned from it stay and stop
  naming it, and the reply lists them in `unlinked_work_items`, so tell Steve. These tools do not
  find a recall's id, and a finding cannot become a recall.
- A quote for work that was not done (a dealer's estimate on an invoice, or a shop's written
  quote) is planned work, not a service line. File it with `plan_work` with the quoted amount in
  `est_cost_cents`. When it came with an invoice, link that service in `quote_service_id`, which
  carries the shop and date; otherwise name the shop in `quoted_by` and the date in `quoted_on`. Do not record it as a zero-cost line on the invoice.
- When planned work was done and there is an invoice, file it with `record_service` and name the
  work in `work_item_ids`, so the service, the reminder, the incident and the recall are all
  linked. Use `update_planned_work` with `status: "done"` only for work that left no paperwork; a recall
  or research finding the job was filed from then reads done only while it holds no mark of its
  own and no other job from it is planned, and an incident stays unresolved until
  `update_incident` resolves it.
