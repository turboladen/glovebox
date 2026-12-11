# ADR-0040: A list of parts answers with a short row

- **Status:** Accepted
- **Date:** 2026-12-10

## Context

`list_parts` answered with every field of every part: the part, its kit contents, notes, both
links and its warranty reading. For a car with 116 parts the reply was about 119,000 characters,
which is over the client's limit, so the client saved the reply to a file and searched it. The
`filing_an_invoice` guide sends the client to `list_parts` for the ids to attach to a service, so
the failure came up in ordinary use and not only in an import of a car's history.

`search_records` already finds a part by its name, part number, seller, location or order
number, because `fts_parts` indexes all of them. The client did not use it.

## Decision

**`list_parts` answers a short row by default.** Each row holds `id`, `name`, `part_number`,
`status`, `status_on`, `order_ref` and `warranty`. A key the part has no value for is left out, so
a row stays small. `status_on` is the day the part's status records: the purchase day of a
purchased part, the install day of an installed one, the replacement day of a replaced one and the
return day of a returned one. A part that records no such day falls back to its install day and
then its purchase day, and an installed part with no install day of its own takes the date of the
service that installed it. The parts page uses the same rule to order its groups, so both read one
shared function (`part::status_day`), and the service dates come from one batched query.

**`detail: "full"` answers today's full rows.** The argument is an enum with the values `short`
and `full`, so the tool's schema lists both. The parts page of the web server keeps reading full
rows.

**`list_parts` takes two more filters,** `installed_service_id` and `order_ref`, beside `status`,
`under_warranty` and `limit`. Both are applied in SQL. The order number is compared as
`same_order_parts` compares it, ignoring ASCII case and surrounding spaces, tabs and line breaks. A service id that
names no service of the vehicle matches nothing, so the filter tells a caller nothing about
other vehicles' services. The `under_warranty` judgment and `limit` act the same for both forms.

**The guides send the client to `search_records` for one part** and to a filter for a group of
parts.

## Alternatives considered

- **A text filter on `list_parts`.** `search_records` already ranks parts by every field a person
  would type, so a second matcher would be a weaker copy of it.
- **A cursor.** A short row for 116 parts is under 25,000 characters, and a car's parts grow by
  tens a year, so the reply stays within the limit for years. `limit` and the filters cover the
  rest. A cursor can be added when a car's list outgrows that.
- **Short rows only, with the full part read by a new tool.** The full rows are still how the
  client reads a kit's contents and a part's notes, and a second tool would split one read in two.

## Consequences

- A client that read `contents`, `notes`, the links or any other full-row key from `list_parts`
  sends `detail: "full"`. The `warranty` reading is the same in both forms.
- A part with a long history costs the client one search or one filtered list rather than one
  list of everything.
- No stored record changes.
