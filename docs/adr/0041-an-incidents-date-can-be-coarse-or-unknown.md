# ADR-0041: An incident's date can be a month, a year or unknown

- **Status:** Accepted
- **Date:** 2026-12-10

## Context

An incident's `occurred_at` is a `dates::DayOrTime` (ADR-0001): a day or a local date and time.
`log_incident` filled a missing date with the current time. An import of old problems left the
date out because nobody knew it, so those incidents carry the import's timestamp, and one carries
a first of the month that nobody stated. The record then states a day that is not known.

That invented day is not harmless. `list_incidents` and the car's pages sort by it, so an old
problem reads as the newest. A service reply's `open_incidents` offers only incidents dated no
later than the service, so an old problem dated on the import day is never offered to the
service that fixed it. The owner's rule is that no number is invented: what is not known stays
unknown.

Followups and odometer readings share `DayOrTime`, and a reading needs an exact day, because the
mileage estimate, wear series and warranty bounds count from it.

## Decision

**A new type, `dates::EventDate`, holds an incident's date.** It is an exact `DayOrTime`, a month
or a year. It is stored and serialized as text in one of four zero-padded forms:
`YYYY-MM-DD HH:MM:SS`, `YYYY-MM-DD`, `YYYY-MM` and `YYYY`. A month or a year that is not real
(`2026-13`, `2026-00`, the year `0000`, which the calendar does not have) is refused, as is any
text that does not print back as itself. `first_day` and `last_day` give the span's edges; a day
or a time spans its own day. `dates::parse_event_date` is the one reader of owner-typed text, and
its message names the forms without any tool syntax.

**`DayOrTime` is not widened.** A month in `DayOrTime` would reach every followup and odometer
reading, and every reader of those would need a rule for a value it must never hold.

**An unknown date is no date.** `incidents.occurred_at` is nullable and the entity field is
`Option<EventDate>`; `None` means unknown. Every reply returns the date as stored and `null` for
unknown.

**The caller always says.** `log_incident`'s `occurred_at` is required: a day, a date and time, a
month, a year, or the word `unknown`. A problem noticed in the conversation sends today's date,
and an old one never does. `update_incident` takes the same forms, and `unknown` or an explicit null clears the date, as null
clears any field of an update; a key left out leaves the date alone.
The word belongs to the MCP surface; the shared input states the choice as
`inputs::incident::When { Now, Unknown, At(EventDate) }`, and an update as
`Option<Option<EventDate>>`, where `Some(None)` marks the date unknown. `When::Now`, the default,
dates a `save_note` note, which is always something said in the conversation. A required argument
makes a client that leaves the date out get an error instead of a date nobody gave.

**A newest-first list orders a coarse date as the end of its span** (`EventDate::or_end_of_span`),
as a bare day already counts as the end of its day, and puts an unknown date after every known
one; the id breaks a tie. `dates::newest_first_key` is the rule for `list_incidents`, the
waiting list and `whats_coming`'s `open_incidents`, which read through `incident::list_rows`. The
activity feed sorts its items by the same function. Because the stored text of a month sorts below that
month's days and NULL below every date, the feed loads a vehicle's incidents whole and cuts them
in memory, as `incident::rows` does, instead of ordering and limiting them in SQL.

**A service offers an incident whose span starts by its last day.** `open_incidents` keeps an
incident whose `first_day()` is on or before the service's last day, so a month or a year that
only partly precedes the service is offered, and it always offers an incident with no date, which
could precede any service.

**A date after today is not refused.** Incidents had no such rule for exact dates, and a coarse
date follows it; a later rule would judge a month or a year by its first day.

The web page prints an incident's month or year as stored and "Date unknown" for none, in gray,
on the Open work tab and in the History tab's activity. The work sheet and search read no
incident date.

## Alternatives considered

- **Keep "now" as the default and add an explicit `unknown`.** Fewer calls change, but a client
  that leaves the date out of an old problem still invents a date, which is how the import went
  wrong. The owner rejected it.
- **Widen `DayOrTime` to hold a month and a year.** One type for every event time, but followups
  and odometer readings would accept dates they cannot use.
- **Store a coarse date as its first day with a precision column.** Sorting and comparing stay on
  plain dates, but the stored text states a day nobody gave, and every reader must remember to
  look at the second column.
- **Order a coarse date by the start of its span.** It matches the stored text, but a bare day
  already counts as the end of its day, and a month would then sort below every day inside it.

## Consequences

- `m20261210_000001_incident_date_unknown` drops NOT NULL from `incidents.occurred_at` by editing
  the stored table definition (ADR-0003); `incident_followups.occurred_at` stays required. No row
  changes.
- The upgrade changes no stored incident: every stored date is an exact day or time, and each
  incident reads as it did until the owner corrects it. An incident the import dated on its own
  day keeps that date until `update_incident` sets a month or a year, or clears the date with
  `unknown` or null.
- Every MCP test and client call to `log_incident` sends `occurred_at`.
- The demo seed's first car carries an incident dated to a month and one with no date, so the
  pages and their accessibility checks reach both labels.
