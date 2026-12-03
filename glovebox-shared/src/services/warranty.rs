//! How a warranty reads on a given day. A warranty has an expiry date, an
//! expiry odometer reading or both, and it ends at whichever comes first.

use chrono::NaiveDate;
use serde::Serialize;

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

/// The odometer a mileage bound of vehicle `v` is judged against on `today`:
/// the mileage [`super::reminders::estimate_mileage`] projects, or for a sold
/// car what [`sold_odometer`] gives.
pub(crate) async fn odometer_on(
    db: &impl sea_orm::ConnectionTrait,
    v: &crate::entities::vehicle::Model,
    today: NaiveDate,
) -> crate::error::DomainResult<i32> {
    if let Some(miles) = sold_odometer(db, v, today).await? {
        return Ok(miles);
    }
    Ok(super::reminders::estimate_mileage(db, v.id, v, today)
        .await?
        .0)
}

/// For a sold car, an archived vehicle that records a sale date or a sale
/// reading, the highest of its sale reading, its newest logged reading and
/// its purchase mileage, or zero with none of them. It is none for any other
/// vehicle.
pub(crate) async fn sold_odometer(
    db: &impl sea_orm::ConnectionTrait,
    v: &crate::entities::vehicle::Model,
    today: NaiveDate,
) -> crate::error::DomainResult<Option<i32>> {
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
