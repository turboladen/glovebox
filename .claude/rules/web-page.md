---
paths:
  - "glovebox-web/**"
---

# Web page (`glovebox-web/`)

A page is a view of the shared library, and a future page follows the same rules:

- **No queries.** The crate holds `glovebox_shared::db::DatabaseConnection` and calls shared
  services. It never names SeaORM, and the layering gate fails if a manifest, source or test file
  does. The one piece of page state outside the database is `AppState::deleted_todo`, the undo
  slot for the last to-do deleted on the page. It holds only a row this server deleted, and it
  does not make the page a store of records, so a future page keeps its records in the database.
  Its accepted limits: one slot serves every vehicle and tab, a double-clicked Delete or Undo can
  answer with an error page although the action worked, and a failed undo keeps its row without
  showing the banner again.
- **No script.** Every action is an HTML form post followed by a redirect back to the page, and a
  failed write renders the page again with the domain error beside the row. That page is served
  at the form's address, so every link on a page names the page's own path. The content security
  policy allows no scripts and no external resources (the page's font files and its icon are all it
  loads, from this server), so a script would not run.
- **Every count and sentence about the records comes from a tested shared function** (stage,
  step sentences, open counts, option notes, warnings, errors). `src/view.rs` picks labels and
  nouns for those values, such as "× 2" or "Price for 2", and decides which forms a row shows;
  templates print what `view.rs` built.
- **Local only.** The server binds `127.0.0.1` on `GLOVEBOX_WEB_PORT` (4827 for `live`, 4828
  otherwise) and refuses a request whose Host or Origin is not local. Every page shows the
  environment's name in the header, `live` included, and the database file's name when
  `GLOVEBOX_DB_PATH` chose the file. An option's link is shown only for an `http` or `https`
  address.
- **Tests** drive the router in process over an in-memory database with a fixed clock
  (`AppState::today`, `common::today()` = 2026-11-13); date fixtures by `common::today()`, not
  `services::today()`. Askama escapes only `{{ }}` values, so assert literal template text as
  written (`I'm`) and rendered values escaped (`&#39;bogus&#39;`). Askama writes `<` and `>` as
  `&#60;` and `&#62;`. CSS changes case only on screen (the `cap` class), so assert the text as
  the template or `view.rs` writes it.
  Need-row and linked-part tests live in `tests/actions.rs`; its `need_summary` helper reads only
  the row's `<summary>`, so markup a test checks there must sit inside it.
  A page test reads a heading with `h2_text`, a list's rows with `section_rows` and a forecast
  row with `figure_row` or `figure_note` (`tests/pages.rs`), and does not paste the markup.
  A template that matches on a view enum needs the enum imported in `src/pages.rs`, where the
  template is derived.
- **The pages are organized by car** (`docs/adr/0039-the-web-page-is-organized-by-car.md`). The
  site header links Garage, each car that is not archived (`vehicle::list`, read once per page
  by `pages::Chrome`) and Shops. Every page under `/vehicles/{vid}/` shows the car's strip under
  the header (`view::CarStrip` from `vehicle_detail::head`): the name, the year, make, model and
  trim, and the VIN, plate, last logged odometer reading with its day and the estimate for
  today, each only when the car has it, then the car's five tabs. Only a tab's own page marks
  one with `aria-current="page"`, the name in the strip is no heading, and a page that prints
  leaves the strip off with the header. A tab's `<h1>` and title name the car and the tab
  (`Demo GTI: Open work`): the strip builds the heading for the tab it marks
  (`CarStrip::heading`), so a tab's template prints `chrome.heading()` and its handler names
  the tab once. Every other page of a car puts the car's name first in its title in the same
  form (`Demo GTI: Brakes - Glovebox`, `Demo GTI: Work sheet - Glovebox`). Outside the site
  header a page of one car links and posts to no other car's page; `tests/accessibility.rs`
  follows every link of the two-car demo to check it, checks that each page under a vehicle
  carries one strip that marks at most one tab and a title that opens with the car's name, and
  checks that no page of the first car prints `seed::SECOND_CAR_WORD`. An archived
  car's strip links only History, Parts and Costs (`view::Tab::shown_for`), and
  `pages::car_chrome` answers a tab the strip does not list with a redirect to the History tab,
  so its Open work and Coming up addresses lead there.
