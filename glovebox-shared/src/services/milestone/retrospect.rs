//! A milestone the car has passed, read back from the services and their
//! schedule links: which items of the mark's package a service did, and at
//! what odometer.

use chrono::NaiveDate;
use sea_orm::*;
use serde::Serialize;

use super::{MILESTONE_STEP_MILES, label, last_mark};
use crate::{
    entities::{maintenance_schedule_item, service_record, vehicle},
    error::{DomainError, DomainResult},
    services::{costs, reminders, schedule, vehicle as vehicle_svc},
};

/// How many passed marks [`passed_marks`] lists at most.
pub const PASSED_MARKS_SHOWN: usize = 10;

crate::vocab::vocabulary! {
    /// What the records say about one item at a passed mark.
    // No column stores these texts.
    pub enum SlotResult {
        // A service that did the item reads inside the mark's window.
        Done => "done",
        // The records reach both edges of the window, no service in it did
        // the item, and every service that did the item has an odometer.
        NotDone => "not_done",
        // No service in the window did the item, and the records start after
        // its lower edge, end before its upper edge, or hold a service of the
        // item that no reading can place.
        NoRecord => "no_record",
    }
}

/// A milestone the car has passed, with each item of its package and the
/// service that did it.
#[derive(Debug, Serialize, Clone)]
pub struct MilestoneRetrospect {
    pub vehicle_id: i32,
    pub vehicle_name: String,
    /// A multiple of [`MILESTONE_STEP_MILES`] the car has reached.
    pub mark_miles: i32,
    /// The milestone's name, such as `60k service`.
    pub name: String,
    /// The first recorded reading at or above the mark, by which the car had
    /// passed it. None when every recorded reading is below the mark.
    pub passed_by: Option<PassedBy>,
    /// The odometer reading the vehicle's records start at: the earliest
    /// dated of its service mileages, logged readings and dated purchase
    /// reading, up to the day asked about. None with none of them.
    pub records_start_miles: Option<i32>,
    /// The highest of the same readings. A projected mileage does not count.
    /// None with none of them.
    pub records_end_miles: Option<i32>,
    /// The tracked items the manufacturer recommends whose mileage interval
    /// divides the mark, by name.
    pub factory_items: Vec<RetrospectItem>,
    /// The other tracked items whose mileage interval divides the mark.
    pub other_items: Vec<RetrospectItem>,
    /// The names of the tracked items counted only by time, which have no
    /// slot at a mileage and are not judged.
    pub time_only_items: Vec<String>,
    /// How many services that did a listed item have no odometer reading and
    /// none the dated readings can estimate, so they count toward no slot.
    pub unplaced_services: usize,
}

/// The recorded reading by which the car had passed a mark.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
pub struct PassedBy {
    /// The day of the reading.
    pub day: NaiveDate,
    /// The odometer reading, at or above the mark.
    pub miles: i32,
}

/// One item of a passed milestone.
#[derive(Debug, Serialize, Clone)]
pub struct RetrospectItem {
    pub schedule_item_id: i32,
    pub name: String,
    /// The item's current mileage interval, which divides the mark.
    pub interval_miles: i32,
    pub result: SlotResult,
    /// The service nearest the mark inside its window. Set exactly when
    /// `result` is `done`.
    pub service: Option<SlotService>,
}

/// The service that did an item for a passed mark.
#[derive(Debug, Serialize, Clone)]
pub struct SlotService {
    pub service_id: i32,
    pub service_date: NaiveDate,
    /// The service's mileage, or the odometer the dated readings put on its
    /// date when it has none.
    pub odometer: i32,
    /// True when `odometer` was estimated from the dated readings.
    pub odometer_is_estimate: bool,
    /// The odometer minus the mark: negative before the mark.
    pub miles_from_mark: i32,
    /// How many other services inside the same window did the item.
    pub others_in_window: usize,
}

impl SlotService {
    /// Says how far from the mark the service read: `5,000 mi early`,
    /// `at the mark` or `3,000 mi late`.
    #[must_use]
    pub fn distance_text(&self) -> String {
        let miles = reminders::miles_label(self.miles_from_mark.saturating_abs());
        match self.miles_from_mark {
            0 => "at the mark".to_owned(),
            d if d < 0 => format!("{miles} mi early"),
            _ => format!("{miles} mi late"),
        }
    }

    /// The odometer with the service's day, such as `59,900 mi on
    /// 2026-11-01`, and `about 59,900 mi on 2026-11-01 (estimated)` for an
    /// estimate.
    #[must_use]
    pub fn odometer_text(&self) -> String {
        let text = reminders::reading_text(self.odometer, self.service_date);
        if self.odometer_is_estimate {
            format!("about {text} (estimated)")
        } else {
            text
        }
    }

    /// Says how many other services in the window did the item, such as
    /// `and 1 more`, or none when there are none.
    #[must_use]
    pub fn others_text(&self) -> Option<String> {
        (self.others_in_window > 0).then(|| format!("and {} more", self.others_in_window))
    }
}

/// How many items of a passed mark read each result.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
pub struct ResultCounts {
    pub done: usize,
    pub not_done: usize,
    pub no_record: usize,
}

impl MilestoneRetrospect {
    fn all_items(&self) -> impl Iterator<Item = &RetrospectItem> {
        self.factory_items.iter().chain(&self.other_items)
    }

    /// Counts the factory and other items by result, whether or not a reply
    /// lists them.
    #[must_use]
    pub fn counts(&self) -> ResultCounts {
        let count = |result| self.all_items().filter(|i| i.result == result).count();
        ResultCounts {
            done: count(SlotResult::Done),
            not_done: count(SlotResult::NotDone),
            no_record: count(SlotResult::NoRecord),
        }
    }

