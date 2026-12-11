# Capturing an advisory

When the shop flagged something it did not fix, such as "the water pump is weeping but can last
another six months", record it as two linked records.

1. Call `log_incident` with category `shop_observation`, the shop's words as the title and
   description, and `noticed_during_service_id` set to the service you just filed.
2. Call `plan_work` for the fix, with `incident_ids` holding that incident and the shop's timeframe
   as `revisit_by_miles` or `revisit_by_date`. Add `est_cost_cents` when you know it.

The appointment's work sheet prints the title and description of each incident a planned job
addresses, as a reported symptom for the shop, while the incident is unresolved and its category
is not `note`. Whenever you log an incident a job may address, or link a job to one with
`incident_ids`, keep the incident's title and description to what the shop may read, and
put anything private, such as a claim number or what Steve thinks of the shop, in the incident's
`notes`, which never print.

Every `log_incident` says when the incident happened in `occurred_at`. Send the day (or the day
and time) when Steve knows it, a month such as `2025-10` or a year such as `2025` when that is all
he knows, and `unknown` when he does not know. A problem noticed in this conversation, or a shop's
advisory on the service just filed, gets that day. Never send today's date for an old problem:
the date orders the incident and decides which services `open_incidents` offers as its fix.
`update_incident` takes the same forms, and `unknown` or null there clears a wrong date.

Later, when the fix is done, file it with `record_service` and put the planned work's id in
`work_item_ids`. The incident then resolves with that service, and you tell Steve that it did.

Only a job linked with `incident_ids` resolves its incidents. Before any `plan_work` for a repair,
read the open incidents from `whats_coming`. When the job addresses one or more, say which and ask
Steve whether to link them; one diagnostic visit can address several complaints, and the job then
lists each. When a job is already planned without a link, `update_planned_work` sets
`incident_ids`, and that list replaces the stored one, so send every incident the job already
addresses plus the new one. Use `add_incident_followup` to log a
phone call or a second opinion, `update_incident_followup` to correct one already logged (send
only the fields to change, and `null` clears `contact_method`, `contact_with` or `notes`; a
followup always keeps a summary),
`delete_incident_followup` to remove one logged by mistake, and `update_planned_work` with
`status` set to `dropped` when Steve decides not to do the work.
