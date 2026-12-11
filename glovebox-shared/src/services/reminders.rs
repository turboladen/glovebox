use chrono::{Datelike, NaiveDate};
use sea_orm::*;
use serde::Serialize;

use crate::{
    entities::{maintenance_schedule_item, mileage_log, service_record, vehicle},
    error::{DomainError, DomainResult},
    services::schedule::{DEFAULT_WARNING_DAYS, DEFAULT_WARNING_MILES},
};

crate::vocab::vocabulary! {
    /// How close a schedule item or a planned job is to due.
    // A reminder is due soon inside its schedule item's warning miles or
    // days, and a planned job inside the fixed 30 days or 1000 miles that
    // `work_item::revisit_status` uses. Both judge through `DueStatus::judge`.
    // No column stores these texts.
    pub enum DueStatus {
        Overdue => "overdue",
        DueSoon => "due_soon",
        NotDue => "ok",
    }
}

impl DueStatus {
    /// Judges one reading: a negative `remaining` is overdue, one within
    /// `warning` (zero always included) is due soon, and any other is ok.
    pub(crate) fn judge(remaining: i64, warning: i64) -> Self {
        if remaining < 0 {
            Self::Overdue
        } else if remaining <= Ord::max(warning, 0) {
            Self::DueSoon
        } else {
            Self::NotDue
        }
    }

    /// Returns 0 for overdue, 1 for due soon and 2 for ok, so an ascending
    /// sort puts the most urgent first.
    #[must_use]
    pub const fn urgency_rank(self) -> u8 {
        match self {
            Self::Overdue => 0,
            Self::DueSoon => 1,
            Self::NotDue => 2,
        }
    }

    /// The most urgent of `statuses`, or ok when there are none.
    pub fn most_urgent(statuses: impl IntoIterator<Item = Self>) -> Self {
        statuses
            .into_iter()
            .min_by_key(|s| s.urgency_rank())
            .unwrap_or(Self::NotDue)
    }

    /// Whether the status is overdue or due soon.
    #[must_use]
    pub const fn is_due(self) -> bool {
        !matches!(self, Self::NotDue)
    }
}

crate::vocab::vocabulary! {
    /// Which reading of a reminder drives its status.
    // No column stores these texts.
    pub enum Trigger {
        Both => "both",
        Mileage => "mileage",
        Time => "time",
    }
}

impl Trigger {
    /// Names the reading whose status equals the more urgent of the two, or
    /// both when they match. An item that is not due has no trigger.
    pub(crate) fn of(miles: Option<DueStatus>, time: Option<DueStatus>) -> Option<Self> {
        let overall = DueStatus::most_urgent(miles.into_iter().chain(time));
        if !overall.is_due() {
            return None;
        }
        match (miles == Some(overall), time == Some(overall)) {
            (true, true) => Some(Self::Both),
            (true, false) => Some(Self::Mileage),
            _ => Some(Self::Time),
        }
    }
}

/// What a reminder's due point was measured from.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Baseline {
    /// The date and odometer of the latest service linked to the item.
    LastService,
    /// No linked service exists, so the vehicle's purchase date and mileage
    /// stand in. An overdue item with this baseline has no service on record;
    /// the work is not known to be late.
    Purchase,
    /// No linked service, and the purchase record lacks the date or the
    /// mileage the item counts from. A missing date counts from the start of
    /// the model year, and a vehicle with no model year has no due date. A
    /// missing mileage counts from zero.
    None,
}

#[derive(Debug, Serialize, Clone)]
pub struct ReminderStatus {
    pub schedule_item: ScheduleItemSummary,
    /// How close the item is to due, by the more urgent of its mileage and
    /// time readings. An item with neither reading is ok.
    pub status: DueStatus,
    /// What `due_at_miles` counts from, and `due_at_date` too unless
    /// `stated_due_on` is present.
    pub baseline: Baseline,
    /// The due date the owner stated for the item, while it is in force; it
    /// is then also `due_at_date`. Left out of the JSON otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stated_due_on: Option<NaiveDate>,
    pub last_service: Option<LastServiceInfo>,
    pub due_at_miles: Option<i32>,
    pub due_at_date: Option<NaiveDate>,
    pub miles_remaining: Option<i32>,
    pub days_remaining: Option<i64>,
    /// The reading that makes the item due: the one whose status equals
    /// `status`, or both when the two match. It is `None` when the item is ok.
    pub trigger: Option<Trigger>,
    /// The schedule item the vehicle tracks, for a reader that needs its
    /// interval, estimate or factory flag.
    #[serde(skip)]
    pub item: maintenance_schedule_item::Model,
}

#[derive(Debug, Serialize, Clone)]
pub struct ScheduleItemSummary {
    pub id: i32,
    pub name: String,
    /// The item is a renewal, paperwork such as registration. Left out of
    /// the JSON when false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_renewal: bool,
}

#[derive(Debug, Serialize, Clone)]
pub struct LastServiceInfo {
    pub id: i32,
    pub date: NaiveDate,
    pub odometer: Option<i32>,
}

#[derive(Debug, Serialize, Clone)]
pub struct BundleSuggestion {
    pub reason: String,
    pub items: Vec<BundleItem>,
}

#[derive(Debug, Serialize, Clone)]
pub struct BundleItem {
    pub id: i32,
    pub name: String,
    pub status: DueStatus,
    pub due_in_miles: Option<i32>,
}

/// The vehicle's warranty as of the day of the read and its estimated
/// mileage, or for a sold car the highest of its sale reading, its newest
/// logged reading and its purchase mileage, the odometer its parts'
/// warranties are judged at too. `judged_at_miles` names that odometer, which
/// for a sold car differs from the response's `estimated_mileage`. A warranty ends at whichever bound comes first, so `in_force`
/// (flattened in from `bounds` with the per-bound facts) is the reading to
/// report. `possibly_covered` is the looser one: true while either bound still
/// holds, so a vehicle past one bound and inside the other reads `true`.
#[derive(Debug, Serialize, Clone)]
pub struct WarrantyStatus {
    pub expires_on: Option<NaiveDate>,
    pub expires_miles: Option<i32>,
    pub possibly_covered: bool,
    #[serde(flatten)]
    pub bounds: super::warranty::WarrantyBounds,
}

#[derive(Debug, Serialize)]
pub struct RemindersResponse {
    pub vehicle_id: i32,
    pub estimated_mileage: i32,
    pub mileage_is_estimate: bool,
    pub mileage_as_of: NaiveDate,
    /// Holds the miles driven per day, which the mileage readings give, together
    /// with the purchase date and mileage when the readings span under 30 days.
    /// It is 0.0 when the vehicle has no readings.
    pub avg_daily_miles: f64,
    /// `None` when the vehicle has no warranty fields set.
    pub warranty: Option<WarrantyStatus>,
    pub reminders: Vec<ReminderStatus>,
    pub bundle_suggestions: Vec<BundleSuggestion>,
}

/// The vehicle's warranty as of `today` and `mileage`, the odometer
/// `warranty::odometer_on` gives. `None` when neither expiry field is set.
fn warranty_status(v: &vehicle::Model, mileage: i32, today: NaiveDate) -> Option<WarrantyStatus> {
    let bounds = super::warranty::read(
        v.warranty_expires_on,
        v.warranty_expires_miles,
        mileage,
        today,
    )?;
    Some(WarrantyStatus {
        expires_on: v.warranty_expires_on,
        expires_miles: v.warranty_expires_miles,
        possibly_covered: bounds.date_passed == Some(false) || bounds.mileage_passed == Some(false),
        bounds,
    })
}

/// Number of newest odometer readings the daily rate is measured over.
const RATE_WINDOW_READINGS: u64 = 50;

/// The fewest days the readings window must span for its rate to be trusted.
/// A shorter span is dominated by how the readings happened to be filed, so
/// the rate is measured from an earlier point instead.
const RATE_MIN_SPAN_DAYS: i64 = 30;

/// Miles per day between two dated odometer points. A span of zero or fewer
/// days and a falling odometer (a mistyped reading) both give zero.
#[allow(clippy::cast_precision_loss)]
fn daily_rate(from: (NaiveDate, i32), to: (NaiveDate, i32)) -> f64 {
    let days = (to.0 - from.0).num_days();
    if days <= 0 {
        return 0.0;
    }
    f64::from(Ord::max(to.1 - from.1, 0)) / days as f64
}

/// The oldest point to measure a rate from when the newest readings are too
/// close together: the vehicle's oldest logged reading when it falls outside
/// the readings window, else the purchase date and mileage when both are set.
async fn earlier_rate_anchor(
    db: &impl ConnectionTrait,
    v: &vehicle::Model,
    window_len: usize,
) -> DomainResult<Option<(NaiveDate, i32)>> {
    if window_len as u64 >= RATE_WINDOW_READINGS {
        let oldest = mileage_log::Entity::find()
            .filter(mileage_log::Column::VehicleId.eq(v.id))
            .order_by_asc(mileage_log::Column::RecordedAt)
            .one(db)
            .await?;
        if let Some(point) = oldest.map(|r| (r.recorded_at.day(), r.mileage)) {
            return Ok(Some(point));
        }
    }
    Ok(v.purchase_date.zip(v.purchase_mileage))
}

