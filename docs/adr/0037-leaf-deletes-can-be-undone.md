# ADR-0037: Leaf deletes can be undone

- **Status:** Accepted
- **Date:** 2026-12-04

## Context

Only the web page's to-do delete could be undone, through an in-memory slot that holds the last
deleted row. A delete made through Claude Desktop could only be reversed from a daily backup,
which means restoring the whole database and losing every later write.

The fourteen delete tools are not alike. Six remove a record nothing else refers to: a to-do, an
odometer reading, a wear reading, an incident followup, a need option, and a need with its
options. The others undo work as they go. `delete_service` with `did_not_happen` reopens jobs,
returns parts to purchased, unresolves incidents and resets recalls. `delete_appointment`
unassigns jobs and to-dos, `delete_research_finding` clears the link of every job filed from it,
and `delete_incident`, `delete_part`, `delete_planned_work`, `delete_shop` and `delete_vehicle`
reach into other tables too.

## Decision

**The six leaf deletes keep what they removed for 30 days, and `undo_delete` puts it back.** Each
delete writes one `deleted_records` row in its own transaction: the vehicle, the kind, the record's
id and the removed rows as JSON (`services::undo::Snapshot`). The delete's reply carries the row's
id as `undo_id`. `undo_delete` restores the rows at their own ids, which no later insert can take
because every table's id is `AUTOINCREMENT`, and deletes the kept row in the same transaction, so
a second undo is `NotFound`. `list_deleted` lists the kept deletes, so a later conversation can
find one. Each delete drops the kept rows older than 30 days, and an older one that is still
stored is refused as expired.

**A restore follows the rules the record would meet today.**

- A to-do goes back on its appointment only while that appointment is open, as the web undo does.
- A wear reading whose service is gone comes back with no service. A day or odometer reading it
  took from its service follows that service when the service was corrected after the delete,
  as `wear::follow_service` moves them for a correction.
- A need option the need had chosen is chosen again, with its date and reason, only while the need
  is still undecided, so neither a choice made since nor a shop the owner named since is overwritten.
- A need comes back with its options and its decision. Its part is linked again only while the
  part is the vehicle's and no other need holds it. Each part returned from it is linked again only
  while that part is still returned and names no need.
- A record whose job, need or incident is gone is refused, and the kept delete stays.

Each part of a record that does not come back as it was is named in the reply's `notes`.

**The web page's to-do delete writes the same row.** Its undo still uses the page's slot, and that
undo deletes the kept row holding the same to-do, so the to-do cannot come back twice. A later
delete of the same to-do keeps its own row.

## Alternatives

- **Send the deleted row back.** The delete returns the whole row, and a `restore_*` tool takes it
  back, as the web slot does. It needs no table, but the undo works only in the conversation that
  made the delete, and the client must return every field unchanged.
- **A backup before every delete.** It covers every delete, but undoing one means restoring the
  whole database, which loses every write since.
- **Keep every delete.** Undoing a cascading delete means reversing each change it made in other
  tables, while later writes may have changed those rows again. That is a reverse step per side
  effect for little gain. A mistaken service delete is rare, and `fixing_mistakes` tells Claude to
  read a record before deleting it.

## Consequences

- A cascading delete still has no undo. The backups remain its only recovery.
- A kept delete is JSON of the entity rows. A later migration that changes one of those tables can
  leave an older row unreadable, and `undo_delete` refuses it as deleted by an older version.
- `deleted_records` cascades with its vehicle, so deleting a vehicle drops its kept deletes.
- Moving the web undo onto `deleted_records` would remove the page's in-memory slot and its
  limits. That is left for later.
