# ADR-0054: The web page wears a navy header and two typefaces

- **Status:** Accepted
- **Date:** 2026-12-18

## Context

ADR 0008 set the page's look: one typeface, a muted teal ground, tinted pills and a header that
shared the ground with the content. Every rule in it gave each thing on the page the same weight,
and the owner found the result bland and hard to scan. The site's links, the car a page belongs to
and the records on the page all sat on one surface, a pill's tint colored a normal fact as loudly
as one that needed action, and a part number, a price and a sentence were set alike.

The owner chose the colors of the Gulf racing livery (navy, powder blue and orange) from three
mocked palettes, and asked for a page that reads as a working tool: professional and practical
first, with data that flows in a logical order.

## Decision

This ADR replaces ADR 0008's rules for the typeface, the colors, a pill's tint and the header.
Every other rule of ADR 0008 stands: rows are CSS grids that share a column template, gray text is
a label and dark text is a value, only a form field has a boxed outline, each style of control has
one role, every date is `YYYY-MM-DD`, and the page has no script.

**The header is a navy bar, and the content sits on powder blue.** The site's links sit on one
navy line. A page of a car adds a second navy line with the car's name, its facts and its tabs. An
orange stripe closes whichever line is last. A panel is white with a one-pixel rule around it and
square corners. The site's hint about what the page is for is the last line of the page, so the
header and the car's line stay together.

**Orange marks only what waits on the owner.** A count above zero, the mark of a to-do pill and
the environment's name are orange. Text on orange is the navy ink, which stands 5:1 against it;
white on the same orange stands near 3:1 and is not used. No other state is orange.

**A pill is a mark and a word in an outlined capsule.** The capsule is the one rounded shape on
the page, so it says that the word is one of a known set of values. Its fill is the same pale
blue for every kind, and it carries no state. The five kinds of `PillKind` keep the marks ADR 0008
gave them (a circle, a box, a chevron, a check and a cross), so no two states differ by color
alone, which the owner's color vision needs. A to-do pill has an orange outline and an orange
box, and a problem's pill has a red outline and a red, semibold word.

**The site has an icon, and a section's heading may carry one.** The icon is a glovebox door: a
rounded rectangle with a latch. It sits before the wordmark in orange and is the browser tab's
icon, served from `/assets/favicon.svg`, for which the content security policy allows
`img-src 'self'`. The headings of the Garage page's tables and of an appointment's three sections
each open with a small line drawing in the label gray. Every icon is inline SVG hidden from a
screen reader, because the word beside it names the thing.

**Two typefaces, each for one shape of content.** Barlow, in regular and semibold, sets names,
labels, headings and sentences. JetBrains Mono, in the same two weights, sets a need's row in a
job's ledger, a part number anywhere, and the date in the header, because an itemized row is
compared down its columns and a fixed width keeps those columns even. A sentence inside a need's
row (the memo line and a status line) stays in Barlow. Both are compiled into the binary and
served from `/assets/`, under the SIL Open Font License; the license files sit beside the fonts.

**Both themes use the same roles.** The dark theme keeps the header darker than the ground and the
panels lighter than it, with a lighter orange. The focus ring is the ink on the light theme and
orange on the dark one, and orange on the navy header in both.

## Alternatives considered

- **A black, white and red look after a sports-car maker's site.** Mocked twice. It suits a page
  that shows one thing off, and it made a page of records feel like an advertisement.
- **A shop work order in blue form ink on canary paper.** The novelty wore off in one viewing, and
  the colors tired the eye.
- **The mono for every page.** Mocked. It suits an itemized ledger and made the Garage page, which
  is names and sentences, harder to read.
- **A pill with no outline.** Built first. The owner asked for a shape that marks a value as one
  of a finite set.
- **White text on orange.** It is the mockups' look, and its contrast is too low for a count the
  owner must not miss.
- **A racing-green or a dark timing-screen palette.** Both were mocked beside the Gulf colors, and
  the owner chose Gulf.

## Consequences

- IBM Plex Sans and its license leave the binary, and four font files and two licenses join it.
  One route, `/assets/{name}`, serves every bundled file.
- A pill no longer carries state in its fill, so a row of pills is quieter, and the orange count
  is the one loud thing in a panel.
- The policy gains `img-src 'self'`, which lets a page load an image this server serves and no
  other.
- The tokens `--ok-bg`, `--wait-bg`, `--bad-bg` and `--plain-bg` are gone, and `--chrome`,
  `--on-chrome`, `--chrome-dim` and `--chrome-rule` color the header.