// The vehicle's newest readings, newest first, without any dated after `today`.
async fn recent_readings(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    today: NaiveDate,
) -> DomainResult<Vec<mileage_log::Model>> {
    // A service dated ahead by mistake logs a reading dated ahead, which must
    // not become the point every estimate starts from. The stored text is a
    // day or a day and time, so a reading is dated no later than `today`
    // exactly when its text sorts below tomorrow's day. The bound is part of
    // the query so that readings dated ahead take no place in the window.
    let tomorrow = today.succ_opt().unwrap_or(NaiveDate::MAX);
    Ok(mileage_log::Entity::find()
        .filter(mileage_log::Column::VehicleId.eq(vehicle_id))
        .filter(mileage_log::Column::RecordedAt.lt(crate::dates::DayOrTime::Day(tomorrow)))
        .order_by_desc(mileage_log::Column::RecordedAt)
        .limit(RATE_WINDOW_READINGS)
        .all(db)
        .await?)
}

// A reading with no time of day counts as the end of its day, as a service's
// reading is, although its stored text sorts first. Of two at the same moment
// the higher is the later: an odometer only climbs.
fn newest_reading(entries: &[mileage_log::Model]) -> Option<&mileage_log::Model> {
    entries
        .iter()
        .max_by_key(|e| (e.recorded_at.or_end_of_day(), e.mileage))
}

/// The vehicle's newest logged odometer reading dated no later than `today`,
/// with the day it was taken, or none when no such reading is logged. It is
/// the reading [`estimate_mileage`] projects forward from.
pub(crate) async fn last_reading(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    today: NaiveDate,
) -> DomainResult<Option<(i32, NaiveDate)>> {
    let entries = recent_readings(db, vehicle_id, today).await?;
    Ok(newest_reading(&entries).map(|e| (e.mileage, e.recorded_at.day())))
}

/// Estimate current mileage from `mileage_log` entries.
///
/// The daily rate is measured across the newest 50 readings when they span at
/// least 30 days. A shorter span is measured from an earlier point instead:
/// the oldest logged reading when it lies outside those 50, else the purchase
/// date and mileage when both are set. With neither, the rate comes from the
/// readings alone, and is zero when they share a date. The estimate starts at
/// the newest reading and projects forward at that rate.
pub(crate) async fn estimate_mileage(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    v: &vehicle::Model,
    today: NaiveDate,
) -> DomainResult<(i32, NaiveDate, f64, bool)> {
    let entries = recent_readings(db, vehicle_id, today).await?;
    estimate_from(db, v, &entries, today).await
}

/// What [`last_reading`] and [`estimate_mileage`] return for vehicle `v`, in
/// that order, from one read of its odometer log.
pub(crate) async fn last_reading_and_estimate(
    db: &impl ConnectionTrait,
    v: &vehicle::Model,
    today: NaiveDate,
) -> DomainResult<(Option<(i32, NaiveDate)>, (i32, NaiveDate, f64, bool))> {
    let entries = recent_readings(db, v.id, today).await?;
    let last = newest_reading(&entries).map(|e| (e.mileage, e.recorded_at.day()));
    Ok((last, estimate_from(db, v, &entries, today).await?))
}

// `estimate_mileage` from `entries`, which are what `recent_readings` returns
// for `v` on `today`.
async fn estimate_from(
    db: &impl ConnectionTrait,
    v: &vehicle::Model,
    entries: &[mileage_log::Model],
    today: NaiveDate,
) -> DomainResult<(i32, NaiveDate, f64, bool)> {
    let Some(latest) = newest_reading(entries) else {
        let mileage = v.purchase_mileage.unwrap_or(0);
        return Ok((mileage, today, 0.0, true));
    };
    let latest_date = latest.recorded_at.day();
    let latest_point = (latest_date, latest.mileage);

    let oldest = entries.last().unwrap_or(latest);
    let window_start = (oldest.recorded_at.day(), oldest.mileage);
    let avg_daily = if (latest_date - window_start.0).num_days() >= RATE_MIN_SPAN_DAYS {
        daily_rate(window_start, latest_point)
    } else {
        let from = earlier_rate_anchor(db, v, entries.len())
            .await?
            .unwrap_or(window_start);
        daily_rate(from, latest_point)
    };

    // Extrapolate from latest entry to today
    let days_since = Ord::max((today - latest_date).num_days(), 0);
    let is_estimate = days_since > 0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let estimated = latest.mileage + (avg_daily * days_since as f64) as i32;

    // When estimated, show the date of the last actual reading (what we extrapolated from).
    // When exact, the date is today (same as latest_date).
    Ok((estimated, latest_date, avg_daily, is_estimate))
}

/// Calculate reminders for a vehicle as of today.
pub async fn calculate_reminders(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
) -> DomainResult<RemindersResponse> {
    calculate_reminders_on(db, vehicle_id, crate::services::today()).await
}

/// [`calculate_reminders`] as of `today`.
pub(crate) async fn calculate_reminders_on(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    today: NaiveDate,
) -> DomainResult<RemindersResponse> {
    let v = vehicle::Entity::find_by_id(vehicle_id)
        .one(db)
        .await?
        .ok_or_else(|| DomainError::NotFound(format!("Vehicle {vehicle_id} not found")))?;

    let (estimated_mileage, mileage_as_of, avg_daily_miles, mileage_is_estimate) =
        estimate_mileage(db, vehicle_id, &v, today).await?;

    let effective_items: Vec<maintenance_schedule_item::Model> =
        super::schedule::resolve(db, vehicle_id)
            .await?
            .into_iter()
            .map(|r| r.effective_item)
            .collect();

    // Batch-load all schedule links and service records for this vehicle (avoids N+1)
    let item_ids: Vec<i32> = effective_items.iter().map(|i| i.id).collect();

    let all_links = super::schedule::links_to_items(db, vehicle_id, &item_ids).await?;

    let linked_service_ids: Vec<i32> = all_links
        .iter()
        .map(|(service_id, _)| *service_id)
        .collect();
    let all_services = if linked_service_ids.is_empty() {
        vec![]
    } else {
        service_record::Entity::find()
            .filter(service_record::Column::Id.is_in(linked_service_ids))
            .filter(service_record::Column::VehicleId.eq(vehicle_id))
            .all(db)
            .await?
    };

    // A service filed without an odometer reading is placed by the readings
    // around its date, which are loaded only when there is such a service.
    let readings = if all_services.iter().any(|s| s.mileage.is_none()) {
        dated_readings(db, &v, today).await?
    } else {
        Vec::new()
    };

    let ctx = ReminderContext {
        vehicle: &v,
        links: &all_links,
        services: &all_services,
        readings: &readings,
        avg_daily_miles,
        estimated_mileage,
        today,
    };
    // For each schedule item, find last service and calculate status
    let mut reminders: Vec<ReminderStatus> = effective_items
        .iter()
        .map(|item| reminder_for(&ctx, item))
        .collect();

    // Sort: overdue first, then due soon, then ok
    reminders.sort_by(|a, b| {
        a.status
            .urgency_rank()
            .cmp(&b.status.urgency_rank())
            .then(a.schedule_item.name.cmp(&b.schedule_item.name))
    });

    let bundle_suggestions = calculate_bundles(&reminders);
    // A sold car's warranty is judged at the mileage its parts' warranties are
    // judged at, which is not the projection.
    let warranty_mileage = super::warranty::sold_odometer(db, &v, today)
        .await?
        .unwrap_or(estimated_mileage);

    Ok(RemindersResponse {
        vehicle_id,
        estimated_mileage,
        mileage_is_estimate,
        mileage_as_of,
        avg_daily_miles,
        warranty: warranty_status(&v, warranty_mileage, today),
        reminders,
        bundle_suggestions,
    })
}

/// What every schedule item of one vehicle is judged against.
struct ReminderContext<'a> {
    vehicle: &'a vehicle::Model,
    /// Pairs of a service id and the schedule item it counts toward.
    links: &'a [(i32, i32)],
    services: &'a [service_record::Model],
    /// Dated odometer readings, oldest first. They are loaded only when a
    /// linked service has no mileage of its own, and are empty otherwise.
    readings: &'a [(NaiveDate, i32)],
    avg_daily_miles: f64,
    estimated_mileage: i32,
    today: NaiveDate,
}