- **The Garage page is four tables** (`/` from `checklist::home`, one `view::CarCard` per car
  that is not archived; `docs/adr/0056-the-garage-page-is-one-table-per-kind-of-thing.md`). Each
  table holds one kind of thing over every car, in the cars' order, and a row names its car and
  carries `data-car`. Cars: the name, linked to its Open work tab, its description, the mileage
  its lists are judged at, and the milestone and the forecast total, each linked to its Coming
  up panel and shown under the rule that shows that panel. Appointments: the open appointments
  (`row--card`: purpose, car, phase, date, shop, needs open; one gray sentence for a car with
  none). Maintenance due: the rows of the car's `#maintenance` list (`CarCard::due`, built by
  `WaitingRows`), each linked to it, with the list's `waiting::booked_note` as a row. Not on an
  appointment: a count per car for jobs not scheduled, open recalls, open incidents, to-dos on
  no appointment and the wear series that are overdue or due soon (`wear::due_count`, linked to
  `coming-up#wear` and left out for a car with no series), each a link to the list it counts,
  boxed in orange above zero, with a list's note under its count. The page holds no forms.
  Archived cars (`vehicle::list_archived`) are listed by name under "Archived", each linked to
  its History tab, and a garage with no vehicle gets a sentence.
- **Open work leads with what is waiting** (`/vehicles/{vid}` from `checklist::open_work`). It
  lists the maintenance that is overdue or due soon, every planned job on no appointment, the
  open recalls and the open incidents (`waiting::waiting`), then the open appointments and the
  to-dos on no appointment. Those four lists hold no forms. An item a planned job covers links
  to the job, and an item whose job is on an appointment is left out. Each list carries its
  `id` (`maintenance`, `jobs`, `recalls`, `incidents`, `appointments`, `todos`), on its section
  or, for a list with no row, on its row of the closing table: `view::empty_lists` names the
  empty lists there, a sentence each, with the note of a list whose items are all on an
  appointment. The to-do list always shows, because it holds the add form.
  `docs/adr/0002-home-page-shows-waiting-work.md` records what the lists hold.
- **Coming up is read-only** (`/vehicles/{vid}/coming-up` from `checklist::coming_up`). The next
  milestone's panel lists the items due by it and the factory items done recently, and a car
  with none shows no panel. A wear panel prints one row per series of `wear::outlook` (status,
  latest reading, limit, how far, due day, and the `note` when the series is not judged,
  `WearOutlook::is_judged`), and a car whose outlook has no series shows none. The last panel
  prints the 12-month forecast (`budget::BudgetForecast`, whose `total_text` writes a floor while `unestimated_note` names
  unpriced items, with a `Dated later` row from `after_horizon_note`), and a car with nothing to
  forecast (`is_empty`: no cost, nothing unpriced and no job after the horizon) shows none. A car with none of the three
  gets a sentence. Each section carries its `id` (`milestone`, `wear`, `forecast`), which the
  Garage page links to. `checklist::home` reads a vehicle's reminders and planned jobs once and
  judges the waiting lists, the milestone and the forecast from them (`waiting::from_parts`,
  `milestone::from_reminders`, `budget::forecast_from`), and its entry for a vehicle holds an
  `OpenWork` and a `ComingUp`, what the two tabs read; the wear outlook reads the readings and
  takes only the estimated mileage and the daily rate from the reminders.
- **The work sheet** (`/vehicles/{vid}/appointments/{id}/print`, `work_sheet::for_appointment`)
  opens with the car: its name, the shop and the date, then the year, make, model and trim on
  one line, and the VIN, plate and odometer for each one the vehicle has. The odometer is the
  newest logged reading with its day (`reminders::last_reading`), never the estimate. A job
  prints the title and description of each incident it addresses as a reported symptom, but only
  while the incident is unresolved and its category is not `note`.
  The sheet lists each planned job with the owner's parts (received or ordered, with the name, manufacturer
  and part number the linked part records, never a researched option's, and a kit's contents
  beneath it, each with a tick box) and the shop's parts by the need's name. A job's notes print
  under its title and a linked part's notes under its line.
  Undecided and to-order needs are left off and shown in an on-screen "Before you print" box,
  whose "Ask the shop" posts the existing supplier form without an approach, which leaves the
  stored approach alone. A link or control meant only for the screen goes in the sheet's
  `noprint` strip, so the printed sheet stays unchanged.
  `docs/adr/0009-the-work-sheet-prints-plain.md` records why.
