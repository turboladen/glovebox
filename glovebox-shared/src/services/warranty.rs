//! How a warranty reads on a given day, and the warranties a vehicle holds.
//! A warranty has an expiry date, an expiry odometer reading or both, and it
//! ends at whichever comes first.

use chrono::NaiveDate;
use sea_orm::*;
use serde::Serialize;

use crate::{
    entities::vehicle_warranty,
    error::{DomainError, DomainResult},
    inputs::warranty::{NewWarranty, UpdateWarranty},
};

/// A warranty's bounds as of one day and one odometer reading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WarrantyBounds {
    /// True while no bound the warranty has is passed.
    pub in_force: bool,
    /// Whether the day is after the expiry date. `None` without an expiry date.
    pub date_passed: Option<bool>,
    /// Whether the odometer is above the expiry reading. `None` without one.
    pub mileage_passed: Option<bool>,
    /// Days from the day to the expiry date, zero on the expiry date and
    /// after it. `None` without an expiry date.
    pub days_left: Option<i64>,
    /// Miles from the odometer to the expiry reading, zero at the reading and
    /// above it. `None` without an expiry reading.
    pub miles_left: Option<i32>,
    /// The odometer the expiry reading is judged against. `None` without an
    /// expiry reading.
    pub judged_at_miles: Option<i32>,
}

/// Reads a warranty's bounds as of `today` and `mileage`, or `None` when it
/// has neither an expiry date nor an expiry reading. The expiry date and the
/// expiry reading themselves are still inside the warranty.
#[must_use]
pub fn read(
    expires_on: Option<NaiveDate>,
    expires_miles: Option<i32>,
    mileage: i32,
    today: NaiveDate,
) -> Option<WarrantyBounds> {
    if expires_on.is_none() && expires_miles.is_none() {
        return None;
    }
    let date_passed = expires_on.map(|on| today > on);
    let mileage_passed = expires_miles.map(|miles| mileage > miles);
    Some(WarrantyBounds {
        in_force: date_passed != Some(true) && mileage_passed != Some(true),
        date_passed,
        mileage_passed,
        days_left: expires_on.map(|on| Ord::max((on - today).num_days(), 0)),
        miles_left: expires_miles.map(|miles| Ord::max(miles.saturating_sub(mileage), 0)),
        judged_at_miles: expires_miles.map(|_| mileage),
    })
}

/// One of a vehicle's warranties with how it reads on the day of the list.
/// It serializes as the row's own keys with `warranty` beside them, and
/// `not_started` when the warranty starts after that day.
#[derive(Debug, Clone, Serialize)]
pub struct ListedWarranty {
    #[serde(flatten)]
    pub row: vehicle_warranty::Model,
    /// The bounds as [`read`] judges them on the list's day at the odometer
    /// a mileage bound is compared with, which the reading names in
    /// `judged_at_miles`: the vehicle's estimated mileage, or for a sold car
    /// the highest of its sale reading, its newest logged reading and its
    /// purchase mileage. A warranty that has not started is not in force.
    pub warranty: WarrantyBounds,
    /// True when `starts_on` is after the list's day. The key is left out
    /// otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub not_started: bool,
}

impl ListedWarranty {
    /// The bounds the warranty ends at, such as `61,000 mi or 2030-12-01`.
    #[must_use]
    pub fn bounds_text(&self) -> String {
        super::reminders::due_at(self.row.expires_miles, self.row.expires_on)
    }

    /// How the warranty reads: `Starts 2028-01-01` before its start, else as
    /// [`text`] words it, such as `In force until 61,000 mi or 2030-12-01`.
    #[must_use]
    pub fn reading_text(&self) -> String {
        match self.row.starts_on {
            Some(starts) if self.not_started => format!("Starts {starts}"),
            _ => text(&self.warranty, self.row.expires_on, self.row.expires_miles),
        }
    }
}

/// The odometer a mileage bound of vehicle `v` is judged against on `today`,
/// with the miles a day the car is driven. For a sold car it is what
/// [`sold_odometer`] gives, at no daily rate. Otherwise it is `estimate`,
/// the mileage and daily rate [`super::reminders::estimate_mileage`]
/// projects, which the function computes when the caller has none.
pub(crate) async fn odometer_on(
    db: &impl ConnectionTrait,
    v: &crate::entities::vehicle::Model,
    estimate: Option<(i32, f64)>,
    today: NaiveDate,
) -> DomainResult<(i32, f64)> {
    // The owner's records stop at the sale, so a sold car has no rate.
    if let Some(miles) = sold_odometer(db, v, today).await? {
        return Ok((miles, 0.0));
    }
    if let Some(estimate) = estimate {
        return Ok(estimate);
    }
    let (miles, _, rate, _) = super::reminders::estimate_mileage(db, v.id, v, today).await?;
    Ok((miles, rate))
}

