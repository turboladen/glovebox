//! Every part of a vehicle as its parts page lists them: one group per
//! status, each part with the job it was bought for.

use std::collections::HashMap;

use chrono::NaiveDate;
use sea_orm::*;
use serde::Serialize;

use crate::{
    entities::{
        job_need,
        part::{self, PartStatus},
        service_record, vehicle, work_item,
    },
    error::DomainResult,
    inputs::part::PartFilter,
    services::{
        costs,
        part::{self as part_svc, ListedPart},
        reminders, vehicle as vehicle_svc, warranty,
        work_item::WorkItemRef,
    },
    vocab::Vocabulary,
};

/// A vehicle's parts, grouped by status.
#[derive(Debug, Serialize)]
pub struct PartsHistory {
    pub vehicle: vehicle::Model,
    /// The statuses that hold a part, in the order purchased, installed,
    /// replaced and returned. A status with no part has no group.
    pub groups: Vec<PartGroup>,
    /// What the parts the owner bought outside an invoice cost, counted as
    /// [`costs::is_spend_beyond_invoices`] counts them for the vehicle's cost
    /// summary.
    pub bought_outside_invoices_cents: i64,
}

impl PartsHistory {
    /// How many parts the groups hold.
    #[must_use]
    pub fn part_count(&self) -> usize {
        self.groups.iter().map(|g| g.parts.len()).sum()
    }
}

/// The parts of one status, newest first by the day that status records:
/// the purchase date, the install date, the replacement date or the return
/// date. A part that records no such day is placed by its install date, else
/// its purchase date, and one with none of them comes after the rest. Parts
/// of one day read newest recorded first.
#[derive(Debug, Serialize)]
pub struct PartGroup {
    pub status: PartStatus,
    pub parts: Vec<HistoryPart>,
}

/// One part with the job it fills.
#[derive(Debug, Serialize)]
pub struct HistoryPart {
    #[serde(flatten)]
    pub listed: ListedPart,
    /// The job of the need the part fills, or of the need it was returned
    /// from. It is none for a part bought outside a job.
    pub job: Option<WorkItemRef>,
    /// The day the part went on the car: its own install date, else the date
    /// of the service that installed it. It is none for a part that records
    /// neither.
    pub installed_on: Option<NaiveDate>,
}

impl HistoryPart {
    fn part(&self) -> &part::Model {
        &self.listed.view.part
    }

    /// How the part's warranty reads, as [`warranty::text`] words it. It is
    /// none for a part with no warranty bound and for one that is replaced or
    /// returned, since only a purchased or installed part can be claimed under
    /// it ([`part_svc::is_under_warranty`]).
    #[must_use]
    pub fn warranty_text(&self) -> Option<String> {
        let p = self.part();
        if !matches!(p.status, PartStatus::Purchased | PartStatus::Installed) {
            return None;
        }
        let bounds = self.listed.warranty.as_ref()?;
        Some(warranty::text(
            bounds,
            p.warranty_expires_on,
            p.warranty_expires_miles,
        ))
    }

    /// Where and when the part went on the car, such as
    /// `61,000 mi on 2026-11-01`, or whichever of the two is known, with
    /// `installed_on` as the day. It is `at a service` for a part that names
    /// the service that installed it when neither is known, and none for a
    /// part that was never fitted.
    #[must_use]
    pub fn installed_text(&self) -> Option<String> {
        let p = self.part();
        fitted_text(p.installed_odometer, self.installed_on)
            .or_else(|| p.installed_service_id.map(|_| "at a service".to_owned()))
    }

    /// Where and when the part came off the car, read as
    /// [`Self::installed_text`] is.
    #[must_use]
    pub fn replaced_text(&self) -> Option<String> {
        let p = self.part();
        fitted_text(p.replaced_odometer, p.replaced_date)
    }

    // Gives the day the part's status records, which orders its group. A part
    // that records no such day falls back to its install day, then its
    // purchase day, so an undated replacement still sorts near its era.
    fn status_day(&self) -> Option<NaiveDate> {
        let p = self.part();
        let own = match p.status {
            PartStatus::Purchased => p.purchase_date,
            PartStatus::Installed => self.installed_on,
            PartStatus::Replaced => p.replaced_date,
            PartStatus::Returned => p.returned_on,
        };
        own.or(self.installed_on).or(p.purchase_date)
    }
}