    /// One line counting the results, such as `7 done, 1 not done, 2 with no
    /// record`, leaving out a result no item has. With no item listed it
    /// says no item's interval divides the mark.
    #[must_use]
    pub fn summary(&self) -> String {
        let counts = self.counts();
        let parts: Vec<String> = [
            (counts.done, "done"),
            (counts.not_done, "not done"),
            (counts.no_record, "with no record"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
        if parts.is_empty() {
            format!(
                "No tracked item has a mileage interval that divides {} mi.",
                reminders::miles_label(self.mark_miles)
            )
        } else {
            parts.join(", ")
        }
    }

    /// Says when the car passed the mark, such as `by 2026-11-01, at 60,400
    /// mi`, or none when no recorded reading is at or above it.
    #[must_use]
    pub fn passed_text(&self) -> Option<String> {
        let PassedBy { day, miles } = self.passed_by?;
        Some(format!(
            "by {}, at {} mi",
            crate::services::date_label(day),
            reminders::miles_label(miles)
        ))
    }

    fn no_record_items(&self) -> impl Iterator<Item = &RetrospectItem> {
        self.all_items()
            .filter(|i| i.result == SlotResult::NoRecord)
    }

    /// Says where the records start, such as `The records start at 55,600
    /// mi.`, when an item reads `no_record` because the records start after
    /// its window's lower edge. With no recorded reading at all it says so.
    /// None when no item reads `no_record` for that reason.
    #[must_use]
    pub fn records_start_note(&self) -> Option<String> {
        let mark = self.mark_miles;
        let explains = self.no_record_items().any(|i| {
            self.records_start_miles
                .is_none_or(|start| !reaches_lower_edge(start, mark, i.interval_miles))
        });
        if !explains {
            return None;
        }
        Some(match self.records_start_miles {
            Some(start) => format!("The records start at {} mi.", reminders::miles_label(start)),
            None => "No service, logged reading or dated purchase records the odometer.".to_owned(),
        })
    }

    /// Says where the records end, such as `The last recorded reading is
    /// 59,900 mi.`, when an item reads `no_record` because the highest
    /// recorded reading is below its window's upper edge. None when no item
    /// reads `no_record` for that reason, or when there is no recorded
    /// reading, which [`Self::records_start_note`] reports.
    #[must_use]
    pub fn records_end_note(&self) -> Option<String> {
        let end = self.records_end_miles?;
        let mark = self.mark_miles;
        self.no_record_items()
            .any(|i| !reaches_upper_edge(end, mark, i.interval_miles))
            .then(|| {
                format!(
                    "The last recorded reading is {} mi.",
                    reminders::miles_label(end)
                )
            })
    }

    /// Says which items counted only by time are left out, or none when
    /// there are none.
    #[must_use]
    pub fn time_only_note(&self) -> Option<String> {
        let names = &self.time_only_items;
        let (final_name, earlier) = names.split_last()?;
        Some(if earlier.is_empty() {
            format!("1 item is counted only by time and is not shown: {final_name}.")
        } else {
            format!(
                "{} items are counted only by time and are not shown: {} and {final_name}.",
                names.len(),
                earlier.join(", ")
            )
        })
    }

    /// Says how many services count toward no slot because their odometer is
    /// unknown, or none when every service was placed.
    #[must_use]
    pub fn unplaced_note(&self) -> Option<String> {
        match self.unplaced_services {
            0 => None,
            1 => Some(
                "1 service of these items has no odometer reading to place it, so it is not \
                 counted."
                    .to_owned(),
            ),
            n => Some(format!(
                "{n} services of these items have no odometer reading to place them, so they are \
                 not counted."
            )),
        }
    }
}

/// The passed marks worth listing for a car that has reached
/// `reached_miles` and whose recorded readings run from `records_start_miles`
/// to `records_end_miles`, newest first and at most [`PASSED_MARKS_SHOWN`] of
/// them, for a page that links them. [`all_passed_marks`] has the whole list.
#[must_use]
pub fn passed_marks(
    reached_miles: i32,
    records_start_miles: Option<i32>,
    records_end_miles: Option<i32>,
) -> Vec<i32> {
    let mut marks = all_passed_marks(reached_miles, records_start_miles, records_end_miles);
    marks.truncate(PASSED_MARKS_SHOWN);
    marks
}

/// Every passed mark worth reading for a car that has reached
/// `reached_miles` and whose recorded readings run from `records_start_miles`
/// to `records_end_miles`, newest first. The oldest is the first multiple of
/// [`MILESTONE_STEP_MILES`] at or above the start minus one step. The newest
/// is the first multiple at or above the end, listed only when
/// `reached_miles` has passed it, else the last multiple `reached_miles` has
/// passed. A car with no recorded reading lists none.
#[must_use]
pub fn all_passed_marks(
    reached_miles: i32,
    records_start_miles: Option<i32>,
    records_end_miles: Option<i32>,
) -> Vec<i32> {
    let (Some(reached), Some(start), Some(end)) = (
        last_mark(reached_miles),
        records_start_miles,
        records_end_miles,
    ) else {
        return Vec::new();
    };
    let step = MILESTONE_STEP_MILES;
    // The first multiple at or above `start - step` is one step below the
    // first multiple at or above `start`.
    let first = Ord::max((start + step - 1).div_euclid(step) - 1, 1);
    let last = Ord::min(reached / step, (end + step - 1).div_euclid(step));
    (first..=last).rev().map(|n| n * step).collect()
}

/// The passed marks of vehicle `v` as of `today`, as [`passed_marks`] lists
/// them, given `estimate`, the mileage [`reminders::estimate_mileage`]
/// projects. A car in the garage has reached the larger of `estimate` and its
/// highest recorded reading. An archived car has reached the larger of its
/// sale mileage (else its purchase mileage) and its highest recorded reading,
/// and `estimate` is ignored.
pub(crate) async fn passed_marks_of(
    db: &impl ConnectionTrait,
    v: &vehicle::Model,
    estimate: i32,
    today: NaiveDate,
) -> DomainResult<Vec<i32>> {
    let points = record_points(db, v, today).await?;
    Ok(passed_marks(
        reached_from(v, estimate, &points),
        records_start(&points),
        records_end(&points),
    ))
}

// The record points of a passed mark are the ones `costs` counts plus the
// purchase reading, when the car has both a purchase date and a purchase
// mileage, as `reminders::dated_readings` counts it. `costs` leaves the
// purchase out because it divides money by the miles since the first record,
// while a car owned since new has records that reach back to its purchase.
// A point dated after `today` is left out, as the estimate leaves it out.
async fn record_points(
    db: &impl ConnectionTrait,
    v: &vehicle::Model,
    today: NaiveDate,
) -> DomainResult<Vec<(NaiveDate, i32)>> {
    let mut points = costs::record_points(db, v.id).await?;
    if let (Some(day), Some(miles)) = (v.purchase_date, v.purchase_mileage) {
        points.push((day, miles));
    }
    points.retain(|(day, _)| *day <= today);
    Ok(points)
}

// The records start at the earliest dated point, the lower reading of two on
// that day. A lower reading dated later is a mistyped one, and counting from
// it would call a mark before the records `not_done`.
fn records_start(points: &[(NaiveDate, i32)]) -> Option<i32> {
    points.iter().min().map(|(_, miles)| *miles)
}

// The records end at the highest reading.
fn records_end(points: &[(NaiveDate, i32)]) -> Option<i32> {
    points.iter().map(|(_, m)| *m).max()
}

// A sold car is driven by someone else, so its projection says nothing about
// the records.
fn reached_from(v: &vehicle::Model, estimate: i32, points: &[(NaiveDate, i32)]) -> i32 {
    let base = if v.archived_at.is_some() {
        v.sold_mileage.or(v.purchase_mileage)
    } else {
        Some(estimate)
    };
    base.into_iter()
        .chain(points.iter().map(|(_, m)| *m))
        .max()
        .unwrap_or(0)
}

// This is the one statement of the slot rule. An item with interval `i` has a
// slot at every multiple of `i`, and a service counts toward the slot nearest
// its odometer.
// A reading exactly halfway between two slots counts toward the earlier one,
// so the window of the slot at `mark` is (mark - i/2, mark + i/2]. Doubling
// keeps an odd interval exact.
fn in_window(odometer: i32, mark: i32, interval: i32) -> bool {
    let doubled = 2 * (i64::from(odometer) - i64::from(mark));
    -i64::from(interval) < doubled && doubled <= i64::from(interval)
}

// The records reach a window's lower edge when they start at or before it.
fn reaches_lower_edge(records_start: i32, mark: i32, interval: i32) -> bool {
    2 * i64::from(records_start) <= 2 * i64::from(mark) - i64::from(interval)
}

// The records reach a window's upper edge when a recorded reading is at or
// past it. A projected mileage does not count, because the records say
// nothing about the miles past their highest reading.
fn reaches_upper_edge(records_end: i32, mark: i32, interval: i32) -> bool {
    2 * i64::from(records_end) >= 2 * i64::from(mark) + i64::from(interval)
}

/// Reads the milestone at `mark_miles` for vehicle `vehicle_id` back from its
/// services, as of `today`.
///
/// The items are the vehicle's tracked schedule items, dismissed ones left
/// out, whose current mileage interval divides the mark. Each reads `done`
/// when a service that did it reads inside the mark's window, `not_done`
/// when the recorded readings reach both edges of the window, none does and
/// every service of the item has an odometer, and `no_record` otherwise. The
/// recorded readings are the service mileages, the logged readings and the
/// purchase reading when it has a date, each dated on or before `today`.
///
/// # Errors
/// `NotFound` for a vehicle that does not exist, and `Invalid` for a mark
/// that is not a positive multiple of [`MILESTONE_STEP_MILES`] or that the
/// car has not reached. A car in the garage has reached the larger of its
/// estimated mileage and its highest recorded reading, and an archived car
/// the larger of its sale mileage (else its purchase mileage) and its highest
/// recorded reading.
pub async fn retrospect(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    mark_miles: i32,
    today: NaiveDate,
) -> DomainResult<MilestoneRetrospect> {
    load(db, vehicle_id, today).await?.judge(mark_miles)
}

/// Reads every mark of vehicle `vehicle_id` that [`all_passed_marks`] lists,
/// as [`retrospect`] reads each one, newest mark first. The list is not cut
/// to [`PASSED_MARKS_SHOWN`]. A car with no passed mark gives an empty list.
///
/// # Errors
/// `NotFound` for a vehicle that does not exist.
pub async fn passed_milestones(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    today: NaiveDate,
) -> DomainResult<Vec<MilestoneRetrospect>> {
    let data = load(db, vehicle_id, today).await?;
    let marks = all_passed_marks(data.reached, data.records_start, data.records_end);
    marks.into_iter().map(|mark| data.judge(mark)).collect()
}

// Everything a passed mark is judged from that does not depend on the mark,
// so a list of marks loads it once.
struct Loaded {
    vehicle: vehicle::Model,
    points: Vec<(NaiveDate, i32)>,
    records_start: Option<i32>,
    records_end: Option<i32>,
    reached: i32,
    // The tracked items with a mileage interval, by name.
    mileage_items: Vec<(maintenance_schedule_item::Model, i32)>,
    time_only_items: Vec<String>,
    // The (service, item) pairs of every item in `mileage_items`.
    links: Vec<(i32, i32)>,
    placed: Vec<Placed>,
}

async fn load(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    today: NaiveDate,
) -> DomainResult<Loaded> {
    let vehicle = vehicle_svc::require(db, vehicle_id).await?;
    let points = record_points(db, &vehicle, today).await?;
    let (estimate, _, avg_daily, _) =
        reminders::estimate_mileage(db, vehicle_id, &vehicle, today).await?;
    let reached = reached_from(&vehicle, estimate, &points);
    let (records_start, records_end) = (records_start(&points), records_end(&points));

    let mut mileage_items = Vec::new();
    let mut time_only_items = Vec::new();
    for item in schedule::resolve(db, vehicle_id)
        .await?
        .into_iter()
        .map(|r| r.effective_item)
        // A renewal is paperwork, so it is no part of a milestone's package.
        .filter(|item| !item.is_renewal)
    {
        match item.interval_miles.filter(|i| *i > 0) {
            Some(i) => mileage_items.push((item, i)),
            None if item.interval_months.is_some_and(|m| m > 0) => {
                time_only_items.push(item.name.clone());
            }
            None => {}
        }
    }
    mileage_items.sort_by_key(|(i, _)| schedule::name_key(&i.name));
    time_only_items.sort_by_key(|n| schedule::name_key(n));

    let item_ids: Vec<i32> = mileage_items.iter().map(|(i, _)| i.id).collect();
    let links = schedule::links_to_items(db, vehicle_id, &item_ids).await?;
    let placed = place_services(db, &vehicle, today, avg_daily, &links).await?;
    Ok(Loaded {
        vehicle,
        points,
        records_start,
        records_end,
        reached,
        mileage_items,
        time_only_items,
        links,
        placed,
    })
}

impl Loaded {
    // Judges the milestone at `mark_miles` from what was loaded.
    fn judge(&self, mark_miles: i32) -> DomainResult<MilestoneRetrospect> {
        if mark_miles <= 0 || mark_miles % MILESTONE_STEP_MILES != 0 {
            return Err(DomainError::invalid(
                "mark",
                format!(
                    "{} mi is not a milestone; a milestone is a multiple of {} mi",
                    reminders::miles_label(mark_miles),
                    reminders::miles_label(MILESTONE_STEP_MILES)
                ),
            ));
        }
        if mark_miles > self.reached {
            return Err(DomainError::invalid(
                "mark",
                format!(
                    "the car has not reached {} mi; it is at about {} mi",
                    reminders::miles_label(mark_miles),
                    reminders::miles_label(self.reached)
                ),
            ));
        }
        let package: Vec<&(maintenance_schedule_item::Model, i32)> = self
            .mileage_items
            .iter()
            .filter(|(_, i)| mark_miles % i == 0)
            .collect();
        let (records_start_miles, records_end_miles) = (self.records_start, self.records_end);
        let mut factory_items = Vec::new();
        let mut other_items = Vec::new();
        for (item, interval) in &package {
            let row = judge(
                item,
                *interval,
                mark_miles,
                (records_start_miles, records_end_miles),
                &self.links,
                &self.placed,
            );
            if item.is_factory_recommended == Some(true) {
                factory_items.push(row);
            } else {
                other_items.push(row);
            }
        }
        let passed_by = self
            .points
            .iter()
            .filter(|(_, m)| *m >= mark_miles)
            .min()
            .map(|&(day, miles)| PassedBy { day, miles });
        Ok(MilestoneRetrospect {
            vehicle_id: self.vehicle.id,
            vehicle_name: self.vehicle.name.clone(),
            mark_miles,
            name: label(mark_miles),
            passed_by,
            records_start_miles,
            records_end_miles,
            factory_items,
            other_items,
            time_only_items: self.time_only_items.clone(),
            unplaced_services: self.unplaced_count(&package),
        })
    }

    // How many services of the package's items no reading can place.
    fn unplaced_count(&self, package: &[&(maintenance_schedule_item::Model, i32)]) -> usize {
        let ids: Vec<i32> = package.iter().map(|(i, _)| i.id).collect();
        self.placed
            .iter()
            .filter(|p| p.odometer.is_none())
            .filter(|p| {
                self.links
                    .iter()
                    .any(|(service, item)| *service == p.id && ids.contains(item))
            })
            .count()
    }
}

/// A linked service with the odometer it is judged at.
struct Placed {
    id: i32,
    date: NaiveDate,
    /// None when the service has no mileage and no reading can place it.
    odometer: Option<i32>,
    is_estimate: bool,
}

// Loads every linked service in one query and gives each an odometer. The
// dated readings are loaded only when a service has no mileage of its own,
// as the reminders do.
async fn place_services(
    db: &impl ConnectionTrait,
    v: &vehicle::Model,
    today: NaiveDate,
    avg_daily: f64,
    links: &[(i32, i32)],
) -> DomainResult<Vec<Placed>> {
    let service_ids =
        crate::services::dedup_ids(&links.iter().map(|(s, _)| *s).collect::<Vec<_>>());
    if service_ids.is_empty() {
        return Ok(Vec::new());
    }
    let services = service_record::Entity::find()
        .filter(service_record::Column::Id.is_in(service_ids))
        .filter(service_record::Column::VehicleId.eq(v.id))
        .filter(service_record::Column::ServiceDate.lte(today))
        .all(db)
        .await?;
    // A service or a purchase dated after `today` is left out, as its record
    // point is.
    let mut readings = if services.iter().any(|s| s.mileage.is_none()) {
        reminders::dated_readings(db, v, today).await?
    } else {
        Vec::new()
    };
    readings.retain(|(day, _)| *day <= today);
    Ok(services
        .iter()
        .map(|s| {
            let estimate = || reminders::odometer_on(s.service_date, &readings, avg_daily);
            Placed {
                id: s.id,
                date: s.service_date,
                odometer: s.mileage.or_else(estimate),
                is_estimate: s.mileage.is_none(),
            }
        })
        .collect())
}

fn judge(
    item: &maintenance_schedule_item::Model,
    interval: i32,
    mark: i32,
    (records_start, records_end): (Option<i32>, Option<i32>),
    links: &[(i32, i32)],
    placed: &[Placed],
) -> RetrospectItem {
    let linked: Vec<&Placed> = links
        .iter()
        .filter(|(_, item_id)| *item_id == item.id)
        .filter_map(|(service_id, _)| placed.iter().find(|p| p.id == *service_id))
        .collect();
    let mut inside: Vec<(&Placed, i32)> = linked
        .iter()
        .filter_map(|p| Some((*p, p.odometer?)))
        .filter(|(_, odometer)| in_window(*odometer, mark, interval))
        .collect();
    // The service nearest the mark sorts first, and of two as near, the
    // earlier one does.
    inside.sort_by_key(|(p, odometer)| ((odometer - mark).abs(), *odometer, p.date, p.id));
    let service = inside.first().map(|(p, odometer)| SlotService {
        service_id: p.id,
        service_date: p.date,
        odometer: *odometer,
        odometer_is_estimate: p.is_estimate,
        miles_from_mark: odometer - mark,
        others_in_window: inside.len() - 1,
    });
    // A linked service no reading can place may have done the item inside
    // the window, so the records cannot say it was not done.
    let unplaced = linked.iter().any(|p| p.odometer.is_none());
    let result = if service.is_some() {
        SlotResult::Done
    } else if !unplaced
        && records_start.is_some_and(|start| reaches_lower_edge(start, mark, interval))
        && records_end.is_some_and(|end| reaches_upper_edge(end, mark, interval))
    {
        SlotResult::NotDone
    } else {
        SlotResult::NoRecord
    };
    RetrospectItem {
        schedule_item_id: item.id,
        name: item.name.clone(),
        interval_miles: interval,
        result,
        service,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        inputs::{schedule::NewScheduleItem, vehicle::VehicleSale},
        services::{
            milestone::fixtures::{car, item, log, service, today},
            model_template,
        },
        test_support::{VehicleFixture, assert_empty, date, test_db},
    };

    async fn read(db: &DatabaseConnection, v: i32, mark: i32) -> MilestoneRetrospect {
        retrospect(db, v, mark, today()).await.unwrap()
    }

    fn only(r: &MilestoneRetrospect) -> &RetrospectItem {
        assert_eq!(r.factory_items.len(), 1, "{r:?}");
        &r.factory_items[0]
    }

    fn done(r: &MilestoneRetrospect) -> &SlotService {
        let row = only(r);
        assert_eq!(row.result, SlotResult::Done, "{row:?}");
        row.service.as_ref().unwrap()
    }

    #[tokio::test]
    async fn a_service_before_the_mark_reads_done_early() {
        let db = test_db().await;
        let v = car(&db).await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        let s = service(&db, v, "2025-05-01", Some(58_000), &[oil]).await;

        let r = read(&db, v, 60_000).await;
        let found = done(&r);
        assert_eq!(found.service_id, s);
        assert_eq!(found.miles_from_mark, -2_000);
        assert_eq!(found.distance_text(), "2,000 mi early");
        assert_eq!(found.odometer_text(), "58,000 mi on 2025-05-01");
        assert_eq!(found.others_text(), None);
        assert_eq!(r.name, "60k service");
        assert_eq!(r.summary(), "1 done");
    }

    #[tokio::test]
    async fn a_service_after_the_mark_reads_done_late_and_one_at_it_reads_at_the_mark() {
        let db = test_db().await;
        let v = car(&db).await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        service(&db, v, "2025-08-01", Some(63_000), &[oil]).await;
        service(&db, v, "2026-03-01", Some(70_000), &[oil]).await;

        assert_eq!(
            done(&read(&db, v, 60_000).await).distance_text(),
            "3,000 mi late"
        );
        assert_eq!(
            done(&read(&db, v, 70_000).await).distance_text(),
            "at the mark"
        );
    }

    // The tie rule: a reading exactly halfway between two slots counts toward
    // the earlier one.
    #[tokio::test]
    async fn a_service_exactly_halfway_counts_toward_the_earlier_slot() {
        let db = test_db().await;
        let v = car(&db).await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        service(&db, v, "2025-01-01", Some(55_000), &[oil]).await;
        service(&db, v, "2026-01-01", Some(65_000), &[oil]).await;

        assert_eq!(done(&read(&db, v, 50_000).await).miles_from_mark, 5_000);
        let at_60k = read(&db, v, 60_000).await;
        assert_eq!(done(&at_60k).miles_from_mark, 5_000);
        assert_eq!(done(&at_60k).others_in_window, 0);
        assert!(in_window(55_001, 60_000, 10_000));
        assert!(!in_window(55_000, 60_000, 10_000));
        assert!(in_window(65_000, 60_000, 10_000));
    }

    #[tokio::test]
    async fn a_skipped_item_reads_not_done() {
        let db = test_db().await;
        let v = car(&db).await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        service(&db, v, "2024-06-01", Some(44_000), &[oil]).await;

        let r = read(&db, v, 60_000).await;
        assert_eq!(only(&r).result, SlotResult::NotDone);
        assert!(only(&r).service.is_none());
        assert_eq!(r.summary(), "1 not done");
        assert_eq!(r.records_start_note(), None);
        assert_eq!(r.records_end_note(), None);
    }

    // The readings stop at 52,000 mi, and the projection alone carries the
    // car past 70,000, so the records say nothing about the 60k or 70k
    // windows.
    #[tokio::test]
    async fn a_mark_reached_only_by_projection_reads_no_record() {
        let db = test_db().await;
        let v = VehicleFixture::new()
            .purchase_date("2023-01-01")
            .purchase_mileage(30_000)
            .insert_id(&db)
            .await;
        log(&db, v, 40_000, "2024-01-01").await;
        log(&db, v, 52_000, "2025-01-01").await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        service(&db, v, "2024-06-01", Some(44_000), &[oil]).await;

        for mark in [50_000, 60_000, 70_000] {
            let r = read(&db, v, mark).await;
            assert_eq!(only(&r).result, SlotResult::NoRecord, "{mark}");
            assert_eq!(r.records_start_note(), None, "{mark}");
            assert_eq!(
                r.records_end_note().as_deref(),
                Some("The last recorded reading is 52,000 mi."),
                "{mark}"
            );
        }
        assert_eq!(read(&db, v, 70_000).await.passed_by, None);
        // The vehicle's History page stops at 60k, the first mark at or above the
        // last reading, although the 70k page opens. It starts at 20k, one
        // step below the purchase reading of 30,000.
        let detail = crate::services::vehicle_detail::history(&db, v, today())
            .await
            .unwrap();
        assert_eq!(
            detail.passed_marks,
            [60_000, 50_000, 40_000, 30_000, 20_000]
        );
    }

    // The 70k oil window runs to 75,000, past the highest reading of 72,000,
    // so the 70k oil change is not judged yet.
    #[tokio::test]
    async fn a_window_ending_past_the_highest_reading_reads_no_record() {
        let db = test_db().await;
        let v = car(&db).await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        service(&db, v, "2024-06-01", Some(44_000), &[oil]).await;

        let r = read(&db, v, 70_000).await;
        assert_eq!(only(&r).result, SlotResult::NoRecord);
        assert_eq!(
            r.records_end_note().as_deref(),
            Some("The last recorded reading is 72,000 mi.")
        );
        assert!(!reaches_upper_edge(72_499, 70_000, 5_000));
        assert!(reaches_upper_edge(72_500, 70_000, 5_000));
    }

    #[tokio::test]
    async fn a_window_before_or_across_the_start_of_the_records_reads_no_record() {
        let db = test_db().await;
        let v = car(&db).await;
        item(&db, v, "Oil", Some(10_000)).await;

        // The 30k window ends before the records start at 40,000, and the
        // 40k window starts before them.
        for mark in [30_000, 40_000] {
            let r = read(&db, v, mark).await;
            assert_eq!(only(&r).result, SlotResult::NoRecord, "{mark}");
            assert_eq!(r.records_start_miles, Some(40_000));
            assert_eq!(
                r.records_start_note().as_deref(),
                Some("The records start at 40,000 mi."),
                "{mark}"
            );
            assert_eq!(r.records_end_note(), None, "{mark}");
        }
        assert_eq!(
            only(&read(&db, v, 50_000).await).result,
            SlotResult::NotDone
        );
        assert_eq!(read(&db, v, 40_000).await.summary(), "1 with no record");
    }

    #[tokio::test]
    async fn two_services_in_one_window_show_the_nearest_and_count_the_other() {
        let db = test_db().await;
        let v = car(&db).await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        service(&db, v, "2025-03-01", Some(57_000), &[oil]).await;
        let near = service(&db, v, "2025-07-01", Some(61_000), &[oil]).await;

        let r = read(&db, v, 60_000).await;
        let found = done(&r);
        assert_eq!(found.service_id, near);
        assert_eq!(found.others_in_window, 1);
        assert_eq!(found.others_text().as_deref(), Some("and 1 more"));
    }

    #[tokio::test]
    async fn a_service_with_no_mileage_is_placed_by_the_readings() {
        let db = test_db().await;
        let v = car(&db).await;
        log(&db, v, 60_000, "2025-06-01").await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        service(&db, v, "2025-06-01", None, &[oil]).await;

        let r = read(&db, v, 60_000).await;
        let found = done(&r);
        assert!(found.odometer_is_estimate);
        assert_eq!(found.odometer, 60_000);
        assert_eq!(
            found.odometer_text(),
            "about 60,000 mi on 2025-06-01 (estimated)"
        );
        assert_eq!(r.unplaced_note(), None);
    }

    // Only the services of the mark's own items count as unplaced: a service
    // of an item whose interval does not divide the mark is none of its
    // package.
    #[tokio::test]
    async fn an_unplaced_service_of_an_item_outside_the_package_is_not_counted() {
        let db = test_db().await;
        let v = VehicleFixture::new()
            .purchase_mileage(75_000)
            .insert_id(&db)
            .await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        let filter = item(&db, v, "Filter", Some(7_000)).await;
        service(&db, v, "2025-05-01", None, &[oil]).await;
        service(&db, v, "2025-06-01", None, &[filter]).await;

        assert_eq!(read(&db, v, 60_000).await.unplaced_services, 1);
        assert_eq!(read(&db, v, 70_000).await.unplaced_services, 2);
    }

    #[tokio::test]
    async fn a_service_no_reading_can_place_counts_toward_no_slot() {
        let db = test_db().await;
        // The car has a purchase mileage but no purchase date, no logged
        // reading and no service mileage, so nothing dates a reading.
        let v = VehicleFixture::new()
            .purchase_mileage(65_000)
            .insert_id(&db)
            .await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        service(&db, v, "2025-05-01", None, &[oil]).await;

        let r = read(&db, v, 60_000).await;
        assert_eq!(r.unplaced_services, 1);
        assert_eq!(
            r.unplaced_note().as_deref(),
            Some(
                "1 service of these items has no odometer reading to place it, so it is not \
                 counted."
            )
        );
        assert_eq!(only(&r).result, SlotResult::NoRecord);
        assert_eq!(r.records_start_miles, None);
        assert_eq!(
            r.records_start_note().as_deref(),
            Some("No service, logged reading or dated purchase records the odometer.")
        );
        assert_eq!(r.records_end_note(), None);
    }

    #[tokio::test]
    async fn items_counted_only_by_time_are_named_and_not_judged() {
        let db = test_db().await;
        let v = car(&db).await;
        item(&db, v, "Wipers", None).await;
        item(&db, v, "Brake fluid", None).await;
        item(&db, v, "Oil", Some(10_000)).await;
        // A 20,000-mile interval does not divide 70,000.
        item(&db, v, "Air filter", Some(20_000)).await;

        let r = read(&db, v, 70_000).await;
        assert_eq!(only(&r).name, "Oil");
        assert_eq!(r.time_only_items, ["Brake fluid", "Wipers"]);
        assert_eq!(
            r.time_only_note().as_deref(),
            Some("2 items are counted only by time and are not shown: Brake fluid and Wipers.")
        );
    }

    #[tokio::test]
    async fn a_dismissed_item_is_left_out_and_others_split_by_the_factory_flag() {
        let db = test_db().await;
        let v = car(&db).await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        let input = NewScheduleItem {
            name: "Alignment".into(),
            interval_miles: Some(30_000),
            is_factory_recommended: Some(false),
            ..Default::default()
        };
        schedule::create_for_vehicle(&db, v, input).await.unwrap();
        let plugs = item(&db, v, "Plugs", Some(60_000)).await;
        schedule::dismiss_for_vehicle(&db, v, plugs, None)
            .await
            .unwrap();

        let r = read(&db, v, 60_000).await;
        assert_eq!(only(&r).schedule_item_id, oil);
        let others: Vec<&str> = r.other_items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(others, ["Alignment"]);
    }

    // ADR-0020: a link to the inherited row counts toward the vehicle's own
    // copy of the item.
    #[tokio::test]
    async fn a_service_linked_to_the_inherited_item_counts_toward_the_vehicles_copy() {
        let db = test_db().await;
        let template = model_template::list(&db)
            .await
            .unwrap()
            .into_iter()
            .find(|t| t.model.as_deref() == Some("Golf GTI"))
            .unwrap();
        let v = VehicleFixture::new()
            .model_template_id(template.id)
            .purchase_date("2023-01-01")
            .purchase_mileage(30_000)
            .insert_id(&db)
            .await;
        log(&db, v, 72_000, "2026-11-01").await;
        let oil_id = |items: Vec<schedule::ResolvedScheduleItem>| {
            items
                .into_iter()
                .find(|r| r.effective_item.name == "Oil & Filter Change")
                .unwrap()
                .effective_item
                .id
        };
        let inherited = oil_id(schedule::resolve(&db, v).await.unwrap());
        let s = service(&db, v, "2025-06-01", Some(59_500), &[inherited]).await;
        let input = NewScheduleItem {
            name: "oil & filter change".into(),
            est_cost_cents: Some(9_000),
            ..Default::default()
        };
        let copy = schedule::create_for_vehicle(&db, v, input)
            .await
            .unwrap()
            .id;
        assert_ne!(copy, inherited);

        let r = read(&db, v, 60_000).await;
        let oil = r
            .factory_items
            .iter()
            .find(|i| i.schedule_item_id == copy)
            .expect("the copy is in the 60k package");
        assert_eq!(oil.service.as_ref().map(|s| s.service_id), Some(s));
    }

    #[tokio::test]
    async fn a_mark_off_the_grid_or_not_reached_is_refused() {
        let db = test_db().await;
        let v = car(&db).await;
        for mark in [65_000, 0, -10_000] {
            let err = retrospect(&db, v, mark, today()).await.unwrap_err();
            assert!(matches!(err, DomainError::Invalid { .. }), "{mark}: {err}");
        }
        // On the day of the last reading the car reads exactly 72,000 mi.
        let err = retrospect(&db, v, 80_000, date("2026-11-01"))
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "mark: the car has not reached 80,000 mi; it is at about 72,000 mi"
        );
        assert!(retrospect(&db, v, 70_000, today()).await.is_ok());
    }

    #[tokio::test]
    async fn another_vehicle_is_not_found() {
        let db = test_db().await;
        car(&db).await;
        let err = retrospect(&db, 999, 60_000, today()).await.unwrap_err();
        assert!(matches!(err, DomainError::NotFound(_)), "{err}");
    }

    #[tokio::test]
    async fn an_archived_car_reaches_its_sale_mileage_and_projects_nothing() {
        let db = test_db().await;
        let v = car(&db).await;
        let sale = VehicleSale {
            sold_date: Some(date("2026-11-02")),
            sold_price_cents: None,
            sold_mileage: Some(81_000),
        };
        vehicle_svc::archive(&db, v, sale).await.unwrap();
        let archived = vehicle_svc::require(&db, v).await.unwrap();
        // Years later the readings would project far past the sale.
        let later = date("2030-01-01");
        let (estimate, _, _, _) = reminders::estimate_mileage(&db, v, &archived, later)
            .await
            .unwrap();
        assert!(estimate > 90_000, "{estimate}");
        let points = costs::record_points(&db, v).await.unwrap();
        assert_eq!(reached_from(&archived, estimate, &points), 81_000);
        assert!(retrospect(&db, v, 80_000, later).await.is_ok());
        assert!(retrospect(&db, v, 90_000, later).await.is_err());
    }

    #[tokio::test]
    async fn the_passed_by_day_is_the_first_record_at_or_above_the_mark() {
        let db = test_db().await;
        let v = car(&db).await;
        log(&db, v, 60_400, "2025-07-01").await;
        log(&db, v, 61_000, "2025-08-01").await;

        let r = read(&db, v, 60_000).await;
        let by = PassedBy {
            day: date("2025-07-01"),
            miles: 60_400,
        };
        assert_eq!(r.passed_by, Some(by));
        assert_eq!(
            r.passed_text().as_deref(),
            Some("by 2025-07-01, at 60,400 mi")
        );
        assert_eq!(
            r.summary(),
            "No tracked item has a mileage interval that divides 60,000 mi."
        );
    }

    #[test]
    fn passed_marks_list_newest_first_up_to_the_cap() {
        let marks = |reached| passed_marks(reached, Some(0), Some(reached));
        assert_empty(&marks(9_999));
        assert_eq!(marks(32_000), [30_000, 20_000, 10_000]);
        let many = marks(205_000);
        assert_eq!(many.len(), PASSED_MARKS_SHOWN);
        assert_eq!(many.first(), Some(&200_000));
        assert_eq!(many.last(), Some(&110_000));
        assert_empty(&marks(-5));
    }

    // The oldest mark listed is the first multiple at or above the start of
    // the records minus one step.
    #[test]
    fn passed_marks_start_one_step_below_the_records() {
        let marks = |reached, start| passed_marks(reached, Some(start), Some(reached));
        assert_eq!(
            marks(72_000, 40_000),
            [70_000, 60_000, 50_000, 40_000, 30_000]
        );
        assert_eq!(marks(72_000, 40_001), [70_000, 60_000, 50_000, 40_000]);
        assert_eq!(marks(62_000, 55_600), [60_000, 50_000]);
        assert_eq!(marks(32_000, 5_000), [30_000, 20_000, 10_000]);
        assert_empty(&passed_marks(130_000, None, None));
    }

    // The newest mark listed is the first multiple at or above the highest
    // recorded reading, and only once the car has passed it.
    #[test]
    fn passed_marks_end_at_the_first_mark_past_the_records() {
        let marks = |reached, end| passed_marks(reached, Some(52_000), Some(end));
        assert_eq!(marks(81_800, 59_900), [60_000, 50_000]);
        assert_eq!(marks(59_950, 59_900), [50_000]);
        assert_eq!(marks(81_800, 60_000), [60_000, 50_000]);
        assert_eq!(marks(81_800, 60_001), [70_000, 60_000, 50_000]);
    }

    // A car owned since new has records from its purchase reading, so a
    // skipped early item reads not done.
    #[tokio::test]
    async fn the_purchase_reading_starts_the_records_of_a_car_owned_since_new() {
        let db = test_db().await;
        let v = VehicleFixture::new()
            .purchase_date("2022-01-01")
            .purchase_mileage(10)
            .insert_id(&db)
            .await;
        log(&db, v, 40_000, "2025-01-01").await;
        item(&db, v, "Oil", Some(10_000)).await;

        let r = read(&db, v, 10_000).await;
        assert_eq!(r.records_start_miles, Some(10));
        assert_eq!(only(&r).result, SlotResult::NotDone);
        let detail = crate::services::vehicle_detail::history(&db, v, today())
            .await
            .unwrap();
        assert_eq!(detail.passed_marks, [40_000, 30_000, 20_000, 10_000]);
    }

    // A reading dated after the day asked about counts toward nothing: not
    // the mileage reached, the end of the records or the day the mark passed.
    #[tokio::test]
    async fn a_reading_after_today_is_left_out() {
        let db = test_db().await;
        let v = car(&db).await;
        item(&db, v, "Oil", Some(10_000)).await;
        log(&db, v, 95_000, "2026-11-30").await;

        let r = read(&db, v, 70_000).await;
        assert_eq!(r.records_end_miles, Some(72_000));
        assert_eq!(r.passed_by.map(|p| p.miles), Some(72_000));
        assert!(retrospect(&db, v, 90_000, today()).await.is_err());
        let detail = crate::services::vehicle_detail::history(&db, v, today())
            .await
            .unwrap();
        assert_eq!(detail.passed_marks.first(), Some(&70_000));
    }

    // The 40,000 mi reading is dated after the 60,000 mi one, so it is a
    // mistyped reading and the records start at 60,000 mi. They miss the
    // lower edge of the 60k window, so the item cannot read not done.
    #[tokio::test]
    async fn the_records_start_at_the_earliest_dated_reading() {
        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;
        log(&db, v, 60_000, "2024-01-01").await;
        log(&db, v, 40_000, "2025-01-01").await;
        log(&db, v, 72_000, "2026-11-01").await;
        item(&db, v, "Oil", Some(10_000)).await;

        let r = read(&db, v, 60_000).await;
        assert_eq!(r.records_start_miles, Some(60_000));
        assert_eq!(only(&r).result, SlotResult::NoRecord);
        let detail = crate::services::vehicle_detail::history(&db, v, today())
            .await
            .unwrap();
        assert_eq!(detail.passed_marks, [70_000, 60_000, 50_000]);
    }

    // A service dated after the day asked about did nothing by that day.
    #[tokio::test]
    async fn a_service_after_today_fills_no_slot() {
        let db = test_db().await;
        let v = car(&db).await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        service(&db, v, "2026-11-20", Some(61_000), &[oil]).await;

        let r = read(&db, v, 60_000).await;
        assert_eq!(only(&r).result, SlotResult::NotDone);
    }

    // The purchase is dated after the day asked about, so its reading places
    // nothing. The oil service counts on from the 64,000 mi reading, inside
    // the 60k window; counted toward the purchase reading it would fall
    // outside.
    #[tokio::test]
    async fn a_purchase_after_today_places_no_service() {
        let db = test_db().await;
        let v = VehicleFixture::new()
            .purchase_date("2026-12-31")
            .purchase_mileage(80_000)
            .insert_id(&db)
            .await;
        log(&db, v, 30_000, "2024-01-01").await;
        log(&db, v, 64_000, "2026-11-01").await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        service(&db, v, "2026-11-12", None, &[oil]).await;

        let r = read(&db, v, 60_000).await;
        assert!(done(&r).odometer_is_estimate, "{r:?}");
    }

    // The oil service has no mileage and no reading to place it, so it may
    // have been the 60k oil change. The two services with a mileage keep the
    // records spanning 40,000 to 72,000 mi with no logged reading, as rows
    // stored without the reading a service logs do.
    #[tokio::test]
    async fn an_item_with_an_unplaced_service_reads_no_record() {
        use crate::entities::mileage_log;
        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;
        let oil = item(&db, v, "Oil", Some(10_000)).await;
        let wipers = item(&db, v, "Wipers", None).await;
        service(&db, v, "2024-01-01", Some(40_000), &[wipers]).await;
        service(&db, v, "2026-11-01", Some(72_000), &[wipers]).await;
        service(&db, v, "2025-06-01", None, &[oil]).await;
        mileage_log::Entity::delete_many()
            .filter(mileage_log::Column::VehicleId.eq(v))
            .exec(&db)
            .await
            .unwrap();

        let r = read(&db, v, 60_000).await;
        let span = (r.records_start_miles, r.records_end_miles);
        assert_eq!(span, (Some(40_000), Some(72_000)));
        assert_eq!(r.unplaced_services, 1);
        assert_eq!(only(&r).result, SlotResult::NoRecord);
    }
}
