# ADR-0057: Every page is headed tables

- **Status:** Accepted
- **Date:** 2026-12-18

## Context

ADR 0055 and ADR 0056 gave the appointment page and the Garage page one structure: a heading
with an icon and a count on the page's ground, a table under it, and a navy strip over each
group of rows. The car's five tabs and the job, service, milestone and shop pages kept the
structure of ADR 0008, where a list's heading and count sit inside its white panel. The owner
moved between the two structures on every visit, and a panel's heading read as one more row of
its table.

## Decision

**A list is a section: a heading on the page's ground and one table under it.** The heading is
the level below the page's and carries an icon from `templates/icons/`, a list of records
counts its rows there, and a note about the list (what it leaves out, the mileage it is judged
at) sits beside it. A table of figures, the wear series and the next milestone carry no count,
the closing table of Open work's empty lists carries no icon, and History's passed milestones
are a list of links with no table. The section carries the `id` other pages link to.

**A page that divides one kind of row into groups puts each group under a navy strip.** The
Parts tab has a strip per status, a passed milestone's page a strip per group of items, and a
service's page one "Work recorded" heading with a strip per list of what the service did. The
strip names the group and counts its rows.

**A value from a fixed list is a pill.** An incident's kind, a record's kind on the History tab,
an invoice line's kind and payer and a service's document kind are plain pills.

**An itemized row is set in the mono.** A part's row on the Parts tab and an invoice's line are
set as a need's row is, and a sentence inside one stays in the sans.

**Figures are a table.** The forecast and the cost summary print a figure, what it covers and
one right-aligned amount column.

**A job's page states its status and open needs in its head**, and its ledger keeps only the
sticky column heads, since the page's title names the job.

The work sheet and the two printable pages stay plain (ADR 0009). No read, count, sentence, link
or form changes: `view::empty_lists` still names the empty lists of Open work in one closing
table, and every list is left out under the rule that left its panel out.

## Alternatives

- **Keep the panels and add icons to their heads.** The two structures would still differ, and
  the heading would still read as a row.
- **A navy strip over every list.** A page of six strips reads as six equal groups of one thing,
  which the lists of Open work are not.
- **Group History's lists under strips.** Its lists are different kinds of record with different
  columns, as the Garage page's tables are.

## Consequences

- A test that finds a list by its panel finds it by its section, and one that pins a heading
  reads the heading's words apart from its icon and count.
- The groups of a service's work are third-level headings under "Work recorded".
- ADR 0008's rule of one sticky header line per job now covers the column heads only.
