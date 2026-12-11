# Filing an invoice

1. Read the whole PDF. Note the car it is for (the VIN, the plate, and the year and model as
   printed), the dates, who did the work, the odometer reading, the printed invoice or repair order
   number, every line, every part, and anything the shop wrote about what they saw. Match the VIN
   or plate to a car in `list_vehicles` before you file anything. A VIN printed in part, such as
   its last eight characters, matches the car whose VIN ends with them. When the paperwork shows
   neither, or matches no car on file, ask Steve which car it is for. Never pick a car by year,
   make or model alone, because two cars can share them. When the car Steve names has no VIN or
   plate on file and the paperwork prints the plate or the full 17-character VIN, offer to store
   it with `update_vehicle`, so the next document matches without asking. Never store a VIN
   printed in part.
2. Call `whats_coming` to get the ids of the schedule items, planned work, open recalls and
   incidents this work might satisfy.
3. Make one `record_service` call. Do not split an invoice across calls.
   - `service_date` is the day the car went in, and `end_date` is the pick-up day for a multi-day
     job. Omit `end_date` for same-day work.
   - `performed_by` is `shop`, or `self` for work Steve did, such as an ECU flash. A `self` job
     names no shop.
   - Name the shop by `shop_id` from `list_shops`, or by `shop_name` when it matches one listed
     shop. A name that matches none is refused, so for a shop not yet listed, ask Steve whether it
     is a listed shop under another name, and add it with `add_shop` only when it is new.
   - `mileage` is the odometer reading. It also logs a mileage entry.
   - `total_cost_cents` is the invoice's grand total across all lines, including lines someone else
     paid for. A covered line's `cost_cents` is the value the invoice shows for that work (zero or
     omitted when the invoice shows none). What Steve paid is derived as the total minus the covered
     lines. Example: an invoice shows a $450 warranty repair and a $129 oil change plus $11 in fees,
     and Steve pays $140. File it with `total_cost_cents: 59000`, the warranty line at
     `cost_cents: 45000` with `paid_by: "manufacturer"`, the oil change at 12900 and the fee at 1100.
     `cost_summary` then reports $140 out of pocket and $450 covered. Fill `parts_cost_cents` and
     `labor_cost_cents` only when the invoice prints those subtotals.
   - A work order or a receipt is filed as a service with its kind: send `document_kind` as
     `invoice`, `work_order` or `receipt`, and leave it out when you cannot tell. A document that
     prints an estimate and no final total goes in `estimated_total_cents`, never in
     `total_cost_cents`: no sum counts an estimate, so the service reads as having no total until
     the final one arrives, and `cost_summary` lists it in `services_without_total` with its
     estimate. A service may hold both figures, and a final total never replaces the estimate. When
     the final bill arrives for a work order already filed, do not file it again: the same number
     answers `already_recorded` and drops the total, and a different number makes a second service
     for one visit. Send the total to the stored service with `correct_service` and
     `total_cost_cents` (and `document_kind: "invoice"` when the final document is an invoice),
     and leave the estimate as the work order printed it. An
     estimate for work that was not done is planned work, not a service (see the quote step below).
   - An insurer or a service contract that paid the bill less a flat deductible fits no line.
     File the invoice's real lines, set the service's `paid_by` (`insurance` for an insurer,
     `third_party` for a service contract), and state what Steve paid in `owner_paid_cents`: the
     deductible, or whatever the invoice shows him owing. It needs `total_cost_cents` and is never
     above it. Never invent a line for the payer's portion or for the deductible. Example: a $1,000
     body repair with a $250 deductible is filed with `total_cost_cents: 100000`,
     `paid_by: "insurance"`, `owner_paid_cents: 25000` and the repair's own lines. `cost_summary`
     then reports $250 out of pocket and $750 covered. For an insurer, find or log the accident
     incident with `log_incident` (category `accident`), put the claim details on it with
     `update_incident`, and name it in `resolved_incident_ids`. A service contract claim has no
     accident, so it needs no incident.
   - `invoice_ref` is the number printed on the document, whatever its kind. It holds the number
     only, never a word or prefix that names the kind (send `10442`, not `WO 10442`), because the
     kind is `document_kind`. Always send it when there is one: filing
     the same number again returns the existing record with `already_recorded: true` and a `message`, and ignores
     everything else you sent, which makes a stack of scans safe to file twice. The check is per
     car. When another car already holds a service with this number, the record is still written
     and the result lists that service in `invoice_on_other_vehicles`. One of the two may be on
     the wrong car, and it can be the older one: check the VIN or plate on the paperwork against
     both cars, read the listed service with `get_service`, and when either record is on a car
     the paperwork does not match, tell Steve and follow the wrong-car steps in `guide` with
     `topic: "fixing_mistakes"` for that record. Two shops can print the same number, so when
     the two are different invoices, say so and leave both.
   - `line_items` has one entry per job on the paperwork, each with a `work_kind` of
     `maintenance`, `mod`, `repair`, `inspection`, `recall`, `fee` or `discount`. One invoice can mix kinds. A
     recall line uses `work_kind: "recall"`. File tax, shop supplies and disposal charges as `fee`
     lines so the lines add up to the total. File a coupon, a dealer discount or a labor credit
     as one line of kind `discount` with the negative amount the invoice shows (`cost_cents:
     -2500` for $25 off), never as a negative `fee` and never by lowering another line. The
     service's total stays the invoice's own total, so the lines still add up to it. A `discount`
     line is refused when its amount is above zero. Put inspection results, such as pass or fail and the
     certificate number, in `notes`. The service's `paid_by` is who paid the invoice overall. Work the
     manufacturer paid for, such as a recall or warranty repair, uses `paid_by: "manufacturer"`
     on the service; the default `self` records it as owner-paid. A line's own `paid_by` overrides
     the service's for that line, so a warranty or recall line on an invoice Steve paid is marked
     `manufacturer` (a `recall` line normally is), and a line Steve paid on a covered invoice is
     marked `self`. Leave a line's `paid_by` out when it matches the service's; reads show the payer a line
     resolves to as `effective_paid_by`.
   - `parts` has every part the invoice lists, each with `supplied_by` set to `self` when Steve
     bought it and `shop` when the shop sourced it. Ask Steve who supplied a part when the invoice
     does not make it clear. For a self-supplied part, record the `seller` (for example "FCP
     Euro"), the `part_number`, the `purchase_date`, and any warranty expiry, because those are the
     facts a warranty claim needs. A self-supplied part was paid for elsewhere, so its `cost_cents` is
     not part of the invoice total.
   - A part recorded earlier with `record_part`, such as one Steve bought before the visit, is
     attached with `part_ids`, not listed again under `parts`. Find one part with `search_records`
     (by its name, number, seller or order number), or list with a filter such as `order_ref` or
     `status`; each row of `list_parts` carries the part's `id`, and the default short row is enough to
     pick it. Ask for `detail: "full"` only together with a filter, when a part's notes or a kit's
     contents are needed.
   - When the invoice says the shop used the customer's parts without naming them, ask Steve
     which of the recorded parts went on before you send `part_ids`.
     Send those ids with `fitted_parts_basis: "invoice_mentions_customer_parts"`, so the record says
     how Steve knows each part is on the car. A part the invoice does name takes
     `fitted_parts_basis: "invoice_lists_part"`, and an inline part in `parts` takes `install_basis` of
     `invoice_lists_part` (or `invoice_mentions_customer_parts` when the invoice only says the
     shop fitted the customer's parts). An invoice cannot verify a part: `owner_verified` is refused
     here, and a basis you leave out stays unset, so never pick one Steve has not said.
   - A part in `parts` or recorded with `record_part` that carries an `order_ref` another part
     already has makes the reply list those parts in `same_order_parts`. That is not an error:
     ask Steve whether the new part is one of them, and when it is, correct or delete the
     duplicate with `correct_part` or `delete_part` after he says which record is right.
   - A part's `part_number` holds the number only. Put a seller's SKU or a size in `notes`.
   - `wear_readings` has every brake pad, brake rotor and tire tread measurement the invoice
     reports, one per component and axle, in the number and unit the shop wrote: `{"value": 4,
     "unit": "mm"}` for 4 mm, `{"value": 7, "unit": "in_32"}` for 7/32 in. Put the minimum the
     shop stated beside it ("min spec 3 mm") in `limit`, and a mark such as "caution" or "FAIL" in
     its `notes`. A percentage ("front 50%") is not a length: leave it in the service's notes. When
     the invoice replaces pads, rotors or tires, give that part `wears_as` (`{"component":
     "brake_pads", "axle": "front"}`, or `{"component": "tire_tread"}` for tires, which are one
     set), so the wear projection starts over from the install. A part attached by `part_ids`
     cannot carry it in that call: tag it with `correct_part`'s `wears_as` afterwards. Readings
     the same invoice took of the part it replaced stay with the old part.
   - `schedule_item_ids` names every schedule item the work satisfies, not only the one Steve
     mentioned, `work_item_ids` the planned
     work it completes, `resolved_incident_ids` the incidents it fixed, `noticed_incident_ids` the
     incidents first noticed during it, and `recall_finding_ids` the recalls it performed. If one id
     is wrong, nothing is recorded, so fix the id and call again.
   - Glovebox stores each recall's NHTSA campaign number (`campaign_number`, for example
     24V110000), not the manufacturer's own code. When the invoice cites the NHTSA number, match
     it. When it cites only a manufacturer code such as 20UF, match on the recall's component and
     description instead, and ask Steve when you are not sure. Pass the matching `finding_id` in
     `recall_finding_ids`. NHTSA is queried by make, model and year, so it cannot know what was
     already done to this car; the invoice is the evidence.
   - When the invoice is for a planned appointment (`list_appointments` has the ids), pass
     `appointment_id`. Naming the appointment installs and completes nothing by itself: still name
     the jobs the invoice finished in `work_item_ids`, and the parts the shop fitted in `part_ids`
     or `parts`, because a shop does not always fit everything that was brought. A part the shop
     supplied and that is not recorded yet goes in `parts` with the `need_id` it fills.
   - A quote for work that was not done, such as a dealer's estimate printed on the invoice, is
     planned work and never a line. After the service is recorded, file it with `plan_work`, with
     the quoted amount in `est_cost_cents` and the service in `quote_service_id`.
4. Read the result. It is short: the service's figures, a `line_item_count` and the ids of what
   the call wrote or linked (`part_ids`, `completed_work_item_ids`, `resolved_incident_ids` and
   the like), plus the follow-up keys below. Call `get_service` for the lines, parts and links, or
   send `detail: "full"` with the call to get them in the reply. `unfitted_needs` lists every need on a job the invoice completed whose part is
   linked but neither installed nor replaced. Ask Steve about every entry: was it fitted? When it was fitted, call
   `correct_service` with a `part_ids` list holding every part the service installed plus this one
   (the list replaces the old one). When it was not, leave it and say so. `lines_total_cents` is
   the sum of the lines; when it differs from the total, a `note` gives both amounts, and a `fee`
   line for the tax or shop charges closes the gap (use `correct_service` to add it). `message` is
   separate: it appears only for an already-recorded invoice number.
5. Tell Steve what the service closed. When `resolved_incident_ids` is not empty, call
   `get_service` and name every incident in its `resolved_incidents` that reads `resolved: true`
   by its title, whether the invoice named it or a completed job brought it, so he hears that it
   is resolved and can say when it is not (`update_incident` with `resolved: false` reopens it). Then read `open_incidents`, the incidents this visit could have
   fixed and did not: still unresolved, dated no later than the service (a month or a year that
   starts by the service's last day counts, and so does an incident with no date), and neither
   noticed during it nor brought by one of its jobs. Ask whether this visit fixed any of them. When it
   did, call `correct_service` with a `resolved_incident_ids` list holding every incident the
   invoice names plus this one (the list replaces the old one). An entry with
   `planned_work_item_ids` has a job planned that addresses it: ask whether that job was part of this visit,
   and when it was, call `correct_service` with a `work_item_ids` list holding every job the
   service completed plus this one (that list replaces the old one too). An empty `open_incidents`
   means nothing is open. The key is absent when the invoice number was already recorded, because
   that call did not look. `correct_service` returns both lists when it sends `work_item_ids` or
   `resolved_incident_ids`, so do the same after it. Then call `get_service` if you
   want to confirm the lines, parts and links.
