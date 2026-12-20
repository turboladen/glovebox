# ADR-0047: The forecast takes its horizon

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

The cost forecast covered twelve months, fixed by two constants in `budget.rs`. The owner asked
what the work ahead costs if the car is kept one month, four months or a year, and the forecast
could answer only the last of those. It also summed every planned job whatever its revisit date,
so a job dated three years out counted in a year's total.

## Decision

**The horizon is an argument.** `budget::Horizon` holds a whole number of months. Its constructor
refuses zero and anything above 60 with `Invalid` on `horizon_months`, and its default is twelve.
The horizon ends on a calendar day: `Horizon::end` is `today` plus the months, so one month from
2026-12-11 ends on 2027-01-11, and `Horizon::days_from` is the one count of days from `today` to
that end, which the forecast compares every line with. A day equal to the end belongs after the
horizon, and the twelve-month default covers 365 or 366 days. The end clamps to the last day
chrono represents when the sum overflows, which only a date within five years of that day can
reach, so the type needs no panic path. `budget::forecast_from` takes the horizon beside `today`.
A schedule item's first occurrence, its repeats and the items it names as unpriced are all judged
against that day count. `whats_coming` takes an optional `horizon_months`; left out, the reply is
the twelve-month reply plus the new key below.

**The web page keeps twelve months.** The Garage card's forecast total and the Coming up tab's
forecast panel pass the default, and neither offers a control, because the page has no form for a
read. The page builds its month labels from `horizon_months` (`budget::months_label`). The Garage
card prints the total alone, with "At least" before a floor (`BudgetForecast::total_text`), and
links to the panel. The panel
prints `BudgetForecast::after_horizon_note` under the unpriced row, and the tool reply lists each
job in `planned_after_horizon`, so those two name every job the total leaves out. The total is not
a floor because of it. A forecast whose only content is a job after the horizon is not empty: the
panel shows with a total of zero and the note, and the card shows that total too, because the
card follows the panel's rule.

**Work planned after the horizon is listed apart.** A planned job's day is the planned date of the
open appointment it is on, when that appointment has one. Otherwise it is the job's
`revisit_by_date`, unless the job's `revisit_by_miles` is reached inside the horizon, either
already or before the end day at the reminders' mileage rate, which counts the job inside because
`work_item::revisit_status` reads a job overdue when either its date or its mileage has passed. A
job with no revisit date has no day and counts inside, whatever its mileage. `budget::job_day` is
the one function. A job whose day falls on or after the end of the horizon is left out of
`planned_work_cents`, the total and the unpriced list, and is listed under `planned_after_horizon`
with its id, title, day (always a stored date) and estimate when it has one, and its
`appointment_id` when the day came from the appointment. The key is always present, an empty list
when no job falls after the horizon. A job whose day is in the past counts.

A job after the horizon still stands in for the first occurrence of its schedule item. The
suppression exists so a dollar is counted once, and the job's dollar is in
`planned_after_horizon`, so the item's first occurrence is in no line and its later cycles project
as they do for a job inside.

## Alternatives

- **A default horizon of the car's planned sale day.** The vehicle stores no such day. It would
  be a separate feature, and the argument leaves room for it.
- **Keep every planned job in the sum.** A one-month answer would then include work the owner
  has dated a year away, which is the figure the owner was trying to avoid.

## Consequences

- A conversation about costs ahead reads the `whats_coming` guide, which says to pass
  `horizon_months` and to name the jobs in `planned_after_horizon` as work not in the total.
- A longer horizon repeats a schedule item at its interval more times, so a 60-month answer is a
  projection from today's intervals and mileage rate.
