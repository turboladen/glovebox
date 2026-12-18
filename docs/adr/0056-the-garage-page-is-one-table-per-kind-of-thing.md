# ADR-0056: The Garage page is one table per kind of thing

- **Status:** Accepted
- **Date:** 2026-12-18

## Context

ADR 0039 made the Garage page a card per car: seven counts in a row, the car's open appointments,
and its milestone and forecast. Every count on a card looked alike, so a card with seven orange
boxes said only that something somewhere needed attention, and the owner had to read each card in
turn to compare the cars. A mockup that merged every car's items into one list by date read to the
owner as separate kinds of data lumped together.

## Decision

This ADR replaces the card of ADR 0039 and of ADR 0008. What the page reads is unchanged: it is
built from `checklist::home`, holds no form, and every count is a link to the list it counts.

**The page is four tables, each holding one kind of thing over every car that is not archived.**
A table has its own columns and a heading above it, and a row names its car.

- **Cars.** A row per car: the name, linked to its Open work tab, with the year, make, model and
  trim beneath, the mileage its lists are judged at, the next milestone and the forecast total,
  each linked to its Coming up panel and left empty under the rule that leaves that panel out.
- **Appointments.** A row per open appointment: its purpose, linked to its page, the car, the
  phase, the date, the shop and the open needs. A car with none has one row that says so.
- **Maintenance due.** A row per item that is overdue or due soon, as the car's Open work tab
  lists it: the item, linked to that list, the car, the status, when it is due and how far that
  is. A car with none has one row that says so, and a list that leaves out items on an
  appointment prints its note as a row.
- **Not on an appointment.** A row per car with a count for the planned jobs, the open recalls,
  the open incidents and the to-dos on no appointment, and the wear series that are overdue or
  due soon, each a link to its list. A list's note sits under its count, and a car with no wear
  series has no wear count.

**Rows keep the cars' order.** Each table lists the first car's rows, then the next car's. The
page sorts nothing across cars, so no order on it needs a rule of its own.

**The maintenance counts leave the page.** The two counts of overdue and due-soon items are the
rows of the maintenance table, which shows each item.

## Alternatives considered

- **Restyled cards.** The counts would still all look alike, and comparing two cars would still
  mean reading two cards.
- **One list of everything that needs the owner, soonest first.** Mocked. Appointments, maintenance
  and recalls have different columns, and one list forced them into a sentence each.
- **A mileage scale per car with its due items marked on it.** Mocked. It looked good and answered
  no question the tables do not.

## Consequences

- A second car adds a row to each table and no new panel.
- The maintenance table grows with every due item of every car, where a card showed two numbers.
- A test reads what the page says about one car from the rows that carry the car's id
  (`data-car`), since a car no longer has a panel of its own.