/// The reminder for one schedule item, counted from its latest linked service
/// or else from the vehicle's purchase. A stated due date in force (see
/// `stated_due_on`) is the time due date instead.
fn reminder_for(
    ctx: &ReminderContext<'_>,
    item: &maintenance_schedule_item::Model,
) -> ReminderStatus {
    let v = ctx.vehicle;
    // Find the most recent service linked to this schedule item
    let item_service_ids: Vec<i32> = ctx
        .links
        .iter()
        .filter(|(_, item_id)| *item_id == item.id)
        .map(|(service_id, _)| *service_id)
        .collect();

    let item_services: Vec<&service_record::Model> = ctx
        .services
        .iter()
        .filter(|s| item_service_ids.contains(&s.id))
        .collect();
    let last_service = item_services.iter().copied().max_by_key(|s| s.service_date);
    let stated = stated_due_on(item, item_services.iter().map(|s| s.service_date));

    // Baseline: last service or vehicle purchase
    let (baseline_miles, baseline_date) = match &last_service {
        Some(svc) => {
            let date = svc.service_date;
            let miles = svc
                .mileage
                .or_else(|| odometer_on(date, ctx.readings, ctx.avg_daily_miles))
                .unwrap_or(v.purchase_mileage.unwrap_or(0));
            (miles, Some(date))
        }
        None => (
            v.purchase_mileage.unwrap_or(0),
            v.purchase_date.or_else(|| model_year_start(v)),
        ),
    };

    // Calculate due mileage and date
    let due_at_miles = item.interval_miles.map(|i| baseline_miles + i);
    let due_at_date = stated.or_else(|| {
        item.interval_months
            .zip(baseline_date)
            .map(|(months, from)| add_months(from, months))
    });

    let miles_remaining = due_at_miles.map(|due| due - ctx.estimated_mileage);
    let days_remaining = due_at_date.map(|due| (due - ctx.today).num_days());

    // Determine status based on whichever is closer to due
    let warning_miles = item.warning_miles.unwrap_or(DEFAULT_WARNING_MILES);
    let warning_days = item.warning_days.unwrap_or(DEFAULT_WARNING_DAYS);

    let miles_status =
        miles_remaining.map(|r| DueStatus::judge(i64::from(r), i64::from(warning_miles)));
    let time_status = days_remaining.map(|r| DueStatus::judge(r, i64::from(warning_days)));

    // Use the more urgent status
    let status = DueStatus::most_urgent(miles_status.into_iter().chain(time_status));

    let trigger = Trigger::of(miles_status, time_status);

    ReminderStatus {
        schedule_item: ScheduleItemSummary {
            id: item.id,
            name: item.name.clone(),
            is_renewal: item.is_renewal,
        },
        status,
        baseline: if last_service.is_some() {
            Baseline::LastService
        } else if purchase_gives_baseline(v, item) {
            Baseline::Purchase
        } else {
            Baseline::None
        },
        stated_due_on: stated,
        last_service: last_service.map(|s| LastServiceInfo {
            id: s.id,
            date: s.service_date,
            odometer: s.mileage,
        }),
        due_at_miles,
        due_at_date,
        miles_remaining,
        days_remaining,
        trigger,
        item: item.clone(),
    }
}

/// The days that stand for half a month in half of an odd `interval_months`.
const HALF_MONTH_DAYS: i64 = 15;

/// The item's stated due date while none of `service_dates` cancels it. A
/// service dated before the day it was stated never cancels it, and one dated
/// after always does. One dated on that day cancels it only when the date
/// falls no later than half the item's `interval_months` after the service
/// (its `warning_days` with no time interval). Once cancelled, the due date
/// counts from the latest service as any other item's does.
// A date that near the same-day service is the expiry that service renewed,
// so the owner stated the old card's date and then recorded the renewal; a
// later date is the new expiry stated beside the renewal. Half an interval
// sits midway between the two.
fn stated_due_on(
    item: &maintenance_schedule_item::Model,
    mut service_dates: impl Iterator<Item = NaiveDate>,
) -> Option<NaiveDate> {
    let stated = super::schedule::StatedDue::of(item)?;
    let renews = |d: NaiveDate| {
        // Half of an odd number of months is the whole months and 15 days.
        let (months, days) = match item.interval_months {
            Some(months) => (months / 2, i64::from(months % 2) * HALF_MONTH_DAYS),
            None => (
                0,
                i64::from(item.warning_days.unwrap_or(DEFAULT_WARNING_DAYS)),
            ),
        };
        // A horizon past the last day a date can hold is later than any
        // stated date.
        add_months(d, months)
            .checked_add_signed(chrono::Duration::days(days))
            .is_none_or(|horizon| stated.due_on <= horizon)
    };
    let cancelled =
        service_dates.any(|d| d > stated.stated_on || (d == stated.stated_on && renews(d)));
    (!cancelled).then_some(stated.due_on)
}

/// Whether the purchase record holds the date and the mileage `item` counts
/// from, for each of the two the item has an interval in.
fn purchase_gives_baseline(v: &vehicle::Model, item: &maintenance_schedule_item::Model) -> bool {
    let date = item.interval_months.is_none() || v.purchase_date.is_some();
    let miles = item.interval_miles.is_none() || v.purchase_mileage.is_some();
    (v.purchase_date.is_some() || v.purchase_mileage.is_some()) && date && miles
}

/// The first day of the vehicle's model year, which stands in for the date
/// the car was new. A car is often sold some months before it.
fn model_year_start(v: &vehicle::Model) -> Option<NaiveDate> {
    v.year.and_then(|year| NaiveDate::from_ymd_opt(year, 1, 1))
}

/// The vehicle's odometer readings with their dates, oldest first: every
/// logged reading dated no later than `today`, and the purchase reading when
/// the vehicle has both a purchase date and a purchase mileage.
pub(crate) async fn dated_readings(
    db: &impl ConnectionTrait,
    v: &vehicle::Model,
    today: NaiveDate,
) -> DomainResult<Vec<(NaiveDate, i32)>> {
    let mut readings: Vec<(NaiveDate, i32)> = mileage_log::Entity::find()
        .filter(mileage_log::Column::VehicleId.eq(v.id))
        .all(db)
        .await?
        .into_iter()
        .map(|log| (log.recorded_at.day(), log.mileage))
        .filter(|(day, _)| *day <= today)
        .collect();
    if let (Some(date), Some(miles)) = (v.purchase_date, v.purchase_mileage) {
        readings.push((date, miles));
    }
    readings.sort_unstable();
    Ok(readings)
}

/// Estimates the odometer on `date` from dated readings sorted oldest first.
/// Between two readings the estimate is interpolated. After the newest
/// reading or before the oldest one it moves away from that reading at
/// `avg_daily_miles`, never below zero. `None` when there are no readings.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub(crate) fn odometer_on(
    date: NaiveDate,
    readings: &[(NaiveDate, i32)],
    avg_daily_miles: f64,
) -> Option<i32> {
    let before = readings.iter().rev().find(|(day, _)| *day <= date);
    let after = readings.iter().find(|(day, _)| *day >= date);
    let drift = |from: NaiveDate| (avg_daily_miles * (date - from).num_days() as f64) as i32;
    match (before, after) {
        (Some(&(day0, miles0)), Some(&(day1, miles1))) => {
            let span = (day1 - day0).num_days();
            if span == 0 {
                return Some(miles0);
            }
            let elapsed = (date - day0).num_days();
            let gained = (i64::from(miles1) - i64::from(miles0)) * elapsed / span;
            Some(miles0 + gained as i32)
        }
        (Some(&(day, miles)), None) | (None, Some(&(day, miles))) => {
            Some(Ord::max(miles + drift(day), 0))
        }
        (None, None) => None,
    }
}

/// The days it takes to drive `miles` at `avg_daily` miles a day, rounded up,
/// or `None` with no rate or a count past a century.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the day count is capped before the cast"
)]
pub(crate) fn days_to_drive(miles: i32, avg_daily: f64) -> Option<i64> {
    // The cap keeps the cast and any date arithmetic on the result in range.
    const MAX_DAYS: f64 = 36_500.0;
    if avg_daily <= 0.0 || !avg_daily.is_finite() {
        return None;
    }
    let days = (f64::from(miles) / avg_daily).ceil();
    (days <= MAX_DAYS).then_some(days as i64)
}

