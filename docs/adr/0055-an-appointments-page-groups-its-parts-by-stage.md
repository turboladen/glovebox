# ADR-0055: An appointment's page groups its parts by stage

- **Status:** Accepted
- **Date:** 2026-12-18

## Context

An appointment's page showed every need twice: once under "Next steps", as a sentence in a group
for its stage, and again under "By job", as a row of its job's ledger with a memo line beneath.
The owner read the page as a wall of text. Each need took two or three lines in the ledger, a
normal fact such as a confirmed fit was printed on every row, and the head repeated counts that
the groups below already carried.

Mockups tried one ledger with every stage in it, and a bar of stage counts across the top. The
owner found the single ledger as hard to read as the page it replaced, and could not tell whether
the bar was a filter or a sequence.

## Decision

**The page has three sections in the order the records nest: Jobs, Parts and To-dos.** An
appointment holds jobs and to-dos, and a job holds needs, so the page states the jobs first, then
every job's needs together, then the to-dos.

**Jobs is one table.** A row is a job: its title, linked to the job's page, its status, how many
needs it has and how many are open. The job's own page keeps the ledger of its needs.

**Parts is one panel per stage, in the order a part moves.** The stages are To decide, To order,
Arriving, Ready for the shop and Fitted, each under a navy strip with its count, and a stage with
no need is left out. The count of a stage that waits on the owner is orange. The stages come from
the checklist's next steps, which a tested shared function builds. The page splits the done group
by each need's stage and its job's status: a part on the car is Fitted, a need of a planned job is
Ready for the shop, and a need of a finished job whose part is not on the car (the shop supplied
it, or it was never fitted) sits in a last panel, On finished jobs. The checklist's warnings keep
their Check panel, above the stages.

**A need appears once, as one line.** Its row names its job in the column where a job's ledger
shows the stage, because the panel's heading already states the stage. The stage stays in the
markup, hidden from sight, so a screen reader still hears it with the need's name. The row's memo
(the fit, the supplier, the approach, the reason, the purchase, a kit's items and the notes) shows
only while the row is open, and opens with the sentence the step's shared function gives.

**A row ends with its next action.** A row to decide, to order or to receive ends with an
outlined button, which is a link that opens the row in place at the form the action needs. The
order form is open when the link opened the row. Every form the need has stays inside its row, so
no form is on the page twice.

**The head states the vehicle, the shop, the date, the status and the work sheet's link.** The
counts of open needs, open to-dos and jobs leave the head, because each section's heading carries
its own count.

## Alternatives considered

- **One ledger with a band per stage.** Mocked. One set of columns served every stage, and the
  owner read the result as a wall of text.
- **A bar of stage counts above the page.** Mocked. It looked like a control and was not one.
- **Sections ordered by who must act.** It puts the owner's next action first, and it splits the
  sequence of stages and mixes to-dos in with parts.
- **A button that posts from the closed row.** An order needs a seller, a day and a price, and a
  receipt takes a day, so each needs its form.

## Consequences

- Marking a part ordered or received takes one more click than it did from a next-steps row,
  because the form sits inside the row the button opens.
- A warning in a need's notes shows only in the Check panel until the row is open.
- The templates lose `step_row.html`, and `need_row.html` serves the job's page and the
  appointment's page.