// Words an odometer reading with its day, or whichever of the two is known.
fn fitted_text(odometer: Option<i32>, day: Option<NaiveDate>) -> Option<String> {
    match (odometer, day) {
        (Some(miles), Some(day)) => Some(reminders::reading_text(miles, day)),
        (Some(miles), None) => Some(reminders::judged_at(miles, false)),
        (None, Some(day)) => Some(super::date_label(day)),
        (None, None) => None,
    }
}

/// Reads every part of vehicle `vehicle_id`, with each warranty judged on
/// `today`. An archived vehicle reads like any other.
///
/// # Errors
/// `NotFound` for a vehicle that does not exist.
pub async fn for_vehicle(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    today: NaiveDate,
) -> DomainResult<PartsHistory> {
    let vehicle = vehicle_svc::require(db, vehicle_id).await?;
    let listed = part_svc::list_on(db, vehicle_id, PartFilter::default(), today).await?;
    let mut jobs = jobs_of(db, listed.iter().map(|l| &l.view.part)).await?;
    let service_days = installing_service_days(db, listed.iter().map(|l| &l.view.part)).await?;
    let bought_outside_invoices_cents = listed
        .iter()
        .map(|l| &l.view.part)
        .filter(|p| costs::is_spend_beyond_invoices(p))
        .filter_map(|p| p.cost_cents)
        .map(i64::from)
        .sum();
    let mut parts: Vec<HistoryPart> = listed
        .into_iter()
        .map(|l| {
            let p = &l.view.part;
            let installed_on = p.installed_date.or_else(|| {
                p.installed_service_id
                    .and_then(|id| service_days.get(&id).copied())
            });
            HistoryPart {
                job: jobs.remove(&p.id),
                installed_on,
                listed: l,
            }
        })
        .collect();
    parts.sort_by_key(|h| {
        let status = h.part().status;
        let day = h.status_day();
        (
            PartStatus::ALL.iter().position(|s| *s == status),
            day.is_none(),
            std::cmp::Reverse(day),
            std::cmp::Reverse(h.part().id),
        )
    });
    let mut groups: Vec<PartGroup> = Vec::new();
    for h in parts {
        let status = h.part().status;
        match groups.last_mut() {
            Some(group) if group.status == status => group.parts.push(h),
            _ => groups.push(PartGroup {
                status,
                parts: vec![h],
            }),
        }
    }
    Ok(PartsHistory {
        vehicle,
        groups,
        bought_outside_invoices_cents,
    })
}