/// For a sold car, an archived vehicle that records a sale date or a sale
/// reading, the highest of its sale reading, its newest logged reading and
/// its purchase mileage, or zero with none of them. It is none for any other
/// vehicle.
pub(crate) async fn sold_odometer(
    db: &impl ConnectionTrait,
    v: &crate::entities::vehicle::Model,
    today: NaiveDate,
) -> DomainResult<Option<i32>> {
    // A sold car is driven by someone else, so a projection past the sale
    // says nothing about the owner's records. An archived car with no sale
    // recorded may still be the owner's, so it keeps the projection, and an
    // unarchived car keeps its stored sale but is back in the garage.
    let sold = v.archived_at.is_some() && (v.sold_date.is_some() || v.sold_mileage.is_some());
    if !sold {
        return Ok(None);
    }
    let logged = super::reminders::last_reading(db, v.id, today)
        .await?
        .map(|(miles, _)| miles);
    // The newest logged reading is the one the estimate of a car still owned
    // starts from, so a mistyped higher reading filed earlier decides neither.
    let highest = [logged, v.sold_mileage, v.purchase_mileage]
        .into_iter()
        .flatten()
        .max();
    Ok(Some(highest.unwrap_or(0)))
}

/// Says how a warranty with `expires_on` and `expires_miles` reads by
/// `bounds`, the reading [`read`] gives for them: `In force until 80,000 mi
/// or 2027-05-01` while it holds, and `Ended at 2026-01-01` naming the bound
/// or bounds passed once it does not.
#[must_use]
pub fn text(
    bounds: &WarrantyBounds,
    expires_on: Option<NaiveDate>,
    expires_miles: Option<i32>,
) -> String {
    if bounds.in_force {
        return format!(
            "In force until {}",
            super::reminders::due_at(expires_miles, expires_on)
        );
    }
    let passed_miles = expires_miles.filter(|_| bounds.mileage_passed == Some(true));
    let passed_on = expires_on.filter(|_| bounds.date_passed == Some(true));
    format!(
        "Ended at {}",
        super::reminders::due_at(passed_miles, passed_on)
    )
}

fn not_found(id: i32) -> DomainError {
    DomainError::NotFound(format!("Warranty {id} not found"))
}

/// The warranty `id` of vehicle `vehicle_id`. A warranty of another vehicle
/// reads as one that does not exist.
async fn require(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    id: i32,
) -> DomainResult<vehicle_warranty::Model> {
    vehicle_warranty::Entity::find_by_id(id)
        .filter(vehicle_warranty::Column::VehicleId.eq(vehicle_id))
        .one(db)
        .await?
        .ok_or_else(|| not_found(id))
}

// A create and an update check the fields as they will be stored by the
// rules the table's CHECK constraints hold, and write them the same way.
impl NewWarranty {
    fn checked(self) -> DomainResult<Self> {
        super::validate_not_blank("covers", &self.covers)?;
        if self.expires_on.is_none() && self.expires_miles.is_none() {
            return Err(DomainError::invalid(
                "expires_on",
                "a warranty needs an expiry date, an expiry odometer reading or both",
            ));
        }
        if self.expires_miles.is_some_and(|miles| miles <= 0) {
            return Err(DomainError::invalid("expires_miles", "must be above zero"));
        }
        if let (Some(starts), Some(ends)) = (self.starts_on, self.expires_on)
            && starts > ends
        {
            return Err(DomainError::invalid(
                "starts_on",
                "must not be after the expiry date",
            ));
        }
        let trimmed = |text: Option<String>| text.as_deref().and_then(super::trim_to_none);
        Ok(Self {
            covers: self.covers.trim().to_owned(),
            granted_by: trimmed(self.granted_by),
            conditions: trimmed(self.conditions),
            notes: trimmed(self.notes),
            ..self
        })
    }

    fn write(self, active: &mut vehicle_warranty::ActiveModel) {
        active.covers = Set(self.covers);
        active.granted_by = Set(self.granted_by);
        active.starts_on = Set(self.starts_on);
        active.expires_on = Set(self.expires_on);
        active.expires_miles = Set(self.expires_miles);
        active.conditions = Set(self.conditions);
        active.notes = Set(self.notes);
    }
}

/// Records a warranty on a vehicle. Blank optional text is stored as absent.
///
/// # Errors
/// `NotFound` for a vehicle that does not exist; `Invalid` for a blank
/// `covers`, a warranty with neither an expiry date nor an expiry reading, an
/// expiry reading of zero or less, and a start after the expiry date.
pub async fn create<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    input: NewWarranty,
) -> DomainResult<vehicle_warranty::Model> {
    let input = input.checked()?;
    let txn = super::begin_write(db).await?;
    super::vehicle::require(&txn, vehicle_id).await?;
    let mut active = vehicle_warranty::ActiveModel {
        vehicle_id: Set(vehicle_id),
        ..Default::default()
    };
    input.write(&mut active);
    let out = active.insert(&txn).await?;
    txn.commit().await?;
    Ok(out)
}

