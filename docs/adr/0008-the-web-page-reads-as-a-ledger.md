# ADR-0008: The web page reads as a ledger

- **Status:** Accepted; ADR 0054 replaces its rules for the typeface, the colors, a pill's tint and
  the header, ADR 0056 replaces the Garage page's card per car with four tables, and ADR 0057 moves a
  list's heading out of its panel
- **Date:** 2026-11-16

## Context

The web pages are a working record, like the notebook an owner keeps in the glovebox. The owner
reads many rows of parts and decisions and acts on a few of them. Every row has to make three
things plain: which text is a label printed by the page, which is a value from the record, and
what can be acted on. The page also has to separate what still needs the owner from what is
settled. The owner has a mild color-vision deficiency, so no state may be told apart by color
alone, and the page must work in both light and dark themes.

The page runs no script and loads nothing from another origin, so every visual device has to be
plain HTML and CSS.

## Decision

**The page is a ledger of panels on a tinted ground.** Each group of steps and each job sits in a
panel. An open need takes an inset background and an ink bar at its start. The colors are
tokens on `:root` in the one inline stylesheet in `glovebox-web/templates/base.html`, with a
second set under `prefers-color-scheme: dark`.

**A job's needs sit in columns under one header line**, with prices right aligned. Rows are CSS
grids that share one column template, so each kind of fact sits in the same column on every row, and
an option lines up under the part it would replace. The job's head and the header line stick to the
top of the window while its rows scroll. On a narrow window the header line is hidden and each row
becomes a list of label and value pairs, with a missing value left out together with its label.

**One typeface in two weights and four sizes.** IBM Plex Sans in regular and semibold is compiled
into `glovebox-web` from IBM's unmodified release, with its license beside the files, and served
from `/assets/` by this server. The sizes are label, data, heading and page title, each a token in
the stylesheet. Numerals are tabular. The slashed zero is on only for part numbers and prices, where
a zero sits beside letters or must line up in a column.

**Gray text is a label and dark text is a value.** A missing value such as "Not decided" is the
one gray value.

**A pill is a value from a fixed list, and each kind has a tint and a mark.** `PillKind` in
`glovebox-web/src/view.rs` has five kinds, and an exhaustive match maps each typed value to one,
so a new variant needs a kind before it compiles:

- `todo` (accent fill, semibold, empty box) needs the owner, such as Undecided;
- `wait` (blue tint, chevron) is on its way, such as Ordered;
- `ok` (green tint, check) is settled, such as Installed;
- `bad` (red tint, semibold, cross) is a problem, such as Overdue;
- `plain` (gray tint, small circle) is a fact, such as Planned.

A need still open on a done or dropped job shows a plain stage pill, because it asks nothing of
the owner. Every mark is drawn with CSS borders and gradients, so none depends on a glyph. The
environment name in the header uses the accent fill with no mark, because it is a standing
reminder and not a state. A count of things waiting on the owner sits in a square accent box.

**Only form fields have a boxed outline.** Text fields, selects and textareas have an outline and
the field background, and radios, checkboxes and the tick are drawn to match. A form sits in a
bordered panel. An error is a line with a red bar at its start, the invalid field gets a red border,
and the focus ring is the ink on the light theme and the accent on the dark one.

**Each style of control has one role.** A solid button commits something. An outlined button
opens a form or a row. Underlined text does minor things, such as Delete, Show and Hide. The
control that opens a form and the button that submits it carry the same words (Mark ordered,
Return it, Add a to-do).

**Every date is `YYYY-MM-DD`.**

**The shop pages follow the same rules (2026-11-20).** `/shops` is one panel whose ledger lists
each shop with its address in gray beneath the name, its service and appointment counts right
aligned, and its last visit. A shop's page heads with its details and totals as labeled values (Invoiced, the invoices' grand totals including work others paid for, and You paid),
like an appointment's head. It then has one panel for the services, with the totals and the
owner's share right aligned as prices, and one for the appointments, which reuse the phase
pills and add no kind. A missing value is gray: "No services", "No total" and "Not booked". The shared layer writes "not booked", as it does for the home rows. The
pages hold no forms, because the shop directory changes only through Claude Desktop. A shop
name printed elsewhere links to its page, and on the work sheet that link sits in the on-screen
strip, so the printed sheet stays plain.

