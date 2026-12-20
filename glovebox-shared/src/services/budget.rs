//! Spend forecast over a horizon of months (twelve by default): schedule intervals × the vehicle's actual
//! mileage rate × each item's `est_cost_cents`, plus the planned-work
//! backlog. Money is integer cents throughout; only the day arithmetic
//! touches floats (the mileage rate).
//!
//! Baselines, due dates, and the mileage rate all come from
//! [`calculate_reminders`](crate::services::reminders::calculate_reminders):
//! the rate machinery lives in `reminders::estimate_mileage`, which the
//! reminders response surfaces as `avg_daily_miles`.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::{
    error::{DomainError, DomainResult},
    money::format_cents,
    services::{
        appointment::AppointmentSummary, reminders::RemindersResponse, work_item::PlannedItem,
    },
};

/// The longest forecast horizon, in months.
pub const MAX_HORIZON_MONTHS: u32 = 60;

/// How far ahead a forecast looks: a whole number of months from 1 to
/// [`MAX_HORIZON_MONTHS`]. The default is twelve months.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Horizon(u32);

impl Horizon {
    /// A horizon of `months` months.
    ///
    /// Returns `Invalid` on `horizon_months` for zero and for anything above
    /// [`MAX_HORIZON_MONTHS`].
    pub fn new(months: u32) -> DomainResult<Self> {
        if (1..=MAX_HORIZON_MONTHS).contains(&months) {
            Ok(Self(months))
        } else {
            Err(DomainError::invalid(
                "horizon_months",
                format!("must be from 1 to {MAX_HORIZON_MONTHS} months"),
            ))
        }
    }

    /// The horizon of `months`, or the default when it is `None`.
    pub fn or_default(months: Option<u32>) -> DomainResult<Self> {
        months.map_or_else(|| Ok(Self::default()), Self::new)
    }

    /// The number of months.
    #[must_use]
    pub fn months(self) -> u32 {
        self.0
    }

    /// The first day after the horizon that starts on `today`: `today` plus
    /// the months, so one month from 2026-12-11 ends on 2027-01-11. A day
    /// equal to the end belongs after the horizon.
    #[must_use]
    pub fn end(self, today: chrono::NaiveDate) -> chrono::NaiveDate {
        // The longest horizon is 60 months, so the sum fails only within five
        // years of the last day chrono represents, and the end is clamped to
        // that day there.
        today
            .checked_add_months(chrono::Months::new(self.0))
            .unwrap_or(chrono::NaiveDate::MAX)
    }

    /// The number of days from `today` to [`end`](Self::end): the forecast
    /// covers day offsets `0..days_from(today)`. The default twelve months
    /// is 365 or 366 days.
    #[must_use]
    pub fn days_from(self, today: chrono::NaiveDate) -> i64 {
        (self.end(today) - today).num_days()
    }
}

/// Prints a number of months the way a sentence reads it: `1 month` or
/// `12 months`.
#[must_use]
pub fn months_label(months: u32) -> String {
    if months == 1 {
        "1 month".to_owned()
    } else {
        format!("{months} months")
    }
}

impl Default for Horizon {
    fn default() -> Self {
        Self(12)
    }
}

/// The two-bucket forecast model. Each dollar appears in exactly one
/// bucket: schedule projections (minus occurrences already on the planned
/// backlog) and the planned-work backlog.
#[derive(Debug, Serialize)]
pub struct BudgetForecast {
    pub horizon_months: u32,
    /// Σ projected schedule-item occurrences within the horizon. A
    /// schedule item that appears (via a work item's `schedule_item_id`) on
    /// the planned backlog skips its FIRST projected occurrence: that spend
    /// is already counted in `planned_work_cents` ("already planned").
    /// Later cycles still project.
    pub projected_maintenance_cents: i64,
    /// Σ planned work items carrying `est_cost_cents`: the backlog the user
    /// intends to do.
    pub planned_work_cents: i64,
    /// `projected_maintenance_cents + planned_work_cents`.
    pub total_cents: i64,
    pub lines: Vec<ForecastLine>,
    /// Schedule items the forecast expects to come due in the window that
    /// have no `est_cost_cents`. Their cost is missing from every figure
    /// above, so `total_cents` is a floor while this list is not empty.
    pub unestimated_items: Vec<UnestimatedItem>,
    /// The length of `unestimated_items`.
    pub unestimated_item_count: usize,
    /// Planned work items with no `est_cost_cents`, also missing from
    /// `total_cents`.
    pub unestimated_planned_work: Vec<UnestimatedWork>,
    /// The length of `unestimated_planned_work`.
    pub unestimated_planned_work_count: usize,
    /// Planned jobs whose day falls on or after the end of the horizon,
    /// soonest first. A job's day is the planned date of the open appointment
    /// it is on, else its revisit date, unless its revisit mileage is reached
    /// inside the horizon, which counts it inside. Their estimates are in no
    /// figure above. A job with no day is never listed here: it counts inside
    /// the horizon.
    pub planned_after_horizon: Vec<PlannedAfterHorizon>,
}

