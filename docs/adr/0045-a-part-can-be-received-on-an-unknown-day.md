# ADR-0045: A part can be received on an unknown day

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

A need reads `received` only when its part has a `received_on` day, and every write that marks a
part received stores a day. A part the owner already holds, such as one bought months ago and
found in the garage, has no known arrival day. The client could only leave the need reading
`ordered`, which keeps it in the open lists, or invent a day, which is a false record that a later
reader takes as true. An import of an old history meets this for most of its parts.

## Decision

**Whether a part has arrived is one fact with data**, as ADR-0016 describes for a state whose
fields depend on each other. `part::Receipt` is `NotReceived` or `Received` on an `Arrival`, which
is a day or `UnknownDay`. `Receipt::write` is the only function that sets `parts.received` and
`parts.received_on`, and `Receipt::of` reads them back.

**Storage stays flat.** `parts.received` is a NOT NULL boolean, false by default, beside the
existing `received_on`. The migration `m20261211_000001_part_received_flag` sets it where a day
is stored and adds the CHECK `parts_day_while_received`, so a day never sits on a part that has
not arrived. A part read carries `received` beside `received_on`.

**Every reader of the fact goes through `Receipt::of`.** `need::stage` reads a need as
`received` from it, and `counts_as_open`, the work sheet's owner parts, the checklist sentences
and the web rows follow the stage. The parts page reads only the day, and
prints `day unknown` for a received part with none (`Receipt::day_text`). A need's sentence reads
`received, on a day nobody knows` (`Receipt::sentence`).

**The tools take the word `unknown` for the day.** `mark_need_received` and `link_part_to_need`
take `received_on` as a day or `unknown`. Left out on `mark_need_received`, it is today, which
fits a part that arrives the day the owner says so; the description and the guides tell the client
to send `unknown` for a part the owner already holds with no known day, and never to send today's
date for a part that came earlier. `correct_part` takes a day, `unknown`, or `null`, which says the
part has not arrived and keeps the rule that refuses it for a part coming off the car. The MCP
input parses the word, and the shared input is the typed command (`Arrival`, `Receipt`).

**The web page's receive form has a second button**, "In hand, day unknown", in the same form as
"Mark received". It is underlined text beside the solid button, because it is the rarer answer
and a row has one solid commit. Its undo is the existing one.

**A part that comes off the car keeps an unknown-day receipt.** The install date stands in only
for a part with no receipt at all (ADR-0010).

## Alternatives considered

- **A nullable day with no flag.** The two states "not received" and "received, day unknown" would
  both be NULL, which is the gap itself.
- **A sentinel date.** Every reader of the day would need to know the sentinel, and sorting and
  warranty arithmetic would read it as a real day.
- **Storing only `received` and dropping `received_on`.** The day is the right answer when
  it is known, and the parts page prints it.

## Consequences

- A client that marked such a part with today's date corrects it with `correct_part` and
  `received_on: "unknown"`.
- A part read has one more key, `received`.
- A stored day marks its part received when the migration runs, so every part that read received
  still does.