/// Corrects a vehicle's warranty. The warranty keeps at least one of its
/// bounds after the change. A warranty of another vehicle reads as one that
/// does not exist.
///
/// # Errors
/// `NotFound` for a warranty that is not the vehicle's; `Invalid` as
/// [`create`] gives it, judged on the fields as they stand after the change.
pub async fn update<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    id: i32,
    input: UpdateWarranty,
) -> DomainResult<vehicle_warranty::Model> {
    let txn = super::begin_write(db).await?;
    let existing = require(&txn, vehicle_id, id).await?;
    let after = NewWarranty {
        covers: input.covers.unwrap_or_else(|| existing.covers.clone()),
        granted_by: input
            .granted_by
            .unwrap_or_else(|| existing.granted_by.clone()),
        starts_on: input.starts_on.unwrap_or(existing.starts_on),
        expires_on: input.expires_on.unwrap_or(existing.expires_on),
        expires_miles: input.expires_miles.unwrap_or(existing.expires_miles),
        conditions: input
            .conditions
            .unwrap_or_else(|| existing.conditions.clone()),
        notes: input.notes.unwrap_or_else(|| existing.notes.clone()),
    }
    .checked()?;
    let mut active: vehicle_warranty::ActiveModel = existing.into();
    after.write(&mut active);
    active.updated_at = Set(super::now());
    let out = active.update(&txn).await?;
    txn.commit().await?;
    Ok(out)
}

/// Deletes a vehicle's warranty. A warranty of another vehicle reads as one
/// that does not exist.
///
/// # Errors
/// `NotFound` for a warranty that is not the vehicle's.
pub async fn delete<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    id: i32,
) -> DomainResult<()> {
    let txn = super::begin_write(db).await?;
    require(&txn, vehicle_id, id).await?.delete(&txn).await?;
    txn.commit().await?;
    Ok(())
}

/// The vehicle's warranties, each with how it reads on `today`. A mileage
/// bound is compared with the vehicle's estimated mileage on that day, or for
/// a sold car with the highest of its sale reading, its newest logged reading
/// and its purchase mileage.
///
/// The warranties in force come first, the one expected to end soonest
/// first: by the earlier of its expiry date and the day the car's daily
/// mileage reaches its expiry reading, with the ones whose end cannot be told
/// (a mileage bound alone on a car with no daily rate) last. The warranties
/// that have not started follow by start day, and then the ones that have
/// ended, the latest expiry date first and those with no expiry date last.
/// The id breaks a tie.
///
/// # Errors
/// `NotFound` for a vehicle that does not exist.
pub async fn list_on(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    today: NaiveDate,
) -> DomainResult<Vec<ListedWarranty>> {
    let v = super::vehicle::require(db, vehicle_id).await?;
    list_for(db, &v, None, today).await
}

/// [`list_on`] for vehicle `v`, judged at what [`odometer_on`] gives for
/// `estimate`, the mileage and daily rate the caller has already projected,
/// if any.
pub(crate) async fn list_for(
    db: &impl ConnectionTrait,
    v: &crate::entities::vehicle::Model,
    estimate: Option<(i32, f64)>,
    today: NaiveDate,
) -> DomainResult<Vec<ListedWarranty>> {
    let rows = vehicle_warranty::Entity::find()
        .filter(vehicle_warranty::Column::VehicleId.eq(v.id))
        .all(db)
        .await?;
    let (mileage, rate) = if rows.iter().any(|w| w.expires_miles.is_some()) {
        odometer_on(db, v, estimate, today).await?
    } else {
        (0, 0.0)
    };
    let mut listed: Vec<(Place, ListedWarranty)> = rows
        .into_iter()
        .filter_map(|row| {
            // The table refuses a row with no bound, so every row has a reading.
            let mut warranty = read(row.expires_on, row.expires_miles, mileage, today)?;
            let not_started = row.starts_on.is_some_and(|starts| starts > today);
            warranty.in_force &= !not_started;
            let listed = ListedWarranty {
                row,
                warranty,
                not_started,
            };
            Some((Place::of(&listed, rate, today), listed))
        })
        .collect();
    listed.sort_by_key(|(place, w)| (*place, w.row.id));
    Ok(listed.into_iter().map(|(_, w)| w).collect())
}