/// Writes a mileage with a comma between thousands, such as `61,200`.
#[must_use]
pub(crate) fn miles_label(miles: i32) -> String {
    let digits = miles.unsigned_abs().to_string();
    let mut out = String::from(if miles < 0 { "-" } else { "" });
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Writes an odometer reading with the day it was read, such as
/// `61,000 mi on 2026-11-01`.
#[must_use]
pub fn reading_text(miles: i32, day: NaiveDate) -> String {
    format!("{} mi on {}", miles_label(miles), super::date_label(day))
}

/// Says how far past or short of due a schedule item is, from its
/// `miles_remaining` and `days_remaining`: `1,200 mi over`, `in 800 mi`,
/// `45 days over`, `in 1 day`, and `due now` or `due today` at exactly zero.
/// An item judged on both reads as both, mileage first.
#[must_use]
pub fn how_far(miles_remaining: Option<i32>, days_remaining: Option<i64>) -> String {
    let miles = miles_remaining.map(|r| match r {
        0 => "due now".to_owned(),
        r if r < 0 => format!("{} mi over", miles_label(r.saturating_neg())),
        r => format!("in {} mi", miles_label(r)),
    });
    let days = days_remaining.map(|r| {
        let noun = if r.abs() == 1 { "day" } else { "days" };
        match r {
            0 => "due today".to_owned(),
            r if r < 0 => format!("{} {noun} over", -r),
            r => format!("in {r} {noun}"),
        }
    });
    miles.into_iter().chain(days).collect::<Vec<_>>().join(", ")
}

/// Says where a schedule item comes due: `60,040 mi`, `2027-03-05`, or
/// `60,040 mi or 2027-03-05` for an item judged on both. It is empty for an
/// item with neither.
#[must_use]
pub fn due_at(miles: Option<i32>, date: Option<NaiveDate>) -> String {
    let miles = miles.map(|m| format!("{} mi", miles_label(m)));
    let date = date.map(super::date_label);
    miles
        .into_iter()
        .chain(date)
        .collect::<Vec<_>>()
        .join(" or ")
}

/// Says which odometer reading the maintenance was judged against:
/// `64,000 mi`, or `about 61,200 mi (estimated)` for a projected one.
#[must_use]
pub fn judged_at(miles: i32, is_estimate: bool) -> String {
    let miles = miles_label(miles);
    if is_estimate {
        format!("about {miles} mi (estimated)")
    } else {
        format!("{miles} mi")
    }
}

/// One shop-trip suggestion listing every overdue or due-soon item that is
/// not a renewal, or none when fewer than two such items are due.
fn calculate_bundles(reminders: &[ReminderStatus]) -> Vec<BundleSuggestion> {
    let items: Vec<BundleItem> = reminders
        .iter()
        .filter(|r| r.status.is_due() && !r.item.is_renewal)
        .map(|r| BundleItem {
            id: r.schedule_item.id,
            name: r.schedule_item.name.clone(),
            status: r.status,
            due_in_miles: r.miles_remaining,
        })
        .collect();
    if items.len() < 2 {
        return Vec::new();
    }
    vec![BundleSuggestion {
        reason: format!(
            "{} items are overdue or due soon; do them in one shop trip",
            items.len()
        ),
        items,
    }]
}

#[allow(clippy::cast_sign_loss, clippy::cast_possible_wrap)]
fn add_months(date: NaiveDate, months: i32) -> NaiveDate {
    if months <= 0 {
        return date;
    }
    let total_months = date.month() as i32 + months - 1;
    let new_year = date.year() + total_months / 12;
    let new_month = (total_months % 12 + 1) as u32;
    let new_day = Ord::min(date.day(), days_in_month(new_year, new_month));
    NaiveDate::from_ymd_opt(new_year, new_month, new_day).unwrap_or(date)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        2 => {
            if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                29
            } else {
                28
            }
        }
        // 30-day months + unreachable fallback for invalid month values
        _ => 30,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::{
        entities::service_schedule_link,
        test_support::{VehicleFixture, date, days_ago, test_db},
    };

    #[test]
    fn due_at_names_the_mileage_the_date_or_both() {
        let day = date::<NaiveDate>("2027-03-05");
        assert_eq!(due_at(Some(60040), None), "60,040 mi");
        assert_eq!(due_at(None, Some(day)), "2027-03-05");
        assert_eq!(due_at(Some(60040), Some(day)), "60,040 mi or 2027-03-05");
        assert_eq!(due_at(None, None), "");
    }

    #[test]
    fn judged_at_marks_an_estimate() {
        assert_eq!(judged_at(64000, false), "64,000 mi");
        assert_eq!(judged_at(61200, true), "about 61,200 mi (estimated)");
    }

    #[test]
    fn miles_label_puts_a_comma_between_thousands() {
        for (miles, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (61200, "61,200"),
            (1_234_567, "1,234,567"),
            (-1500, "-1,500"),
        ] {
            assert_eq!(miles_label(miles), text);
        }
    }

    #[test]
    fn how_far_words_each_reading_and_joins_both() {
        for (miles, days, text) in [
            (Some(-1200), None, "1,200 mi over"),
            (Some(800), None, "in 800 mi"),
            (Some(0), None, "due now"),
            (None, Some(-45), "45 days over"),
            (None, Some(1), "in 1 day"),
            (None, Some(-1), "1 day over"),
            (None, Some(0), "due today"),
            (Some(-3960), Some(30), "3,960 mi over, in 30 days"),
            (None, None, ""),
        ] {
            assert_eq!(how_far(miles, days), text);
        }
    }

    async fn seed_vehicle(
        db: &impl ConnectionTrait,
        warranty_expires_on: Option<&str>,
        warranty_expires_miles: Option<i32>,
    ) -> i32 {
        let mut fixture = VehicleFixture::new();
        if let Some(on) = warranty_expires_on {
            fixture = fixture.warranty_expires_on(&on);
        }
        if let Some(miles) = warranty_expires_miles {
            fixture = fixture.warranty_expires_miles(miles);
        }
        fixture.insert_id(db).await
    }

    #[tokio::test]
    async fn missing_vehicle_is_domain_not_found() {
        let db = test_db().await;
        assert!(matches!(
            calculate_reminders(&db, 999).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn warranty_flag_is_absent_without_fields_and_reflects_date_bound() {
        let db = test_db().await;

        // No warranty fields → no flag.
        let plain = seed_vehicle(&db, None, None).await;
        assert!(
            calculate_reminders(&db, plain)
                .await
                .unwrap()
                .warranty
                .is_none()
        );

        // Date bound still in the future → possibly covered.
        let covered = seed_vehicle(&db, Some("2099-01-01"), None).await;
        let w = calculate_reminders(&db, covered)
            .await
            .unwrap()
            .warranty
            .unwrap();
        assert!(w.possibly_covered);
        assert_eq!(w.expires_on, Some(date("2099-01-01")));

        // Date bound in the past, no mileage bound → not covered.
        let expired = seed_vehicle(&db, Some("2020-01-01"), None).await;
        let w = calculate_reminders(&db, expired)
            .await
            .unwrap()
            .warranty
            .unwrap();
        assert!(!w.possibly_covered);
    }

    #[tokio::test]
    async fn warranty_mileage_bound_covers_until_estimate_passes_it() {
        let db = test_db().await;
        // Expired date but a live mileage bound: EITHER bound suffices.
        let vid = seed_vehicle(&db, Some("2020-01-01"), Some(60_000)).await;
        let now = days_ago(0);
        mileage_log::ActiveModel {
            vehicle_id: Set(vid),
            mileage: Set(50_000),
            recorded_at: Set(now.into()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();

        let resp = calculate_reminders(&db, vid).await.unwrap();
        assert_eq!(resp.estimated_mileage, 50_000);
        assert!(resp.warranty.unwrap().possibly_covered);

        // Same bounds but the odometer is already past → not covered.
        let past = seed_vehicle(&db, Some("2020-01-01"), Some(40_000)).await;
        let now = days_ago(0);
        mileage_log::ActiveModel {
            vehicle_id: Set(past),
            mileage: Set(50_000),
            recorded_at: Set(now.into()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        assert!(
            !calculate_reminders(&db, past)
                .await
                .unwrap()
                .warranty
                .unwrap()
                .possibly_covered
        );
    }

    // The first car is past its warranty date and under its mileage limit, so
    // its warranty is over although the looser flag still reads true.
    #[tokio::test]
    async fn warranty_reports_each_bound_and_ends_at_the_first_one_passed() {
        let db = test_db().await;
        let today = date("2026-11-24");
        let reading = |vehicle_id: i32, mileage: i32| mileage_log::ActiveModel {
            vehicle_id: Set(vehicle_id),
            mileage: Set(mileage),
            recorded_at: Set(date("2026-11-24")),
            ..Default::default()
        };

        let old = seed_vehicle(&db, Some("2020-06-30"), Some(60_000)).await;
        reading(old, 48_500).insert(&db).await.unwrap();
        let w = calculate_reminders_on(&db, old, today)
            .await
            .unwrap()
            .warranty
            .unwrap();
        assert!(w.possibly_covered);
        assert!(!w.bounds.in_force);
        assert_eq!(w.bounds.date_passed, Some(true));
        assert_eq!(w.bounds.days_left, Some(0));
        assert_eq!(w.bounds.mileage_passed, Some(false));
        assert_eq!(w.bounds.miles_left, Some(11_500));

        let young = seed_vehicle(&db, Some("2026-12-24"), Some(60_000)).await;
        reading(young, 48_500).insert(&db).await.unwrap();
        let w = calculate_reminders_on(&db, young, today)
            .await
            .unwrap()
            .warranty
            .unwrap();
        assert!(w.possibly_covered);
        assert!(w.bounds.in_force);
        assert_eq!(w.bounds.days_left, Some(30));
        assert_eq!(w.bounds.miles_left, Some(11_500));

        let driven = seed_vehicle(&db, Some("2026-12-24"), Some(40_000)).await;
        reading(driven, 48_500).insert(&db).await.unwrap();
        let w = calculate_reminders_on(&db, driven, today)
            .await
            .unwrap()
            .warranty
            .unwrap();
        assert!(w.possibly_covered);
        assert!(!w.bounds.in_force);
        assert_eq!(w.bounds.mileage_passed, Some(true));
        assert_eq!(w.bounds.date_passed, Some(false));
    }

    #[tokio::test]
    async fn warranty_serializes_flat_with_null_for_a_bound_the_vehicle_lacks() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, Some("2026-12-24"), None).await;
        let w = calculate_reminders_on(&db, vid, date("2026-11-24"))
            .await
            .unwrap()
            .warranty;
        assert_eq!(
            serde_json::to_value(&w).unwrap(),
            serde_json::json!({
                "expires_on": "2026-12-24",
                "expires_miles": null,
                "possibly_covered": true,
                "in_force": true,
                "date_passed": false,
                "mileage_passed": null,
                "days_left": 30,
                "miles_left": null,
                "judged_at_miles": null
            })
        );
    }

    #[tokio::test]
    async fn an_item_inside_its_warning_window_is_due_soon() {
        let db = test_db().await;
        let vid = seed_vehicle(&db, None, None).await;
        let today = crate::services::today();
        let item = maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(vid)),
            name: Set("Wipers".into()),
            interval_months: Set(Some(12)),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        // Serviced 350 days ago: due in about 15 days, inside the 30-day default.
        let svc = service_record::ActiveModel {
            vehicle_id: Set(vid),
            service_date: Set(today - chrono::Duration::days(350)),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        service_schedule_link::ActiveModel {
            service_record_id: Set(svc.id),
            schedule_item_id: Set(item.id),
        }
        .insert(&db)
        .await
        .unwrap();

        let resp = calculate_reminders(&db, vid).await.unwrap();
        assert_eq!(resp.reminders[0].status, DueStatus::DueSoon);
        assert_eq!(resp.reminders[0].trigger, Some(Trigger::Time));
    }

    #[test]
    fn zero_remaining_is_due_soon_and_only_a_negative_remainder_is_overdue() {
        assert_eq!(DueStatus::judge(0, 1000), DueStatus::DueSoon);
        assert_eq!(DueStatus::judge(0, 0), DueStatus::DueSoon);
        assert_eq!(DueStatus::judge(0, -1), DueStatus::DueSoon);
        assert_eq!(DueStatus::judge(-1, 1000), DueStatus::Overdue);
        assert_eq!(DueStatus::judge(1000, 1000), DueStatus::DueSoon);
        assert_eq!(DueStatus::judge(1001, 1000), DueStatus::NotDue);
    }

    #[test]
    fn a_trigger_names_the_reading_with_the_overall_status() {
        use DueStatus::{DueSoon, NotDue, Overdue};
        // Mileage is due soon and time is overdue, so time drives the status.
        assert_eq!(
            Trigger::of(Some(DueSoon), Some(Overdue)),
            Some(Trigger::Time)
        );
        assert_eq!(
            Trigger::of(Some(Overdue), Some(DueSoon)),
            Some(Trigger::Mileage)
        );
        assert_eq!(
            Trigger::of(Some(DueSoon), Some(DueSoon)),
            Some(Trigger::Both)
        );
        assert_eq!(
            Trigger::of(Some(Overdue), Some(Overdue)),
            Some(Trigger::Both)
        );
        assert_eq!(
            Trigger::of(Some(NotDue), Some(DueSoon)),
            Some(Trigger::Time)
        );
        assert_eq!(
            Trigger::of(Some(DueSoon), Some(NotDue)),
            Some(Trigger::Mileage)
        );
        assert_eq!(Trigger::of(Some(NotDue), Some(NotDue)), None);
        assert_eq!(Trigger::of(Some(DueSoon), None), Some(Trigger::Mileage));
        assert_eq!(Trigger::of(None, Some(Overdue)), Some(Trigger::Time));
        assert_eq!(Trigger::of(None, Some(NotDue)), None);
        assert_eq!(Trigger::of(None, None), None);
    }

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn odometer_on_interpolates_between_readings_and_drifts_past_them() {
        let readings = [(day("2020-01-01"), 10_000), (day("2020-01-11"), 11_000)];
        assert_eq!(
            odometer_on(day("2020-01-01"), &readings, 50.0),
            Some(10_000)
        );
        assert_eq!(
            odometer_on(day("2020-01-06"), &readings, 50.0),
            Some(10_500)
        );
        assert_eq!(
            odometer_on(day("2020-01-21"), &readings, 50.0),
            Some(11_500)
        );
        assert_eq!(odometer_on(day("2019-12-22"), &readings, 50.0), Some(9_500));
        assert_eq!(odometer_on(day("2019-01-01"), &readings, 50.0), Some(0));
        assert_eq!(odometer_on(day("2020-01-06"), &[], 50.0), None);
    }

    #[tokio::test]
    async fn a_service_with_no_odometer_reading_still_restarts_a_mileage_interval() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date("2017-03-05")
            .purchase_mileage(40)
            .insert_id(&db)
            .await;
        mileage_log::ActiveModel {
            vehicle_id: Set(vid),
            mileage: Set(64_000),
            recorded_at: Set(days_ago(0).into()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        let item = maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(vid)),
            name: Set("Spark plugs".into()),
            interval_miles: Set(Some(60_000)),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        assert_eq!(
            calculate_reminders(&db, vid).await.unwrap().reminders[0].status,
            DueStatus::Overdue
        );

        // The invoice had no odometer reading on it.
        let svc = service_record::ActiveModel {
            vehicle_id: Set(vid),
            service_date: Set(days_ago(0)),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        service_schedule_link::ActiveModel {
            service_record_id: Set(svc.id),
            schedule_item_id: Set(item.id),
        }
        .insert(&db)
        .await
        .unwrap();

        let plugs = &calculate_reminders(&db, vid).await.unwrap().reminders[0];
        assert_eq!(plugs.status, DueStatus::NotDue);
        assert_eq!(plugs.due_at_miles, Some(124_000));
    }

    async fn log_reading_at(db: &DatabaseConnection, vehicle_id: i32, at: &str, miles: i32) {
        mileage_log::ActiveModel {
            vehicle_id: Set(vehicle_id),
            mileage: Set(miles),
            recorded_at: Set(date(at)),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn readings_dated_ahead_never_hide_the_last_reading() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        log_reading_at(&db, vid, "2026-11-13 08:00:00", 61_000).await;
        let ahead = usize::try_from(RATE_WINDOW_READINGS).unwrap() + 5;
        for day in date::<NaiveDate>("2026-11-14").iter_days().take(ahead) {
            log_reading_at(&db, vid, &day.to_string(), 99_000).await;
        }

        let last = last_reading(&db, vid, date("2026-11-13")).await.unwrap();

        assert_eq!(last, Some((61_000, date("2026-11-13"))));
    }

    #[tokio::test]
    async fn the_last_reading_and_the_estimate_come_from_one_read_as_they_do_apart() {
        let db = test_db().await;
        let today = date("2026-11-13");
        let bare = VehicleFixture::new().insert_id(&db).await;
        let driven = VehicleFixture::new().insert_id(&db).await;
        log_reading_at(&db, driven, "2026-09-01", 58_000).await;
        log_reading_at(&db, driven, "2026-11-01", 61_000).await;
        log_reading_at(&db, driven, "2026-12-01", 99_000).await;

        for vid in [bare, driven] {
            let v = vehicle::Entity::find_by_id(vid)
                .one(&db)
                .await
                .unwrap()
                .unwrap();
            let (last, estimate) = last_reading_and_estimate(&db, &v, today).await.unwrap();
            assert_eq!(last, last_reading(&db, vid, today).await.unwrap());
            assert_eq!(
                estimate,
                estimate_mileage(&db, vid, &v, today).await.unwrap()
            );
        }
        let v = vehicle::Entity::find_by_id(driven)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let (last, (estimated, ..)) = last_reading_and_estimate(&db, &v, today).await.unwrap();
        assert_eq!(last, Some((61_000, date("2026-11-01"))));
        assert!((61_500..61_700).contains(&estimated), "{estimated}");
    }

    // The timed reading is the higher one, so the rule that a reading with no
    // time of day is the end of its day decides, and the higher reading does
    // not.
    #[tokio::test]
    async fn a_date_only_reading_is_later_than_a_timed_one_on_its_day() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        log_reading_at(&db, vid, "2026-11-10 09:00:00", 61_500).await;
        log_reading_at(&db, vid, "2026-11-10", 61_050).await;

        let last = last_reading(&db, vid, date("2026-11-13")).await.unwrap();

        assert_eq!(last, Some((61_050, date("2026-11-10"))));
    }

    async fn log_reading(db: &DatabaseConnection, vehicle_id: i32, age_days: i64, miles: i32) {
        mileage_log::ActiveModel {
            vehicle_id: Set(vehicle_id),
            mileage: Set(miles),
            recorded_at: Set(days_ago(age_days).into()),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap();
    }

    async fn wipers_every_12_months(db: &DatabaseConnection, vehicle_id: i32) {
        maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(vehicle_id)),
            name: Set("Wipers".into()),
            interval_months: Set(Some(12)),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap();
    }

    // With no purchase date and no service, the car's model year is the
    // earliest the work can have been done.
    #[tokio::test]
    async fn a_time_item_with_no_purchase_date_is_measured_from_the_model_year() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        vehicle::ActiveModel {
            id: Set(vid),
            year: Set(Some(2017)),
            ..Default::default()
        }
        .update(&db)
        .await
        .unwrap();
        wipers_every_12_months(&db, vid).await;

        let wipers = &calculate_reminders(&db, vid).await.unwrap().reminders[0];
        assert_eq!(wipers.due_at_date, Some(day("2018-01-01")));
        assert_eq!(wipers.status, DueStatus::Overdue);
        assert_eq!(wipers.baseline, Baseline::None);
    }

    #[tokio::test]
    async fn a_time_item_with_no_date_to_measure_from_has_no_due_date() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        wipers_every_12_months(&db, vid).await;

        let wipers = &calculate_reminders(&db, vid).await.unwrap().reminders[0];
        assert_eq!(wipers.due_at_date, None);
        assert_eq!(wipers.days_remaining, None);
        assert_eq!(wipers.trigger, None);
    }

    // A reading with no time of day is stored as text that sorts before a
    // timed reading of the same day, and the odometer only climbs.
    #[tokio::test]
    async fn the_highest_of_a_days_readings_is_the_latest() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let today = crate::services::today();
        for (recorded_at, miles) in [
            (
                crate::dates::DayOrTime::Time(today.and_hms_opt(8, 0, 0).unwrap()),
                50_000,
            ),
            (crate::dates::DayOrTime::Day(today), 50_400),
        ] {
            mileage_log::ActiveModel {
                vehicle_id: Set(vid),
                mileage: Set(miles),
                recorded_at: Set(recorded_at),
                ..Default::default()
            }
            .insert(&db)
            .await
            .unwrap();
        }
        let v = vehicle::Entity::find_by_id(vid)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let (estimated, ..) = estimate_mileage(&db, vid, &v, today).await.unwrap();
        assert_eq!(estimated, 50_400);
    }

    async fn vehicle_bought_2017(db: &DatabaseConnection) -> i32 {
        VehicleFixture::new()
            .purchase_date("2017-03-05")
            .purchase_mileage(40)
            .insert_id(db)
            .await
    }

    #[expect(clippy::cast_precision_loss, reason = "a day count in the thousands")]
    fn days_since_purchase() -> f64 {
        (crate::services::today() - day("2017-03-05")).num_days() as f64
    }

    #[tokio::test]
    async fn close_together_readings_measure_the_rate_from_the_purchase() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        log_reading(&db, vid, 2, 64_000).await;
        log_reading(&db, vid, 0, 64_000).await;

        let v = vehicle::Entity::find_by_id(vid)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let (estimated, _, rate, _) = estimate_mileage(&db, vid, &v, crate::services::today())
            .await
            .unwrap();
        let expected = 63_960.0 / days_since_purchase();
        assert!(
            (rate - expected).abs() < 0.5,
            "rate {rate}, expected {expected}"
        );
        assert_eq!(estimated, 64_000);
    }

    #[tokio::test]
    async fn a_mileage_item_approaches_due_at_the_purchase_anchored_rate() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        log_reading(&db, vid, 2, 64_000).await;
        log_reading(&db, vid, 0, 64_000).await;
        let item = maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(vid)),
            name: Set("Oil".into()),
            interval_miles: Set(Some(10_000)),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        // Last done at 54,500, so due at 64,500: 500 miles away.
        let svc = service_record::ActiveModel {
            vehicle_id: Set(vid),
            service_date: Set(days_ago(300)),
            mileage: Set(Some(54_500)),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        service_schedule_link::ActiveModel {
            service_record_id: Set(svc.id),
            schedule_item_id: Set(item.id),
        }
        .insert(&db)
        .await
        .unwrap();

        let resp = calculate_reminders(&db, vid).await.unwrap();
        assert!(resp.avg_daily_miles > 10.0, "rate {}", resp.avg_daily_miles);
        assert_eq!(resp.reminders[0].status, DueStatus::DueSoon);
        assert_eq!(resp.reminders[0].miles_remaining, Some(500));
    }

    #[tokio::test]
    async fn an_item_exactly_at_its_due_mileage_is_due_soon() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        log_reading(&db, vid, 2, 64_000).await;
        log_reading(&db, vid, 0, 64_000).await;
        let item = maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(vid)),
            name: Set("Oil".into()),
            interval_miles: Set(Some(10_000)),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        // The last service was at 54,000, so the item is due at 64,000, which
        // is today's reading.
        let svc = service_record::ActiveModel {
            vehicle_id: Set(vid),
            service_date: Set(days_ago(300)),
            mileage: Set(Some(54_000)),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        service_schedule_link::ActiveModel {
            service_record_id: Set(svc.id),
            schedule_item_id: Set(item.id),
        }
        .insert(&db)
        .await
        .unwrap();

        let resp = calculate_reminders(&db, vid).await.unwrap();
        assert_eq!(resp.reminders[0].miles_remaining, Some(0));
        assert_eq!(resp.reminders[0].status, DueStatus::DueSoon);
        assert_eq!(resp.reminders[0].trigger, Some(Trigger::Mileage));
    }

    #[tokio::test]
    async fn a_window_spanning_ninety_days_keeps_its_own_rate() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        log_reading(&db, vid, 90, 60_000).await;
        log_reading(&db, vid, 0, 60_900).await;

        let v = vehicle::Entity::find_by_id(vid)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let (_, _, rate, _) = estimate_mileage(&db, vid, &v, crate::services::today())
            .await
            .unwrap();
        assert!((rate - 10.0).abs() < 1e-9, "rate {rate}");
    }

    #[tokio::test]
    async fn an_older_reading_outside_the_window_anchors_the_rate() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        // 49 readings on today's date plus one the day before fill the
        // window of 50; the reading 400 days back lies outside it.
        log_reading(&db, vid, 400, 50_000).await;
        log_reading(&db, vid, 1, 60_000).await;
        for _ in 0..49 {
            log_reading(&db, vid, 0, 60_000).await;
        }

        let v = vehicle::Entity::find_by_id(vid)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let (_, _, rate, _) = estimate_mileage(&db, vid, &v, crate::services::today())
            .await
            .unwrap();
        assert!((rate - 10_000.0 / 400.0).abs() < 1e-9, "rate {rate}");
    }

    #[tokio::test]
    async fn two_same_day_readings_without_purchase_data_give_a_zero_rate() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        log_reading(&db, vid, 0, 50_000).await;
        log_reading(&db, vid, 0, 50_400).await;

        let v = vehicle::Entity::find_by_id(vid)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let (estimated, _, rate, _) = estimate_mileage(&db, vid, &v, crate::services::today())
            .await
            .unwrap();
        assert!(rate.abs() < f64::EPSILON, "rate {rate}");
        assert_eq!(estimated, 50_400);
    }

    #[tokio::test]
    async fn one_reading_with_purchase_data_measures_from_the_purchase() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        log_reading(&db, vid, 0, 64_000).await;

        let v = vehicle::Entity::find_by_id(vid)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let (_, _, rate, _) = estimate_mileage(&db, vid, &v, crate::services::today())
            .await
            .unwrap();
        let expected = 63_960.0 / days_since_purchase();
        assert!(
            (rate - expected).abs() < 0.5,
            "rate {rate}, expected {expected}"
        );
    }

    #[tokio::test]
    async fn one_reading_without_purchase_data_gives_a_zero_rate() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        log_reading(&db, vid, 0, 64_000).await;

        let v = vehicle::Entity::find_by_id(vid)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let (_, _, rate, _) = estimate_mileage(&db, vid, &v, crate::services::today())
            .await
            .unwrap();
        assert!(rate.abs() < f64::EPSILON, "rate {rate}");
    }

    #[test]
    fn daily_rate_is_zero_for_a_zero_day_span_and_a_falling_odometer() {
        let start = (day("2020-01-01"), 1_000);
        assert!(daily_rate(start, (day("2020-01-01"), 5_000)).abs() < f64::EPSILON);
        assert!(daily_rate(start, (day("2019-12-31"), 5_000)).abs() < f64::EPSILON);
        assert!(daily_rate(start, (day("2020-01-11"), 500)).abs() < f64::EPSILON);
        assert!((daily_rate(start, (day("2020-01-11"), 1_500)) - 50.0).abs() < 1e-9);
    }

    async fn seed_monthly_item(db: &DatabaseConnection, vehicle_id: i32, name: &str) -> i32 {
        maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(vehicle_id)),
            name: Set(name.into()),
            interval_months: Set(Some(12)),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap()
        .id
    }

    #[tokio::test]
    async fn every_overdue_or_due_soon_item_is_offered_as_one_shop_trip() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date(&days_ago(3_000))
            .insert_id(&db)
            .await;
        for name in ["Brake fluid", "Cabin filter", "Spark plugs"] {
            seed_monthly_item(&db, vid, name).await;
        }

        let resp = calculate_reminders(&db, vid).await.unwrap();
        assert_eq!(resp.bundle_suggestions.len(), 1, "{resp:?}");
        let bundle = &resp.bundle_suggestions[0];
        let mut names: Vec<&str> = bundle.items.iter().map(|i| i.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, vec!["Brake fluid", "Cabin filter", "Spark plugs"]);
        assert!(bundle.items.iter().all(|i| i.status == DueStatus::Overdue));
        assert!(bundle.reason.contains('3'), "{}", bundle.reason);
    }

    // An overdue registration renewal is paperwork: it is not a shop trip,
    // but the waiting list and the forecast still hold it.
    #[tokio::test]
    async fn a_renewal_stays_out_of_the_shop_trip_and_in_the_waiting_list_and_forecast() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date(&days_ago(3_000))
            .insert_id(&db)
            .await;
        seed_monthly_item(&db, vid, "Brake fluid").await;
        let registration = seed_monthly_item(&db, vid, "Registration").await;
        maintenance_schedule_item::ActiveModel {
            id: Set(registration),
            is_renewal: Set(true),
            est_cost_cents: Set(Some(18_500)),
            ..Default::default()
        }
        .update(&db)
        .await
        .unwrap();

        let today = crate::services::today();
        let resp = calculate_reminders_on(&db, vid, today).await.unwrap();
        crate::test_support::assert_empty(&resp.bundle_suggestions);
        assert_eq!(resp.reminders.len(), 2);

        let waiting = crate::services::waiting::waiting(&db, vid, today)
            .await
            .unwrap();
        assert!(
            waiting.maintenance.iter().any(|m| m.name == "Registration"),
            "{:?}",
            waiting
                .maintenance
                .iter()
                .map(|m| &m.name)
                .collect::<Vec<_>>()
        );
        let backlog = crate::services::upcoming::planned_work(&db, vid, today)
            .await
            .unwrap();
        let forecast = crate::services::budget::forecast_from(
            &resp,
            &backlog,
            &[],
            today,
            crate::services::budget::Horizon::default(),
        );
        assert!(
            forecast
                .lines
                .iter()
                .any(|l| l.label.contains("Registration")),
            "{:?}",
            forecast.lines
        );
    }

    #[tokio::test]
    async fn one_due_item_is_not_a_bundle() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_date(&days_ago(3_000))
            .insert_id(&db)
            .await;
        seed_monthly_item(&db, vid, "Brake fluid").await;

        let resp = calculate_reminders(&db, vid).await.unwrap();
        assert!(resp.bundle_suggestions.is_empty());
    }

    #[tokio::test]
    async fn a_reminder_says_what_its_due_point_was_measured_from() {
        let db = test_db().await;
        let dated = VehicleFixture::new()
            .purchase_date(&days_ago(3_000))
            .insert_id(&db)
            .await;
        let serviced = seed_monthly_item(&db, dated, "Serviced").await;
        seed_monthly_item(&db, dated, "Never serviced").await;
        let svc = service_record::ActiveModel {
            vehicle_id: Set(dated),
            service_date: Set(days_ago(100)),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        service_schedule_link::ActiveModel {
            service_record_id: Set(svc.id),
            schedule_item_id: Set(serviced),
        }
        .insert(&db)
        .await
        .unwrap();

        let resp = calculate_reminders(&db, dated).await.unwrap();
        let baseline = |name: &str| {
            resp.reminders
                .iter()
                .find(|r| r.schedule_item.name == name)
                .unwrap()
                .baseline
        };
        assert_eq!(baseline("Serviced"), Baseline::LastService);
        assert_eq!(baseline("Never serviced"), Baseline::Purchase);

        let undated = VehicleFixture::new().insert_id(&db).await;
        seed_monthly_item(&db, undated, "Never serviced").await;
        let resp = calculate_reminders(&db, undated).await.unwrap();
        assert_eq!(resp.reminders[0].baseline, Baseline::None);
        let json = serde_json::to_value(&resp.reminders[0]).unwrap();
        assert_eq!(json["baseline"], "none");
    }

    // A purchase mileage alone gives a monthly item nothing to count from.
    #[tokio::test]
    async fn a_baseline_is_purchase_only_when_the_purchase_gives_what_the_item_counts_from() {
        let db = test_db().await;
        let vid = VehicleFixture::new()
            .purchase_mileage(30_000)
            .insert_id(&db)
            .await;
        seed_monthly_item(&db, vid, "Wipers").await;
        maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(vid)),
            name: Set("Oil".into()),
            interval_miles: Set(Some(10_000)),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();

        let resp = calculate_reminders(&db, vid).await.unwrap();
        let baseline = |name: &str| {
            resp.reminders
                .iter()
                .find(|r| r.schedule_item.name == name)
                .unwrap()
                .baseline
        };
        assert_eq!(baseline("Wipers"), Baseline::None);
        assert_eq!(baseline("Oil"), Baseline::Purchase);
    }

    async fn estimate_today(db: &DatabaseConnection, vid: i32) -> i32 {
        let v = vehicle::Entity::find_by_id(vid)
            .one(db)
            .await
            .unwrap()
            .unwrap();
        estimate_mileage(db, vid, &v, crate::services::today())
            .await
            .unwrap()
            .0
    }

    async fn log_at(db: &DatabaseConnection, vid: i32, at: crate::dates::DayOrTime, miles: i32) {
        mileage_log::ActiveModel {
            vehicle_id: Set(vid),
            mileage: Set(miles),
            recorded_at: Set(at),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap();
    }

    // The owner mistypes a reading and logs the right one a minute later.
    #[tokio::test]
    async fn a_later_timed_reading_corrects_an_earlier_one_of_the_same_day() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let today = crate::services::today();
        let at = |h, m| crate::dates::DayOrTime::Time(today.and_hms_opt(h, m, 0).unwrap());
        log_at(&db, vid, at(9, 0), 540_000).await;
        log_at(&db, vid, at(9, 1), 54_000).await;
        assert_eq!(estimate_today(&db, vid).await, 54_000);
    }

    // A service whose date was mistyped a year ahead logs such a reading.
    #[tokio::test]
    async fn a_reading_dated_after_today_does_not_start_the_estimate() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let today = crate::services::today();
        log_at(&db, vid, today.into(), 54_000).await;
        log_at(
            &db,
            vid,
            (today + chrono::Duration::days(300)).into(),
            61_000,
        )
        .await;
        assert_eq!(estimate_today(&db, vid).await, 54_000);

        // Nor does it place a service that has no reading of its own.
        let v = vehicle::Entity::find_by_id(vid)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            dated_readings(&db, &v, today).await.unwrap(),
            vec![(today, 54_000)]
        );
    }

    // A renewal the owner gave a due date on `stated_on`, on a car bought in
    // 2017.
    async fn renewal(
        db: &DatabaseConnection,
        vid: i32,
        (months, miles): (Option<i32>, Option<i32>),
        due_on: &str,
        stated_on: &str,
    ) -> i32 {
        maintenance_schedule_item::ActiveModel {
            vehicle_id: Set(Some(vid)),
            name: Set("Registration".into()),
            interval_months: Set(months),
            interval_miles: Set(miles),
            next_due_on: Set(Some(day(due_on))),
            next_due_stated_on: Set(Some(day(stated_on))),
            enabled: Set(true),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap()
        .id
    }

    async fn renewed_on(db: &DatabaseConnection, vid: i32, item: i32, on: &str, miles: i32) {
        let svc = service_record::ActiveModel {
            vehicle_id: Set(vid),
            service_date: Set(day(on)),
            mileage: Set(Some(miles)),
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

    // The owner states `due_on` for the item on `on`.
    async fn restate(db: &DatabaseConnection, vid: i32, item: i32, due_on: &str, on: &str) {
        crate::services::schedule::update_for_vehicle_on(
            db,
            vid,
            item,
            crate::inputs::schedule::UpdateScheduleItem {
                next_due_on: Some(Some(day(due_on))),
                ..Default::default()
            },
            day(on),
        )
        .await
        .unwrap();
    }

    const RENEWAL_TODAY: &str = "2026-12-02";
    const YEARLY: (Option<i32>, Option<i32>) = (Some(12), None);

    async fn renewal_reminder(db: &DatabaseConnection, vid: i32) -> ReminderStatus {
        calculate_reminders_on(db, vid, day(RENEWAL_TODAY))
            .await
            .unwrap()
            .reminders
            .remove(0)
    }

    #[tokio::test]
    async fn a_stated_date_ahead_with_no_service_is_the_due_date() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        renewal(&db, vid, YEARLY, "2027-03-31", "2026-12-01").await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, Some(day("2027-03-31")));
        assert_eq!(r.stated_due_on, Some(day("2027-03-31")));
        assert_eq!(r.baseline, Baseline::Purchase);
        assert_eq!(r.status, DueStatus::NotDue);
        assert_eq!(r.days_remaining, Some(119));
    }

    #[tokio::test]
    async fn a_stated_date_passed_with_no_service_is_overdue() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        renewal(&db, vid, YEARLY, "2026-11-15", "2026-06-01").await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, Some(day("2026-11-15")));
        assert_eq!(r.stated_due_on, Some(day("2026-11-15")));
        assert_eq!(r.status, DueStatus::Overdue);
        assert_eq!(r.trigger, Some(Trigger::Time));
    }

    #[tokio::test]
    async fn a_service_dated_before_the_stated_day_keeps_the_stated_date() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        let item = renewal(&db, vid, YEARLY, "2027-03-31", "2026-12-01").await;
        // A backfilled invoice from a cycle before the date was stated.
        renewed_on(&db, vid, item, "2026-11-30", 59_000).await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, Some(day("2027-03-31")));
        assert_eq!(r.stated_due_on, Some(day("2027-03-31")));
        assert_eq!(r.baseline, Baseline::LastService);
        assert_eq!(
            r.last_service.as_ref().map(|s| s.date),
            Some(day("2026-11-30"))
        );
    }

    #[tokio::test]
    async fn a_service_dated_the_stated_day_keeps_next_years_expiry() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        // The owner renews and states the new expiry on the same day.
        let item = renewal(&db, vid, YEARLY, "2027-11-30", "2026-11-20").await;
        renewed_on(&db, vid, item, "2026-11-20", 60_000).await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, Some(day("2027-11-30")));
        assert_eq!(r.stated_due_on, Some(day("2027-11-30")));
    }

    // The owner adds the item with the current card's expiry and records
    // today's renewal in the same session.
    #[tokio::test]
    async fn a_service_dated_the_stated_day_renews_a_near_expiry() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        let item = renewal(&db, vid, YEARLY, "2026-12-15", "2026-11-20").await;
        renewed_on(&db, vid, item, "2026-11-20", 60_000).await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, Some(day("2027-11-20")));
        assert_eq!(r.stated_due_on, None);
    }

    // Half of twelve months after the service is the last date it renews.
    #[tokio::test]
    async fn a_same_day_service_renews_a_date_up_to_half_an_interval_out() {
        let db = test_db().await;
        for (due, holds) in [("2027-05-20", false), ("2027-05-21", true)] {
            let vid = vehicle_bought_2017(&db).await;
            let item = renewal(&db, vid, YEARLY, due, "2026-11-20").await;
            renewed_on(&db, vid, item, "2026-11-20", 60_000).await;
            let r = renewal_reminder(&db, vid).await;
            assert_eq!(r.stated_due_on.is_some(), holds, "{due}");
        }
    }

    // Half of one month is 15 days.
    #[tokio::test]
    async fn half_of_an_odd_interval_keeps_its_half_month() {
        let db = test_db().await;
        for (due, holds) in [("2026-12-05", false), ("2026-12-06", true)] {
            let vid = vehicle_bought_2017(&db).await;
            let item = renewal(&db, vid, (Some(1), None), due, "2026-11-20").await;
            renewed_on(&db, vid, item, "2026-11-20", 60_000).await;
            let r = renewal_reminder(&db, vid).await;
            assert_eq!(r.stated_due_on.is_some(), holds, "{due}");
        }
    }

    // The warning window reaches past the last day a date can hold, so the
    // same-day service renews any stated date.
    #[tokio::test]
    async fn a_warning_window_too_long_for_a_date_renews_every_stated_date() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        let item = renewal(&db, vid, (None, None), "2027-11-20", "2026-11-20").await;
        maintenance_schedule_item::Entity::update_many()
            .col_expr(
                maintenance_schedule_item::Column::WarningDays,
                sea_orm::sea_query::Expr::value(i32::MAX),
            )
            .exec(&db)
            .await
            .unwrap();
        renewed_on(&db, vid, item, "2026-11-20", 60_000).await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.stated_due_on, None);
    }

    #[tokio::test]
    async fn with_no_interval_a_same_day_service_renews_a_date_within_the_warning() {
        let db = test_db().await;
        for (due, holds) in [("2026-12-20", false), ("2026-12-21", true)] {
            let vid = vehicle_bought_2017(&db).await;
            let item = renewal(&db, vid, (None, None), due, "2026-11-20").await;
            renewed_on(&db, vid, item, "2026-11-20", 60_000).await;
            let r = renewal_reminder(&db, vid).await;
            assert_eq!(r.stated_due_on.is_some(), holds, "{due}");
            assert_eq!(r.due_at_date.is_some(), holds, "{due}");
        }
    }

    #[tokio::test]
    async fn a_service_after_the_stated_day_counts_from_the_service() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        let item = renewal(&db, vid, YEARLY, "2027-01-15", "2026-10-01").await;
        renewed_on(&db, vid, item, "2026-11-20", 60_000).await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, Some(day("2027-11-20")));
        assert_eq!(r.baseline, Baseline::LastService);
        assert_eq!(r.stated_due_on, None);
        assert_eq!(r.status, DueStatus::NotDue);
    }

    #[tokio::test]
    async fn a_date_stated_after_a_late_renewal_is_the_due_date() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        let item = renewal(&db, vid, YEARLY, "2026-03-31", "2026-01-10").await;
        renewed_on(&db, vid, item, "2026-04-05", 55_000).await;
        assert_eq!(
            renewal_reminder(&db, vid).await.due_at_date,
            Some(day("2027-04-05"))
        );

        restate(&db, vid, item, "2027-03-31", "2026-04-06").await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, Some(day("2027-03-31")));
        assert_eq!(r.stated_due_on, Some(day("2027-03-31")));
    }

    #[tokio::test]
    async fn a_date_restated_after_an_early_renewal_applies_again() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        let item = renewal(&db, vid, YEARLY, "2027-01-15", "2026-10-01").await;
        renewed_on(&db, vid, item, "2026-11-20", 60_000).await;
        restate(&db, vid, item, "2028-01-15", "2026-11-21").await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, Some(day("2028-01-15")));
        assert_eq!(r.stated_due_on, Some(day("2028-01-15")));
    }

    #[tokio::test]
    async fn a_stated_date_with_no_interval_reads_no_due_date_once_satisfied() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        let item = renewal(&db, vid, (None, None), "2026-12-20", "2026-11-01").await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, Some(day("2026-12-20")));
        assert_eq!(r.status, DueStatus::DueSoon);

        renewed_on(&db, vid, item, "2026-11-25", 60_000).await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, None);
        assert_eq!(r.baseline, Baseline::LastService);
        assert_eq!(r.status, DueStatus::NotDue);
    }

    #[tokio::test]
    async fn a_stated_date_leaves_the_mileage_judgment_alone() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        let item = renewal(&db, vid, (Some(12), Some(5000)), "2027-03-31", "2026-02-01").await;
        renewed_on(&db, vid, item, "2026-01-10", 60_000).await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.due_at_date, Some(day("2027-03-31")));
        assert_eq!(r.due_at_miles, Some(65_000));
        assert_eq!(r.stated_due_on, Some(day("2027-03-31")));
        assert_eq!(r.baseline, Baseline::LastService);
    }

    #[tokio::test]
    async fn a_stated_date_with_no_history_reads_the_baseline_as_before() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        renewal(&db, vid, (Some(12), Some(5000)), "2027-03-31", "2026-12-01").await;
        let r = renewal_reminder(&db, vid).await;
        assert_eq!(r.baseline, Baseline::None);
        assert_eq!(r.stated_due_on, Some(day("2027-03-31")));
        assert_eq!(r.due_at_date, r.stated_due_on);
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json["stated_due_on"], "2027-03-31");
        assert_eq!(json["baseline"], "none");
    }

    #[tokio::test]
    async fn a_reminder_with_no_stated_date_leaves_the_key_out() {
        let db = test_db().await;
        let vid = vehicle_bought_2017(&db).await;
        let item = renewal(&db, vid, YEARLY, "2027-01-15", "2026-10-01").await;
        renewed_on(&db, vid, item, "2026-11-20", 60_000).await;
        let json = serde_json::to_value(renewal_reminder(&db, vid).await).unwrap();
        assert!(json.get("stated_due_on").is_none(), "{json}");
    }
}