- **The shop pages are read-only** (`/shops` from `shop::list`, `/shops/{id}` from
  `shop::history`). The directory changes only through Claude Desktop, and every shop name a page
  prints links to the shop's page. A shop's head prints "Before it" with its predecessor and
  "After it" with its successors, each linked, and prints neither for a shop with no link.
- **A service's page is read-only** (`/vehicles/{vid}/services/{id}` from `service_detail::get`,
  which wraps the read `get_service` returns). It heads with the date, shop, odometer, invoice
  reference and totals, then lists the lines, the jobs completed, the quotes, the parts installed
  (a kit's items beneath), the schedule items, the recalls, the incidents and the wear readings
  it took, and leaves out a
  section that is empty. Its lists reuse the waiting columns (`row--wait`). A shop
  page's service row links to it, as does the page of a job it completed
  (`JobView::completed_by`), and a service is corrected only through Claude Desktop.
- **History is read-only** (`/vehicles/{vid}/history` from `vehicle_detail::history`). Its head
  prints the purchase and the color, says so when the car is archived and shows its sale, and
  links the printable history and the printable disclosures. A Warranties section lists each warranty in `warranty::list_on`
  order (what it covers, the bounds, the `warranty::text` reading, who grants it, and the
  conditions beneath), on an archived car's page too. It then lists the latest 20 records
  (`activity::recent`), each service linking to its page; an odometer reading's row prints its
  notes (`ActivityItem::reading_notes`, which is not serialized) or a gray "No note". Then it lists every appointment whatever its status (`appointment::history`: undated ones that still take work first, whether or not their jobs are done, then newest first by `AppointmentSummary::history_day`, which for a put-away one is the earlier of its planned date and the day it was put away, and its Date cell prints `history_when`, such as `Cancelled 2026-11-05` when the put-away day is the one used) in the shop page's appointment ledger (`row--appts`) with the shop in place of the vehicle, so a closed or cancelled appointment is reachable from here. Then come the passed milestones, every wear reading, newest day first and a day's readings in the order recorded, and the "Schedule changes" of its own schedule items (`schedule::interval_changes_for_vehicle`, each interval written by `schedule::interval_label`), newest first. A section with nothing in it is left
  out. A car's name on a service, job, appointment, milestone or shop page links to its Open
  work tab (`view::VehicleLink`).
- **Costs is read-only** (`/vehicles/{vid}/costs` from `costs::summary`). It prints the cost
  summary's figures (`view::cost_rows`), with `CostSummary::records_cover` beside the figure per
  1,000 miles, a sentence under them while a service someone else performed has no total
  (`CostSummary::without_total_note`), and a car with no service and no part gets a sentence.
- **A passed milestone's page is read-only** (`/vehicles/{vid}/milestones/{mark}` from
  `milestone::retrospect`). It heads with the vehicle, the mark, when the car passed it and the
  results counted on one line, then lists the factory items and the other items whose current
  mileage interval divides the mark, each `done` (linking to the service nearest the mark in the
  item's window), `not_done` (the recorded readings reach both edges of the window) or
  `no_record`, and the head says where the records start or end when that explains a
  `no_record` row. A mark off the 10,000-mile grid or not reached yet is the not-found page, and
  `list_passed_milestones` refuses it as `Invalid`. The
  History tab links the passed marks newest first (`milestone::passed_marks`), from the
  first multiple of 10,000 at or above the start of the records minus 10,000 up to the first
  multiple at or above the highest recorded reading when the car has reached it, else the last
  one it has reached. The records include the purchase reading when it has a date, and leave out
  a point dated after today. The Coming up panel's head links to the page only while the
  milestone is `passed`. The slot, window and tie rules are in
  `docs/adr/0029-a-milestone-service-is-derived.md`.
- **A vehicle's service history prints plain** (`/vehicles/{vid}/history/print` from
  `history::for_vehicle`, linked from the History tab). It lists every service oldest first (date, description, odometer, shop
  or "Self-performed", total, and each line's description and kind), then the parts whose status
  is `installed`. Its head names the car, the VIN, the day it was printed (the page's clock) and
  the span of the services. It reuses the work sheet's `ws` classes and print rules; the links
  out sit in the site header and the car's strip, which paper leaves out, and a link inside the
  history prints as plain text.
  `docs/adr/0025-a-vehicle-has-a-printable-history.md` records what it includes and why.
- **A vehicle's disclosures print plain** (`/vehicles/{vid}/disclosures/print` from
  `disclosures::for_vehicle`, linked from the History tab beside the printable history, an
  archived car's included). It lists every incident of the category `accident` (resolved ones
  too, with the repair's date and shop when a service resolved it), every other unresolved
  incident that is not a note, and every recall that reads `open` or `planned`, each oldest
  first, and prints a sentence for a list with nothing in it. The read's types hold only the
  fields the page prints (date, title, description, whether it is resolved, the repair's date and
  shop, a recall's campaign number and line note), so an incident's notes, fault, OBD codes,
  other party, insurer, claim number and costs cannot reach the template. It reuses the work
  sheet's `ws` classes and print rules. The printable history lists services and installed parts
  and no incident or recall (`docs/adr/0051-a-car-has-a-printable-disclosures-page.md`).
- **A vehicle's parts page is read-only** (the Parts tab, `/vehicles/{vid}/parts` from
  `parts_history::for_vehicle`). It groups every part
  by status in the order purchased, installed, replaced and returned, newest first by the day
  that status records (else the install day, else the purchase day), and leaves out an empty
  group. A part installed at a service with no install day of its own takes that service's date
  (`HistoryPart::installed_on`, one batched query). A row prints the name, `part::label`, the
  seller, the cost, the days the part records (the install entry links to its service, and reads
  `at a service` only when the service's date cannot be read), the `warranty::text` reading on a
  purchased or installed part only, and beneath it the return reason, the job it was bought for
  (unlinked on a returned part, since the job page lists only the parts its needs hold), how the install is known (`HowKnown::text`, one sentence, only for a part with a basis), a kit's items and its notes. Its head counts the parts and sums the ones bought outside an invoice
  by `costs::is_spend_beyond_invoices`, the rule the cost summary counts them by. Its rows use the one parts grid (`row--parts`), and a vehicle with no part
  gets a sentence. `docs/adr/0033-the-web-page-shows-past-appointments-and-parts.md` records why.
- **An appointment's page reads jobs, then parts by stage, then to-dos**
  (`/vehicles/{vid}/appointments/{id}` from `checklist`, `view::steps`;
  `docs/adr/0055-an-appointments-page-groups-its-parts-by-stage.md`). Jobs is one table, a row per
  job linked to its page with its status, its count of needs and its open needs. Parts holds a
  panel per stage that has a need, in the order a part moves (`view::StagePanel`: To decide, To
  order, Arriving, Ready for the shop, Fitted, from `Checklist::next_steps`, with the done group
  split by each need's stage and its job's status, so a need of a done job whose part is not on
  the car sits in a last panel, On finished jobs), under a Check panel when the checklist has
  warnings. A stage's
  row is `need_row.html` with `NeedCard::staged` filled: it names the job where a job's ledger
  shows the stage (the stage cell stays in the markup for a screen reader), shows its memo only
  while open, opens with the step's sentence, and ends with a link that opens the row at the
  form its next action needs (`view::Go`). The job's own page keeps the ledger by job.
- **A closed or cancelled appointment's page keeps its forms.** No need write looks at the
  appointment, so every need form a stage shows posts and leaves it put away, and un-ticking a
  to-do reopens a hand-closed one by design (`tests/actions.rs` pins both).
- **Marking a need ordered has no undo**, because it creates a purchase record. A to-do tick, a
  received mark (a day, or "In hand, day unknown" from the second button of the same form) and a
  deleted to-do show a banner with an undo form. The undo of a delete puts
  the row back through `todo::restore` and lasts until the next delete or a restart of the server.
  It is one of the two posts that do not return to their page: a to-do whose appointment has
  closed comes back on no appointment, so its undo redirects to the car's Open work tab, which
  lists it, as does the un-tick that takes a to-do off a cancelled appointment. A post whose
  `back` names no path on this site returns there too. A failed write shows its page again only
  when `back` names the Open work tab, an appointment, a job or a work sheet of the post's own
  vehicle (`actions::page_of`); any other, the Garage page included, gets the failure page, as
  does a failed write whose page cannot be built, because its record is gone or the car is
  archived (`pages::respond` holds that rule for every page). The page's
  delete also keeps the row in `deleted_records`, and its undo drops the kept row holding the same to-do
  (`undo::forget_todo`).

- **A page reads the same to a screen reader at every width.** A ledger cell that shows its
  column's name only on a narrow window (`data-l`) starts with the same name in a `.vh` span,
  inside the `if` when the value is optional, so a cell with no value stays empty and the narrow
  layout hides it. A need's `<summary>` is named by its name and stage (`aria-labelledby`) and
  described by the whole row (`aria-describedby` naming itself). A page has one `<h1>`, a
  panel's heading is the next level down, a field sits inside its `<label>`, and a pointer
  target is at least 24 by 24 CSS pixels. `tests/accessibility.rs` follows every link from the
  home page over the demo seed and checks these on each page, so a new template is covered
  once the seed reaches it.

- **Below 76rem a `[data-l]` cell is a subgrid**, so a boxed child (a pill, an `n--todo` count)
  stretches across the value column unless the narrow rule gives it `justify-self: start`.

The look lives in one inline stylesheet in `templates/base.html`, with the two typefaces served by
`src/assets.rs` beside the site's icon (one route, `/assets/{name}`, over the `ASSETS` table).
`docs/adr/0008-the-web-page-reads-as-a-ledger.md` states the layout rules: panels on a tinted
ground, one sticky header line per job, gray labels and dark values, five pill kinds each with a
mark (`view::PillKind`), boxed outlines on form fields only, one role per control style, and
`YYYY-MM-DD` dates. `docs/adr/0054-the-web-page-wears-a-navy-header-and-two-typefaces.md` states
the colors and type: a navy header over a powder blue ground, orange only on what waits on the
owner with navy text on it, a pill as a mark and a word in an outlined capsule, Barlow for names
and sentences, JetBrains Mono for a need's row and a part number, and inline SVG icons from
`templates/icons/` that a screen reader skips.
`docs/adr/0057-every-page-is-headed-tables.md` states how a page is built: a list is a
`section page` with its heading, icon and count on the ground and one table under it (`sheet card`, or a
bare `sheet` where the rows open, as a job's needs and the to-dos do), a group of rows sits under a navy strip (`sheet stage`), a value from a fixed list is a pill,
and a part's row and an invoice's line are set in the mono (`itemized`).

## Checking a page by eye

```bash
# Visual checks: `just seed <name>` then `just web <name>`; Playwright screenshots must go under .playwright-mcp/ (git-ignored), not the scratchpad
# For an agent's check, serve without opening a tab: `GLOVEBOX_ENV=test cargo run --quiet --release -p glovebox-web` in the background,
# and stop it with `kill $(lsof -tiTCP:4828 -sTCP:LISTEN)`
# "Address already in use" from `just web <name>` is an earlier server: `lsof -nP -iTCP:4828 -sTCP:LISTEN` names it
# To preview beside the owner's `just web test`, seed another environment and serve it with `GLOVEBOX_WEB_PORT=4829`
# The templates and the stylesheet are compiled in: rebuild and restart the server to see a change to either
# A size or alignment bug is settled by measuring (`getBoundingClientRect` through `browser_evaluate`) at 1200 and 1500 wide
# The content security policy blocks `fetch` inside `browser_evaluate`: navigate to each page and measure it there
# To see how a page reads with the owner's own records (the demo seed's two cars are made up), copy the newest backup to the scratchpad, serve it with
# `GLOVEBOX_ENV=test GLOVEBOX_DB_PATH=<copy> target/release/glovebox-web`, and delete the copy afterwards
# The column layout starts above 1200 px: screenshot at 1500 wide for it, and at 1200 for the stacked rows
# In a worktree, `just seed <name>` writes that worktree's own data/, and screenshots still land in the main checkout's .playwright-mcp/
```