impl BudgetForecast {
    /// True when the forecast has nothing to say: no cost in either bucket,
    /// nothing left unpriced and no job dated after the horizon.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.total_cents == 0
            && self.unestimated_count() == 0
            && self.planned_after_horizon.is_empty()
    }

    /// Counts the schedule items and planned jobs whose cost is missing from
    /// `total_cents`. The total is a floor while this is above zero.
    #[must_use]
    pub fn unestimated_count(&self) -> usize {
        self.unestimated_item_count + self.unestimated_planned_work_count
    }

    /// The total in dollars, written as a floor (`At least $650.00`) while an
    /// item's cost is missing from it.
    #[must_use]
    pub fn total_text(&self) -> String {
        let total = format_cents(self.total_cents);
        if self.unestimated_count() == 0 {
            total
        } else {
            format!("At least {total}")
        }
    }

    /// Says how many items the total leaves out, such as
    /// `3 items have no estimate`, or `None` when every item is priced.
    #[must_use]
    pub fn unestimated_note(&self) -> Option<String> {
        match self.unestimated_count() {
            0 => None,
            1 => Some("1 item has no estimate".to_owned()),
            n => Some(format!("{n} items have no estimate")),
        }
    }

    /// Says how many planned jobs the total leaves out because they are dated
    /// after the horizon, such as `2 planned jobs are dated after these 12
    /// months`, or `None` when there are none.
    #[must_use]
    pub fn after_horizon_note(&self) -> Option<String> {
        let period = months_label(self.horizon_months);
        match self.planned_after_horizon.len() {
            0 => None,
            1 => Some(format!("1 planned job is dated after the next {period}")),
            n => Some(format!(
                "{n} planned jobs are dated after the next {period}"
            )),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UnestimatedItem {
    pub id: i32,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct UnestimatedWork {
    pub id: i32,
    pub title: String,
}

/// A planned job the forecast leaves out because its day is after the horizon.
#[derive(Debug, Serialize)]
pub struct PlannedAfterHorizon {
    pub id: i32,
    pub title: String,
    /// The planned date of the job's appointment, else its revisit date.
    pub day: chrono::NaiveDate,
    /// The appointment the day came from; absent when the day is the job's
    /// revisit date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appointment_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub est_cost_cents: Option<i32>,
}

/// One projected occurrence of a schedule item.
#[derive(Debug, Serialize)]
pub struct ForecastLine {
    pub label: String,
    /// Projected date (today for overdue items).
    pub when: chrono::NaiveDate,
    pub est_cents: i64,
}

/// The day of a planned job and the appointment it came from, or none when the
/// job counts inside the horizon. `booked` maps an open appointment's id to its
/// planned date, and `reached_inside` says whether the car reaches a mileage
/// before the horizon ends.
fn job_day(
    job: &PlannedItem,
    booked: &HashMap<i32, chrono::NaiveDate>,
    reached_inside: impl Fn(i32) -> bool,
) -> Option<(chrono::NaiveDate, Option<i32>)> {
    // The date of the appointment the job is on wins over everything the job
    // itself says.
    if let Some(on_appointment) = job
        .item
        .appointment_id
        .and_then(|id| booked.get(&id).map(|day| (*day, Some(id))))
    {
        return Some(on_appointment);
    }
    // Otherwise the day is the revisit date, which a revisit mileage the car
    // reaches inside the horizon overrides, because a job reads overdue when
    // either its date or its mileage has passed. A job with no revisit date
    // has no day, whatever its mileage.
    let date = job.item.revisit_by_date?;
    if job.item.revisit_by_miles.is_some_and(reached_inside) {
        return None;
    }
    Some((date, None))
}

/// Splits `backlog` into the jobs inside the horizon and, soonest first, the
/// jobs whose [`job_day`] is on or after its end. `appointments` are the
/// vehicle's open ones.
fn split_backlog<'a>(
    backlog: &'a [PlannedItem],
    appointments: &[AppointmentSummary],
    rems: &RemindersResponse,
    today: chrono::NaiveDate,
    horizon: Horizon,
) -> (Vec<&'a PlannedItem>, Vec<PlannedAfterHorizon>) {
    let booked: HashMap<i32, chrono::NaiveDate> = appointments
        .iter()
        .filter_map(|a| Some((a.appointment.id, a.appointment.planned_date?)))
        .collect();
    let horizon_days = horizon.days_from(today);
    let reached_inside = |miles: i32| {
        miles <= rems.estimated_mileage
            || super::reminders::days_to_drive(miles - rems.estimated_mileage, rems.avg_daily_miles)
                .is_some_and(|days| days < horizon_days)
    };
    let mut inside = Vec::new();
    let mut after = Vec::new();
    for p in backlog {
        match job_day(p, &booked, reached_inside) {
            Some((day, appointment_id)) if (day - today).num_days() >= horizon_days => {
                after.push(PlannedAfterHorizon {
                    id: p.item.id,
                    title: p.item.title.clone(),
                    day,
                    appointment_id,
                    est_cost_cents: p.item.est_cost_cents,
                });
            }
            _ => inside.push(p),
        }
    }
    after.sort_by_key(|work| (work.day, work.id));
    (inside, after)
}

/// The summed estimates of the planned backlog, and the items with none.
fn planned_work_cost(backlog: &[&PlannedItem]) -> (i64, Vec<UnestimatedWork>) {
    let cents = backlog
        .iter()
        .filter_map(|p| p.item.est_cost_cents)
        .map(i64::from)
        .sum();
    // The backlog arrives most urgent revisit first, and this list is in the
    // order the jobs were planned.
    let mut unestimated: Vec<UnestimatedWork> = backlog
        .iter()
        .filter(|p| p.item.est_cost_cents.is_none())
        .map(|p| UnestimatedWork {
            id: p.item.id,
            title: p.item.title.clone(),
        })
        .collect();
    unestimated.sort_by_key(|work| work.id);
    (cents, unestimated)
}

/// Projects the vehicle's maintenance spend over `horizon` from `today`, from reminders
/// the caller has already computed with
/// [`calculate_reminders`](crate::services::reminders::calculate_reminders)
/// and from `backlog`, the vehicle's planned jobs as
/// [`planned_work`](crate::services::upcoming::planned_work) lists them, where
/// each job's schedule item is the one the vehicle tracks.
///
/// For each enabled resolved schedule item carrying `est_cost_cents`:
/// occurrences repeat at the item's interval — `interval_months`, and/or
/// `interval_miles` divided by the vehicle's actual mileage rate (whichever
/// cycle is shorter). Overdue items count as one occurrence now. Items with
/// no projectable due date (e.g. mileage-only interval on a vehicle with no
/// mileage history) are skipped unless overdue.
///
/// `appointments` are the vehicle's open ones. A planned job whose day is on
/// or after the end of the horizon is listed in `planned_after_horizon` and
/// counts in no total. Its day is the planned date of its appointment, else
/// its revisit date, and a job whose revisit mileage the car reaches inside
/// the horizon counts inside. A job with no day counts.
pub(crate) fn forecast_from(
    rems: &RemindersResponse,
    backlog: &[PlannedItem],
    appointments: &[AppointmentSummary],
    today: chrono::NaiveDate,
    horizon: Horizon,
) -> BudgetForecast {
    let horizon_days = horizon.days_from(today);
    // The planned backlog: its schedule links suppress first occurrences
    // ("already planned"), and its estimates inside the horizon are the
    // second bucket. A job after the horizon still stands in for its item,
    // since the dollar is in `planned_after_horizon`.
    let planned_schedule_items: HashSet<i32> = backlog
        .iter()
        .filter_map(|p| p.item.schedule_item_id)
        .collect();
    let (backlog, planned_after_horizon) =
        split_backlog(backlog, appointments, rems, today, horizon);

    let avg_daily = rems.avg_daily_miles;
    let miles_to_days = |miles: i32| super::reminders::days_to_drive(miles, avg_daily);

    let mut lines: Vec<ForecastLine> = Vec::new();
    let mut unestimated_items: Vec<UnestimatedItem> = Vec::new();
    for r in &rems.reminders {
        let item = &r.item;

        // Days until the first occurrence; an item at or past its due point
        // counts as one now, whatever the mileage rate.
        let at_due_point =
            r.miles_remaining.is_some_and(|m| m <= 0) || r.days_remaining.is_some_and(|d| d <= 0);
        let first_due: Option<i64> = if at_due_point {
            Some(0)
        } else {
            [r.days_remaining, r.miles_remaining.and_then(miles_to_days)]
                .into_iter()
                .flatten()
                .min()
        };
        let Some(first) = first_due else { continue };
        if first >= horizon_days {
            continue;
        }

        // Repeat cycle in days: the shorter of the time-based and
        // mileage-based intervals. No projectable cycle → one occurrence.
        let cycle_days: Option<i64> = [
            item.interval_months.map(|m| i64::from(m) * 365 / 12),
            item.interval_miles.and_then(miles_to_days),
        ]
        .into_iter()
        .flatten()
        .filter(|d| *d >= 1)
        .min();

        let mut day = Ord::max(first, 0);
        // Already planned: the first occurrence is counted in
        // `planned_work_cents`; only later cycles project here.
        if planned_schedule_items.contains(&item.id) {
            let Some(cycle) = cycle_days else { continue };
            day += cycle;
            if day >= horizon_days {
                continue;
            }
        }
        // An item expected to come due but with no estimate is named instead
        // of priced.
        let Some(cost) = item.est_cost_cents.map(i64::from) else {
            unestimated_items.push(UnestimatedItem {
                id: item.id,
                name: item.name.clone(),
            });
            continue;
        };
        loop {
            lines.push(ForecastLine {
                label: item.name.clone(),
                when: today + chrono::Duration::days(day),
                est_cents: cost,
            });
            let Some(cycle) = cycle_days else { break };
            day += cycle;
            if day >= horizon_days {
                break;
            }
        }
    }
    lines.sort_by(|a, b| a.when.cmp(&b.when).then_with(|| a.label.cmp(&b.label)));
    let projected_maintenance_cents: i64 = lines.iter().map(|l| l.est_cents).sum();

    let (planned_work_cents, unestimated_planned_work) = planned_work_cost(&backlog);

    BudgetForecast {
        horizon_months: horizon.months(),
        projected_maintenance_cents,
        planned_work_cents,
        total_cents: projected_maintenance_cents + planned_work_cents,
        lines,
        unestimated_item_count: unestimated_items.len(),
        unestimated_items,
        unestimated_planned_work_count: unestimated_planned_work.len(),
        unestimated_planned_work,
        planned_after_horizon,
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::*;

    use super::*;
    use crate::{
        entities::{
            maintenance_schedule_item, mileage_log, service_record, service_schedule_link,
            work_item::JobStatus,
        },
        error::{DomainError, DomainResult},
        inputs::{
            appointment::NewAppointment,
            work_item::{NewWorkItem, UpdateWorkItem},
        },
        services::{appointment as appointment_svc, reminders, work_item as work_item_svc},
        test_support::{VehicleFixture, days_ago, test_db},
    };

    async fn forecast(db: &DatabaseConnection, vehicle_id: i32) -> DomainResult<BudgetForecast> {
        forecast_over(db, vehicle_id, 12).await
    }

    async fn seed_item(
        db: &impl ConnectionTrait,
        vehicle_id: i32,
        name: &str,
        interval_miles: Option<i32>,
        interval_months: Option<i32>,
        est_cost_cents: Option<i32>,
    ) -> i32 {
        maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(vehicle_id)),
            name: Set(name.into()),
            interval_miles: Set(interval_miles),
            interval_months: Set(interval_months),
            est_cost_cents: Set(est_cost_cents),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap()
        .id
    }

    #[tokio::test]
    async fn missing_vehicle_is_not_found() {
        let db = test_db().await;
        assert!(matches!(
            forecast(&db, 999).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    // The Coming up page prints these two readings of a forecast.
    #[tokio::test]
    async fn a_forecast_says_how_many_items_it_could_not_price() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date(&days_ago(730))
            .purchase_mileage(0)
            .insert_id(&db)
            .await;
        let nothing = forecast(&db, vid).await.unwrap();
        assert!(nothing.is_empty());
        assert_eq!(nothing.unestimated_note(), None);

        let plan = |title: &str, est_cost_cents| NewWorkItem {
            title: title.into(),
            est_cost_cents,
            ..Default::default()
        };
        work_item_svc::create(&db, vid, plan("Priced", Some(7_500)))
            .await
            .unwrap();
        let priced = forecast(&db, vid).await.unwrap();
        assert!(!priced.is_empty());
        assert_eq!(priced.unestimated_note(), None);
        assert_eq!(priced.total_text(), "$75.00");

        work_item_svc::create(&db, vid, plan("Unpriced", None))
            .await
            .unwrap();
        let one = forecast(&db, vid).await.unwrap();
        assert_eq!(
            one.unestimated_note().as_deref(),
            Some("1 item has no estimate")
        );
        // The unpriced job makes the total a floor.
        assert_eq!(one.total_text(), "At least $75.00");

        // An overdue schedule item with no estimate counts beside the job.
        seed_item(&db, vid, "Timing belt check", None, Some(12), None).await;
        let two = forecast(&db, vid).await.unwrap();
        assert_eq!(two.unestimated_count(), 2);
        assert_eq!(
            two.unestimated_note().as_deref(),
            Some("2 items have no estimate")
        );
        assert_eq!(two.total_cents, 7_500);
    }

    // The planned jobs reach the forecast most urgent first, and the list of
    // unpriced ones stays in the order they were planned.
    #[tokio::test]
    async fn unpriced_planned_work_is_listed_in_id_order() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let first = work_item_svc::create(
            &db,
            vid,
            NewWorkItem {
                title: "No revisit".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let second = work_item_svc::create(
            &db,
            vid,
            NewWorkItem {
                title: "Overdue revisit".into(),
                revisit_by_date: Some(days_ago(10)),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let today = crate::services::today();
        let backlog = crate::services::upcoming::planned_work(&db, vid, today)
            .await
            .unwrap();
        let by_urgency: Vec<i32> = backlog.iter().map(|p| p.item.id).collect();
        assert_eq!(by_urgency, [second.id, first.id]);

        let f = forecast(&db, vid).await.unwrap();

        let listed: Vec<i32> = f.unestimated_planned_work.iter().map(|w| w.id).collect();
        assert_eq!(listed, [first.id, second.id]);
    }

    // A vehicle whose only forecast content is unpriced still has something
    // to show: the count of what the total leaves out.
    #[tokio::test]
    async fn a_forecast_of_only_unpriced_items_is_not_empty() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        work_item_svc::create(
            &db,
            vid,
            NewWorkItem {
                title: "Unpriced".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let f = forecast(&db, vid).await.unwrap();

        assert_eq!(f.total_cents, 0);
        assert!(!f.is_empty());
    }

    #[tokio::test]
    async fn empty_schedule_forecasts_zero() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;

        let f = forecast(&db, vid).await.unwrap();
        assert_eq!(f.horizon_months, 12);
        assert_eq!(f.projected_maintenance_cents, 0);
        assert_eq!(f.planned_work_cents, 0);
        assert_eq!(f.total_cents, 0);
        assert!(f.lines.is_empty());
    }

    // The pinned arithmetic scenario, seeded relative to today:
    // - "Annual inspection" ($100, 12 months, serviced ~6 months ago) occurs once.
    // - "Timing belt check" ($50, 12 months, never serviced) is overdue and
    //   occurs once, because the next one lands past the horizon.
    // - "Oil change" ($20, 5000 miles, 100 mi/day, overdue) cycles every 50
    //   days and occurs 8 times, at days 0, 50, ..., 350.
    // - A planned item with a $75 estimate counts toward `planned_work_cents`;
    //   a dropped item with a $999 estimate does not.
    #[tokio::test]
    async fn pinned_interval_and_rate_scenario() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date(&days_ago(730))
            .purchase_mileage(0)
            .insert_id(&db)
            .await;

        // Pin the mileage rate: 10_000 miles over 100 days, latest today.
        for (age, miles) in [(100, 10_000), (0, 20_000)] {
            mileage_log::ActiveModel {
                vehicle_id: Set(vid),
                mileage: Set(miles),
                recorded_at: Set(days_ago(age).into()),
                ..Default::default()
            }
            .insert(&db)
            .await
            .unwrap();
        }

        let annual = seed_item(&db, vid, "Annual inspection", None, Some(12), Some(10_000)).await;
        seed_item(&db, vid, "Timing belt check", None, Some(12), Some(5_000)).await;
        seed_item(&db, vid, "Oil change", Some(5_000), None, Some(2_000)).await;
        // An item without est_cost contributes nothing.
        seed_item(&db, vid, "Free checkup", None, Some(12), None).await;

        // The annual inspection was serviced ~6 months ago (mileage-less
        // record: no auto-log interference with the pinned rate).
        serviced(&db, vid, annual, 182).await;

        // One planned item ($75) and one dropped item ($999).
        work_item_svc::create(
            &db,
            vid,
            NewWorkItem {
                title: "Wipers".into(),
                est_cost_cents: Some(7_500),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let dead_item = work_item_svc::create(
            &db,
            vid,
            NewWorkItem {
                title: "Never happening".into(),
                est_cost_cents: Some(99_900),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        work_item_svc::update(
            &db,
            vid,
            dead_item.id,
            UpdateWorkItem {
                status: Some(JobStatus::Dropped),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let f = forecast(&db, vid).await.unwrap();

        let count = |label: &str| f.lines.iter().filter(|l| l.label == label).count();
        assert_eq!(count("Annual inspection"), 1, "lines: {:?}", f.lines);
        assert_eq!(count("Timing belt check"), 1, "lines: {:?}", f.lines);
        assert_eq!(count("Oil change"), 8, "lines: {:?}", f.lines);
        assert_eq!(count("Free checkup"), 0, "no est_cost, no forecast");

        // 1×10_000 + 1×5_000 + 8×2_000 = 31_000, all integer cents.
        assert_eq!(f.projected_maintenance_cents, 31_000);
        assert_eq!(f.planned_work_cents, 7_500, "dropped item excluded");
        assert_eq!(f.total_cents, 31_000 + 7_500);

        // Overdue occurrences land today; lines are date-ordered.
        assert_eq!(f.lines[0].when, days_ago(0));
        let whens: Vec<chrono::NaiveDate> = f.lines.iter().map(|l| l.when).collect();
        let mut sorted = whens.clone();
        sorted.sort_unstable();
        assert_eq!(whens, sorted);
    }

    // A schedule-linked work item on the planned backlog skips that
    // schedule item's FIRST projected occurrence, so the spend is not
    // counted in both `planned_work` and `projected_maintenance`. Later
    // cycles still project; an item whose only in-horizon occurrence is the
    // planned one projects nothing.
    #[tokio::test]
    async fn schedule_linked_backlog_item_skips_first_occurrence() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date(&days_ago(730))
            .purchase_mileage(0)
            .insert_id(&db)
            .await;
        // Rate pinned at exactly 100 mi/day (as in the pinned scenario).
        for (age, miles) in [(100, 10_000), (0, 20_000)] {
            mileage_log::ActiveModel {
                vehicle_id: Set(vid),
                mileage: Set(miles),
                recorded_at: Set(days_ago(age).into()),
                ..Default::default()
            }
            .insert(&db)
            .await
            .unwrap();
        }

        // Overdue, cycle 50 days → 8 occurrences when unplanned.
        let oil = seed_item(&db, vid, "Oil change", Some(5_000), None, Some(2_000)).await;
        // Overdue, cycle 12 months → exactly 1 occurrence when unplanned.
        let belt = seed_item(&db, vid, "Timing belt check", None, Some(12), Some(5_000)).await;

        let baseline = forecast(&db, vid).await.unwrap();
        let count =
            |f: &BudgetForecast, label: &str| f.lines.iter().filter(|l| l.label == label).count();
        assert_eq!(count(&baseline, "Oil change"), 8);
        assert_eq!(count(&baseline, "Timing belt check"), 1);
        assert_eq!(baseline.total_cents, 8 * 2_000 + 5_000);

        // Plan both onto the to-do list.
        for (title, sched, est) in [("Oil", oil, 2_200), ("Belt", belt, 5_500)] {
            work_item_svc::create(
                &db,
                vid,
                NewWorkItem {
                    title: title.into(),
                    schedule_item_id: Some(sched),
                    est_cost_cents: Some(est),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }

        let f = forecast(&db, vid).await.unwrap();
        // Oil: first occurrence suppressed, later cycles (days 50..350)
        // still project. Belt: its only in-horizon occurrence is the
        // planned one → nothing projects.
        assert_eq!(count(&f, "Oil change"), 7, "lines: {:?}", f.lines);
        assert_eq!(count(&f, "Timing belt check"), 0, "lines: {:?}", f.lines);
        assert_eq!(f.projected_maintenance_cents, 7 * 2_000);
        assert_eq!(f.planned_work_cents, 2_200 + 5_500);
        // No double count: the planned occurrences appear only as the
        // backlog estimates.
        assert_eq!(f.total_cents, 7 * 2_000 + 7_700);
    }

    // A first session of filing invoices logs two readings a couple of days
    // apart. The rate then comes from the purchase, so a mileage-interval
    // item still projects into the 12-month forecast.
    #[tokio::test]
    async fn mileage_items_forecast_when_recent_readings_are_close_together() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date("2017-03-05")
            .purchase_mileage(40)
            .insert_id(&db)
            .await;
        for age in [2, 0] {
            mileage_log::ActiveModel {
                vehicle_id: Set(vid),
                mileage: Set(64_000),
                recorded_at: Set(days_ago(age).into()),
                ..Default::default()
            }
            .insert(&db)
            .await
            .unwrap();
        }
        let item = seed_item(&db, vid, "Oil change", Some(10_000), None, Some(2_000)).await;
        let svc = service_record::ActiveModel {
            vehicle_id: Set(vid),
            service_date: Set(days_ago(300)),
            mileage: Set(Some(60_000)),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        service_schedule_link::ActiveModel {
            service_record_id: Set(svc.id),
            schedule_item_id: Set(item),
        }
        .insert(&db)
        .await
        .unwrap();

        let rems = reminders::calculate_reminders(&db, vid).await.unwrap();
        let f = forecast(&db, vid).await.unwrap();
        assert!(!f.lines.is_empty(), "rate {}", rems.avg_daily_miles);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a day count in the thousands"
        )]
        let first_in_days = (6_000.0 / rems.avg_daily_miles).ceil() as i64;
        assert_eq!(
            f.lines[0].when,
            crate::services::today() + chrono::Duration::days(first_in_days)
        );
    }

    fn plan(title: &str, est_cost_cents: Option<i32>) -> NewWorkItem {
        NewWorkItem {
            title: title.into(),
            est_cost_cents,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn an_item_at_its_due_mileage_is_forecast_without_a_mileage_rate() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        // One reading and no purchase data give a rate of zero, and the item
        // is due at exactly that reading.
        mileage_log::ActiveModel {
            vehicle_id: Set(vid),
            mileage: Set(5_000),
            recorded_at: Set(days_ago(0).into()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        seed_item(&db, vid, "Oil", Some(5_000), None, Some(2_000)).await;
        seed_item(&db, vid, "Unpriced oil", Some(5_000), None, None).await;

        let rems = reminders::calculate_reminders(&db, vid).await.unwrap();
        assert_eq!(rems.reminders[0].miles_remaining, Some(0));
        let f = forecast(&db, vid).await.unwrap();
        assert_eq!(f.projected_maintenance_cents, 2_000);
        assert_eq!(f.lines.len(), 1);
        assert_eq!(f.unestimated_item_count, 1);
    }

    #[tokio::test]
    async fn the_forecast_names_what_it_leaves_out() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date(&days_ago(730))
            .insert_id(&db)
            .await;
        seed_item(&db, vid, "Priced", None, Some(12), Some(10_000)).await;
        let unpriced = seed_item(&db, vid, "Unpriced", None, Some(12), None).await;
        // Mileage-only with no mileage history: nothing projects, so it is not
        // an item the forecast expects to come due.
        seed_item(&db, vid, "Unknowable", Some(5_000), None, None).await;
        let far = seed_item(&db, vid, "Far off", None, Some(120), None).await;
        serviced(&db, vid, far, 10).await;
        work_item_svc::create(&db, vid, plan("Wipers", Some(7_500)))
            .await
            .unwrap();
        let blank = work_item_svc::create(&db, vid, plan("Alignment", None))
            .await
            .unwrap();

        let f = forecast(&db, vid).await.unwrap();
        assert_eq!(f.total_cents, 17_500);
        assert_eq!(f.unestimated_item_count, 1);
        assert_eq!(f.unestimated_items.len(), 1);
        assert_eq!(f.unestimated_items[0].id, unpriced);
        assert_eq!(f.unestimated_items[0].name, "Unpriced");
        assert_eq!(f.unestimated_planned_work_count, 1);
        assert_eq!(f.unestimated_planned_work[0].id, blank.id);
        assert_eq!(f.unestimated_planned_work[0].title, "Alignment");
    }

    async fn forecast_over(
        db: &DatabaseConnection,
        vehicle_id: i32,
        months: u32,
    ) -> DomainResult<BudgetForecast> {
        let today = crate::services::today();
        let rems = reminders::calculate_reminders(db, vehicle_id).await?;
        let backlog = crate::services::upcoming::planned_work(db, vehicle_id, today).await?;
        let appointments = appointment_svc::list(db, vehicle_id, false, today).await?;
        Ok(forecast_from(
            &rems,
            &backlog,
            &appointments,
            today,
            Horizon::new(months)?,
        ))
    }

    // Records a service `age` days ago that satisfies `item`, so the item
    // falls due `interval_months` after it.
    async fn serviced(db: &DatabaseConnection, vehicle_id: i32, item: i32, age: i64) {
        let svc = service_record::ActiveModel {
            vehicle_id: Set(vehicle_id),
            service_date: Set(days_ago(age)),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap();
        service_schedule_link::ActiveModel {
            service_record_id: Set(svc.id),
            schedule_item_id: Set(item),
        }
        .insert(db)
        .await
        .unwrap();
    }

    fn labels(f: &BudgetForecast) -> Vec<&str> {
        f.lines.iter().map(|l| l.label.as_str()).collect()
    }

    // Three items fall due about 20, 110 and 265 days out, an unpriced one
    // about 90 days out, and four jobs sit at no date, 50, 200 and 400 days.
    #[tokio::test]
    async fn the_horizon_decides_which_items_and_jobs_the_forecast_counts() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date(&days_ago(730))
            .purchase_mileage(0)
            .insert_id(&db)
            .await;
        for (name, cost, age) in [
            ("Soon", Some(10_000), 345),
            ("Middle", Some(20_000), 255),
            ("Late", Some(40_000), 100),
            ("Unpriced middle", None, 275),
        ] {
            let item = seed_item(&db, vid, name, None, Some(12), cost).await;
            serviced(&db, vid, item, age).await;
        }
        let today = crate::services::today();
        for (title, cents, ahead) in [
            ("No date", 8_000, None),
            ("Fifty days", 1_000, Some(50)),
            ("Two hundred days", 2_000, Some(200)),
            ("Four hundred days", 4_000, Some(400)),
        ] {
            work_item_svc::create(
                &db,
                vid,
                NewWorkItem {
                    title: title.into(),
                    est_cost_cents: Some(cents),
                    revisit_by_date: ahead.map(|d| today + chrono::Duration::days(d)),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        let after = |f: &BudgetForecast| {
            f.planned_after_horizon
                .iter()
                .map(|w| w.title.clone())
                .collect::<Vec<_>>()
        };

        let one = forecast_over(&db, vid, 1).await.unwrap();
        assert_eq!(one.horizon_months, 1);
        assert_eq!(labels(&one), ["Soon"]);
        assert_eq!(one.projected_maintenance_cents, 10_000);
        assert_eq!(one.planned_work_cents, 8_000);
        assert_eq!(one.total_cents, 18_000);
        assert_eq!(one.unestimated_item_count, 0);
        assert_eq!(
            after(&one),
            ["Fifty days", "Two hundred days", "Four hundred days"]
        );

        let four = forecast_over(&db, vid, 4).await.unwrap();
        assert_eq!(labels(&four), ["Soon", "Middle"]);
        assert_eq!(four.total_cents, 30_000 + 9_000);
        assert_eq!(four.unestimated_items[0].name, "Unpriced middle");
        assert_eq!(after(&four), ["Two hundred days", "Four hundred days"]);

        let year = forecast_over(&db, vid, 12).await.unwrap();
        assert_eq!(labels(&year), ["Soon", "Middle", "Late"]);
        assert_eq!(year.total_cents, 70_000 + 11_000);
        assert_eq!(after(&year), ["Four hundred days"]);
        let listed = &year.planned_after_horizon[0];
        assert_eq!(listed.day, today + chrono::Duration::days(400));
        assert_eq!(listed.est_cost_cents, Some(4_000));

        let default = forecast(&db, vid).await.unwrap();
        assert_eq!(default.horizon_months, 12);
        assert_eq!(default.total_cents, year.total_cents);
    }

    // A job after the horizon still stands in for the first occurrence of its
    // schedule item, because the job's cost is listed in
    // `planned_after_horizon` and the item's would repeat it.
    #[tokio::test]
    async fn a_job_after_the_horizon_still_stands_in_for_its_items_first_occurrence() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date(&days_ago(730))
            .purchase_mileage(0)
            .insert_id(&db)
            .await;
        let item = seed_item(&db, vid, "Soon", None, Some(12), Some(10_000)).await;
        serviced(&db, vid, item, 345).await;
        let today = crate::services::today();
        let planned = work_item_svc::create(
            &db,
            vid,
            NewWorkItem {
                title: "Do it".into(),
                est_cost_cents: Some(3_000),
                schedule_item_id: Some(item),
                revisit_by_date: Some(today + chrono::Duration::days(400)),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let f = forecast_over(&db, vid, 3).await.unwrap();
        assert!(f.lines.is_empty(), "{:?}", f.lines);
        assert_eq!(f.total_cents, 0);
        assert_eq!(f.planned_after_horizon.len(), 1);
        assert_eq!(f.planned_after_horizon[0].est_cost_cents, Some(3_000));

        work_item_svc::update(
            &db,
            vid,
            planned.id,
            UpdateWorkItem {
                revisit_by_date: Some(Some(today + chrono::Duration::days(30))),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let inside = forecast_over(&db, vid, 3).await.unwrap();
        assert_eq!(inside.total_cents, 3_000);
        assert!(inside.planned_after_horizon.is_empty());
    }

    #[test]
    fn a_horizon_is_from_one_to_sixty_months() {
        for months in [0, 61, u32::MAX] {
            let err = Horizon::new(months).unwrap_err();
            assert!(
                matches!(&err, DomainError::Invalid { field, .. } if field == "horizon_months"),
                "{err:?}"
            );
        }
        assert_eq!(Horizon::new(60).unwrap().months(), 60);
        assert_eq!(Horizon::or_default(None).unwrap(), Horizon::default());
        assert_eq!(Horizon::or_default(Some(4)).unwrap().months(), 4);
        Horizon::or_default(Some(0)).unwrap_err();
    }

    #[test]
    fn a_horizon_ends_on_the_same_day_of_a_later_month() {
        let day = |text: &str| crate::test_support::date::<chrono::NaiveDate>(text);
        let one = Horizon::new(1).unwrap();
        assert_eq!(one.end(day("2026-12-11")), day("2027-01-11"));
        assert_eq!(one.days_from(day("2026-12-11")), 31);
        // A month with no such day ends on its last.
        assert_eq!(one.end(day("2027-01-31")), day("2027-02-28"));
        let year = Horizon::default();
        assert_eq!(year.days_from(day("2026-12-11")), 365);
        assert_eq!(year.days_from(day("2027-12-11")), 366);
        // The end clamps at the last representable day and does not panic.
        assert_eq!(one.end(chrono::NaiveDate::MAX), chrono::NaiveDate::MAX);
    }

    #[test]
    fn a_period_reads_as_a_sentence() {
        assert_eq!(months_label(1), "1 month");
        assert_eq!(months_label(12), "12 months");
    }

    // The day the horizon ends belongs after it, and the day before it counts.
    #[tokio::test]
    async fn a_job_dated_on_the_end_day_is_after_the_horizon() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let today = crate::services::today();
        let end = Horizon::new(1).unwrap().end(today);
        for (title, day) in [
            ("Day before", end - chrono::Duration::days(1)),
            ("On the end", end),
        ] {
            work_item_svc::create(
                &db,
                vid,
                NewWorkItem {
                    title: title.into(),
                    est_cost_cents: Some(1_000),
                    revisit_by_date: Some(day),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }

        let f = forecast_over(&db, vid, 1).await.unwrap();

        assert_eq!(f.planned_work_cents, 1_000);
        let listed: Vec<_> = f.planned_after_horizon.iter().map(|w| w.day).collect();
        assert_eq!(listed, [end]);
    }

    // A revisit mileage the car reaches inside the horizon counts a dated job
    // inside it, as `revisit_status` reads that job overdue or due soon.
    #[tokio::test]
    async fn a_revisit_mileage_reached_inside_the_horizon_brings_a_job_inside() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date(&days_ago(730))
            .purchase_mileage(0)
            .insert_id(&db)
            .await;
        // 100 miles a day, 20,000 miles today.
        for (age, miles) in [(100, 10_000), (0, 20_000)] {
            mileage_log::ActiveModel {
                vehicle_id: Set(vid),
                mileage: Set(miles),
                recorded_at: Set(days_ago(age).into()),
                ..Default::default()
            }
            .insert(&db)
            .await
            .unwrap();
        }
        let far_day = crate::services::today() + chrono::Duration::days(500);
        let far = Some(far_day);
        for (title, revisit_by_date, revisit_by_miles) in [
            ("Passed mileage", far, Some(19_000)),
            ("Mileage in 50 days", far, Some(25_000)),
            ("Mileage in 800 days", far, Some(100_000)),
            ("Date only", far, None),
            ("Mileage only", None, Some(100_000)),
        ] {
            work_item_svc::create(
                &db,
                vid,
                NewWorkItem {
                    title: title.into(),
                    est_cost_cents: Some(1_000),
                    revisit_by_date,
                    revisit_by_miles,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        let after = |f: &BudgetForecast| {
            f.planned_after_horizon
                .iter()
                .map(|w| w.title.clone())
                .collect::<Vec<_>>()
        };

        let one = forecast_over(&db, vid, 1).await.unwrap();
        assert_eq!(one.planned_work_cents, 2_000);
        assert_eq!(
            after(&one),
            ["Mileage in 50 days", "Mileage in 800 days", "Date only"]
        );
        let year = forecast_over(&db, vid, 12).await.unwrap();
        assert_eq!(year.planned_work_cents, 3_000);
        assert_eq!(after(&year), ["Mileage in 800 days", "Date only"]);
        assert_eq!(year.planned_after_horizon[0].day, far_day);
    }

    // A job's day is its open appointment's date first, then its revisit
    // date, and a job with neither counts inside the horizon.
    #[tokio::test]
    async fn a_jobs_day_is_its_appointments_date_before_its_revisit_date() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let today = crate::services::today();
        let ahead = |days| Some(today + chrono::Duration::days(days));
        let book = |planned_date| {
            appointment_svc::create(
                &db,
                vid,
                NewAppointment {
                    purpose: "Shop visit".into(),
                    planned_date,
                    ..Default::default()
                },
            )
        };
        let far = book(ahead(60)).await.unwrap();
        let near = book(ahead(10)).await.unwrap();
        let unbooked = book(None).await.unwrap();
        for (title, appointment_id, revisit_by_date) in [
            ("Far appointment, near revisit", Some(far.id), ahead(5)),
            ("Near appointment, far revisit", Some(near.id), ahead(90)),
            (
                "Unbooked appointment, far revisit",
                Some(unbooked.id),
                ahead(70),
            ),
            ("Unbooked appointment, no revisit", Some(unbooked.id), None),
        ] {
            work_item_svc::create(
                &db,
                vid,
                NewWorkItem {
                    title: title.into(),
                    est_cost_cents: Some(1_000),
                    appointment_id,
                    revisit_by_date,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }

        let f = forecast_over(&db, vid, 1).await.unwrap();

        let listed: Vec<_> = f
            .planned_after_horizon
            .iter()
            .map(|w| (w.title.as_str(), w.appointment_id))
            .collect();
        assert_eq!(
            listed,
            [
                ("Far appointment, near revisit", Some(far.id)),
                ("Unbooked appointment, far revisit", None),
            ]
        );
        assert_eq!(
            f.planned_after_horizon[0].day,
            today + chrono::Duration::days(60)
        );
        assert_eq!(f.planned_work_cents, 2_000);
        assert_eq!(f.total_cents, 2_000);
    }

    #[tokio::test]
    async fn the_after_horizon_note_counts_the_jobs_it_leaves_out() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let none = forecast(&db, vid).await.unwrap();
        assert_eq!(none.after_horizon_note(), None);

        let later = |title: &str| NewWorkItem {
            title: title.into(),
            revisit_by_date: Some(crate::services::today() + chrono::Duration::days(400)),
            ..Default::default()
        };
        work_item_svc::create(&db, vid, later("First"))
            .await
            .unwrap();
        let one = forecast(&db, vid).await.unwrap();
        assert_eq!(
            one.after_horizon_note().as_deref(),
            Some("1 planned job is dated after the next 12 months")
        );
        // The only content is a job after the horizon, so the forecast has
        // something to say, and the unpriced note does not mention it.
        assert!(!one.is_empty());
        assert_eq!(one.total_cents, 0);
        assert_eq!(one.unestimated_note(), None);

        work_item_svc::create(&db, vid, later("Second"))
            .await
            .unwrap();
        let two = forecast_over(&db, vid, 6).await.unwrap();
        assert_eq!(
            two.after_horizon_note().as_deref(),
            Some("2 planned jobs are dated after the next 6 months")
        );
    }
}