// A warranty's place in the list. The variants and their fields sort in the
// order they are declared.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    InForce {
        end_unknown: bool,
        ends: Option<NaiveDate>,
    },
    NotStarted(Option<NaiveDate>),
    // A reversed `None` sorts after every date.
    Ended(std::cmp::Reverse<Option<NaiveDate>>),
}

impl Place {
    fn of(w: &ListedWarranty, rate: f64, today: NaiveDate) -> Self {
        if w.not_started {
            return Self::NotStarted(w.row.starts_on);
        }
        if !w.warranty.in_force {
            return Self::Ended(std::cmp::Reverse(w.row.expires_on));
        }
        // The day the car's daily mileage reaches the expiry reading, which
        // a car with no rate never gives.
        let by_miles = w
            .warranty
            .miles_left
            .and_then(|left| super::reminders::days_to_drive(left, rate))
            .map(|days| today + chrono::Duration::days(days));
        let ends = [w.row.expires_on, by_miles].into_iter().flatten().min();
        Self::InForce {
            end_unknown: ends.is_none(),
            ends,
        }
    }
}

#[cfg(test)]
mod row_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::date;

    fn today() -> NaiveDate {
        date("2026-11-24")
    }

    #[test]
    fn a_warranty_with_no_bound_has_no_reading() {
        assert_eq!(read(None, None, 50_000, today()), None);
    }

    #[test]
    fn a_date_bound_holds_through_its_last_day() {
        let on_the_day = read(Some(today()), None, 50_000, today()).unwrap();
        assert!(on_the_day.in_force);
        assert_eq!(on_the_day.date_passed, Some(false));
        assert_eq!(on_the_day.days_left, Some(0));
        assert_eq!(on_the_day.mileage_passed, None);
        assert_eq!(on_the_day.miles_left, None);

        let ahead = read(Some(date("2026-12-24")), None, 50_000, today()).unwrap();
        assert!(ahead.in_force);
        assert_eq!(ahead.days_left, Some(30));

        let behind = read(Some(date("2026-11-23")), None, 50_000, today()).unwrap();
        assert!(!behind.in_force);
        assert_eq!(behind.date_passed, Some(true));
        assert_eq!(behind.days_left, Some(0));
    }

    #[test]
    fn a_mileage_bound_holds_up_to_its_reading() {
        let at = read(None, Some(50_000), 50_000, today()).unwrap();
        assert!(at.in_force);
        assert_eq!(at.mileage_passed, Some(false));
        assert_eq!(at.miles_left, Some(0));
        assert_eq!(at.date_passed, None);
        assert_eq!(at.days_left, None);

        let under = read(None, Some(60_000), 48_500, today()).unwrap();
        assert!(under.in_force);
        assert_eq!(under.miles_left, Some(11_500));

        let over = read(None, Some(50_000), 50_001, today()).unwrap();
        assert!(!over.in_force);
        assert_eq!(over.mileage_passed, Some(true));
        assert_eq!(over.miles_left, Some(0));
    }

    #[test]
    fn a_warranty_with_both_bounds_ends_at_the_first_one_passed() {
        let both_hold = read(Some(date("2027-01-01")), Some(60_000), 50_000, today()).unwrap();
        assert!(both_hold.in_force);
        assert_eq!(both_hold.days_left, Some(38));
        assert_eq!(both_hold.miles_left, Some(10_000));

        let date_gone = read(Some(date("2016-01-01")), Some(60_000), 50_000, today()).unwrap();
        assert!(!date_gone.in_force);
        assert_eq!(date_gone.date_passed, Some(true));
        assert_eq!(date_gone.mileage_passed, Some(false));
        assert_eq!(date_gone.miles_left, Some(10_000));

        let miles_gone = read(Some(date("2027-01-01")), Some(40_000), 50_000, today()).unwrap();
        assert!(!miles_gone.in_force);
        assert_eq!(miles_gone.date_passed, Some(false));
        assert_eq!(miles_gone.mileage_passed, Some(true));
        assert_eq!(miles_gone.days_left, Some(38));
    }

    #[test]
    fn text_names_every_bound_in_force_and_only_the_bounds_passed() {
        let on = Some(date("2027-01-01"));
        let say = |on, miles, mileage| text(&read(on, miles, mileage, today()).unwrap(), on, miles);
        assert_eq!(say(on, None, 50_000), "In force until 2027-01-01");
        assert_eq!(
            say(on, Some(60_000), 50_000),
            "In force until 60,000 mi or 2027-01-01"
        );
        assert_eq!(say(on, Some(40_000), 50_000), "Ended at 40,000 mi");
        let gone = Some(date("2016-01-01"));
        assert_eq!(say(gone, Some(60_000), 50_000), "Ended at 2016-01-01");
        assert_eq!(
            say(gone, Some(40_000), 50_000),
            "Ended at 40,000 mi or 2016-01-01"
        );
    }
}
