# ADR-0039: The web page is organized by car, under a dashboard

- **Status:** Accepted; ADR 0056 replaces the Garage page's card per car with four tables
- **Date:** 2026-12-10

## Context

The home page listed, for every car, nine panels one after another: the four waiting lists, the
milestone, the wear outlook, the forecast with the latest records, the appointments and the
to-dos (ADR-0002). With two cars it was 4,480 px tall at 1500 px wide, the second car started
2,413 px down, an empty panel took 87 px, and the milestone panel repeated the rows of the
maintenance list beside it. The owner found it too much to parse for one car and asked for two
things: to choose a car and then read only that car's information, and a front page that says
what matters across all cars.

The job, appointment, service, parts, milestone and printable history pages already sit under
`/vehicles/{vid}/`. Only the home page mixed cars.

## Decision

**The owner chose the split and the dashboard's form.** The alternatives below were put to the
owner, who picked five short tabs per car and a card of counts and dates per car. The remaining
rules in this section are the implementer's calls.

**Each car has five tabs.** Every page under `/vehicles/{vid}/` shows a strip under the site
header that names the car and links the tabs, with the current one marked `aria-current`:

- **Open work** (`/vehicles/{vid}`): the maintenance that is overdue or due soon, the planned
  jobs on no appointment, the open recalls and the open incidents (the four lists of
  `waiting::waiting`, under the overlap rules of ADR-0002), then the open appointments and the
  to-dos on no appointment. It holds the only forms among the tabs.
- **Coming up** (`/vehicles/{vid}/coming-up`): the milestone service, the brake and tire wear
  outlook and the 12-month forecast.
- **History** (`/vehicles/{vid}/history`): the latest 20 records, every appointment whatever its
  status (ADR-0033), the passed milestones, every wear reading and the schedule changes, with a
  link to the printable history.
- **Parts** (`/vehicles/{vid}/parts`): the parts page of ADR-0033.
- **Costs** (`/vehicles/{vid}/costs`): the cost summary.

**The strip carries the facts a shop asks for.** It prints the car's name, its year, make, model
and trim, the VIN, the plate, the last logged odometer reading with its day and the estimate for
today, each only when the car has it. The purchase, the color, the warranty and the sale head the
History tab. Each tab's `<h1>` and its browser title name the car and the tab
(`GTI: Open work`), and the name in the strip is no heading. Every other page of a car puts
the car's name first in its browser title in the same form (`GTI: Brakes`, `GTI: Work sheet`),
so the browser tabs of two cars read differently. Only a tab's own page marks a current tab: a
job, appointment, service, milestone or printed page shows the strip with none marked. The
strip is left off paper with the site header.

**An archived car has three tabs.** Nothing is judged for a sold car, and a car with open work
cannot be archived, so its strip links only History, Parts and Costs, and the addresses of its
Open work and Coming up tabs redirect to its History tab. That tab's head says the car is archived
and shows its sale. A write that fails is shown on a page of its own, with the refusal's message
and status, whenever the page its form names cannot be built: the Open work tab of an archived car,
or an appointment, a job or a work sheet that is gone by the time the form is posted.

**The home page is a dashboard.** It is headed "Garage" and shows one card per car that is not
archived. A card prints the car's name, linking to its Open work tab, its year, make, model and
trim, the mileage its lists are judged at, and these counts, each linking to the list it counts:
overdue and due-soon maintenance, jobs not scheduled, open recalls, open incidents, open to-dos
on no appointment, and wear series that are overdue or due soon. Then it lists the car's open
appointments (purpose, phase, date, shop and open needs), the milestone the car is due for and
the total of the 12-month forecast. Each count is the length of the list it links to, except
three that count part of one: overdue and due soon split the maintenance list and add up to
its rows, and the wear count is the wear panel's rows that read overdue or due soon. A card
keeps the "plus 2 on an appointment" note of a list that leaves items out, and the maintenance
list's note sits with the due-soon count. A card shows the wear count, the milestone and the
forecast under the rule that shows that panel on the car's Coming up tab, whose three panels
carry the ids `milestone`, `wear` and `forecast`. The dashboard holds no forms. Archived cars are listed by name beneath the
cards, each linking to its History tab, so their pages stay reachable.

**The site header lists the cars.** Its navigation reads Garage, each car that is not archived,
then Shops, so any car is one click from any page.

**An empty list on Open work is a sentence.** The waiting lists and the appointments that have
no row are named together in one closing panel, one sentence each, and a list that leaves items
out keeps its note there. The to-do panel always shows, because it holds the add form. Each
list carries its `id` (`maintenance`, `jobs`, `recalls`, `incidents`, `appointments`, `todos`)
on its panel or on its sentence, so a link to a list lands on it either way.

**A to-do form returns to the car's Open work tab.** A post that names no usable page to return
to answers there too, as do the undo of a tick that took its to-do off a cancelled appointment
and the undo of a delete whose appointment has closed since, because Open work is the page that
lists a to-do on no appointment.

**The printable history is at `/vehicles/{vid}/history/print`,** as an appointment's work sheet
is at `…/appointments/{id}/print`. Its content and print rules are those of ADR-0025.

**A page of one car links to no other car's records.** Outside the site header, a page under
`/vehicles/{a}/` holds no link to a path under `/vehicles/{b}/`. A test follows every link of
the two-car demo and fails on such a link. A shop's page belongs to no car: it lists the work of
every car, and each car's name on it links to that car's Open work tab.

## Alternatives considered

- **A summary page per car that links to a full page per section.** The car's first page would
  read like a small dashboard, but every full list would sit one more click away, and the
  summary would repeat the dashboard's card.
- **One page per car with jump links.** It needs the fewest pages, but the page of a car with a
  full history would be longer than the home page this decision replaces.
- **Counts plus the most urgent rows on each card.** The owner would see what is overdue without
  a click, but the dashboard would grow with each car and repeat rows the car's tab lists.
- **One table with a row per car.** It is the most compact form and has no room for an
  appointment's purpose, the milestone or the forecast.
- **A jump strip on the long home page.** It shortens nothing and still mixes the cars.

## Consequences

- The home page reads `checklist::home` for the cards, and each tab reads only what it prints:
  `checklist::open_work`, `checklist::coming_up`, `vehicle_detail::history`,
  `parts_history::for_vehicle` and `costs::summary`. The reminders are still read once per page
  that judges from them.
- Every page lists the cars in its header, which costs one query per page. Every page of a car
  also reads `vehicle_detail::head` for the strip, which estimates today's mileage from the
  odometer log, as the reminders do on the two tabs that read them.
- A failed write is shown again on the page its form names only when that page holds forms: Open
  work, an appointment, a job or a work sheet. The Garage page holds none, so a post that names
  it and fails is shown on a page of its own, as is one whose page cannot be built.
- The three latest records the home page printed per car are not on the dashboard. The History
  tab lists the latest 20.
- The milestone and the maintenance list sit on different tabs, so an item due by the mark is
  printed once per page.
- ADR-0002 still decides what the waiting lists hold and how they overlap, ADR-0025 what the
  printable history includes, and ADR-0033 what the appointment and parts lists show. This ADR
  decides where each is shown.
- The demo seed makes two cars, so the accessibility checks and the cross-car link test cover
  every tab of both.