**A service's page follows the same rules (2026-11-24).** It heads with labeled values, like an
appointment's head: the vehicle, date, shop, odometer, invoice reference and amounts, with the
amounts as prices and "No total" in gray. Each kind of linked record then has its own panel (the
lines, the jobs completed, the quotes, the parts installed, the schedule items, the recalls and
the incidents), and a panel with no rows is left out. Every panel reuses the home page's waiting
columns, so the page adds no column template: a line's quantity and cost sit where a waiting row
shows its date and its job. A line's kind and an incident's kind are plain text, as on the home
page, and an incident's status reuses the `ok` and `plain` pills. A kit's items sit under its part
as they do in a need's row, and the one new stylesheet rule (`.row--wait > .memo`) starts that
list at the third waiting column on a wide window. The page holds no forms, because a service is
corrected only through Claude Desktop. A job's page links to the service that completed it as a
labeled value in its head.

**A vehicle's page follows the same rules (2026-11-24).** It heads with the name as the page
title, the year, make, model and trim on one line, and the car's facts as labeled values, like an
appointment's head. The VIN and the plate use the part-number style, because each mixes letters
and digits. The odometer is the last logged reading with its day, "No reading" in gray when
there is none, and the projected mileage is a separate value labeled "Estimated today" and
written as "about 61,200 mi". An archived vehicle shows "Archived" as a labeled value and adds no
pill kind. The costs, the recent activity and the wear readings are panels that reuse the home
page's waiting columns, with amounts right aligned as prices, and a panel with no rows is left
out. An odometer
reading's row shows its notes, or "No note" in gray, because its kind and odometer columns
already state the reading. The monthly
breakdown of the cost summary stays in Claude Desktop, because a row per month would bury the
totals. The page holds no forms and adds no stylesheet rule. A vehicle's name printed on the
home, service, job and appointment pages links to it.

**The home page's budget panel follows the same rules (2026-11-24).** It is one panel after the
waiting lists. The forecast's figures are labeled values, like an appointment's head, with the
amounts as prices, and "At least" before a total that leaves out an unpriced item. The latest
records reuse the vehicle page's activity rows and the waiting columns. The link to the
vehicle's page is underlined text at the end of the panel's head, because it is a minor
control. The panel adds no stylesheet rule and holds no forms.

**The wear panels follow the same rules (2026-12-02).** The home page's "Brake and tire wear"
panel and the wear readings on a vehicle's and a service's page reuse the waiting columns and
hold no forms. A series' status is a due pill, and a series that is not judged shows the plain
pill "Not judged", because it is neither due nor fine; the note beneath it says why. A limit
nobody stated reads "Not known" in gray. The panels add no stylesheet rule and no pill kind.

**A vehicle's appointments and parts follow the same rules (2026-12-02).** The vehicle's page
lists every appointment in the shop page's appointment ledger (`row--appts`) with the shop in
place of the vehicle, which adds no rule.
The parts page heads like the vehicle's page and has one panel per part status with a count. Its
rows share one new column template (`row--parts`: part, part number, seller, dates, warranty and
a right-aligned cost), because a part's days and warranty need wider columns than the waiting
columns give. The days stack in their cell, each with a gray label, and wrap only at a space. The
return reason, the job, a kit's items and the notes sit beneath the row from the second column on
a wide window. The page holds no forms and adds no pill kind.

**A passed milestone's page follows the same rules (2026-12-02).** It heads with labeled
values, like a vehicle's page, and has one panel for the factory items and one for the others,
which reuse the waiting columns and hold no forms. An item's result is a pill: `ok` for Done,
`todo` for Not done, because the item may still need the owner, and `plain` for No record, which
is a fact about the records. The vehicle's page lists the passed marks in a panel of links whose
head shows no count. The home page's milestone panel keeps a plain heading, and for a passed mark
its head ends with the underlined minor link "What was done at this mark", as the budget panel's
head does. The page adds no stylesheet rule and no pill kind.

**A vehicle's printable history departs from the ledger as the work sheet does (2026-11-24).**
ADR 0009 sets that look and ADR 0025 sets the content. On screen and on paper the history is
plain text with no panels and no pills: a heading, the car on one line, labeled facts, then one
block per service and a list of the parts on the car. It reuses the work sheet's classes and
changes two print rules in `templates/base.html`: `.ws a` drops the underline from a link, and
`.ws .l` prints every label black, where the rule covered only the labels of the car's facts.
Both apply to every page printed this way, the work sheet included. On paper the site header is
hidden and the strip of on-screen links is left out.

