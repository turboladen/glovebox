# Importing a car's back history

Steve may hand you a stack of old documents for one car: invoices, repair orders, receipts and
claim letters. The records are filed one document at a time, and then you check what the stack
left out.

1. Filing a document is `filing_an_invoice`, once per document, so read that guide too and follow
   it for each one. Do not batch several documents into one `record_service`. Its reply is short
   (ids and the follow-up keys), which keeps a long import small; call `get_service` when you
   need a service's lines or parts.
   A repair order or work order that prints an estimate and no final total is filed with
   `document_kind: "work_order"` and the printed figure in `estimated_total_cents`, never in
   `total_cost_cents`; `invoice_ref` holds its number alone, with no `WO` prefix. When the stack
   also holds that visit's final invoice, do not file it with `record_service`: send its total
   to the stored service with `correct_service` and `total_cost_cents` (and
   `document_kind: "invoice"`), and leave the estimate as the work order printed it.
2. An old incident needs to say when it happened. Ask Steve, and give `log_incident` the day when
   he knows it, a month such as `2025-10` or a year such as `2025` when that is all he knows, and
   `unknown` when he does not know. Never send today's date for an old problem, because the
   incident would then read as something that happened today and would sort among the newest
   records.
3. A part Steve already holds, for which no document gives an arrival day, is marked received
   with `received_on: "unknown"` (through `link_part_to_need`, `mark_need_received` or
   `correct_part`), never with today's date, which would read as a part that arrived today.
   To find a part you already recorded, call `search_records` with its order number, part number
   or seller, scoped to `parts`. Do not list every part of a car to look for one. To list some,
   give `list_parts` a filter such as `order_ref` or `installed_service_id`; its rows are short,
   and `detail: "full"` is for one part's notes and kit contents.
4. When one order holds parts for more than one car, ask Steve which car each part is on before
   you record it. An order number alone does not say, and a part on the wrong car is a record
   that someone has to find and move. When a reply carries `same_order_parts`, the order number is
   already on other parts, possibly on another car: ask Steve whether the new part is one of them.
   Record a purchase as an order with `record_order` when it held parts for more than one car,
   when a part was bought before its car was chosen, or when its totals are worth keeping;
   otherwise `record_part` alone is enough. Give each line the `part_id` of its recorded part, or
   its `vehicle_id` when Steve names the car but no part is recorded, and neither while he has
   not chosen a car: that line waits, and `list_orders` with `waiting: true` finds it later. A
   linked part with no `order_ref` takes the order's number. Check `list_orders` before you
   record one, because the same seller and number return the stored order and write nothing.
   No cost summary counts an order, its tax or its shipping; each part's own `cost_cents` is
   what counts.
5. A service an insurer paid has an accident behind it. Log the accident with `log_incident`
   (category `accident`), put the claim details Steve gives you on it with `update_incident`, and
   name it in the service's `resolved_incident_ids`, so the claim and the repair read as one
   story. When the insurer or a service contract paid the bill less a deductible, file the
   invoice's real lines with the service's `paid_by` and state what Steve paid in
   `owner_paid_cents`. Never invent a line for the deductible or for the payer's portion.
   A coupon, a dealer discount or a labor credit on an old invoice is a line of kind `discount`
   with the negative amount the invoice shows, never a negative `fee`.
6. A warranty booklet, a coverage extension letter or an extended-warranty contract is a
   warranty: record it with `add_warranty`, never as a research finding, and check
   `list_warranties` first so the same coverage is not recorded twice. `covers` names what is
   covered (`Vehicle` for the car's own factory coverage). `expires_on` and `expires_miles` are the
   absolute end, a date and an odometer reading: for coverage counted from the in-service date,
   such as "10 years or 100,000 miles", work out the end date from that date, send it, and put the
   terms as the document states them in `conditions`. Ask Steve for the in-service date when the
   document does not give it.
7. After the last document, call `whats_coming` and say which schedule items have no history: an
   item whose `baseline` is `purchase` or `none` has no service on record, so its history is
   missing and it is not necessarily late. Then call `list_passed_milestones` and tell Steve the
   gaps: each `not_done` or `no_record` item at a passed 10,000-mile mark. The list starts at the
   first mark at or above the start of the records minus 10,000 miles, so say that nothing below
   it was judged. Put each as a question
   about a missing record ("no oil change is on file between 40,000 and 70,000 mi; do you have an
   invoice for one?"), never as late work, because `no_record` says only that the records are
   silent and `not_done` says only that no service on file did it. Say what `records_start_note`
   and `records_end_note` give when a mark carries them. Then point Steve at the passed-milestone
   pages on the web page, linked from the car's History tab, which show the same marks with the
   services that did each item.
8. The car's printable service history is on the web page at `/vehicles/{vid}/history/print`,
   linked from the car's History tab. Offer it when Steve wants a copy of what is now on file.
9. No document is stored, only what you file from it. Do not offer to attach or link a document
   to a record.