// Reads the date of each service that installed a part with no install date
// of its own, keyed by service id, in one query made only when such a part
// exists.
async fn installing_service_days<'a>(
    db: &impl ConnectionTrait,
    parts: impl Iterator<Item = &'a part::Model>,
) -> DomainResult<HashMap<i32, NaiveDate>> {
    let ids: Vec<i32> = parts
        .filter(|p| p.installed_date.is_none())
        .filter_map(|p| p.installed_service_id)
        .collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(service_record::Entity::find()
        .filter(service_record::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .map(|s| (s.id, s.service_date))
        .collect())
}

// Finds the job behind each part, keyed by part id, with two queries: one for
// the needs that hold a part or that a part was returned from, then one for
// their jobs.
async fn jobs_of<'a>(
    db: &impl ConnectionTrait,
    parts: impl Iterator<Item = &'a part::Model>,
) -> DomainResult<HashMap<i32, WorkItemRef>> {
    let parts: Vec<&part::Model> = parts.collect();
    let part_ids: Vec<i32> = parts.iter().map(|p| p.id).collect();
    let returned_from: Vec<i32> = parts
        .iter()
        .filter_map(|p| p.returned_from_need_id)
        .collect();
    if part_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let needs = job_need::Entity::find()
        .filter(
            Condition::any()
                .add(job_need::Column::PartId.is_in(part_ids))
                .add(job_need::Column::Id.is_in(returned_from)),
        )
        .all(db)
        .await?;
    let titles: HashMap<i32, String> = work_item::Entity::find()
        .filter(work_item::Column::Id.is_in(needs.iter().map(|n| n.work_item_id)))
        .all(db)
        .await?
        .into_iter()
        .map(|j| (j.id, j.title))
        .collect();
    let job_of_need: HashMap<i32, i32> = needs.iter().map(|n| (n.id, n.work_item_id)).collect();
    let need_of_part: HashMap<i32, i32> = needs
        .iter()
        .filter_map(|n| Some((n.part_id?, n.id)))
        .collect();
    Ok(parts
        .iter()
        .filter_map(|p| {
            let need = need_of_part
                .get(&p.id)
                .copied()
                .or(p.returned_from_need_id)?;
            let job = *job_of_need.get(&need)?;
            Some((
                p.id,
                WorkItemRef {
                    id: job,
                    title: titles.get(&job)?.clone(),
                },
            ))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entities::part::Supplier,
        inputs::{
            mileage::NewMileageEntry,
            need::{NewNeed, NewOption, OrderDetails, ReturnInput},
            part::{Install, NewFitting, NewPart, UpdatePart},
            vehicle::VehicleSale,
        },
        services::{mileage, need, part as part_svc},
        test_support::{add_job, date, seed_service, seed_vehicle, test_db},
    };

    fn today() -> NaiveDate {
        date("2026-11-13")
    }

    async fn record(db: &DatabaseConnection, v: i32, input: NewPart) -> i32 {
        part_svc::create(db, v, input).await.unwrap().id
    }

    fn bought(name: &str, on: &str) -> NewPart {
        NewPart {
            name: name.into(),
            purchase_date: Some(date(on)),
            ..Default::default()
        }
    }

    fn fitted(name: &str, on: &str, odometer: i32) -> NewPart {
        NewPart {
            fitting: NewFitting::Installed(Install {
                service_id: None,
                date: Some(date(on)),
                odometer: Some(odometer),
            }),
            ..bought(name, on)
        }
    }

    // Orders a part for a need on `job` and returns the need's id.
    async fn ordered(db: &DatabaseConnection, v: i32, job: i32, name: &str) -> i32 {
        let n = need::add(
            db,
            v,
            job,
            NewNeed {
                name: name.into(),
                supplied_by: Some(Supplier::Owner),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id;
        let o = need::add_option(
            db,
            v,
            n,
            NewOption {
                description: name.into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id;
        need::decide_on(db, v, n, Some(o), None, date("2026-11-01"))
            .await
            .unwrap();
        let details = OrderDetails {
            purchase_date: Some(date("2026-11-02")),
            cost_cents: Some(2_000),
            ..Default::default()
        };
        need::mark_ordered(db, v, n, details).await.unwrap();
        n
    }

    fn names(group: &PartGroup) -> Vec<&str> {
        group
            .parts
            .iter()
            .map(|h| h.listed.view.part.name.as_str())
            .collect()
    }

    #[tokio::test]
    async fn groups_follow_the_status_order_and_read_newest_first() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        record(&db, v, fitted("Old pads", "2025-03-01", 40_000)).await;
        record(&db, v, fitted("New pads", "2026-10-01", 58_000)).await;
        record(
            &db,
            v,
            NewPart {
                purchase_date: None,
                ..bought("Undated bulb", "2026-01-01")
            },
        )
        .await;
        record(&db, v, bought("Wiper blades", "2026-09-01")).await;
        record(&db, v, bought("Cabin filter", "2026-11-01")).await;
        let replaced = NewPart {
            fitting: NewFitting::Replaced(Install {
                service_id: None,
                date: Some(date("2024-05-01")),
                odometer: Some(30_000),
            }),
            ..bought("Battery", "2024-05-01")
        };
        record(&db, v, replaced).await;

        let got = for_vehicle(&db, v, today()).await.unwrap();

        let statuses: Vec<PartStatus> = got.groups.iter().map(|g| g.status).collect();
        // No part is returned, so that group is left out.
        assert_eq!(
            statuses,
            [
                PartStatus::Purchased,
                PartStatus::Installed,
                PartStatus::Replaced
            ]
        );
        assert_eq!(
            names(&got.groups[0]),
            ["Cabin filter", "Wiper blades", "Undated bulb"]
        );
        assert_eq!(names(&got.groups[1]), ["New pads", "Old pads"]);
        assert_eq!(names(&got.groups[2]), ["Battery"]);
        assert_eq!(got.part_count(), 6);
        let new_pads = &got.groups[1].parts[0];
        assert_eq!(
            new_pads.installed_text().as_deref(),
            Some("58,000 mi on 2026-10-01")
        );
        assert_eq!(new_pads.replaced_text(), None);
    }

    #[tokio::test]
    async fn a_part_names_its_job_and_a_returned_one_the_job_it_left() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let brakes = add_job(&db, v, "Brakes", None).await;
        let wipers = add_job(&db, v, "Wipers", None).await;
        ordered(&db, v, brakes, "Front pads").await;
        let blades = ordered(&db, v, wipers, "Wiper blades").await;
        need::return_part_on(
            &db,
            v,
            blades,
            ReturnInput {
                reason: "Too long".into(),
                option_was_wrong: false,
            },
            date("2026-11-05"),
        )
        .await
        .unwrap();
        record(&db, v, bought("Spare bulb", "2026-10-01")).await;

        let got = for_vehicle(&db, v, today()).await.unwrap();

        let jobs: Vec<(&str, Option<&str>)> = got
            .groups
            .iter()
            .flat_map(|g| &g.parts)
            .map(|h| {
                (
                    h.listed.view.part.name.as_str(),
                    h.job.as_ref().map(|j| j.title.as_str()),
                )
            })
            .collect();
        assert_eq!(
            jobs,
            [
                ("Front pads", Some("Brakes")),
                ("Spare bulb", None),
                ("Wiper blades", Some("Wipers")),
            ]
        );
        assert_eq!(got.groups[1].status, PartStatus::Returned);
        // The returned blades' cost is left out of what the owner's parts cost.
        assert_eq!(got.bought_outside_invoices_cents, 2_000);
    }

    #[tokio::test]
    async fn a_part_with_a_warranty_bound_says_how_it_reads() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        record(
            &db,
            v,
            NewPart {
                warranty_expires_on: Some(date("2027-06-01")),
                ..bought("Battery", "2026-06-01")
            },
        )
        .await;
        record(
            &db,
            v,
            NewPart {
                warranty_expires_on: Some(date("2026-01-01")),
                ..bought("Old battery", "2025-01-01")
            },
        )
        .await;
        record(&db, v, bought("Bulb", "2026-07-01")).await;

        let got = for_vehicle(&db, v, today()).await.unwrap();

        let texts: Vec<Option<String>> = got.groups[0]
            .parts
            .iter()
            .map(HistoryPart::warranty_text)
            .collect();
        assert_eq!(
            texts,
            [
                None,
                Some("In force until 2027-06-01".to_owned()),
                Some("Ended at 2026-01-01".to_owned()),
            ]
        );
    }

    // Only a purchased or installed part can be claimed, so a replaced or
    // returned part shows no warranty even while its bound holds.
    #[tokio::test]
    async fn a_replaced_or_returned_part_shows_no_warranty() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let job = add_job(&db, v, "Wipers", None).await;
        let blades = ordered(&db, v, job, "Wiper blades").await;
        let blades_part = for_vehicle(&db, v, today()).await.unwrap().groups[0].parts[0]
            .listed
            .view
            .part
            .id;
        let warranty = UpdatePart {
            warranty_expires_on: Some(Some(date("2027-06-01"))),
            ..Default::default()
        };
        part_svc::correct(&db, v, blades_part, warranty)
            .await
            .unwrap();
        need::return_part_on(
            &db,
            v,
            blades,
            ReturnInput {
                reason: "Too long".into(),
                option_was_wrong: false,
            },
            date("2026-11-05"),
        )
        .await
        .unwrap();
        let replaced = NewPart {
            warranty_expires_on: Some(date("2027-06-01")),
            fitting: NewFitting::Replaced(Install {
                service_id: None,
                date: Some(date("2026-01-01")),
                odometer: None,
            }),
            ..bought("Battery", "2026-01-01")
        };
        record(&db, v, replaced).await;

        let got = for_vehicle(&db, v, today()).await.unwrap();

        let shown: Vec<(PartStatus, bool, Option<String>)> = got
            .groups
            .iter()
            .flat_map(|g| &g.parts)
            .map(|h| {
                (
                    h.part().status,
                    h.listed.warranty.as_ref().is_some_and(|w| w.in_force),
                    h.warranty_text(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (PartStatus::Replaced, true, None),
                (PartStatus::Returned, true, None),
            ]
        );
    }

    // A part whose status records no day sorts by its install day, then its
    // purchase day, and only a part with neither comes last.
    #[tokio::test]
    async fn a_part_with_no_status_day_sorts_by_its_install_then_purchase_day() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let off_car = |name: &str, installed: Option<&str>, purchased: Option<&str>| NewPart {
            name: name.into(),
            purchase_date: purchased.map(date),
            fitting: NewFitting::Replaced(Install {
                service_id: None,
                date: installed.map(date),
                odometer: None,
            }),
            ..Default::default()
        };
        // A new part never records a replacement day, so each of these falls
        // back.
        record(&db, v, off_car("Fitted", Some("2026-01-01"), None)).await;
        record(&db, v, off_car("Bought only", None, Some("2025-03-01"))).await;
        record(&db, v, off_car("Undated", None, None)).await;
        record(&db, v, fitted("Dated pads", "2026-10-01", 58_000)).await;
        let undated_install = NewPart {
            fitting: NewFitting::Installed(Install::default()),
            ..bought("Undated wipers", "2026-10-15")
        };
        record(&db, v, undated_install).await;

        let got = for_vehicle(&db, v, today()).await.unwrap();

        assert_eq!(names(&got.groups[0]), ["Undated wipers", "Dated pads"]);
        assert_eq!(names(&got.groups[1]), ["Fitted", "Bought only", "Undated"]);
    }

    // A part that names its installing service but records no install day of
    // its own is dated, and ordered, by that service's day.
    #[tokio::test]
    async fn a_part_installed_at_a_service_takes_the_services_day() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        // The seeded service is dated 2024-01-01.
        let service = seed_service(&db, v).await;
        record(&db, v, fitted("Wipers", "2025-06-01", 50_000)).await;
        let part = NewPart {
            fitting: NewFitting::Installed(Install {
                service_id: Some(service),
                date: None,
                odometer: None,
            }),
            ..bought("Cabin filter", "2026-10-01")
        };
        record(&db, v, part).await;

        let got = for_vehicle(&db, v, today()).await.unwrap();

        assert_eq!(names(&got.groups[0]), ["Wipers", "Cabin filter"]);
        let filter = &got.groups[0].parts[1];
        assert_eq!(filter.part().installed_date, None);
        assert_eq!(filter.installed_on, Some(date("2024-01-01")));
        assert_eq!(filter.installed_text().as_deref(), Some("2024-01-01"));
    }

    // A sold car is driven by someone else, so its mileage bounds are judged
    // at the highest mileage its records hold, not at a projection. An
    // archived car with no sale recorded keeps the projection.
    #[tokio::test]
    async fn a_sold_cars_mileage_bound_is_judged_at_its_records() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        for (miles, on) in [(60_000, "2026-01-01"), (70_000, "2026-06-01")] {
            let entry = NewMileageEntry {
                mileage: miles,
                recorded_at: Some(date(on)),
                source: None,
                notes: None,
            };
            mileage::create(&db, v, entry).await.unwrap();
        }
        record(
            &db,
            v,
            NewPart {
                warranty_expires_miles: Some(75_000),
                ..bought("Battery", "2026-01-01")
            },
        )
        .await;
        let text =
            async || for_vehicle(&db, v, today()).await.unwrap().groups[0].parts[0].warranty_text();

        // The car's own warranty has the same mileage bound, so it must read
        // as the part's does.
        let mut car: vehicle::ActiveModel = vehicle_svc::require(&db, v).await.unwrap().into();
        car.warranty_expires_miles = Set(Some(75_000));
        car.update(&db).await.unwrap();
        let car_warranty = async || {
            reminders::calculate_reminders_on(&db, v, today())
                .await
                .unwrap()
                .warranty
                .unwrap()
                .bounds
        };

        // The projection to today passes 75,000 mi while the car is kept.
        assert_eq!(text().await.as_deref(), Some("Ended at 75,000 mi"));
        assert!(!car_warranty().await.in_force);
        // An archived car with no sale recorded keeps the projection.
        vehicle_svc::archive(&db, v, VehicleSale::default())
            .await
            .unwrap();
        assert_eq!(text().await.as_deref(), Some("Ended at 75,000 mi"));

        let sale = VehicleSale {
            sold_mileage: Some(72_000),
            ..Default::default()
        };
        vehicle_svc::archive(&db, v, sale).await.unwrap();
        assert_eq!(text().await.as_deref(), Some("In force until 75,000 mi"));
        let listed = part_svc::list_on(&db, v, PartFilter::default(), today())
            .await
            .unwrap();
        let part_bounds = listed[0].warranty.clone().unwrap();
        assert_eq!(part_bounds.miles_left, Some(3_000));
        assert_eq!(part_bounds.judged_at_miles, Some(72_000));
        assert_eq!(car_warranty().await, part_bounds);
        // The reply's estimate keeps projecting, so the reading names the
        // odometer it used.
        let reply = reminders::calculate_reminders_on(&db, v, today())
            .await
            .unwrap();
        assert!(reply.estimated_mileage > 75_000);

        // A sale reading typed below the purchase mileage does not lower the
        // odometer under it.
        let mut car: vehicle::ActiveModel = vehicle_svc::require(&db, v).await.unwrap().into();
        car.purchase_mileage = Set(Some(74_000));
        car.update(&db).await.unwrap();
        assert_eq!(car_warranty().await.judged_at_miles, Some(74_000));
    }

    // A shop-supplied part is billed on its invoice, so the page's figure
    // leaves it out as the vehicle's cost summary does.
    #[tokio::test]
    async fn the_cost_agrees_with_the_cost_summary() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let priced = |name: &str, cents: i32, supplied_by: Supplier| NewPart {
            cost_cents: Some(cents),
            supplied_by: Some(supplied_by),
            ..bought(name, "2026-10-01")
        };
        record(&db, v, priced("Oil filter", 1_500, Supplier::Owner)).await;
        record(&db, v, priced("Shop pads", 9_000, Supplier::Shop)).await;

        let got = for_vehicle(&db, v, today()).await.unwrap();
        let summary = costs::summary(&db, v).await.unwrap();

        assert_eq!(got.bought_outside_invoices_cents, 1_500);
        assert_eq!(
            got.bought_outside_invoices_cents,
            summary.self_supplied_parts_cents
        );
    }

    #[tokio::test]
    async fn a_vehicle_with_no_parts_has_no_group() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let got = for_vehicle(&db, v, today()).await.unwrap();
        crate::test_support::assert_empty(&got.groups);
        assert_eq!(got.part_count(), 0);
        assert_eq!(got.bought_outside_invoices_cents, 0);
    }

    #[tokio::test]
    async fn a_missing_vehicle_is_not_found() {
        let db = test_db().await;
        let error = for_vehicle(&db, 999, today())
            .await
            .unwrap_err()
            .to_string();
        assert_eq!(error, "Vehicle 999 not found");
    }

    // Another vehicle's parts never show.
    #[tokio::test]
    async fn another_vehicles_parts_are_left_out() {
        let db = test_db().await;
        let v = seed_vehicle(&db).await;
        let other = seed_vehicle(&db).await;
        record(&db, other, bought("Their bulb", "2026-10-01")).await;
        let got = for_vehicle(&db, v, today()).await.unwrap();
        crate::test_support::assert_empty(&got.groups);
    }
}