**The page reads the same to assistive technology at every width (2026-11-24).** The header
line of a ledger is hidden from a screen reader, so each cell with a value starts with its
column's name in a visually hidden span, and the name a narrow window shows beside the value is
generated content with empty alternative text, so it is not read a second time. A cell with no
value stays empty. The first cell of a row is the row's own name and carries no label. A need's
row is one disclosure whose name is the need's name and its stage, and the whole row is its
description, so the values in its cells are still read. Every page has one top heading and a
panel's heading is the next level down, which makes it a second-level heading on a page whose
panels sit directly under the title (a vehicle, a service, a shop and the directory) and a
third-level one under a vehicle's or a section's name; the two look the same. Three measures
changed with this. The to-do tick is 24 by 24 CSS pixels, the smallest pointer target WCAG 2.2
allows, and an underlined control is as tall. The focus ring has its own token, `--focus`: the
accent stands 1.2:1 to 1.7:1 against the light theme's grounds, below the 3:1 a focus
indicator needs, so the ring is the ink there (10.7:1 or more) and stays the accent on the dark
theme (8:1 or more). The light theme's label gray is `#46626A`, which stands 4.7:1 against the
tinted ground, where small label text needs 4.5:1.

**A car's pages share a strip and five tabs (2026-12-10).** ADR 0039 sets what the strip and the
tabs hold. The site header's navigation lists Garage, each car and Shops as underlined links,
each at least 24 CSS pixels tall, and wraps onto a second line when they do not fit. Under the
header and its hint, every page of a car shows one panel: the car's name at the panel-heading
size with its description beside it, one line of facts as gray labels with dark values (the VIN
and the plate with the slashed zero, as part numbers have), and under a rule the tabs. A tab is
a link with no underline, 36 CSS pixels tall, and the current one is semibold over a 3-pixel ink
bar, so it is told apart without color. The strip is navigation: it holds no heading, no pill
and no form, its three lines wrap on a narrow window, and paper leaves it out with the site
header. A tab's page heads with the car and the tab in one title. Open work keeps the waiting
columns and the appointments ledger and names its empty lists in one closing panel of labeled
values, headed "Nothing waiting". Coming up keeps the waiting columns and prints the forecast as
labeled values, History heads with labeled values and reuses the waiting columns and the shop
page's appointment ledger, and Costs reuses the waiting columns. The strip and the tabs use
no color, type size or pill kind of their own.

**The Garage page is a card per car (2026-12-10).** ADR 0039 sets what a card holds. A card is
a panel. Its head prints the car's name as a heading that links to the car's Open work tab with
no underline, as a job's name does, then the car's description, and at the end of the line the
mileage its lists are judged at as a gray label. Under a rule, each count is a gray label over
its number at the heading size, and the pair is one link. Only the label is underlined, so the
line does not cross the number's box. A count above zero sits in the square accent box, because
every count on the card is of things waiting on the owner, and a zero is plain. A list's note
that it leaves items out is a gray label under its count. Above 76rem the counts are seven
equal columns, so a count sits in the same column on every card and a car with no wear series
leaves the last column empty; below it they wrap. The open appointments are a ledger with one
new column template (`row--card`: appointment, status, date, shop and needs open) that reuses
the phase pills, and a car with none prints one gray sentence. The milestone and the forecast
total are labeled values whose values are underlined links, the total as a price with "At
least" before a floor. The archived cars are one closing panel of underlined names. Every
link on the page is at least 24 CSS pixels tall and wide, the wordmark in the site header
included. The page holds no forms and adds no color, type size or pill kind.

**The page has no script.** The content security policy in `glovebox-web/src/guard.rs` allows
inline styles and fonts from this server, and nothing else loads.

## Alternatives considered

- **A decorative, luxury-brand look.** It suits a showroom, not a page for working with data.
- **Instrument-face skins over unchanged markup.** They changed the colors without answering what
  is a label, what is a value and what can be acted on, and each need row still stacked several
  text styles in one cell.
- **An HTML `<table>`.** A need opens in place with `<details>`, and a table row cannot be a
  `<summary>`. Shared grid templates align the columns without a table.
- **A font from a CDN, or the system font.** The policy forbids the first, and the second varies by
  machine and may lack the slashed zero and the `×` glyph the rows use.

## Consequences

- A new page reuses the tokens, the five pill kinds and the control styles; it does not add a
  color, a typeface, a fifth size or a boxed outline on something that is not a field.
- A new typed value that shows as a pill must be given a kind in `PillKind`.
- The font files ship inside the binary, so changing the typeface means rebuilding `glovebox-web`.
- A grayscale screenshot must still tell every pill apart by its mark and its word, and that is the
  check for any new pill kind.
