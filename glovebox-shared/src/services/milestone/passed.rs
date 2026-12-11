//! The passed milestones of a car as a list a client reads for gaps.

use chrono::NaiveDate;
use sea_orm::ConnectionTrait;
use serde::Serialize;

use super::retrospect::{
    MilestoneRetrospect, ResultCounts, SlotResult, passed_milestones, retrospect,
};
use crate::error::DomainResult;

/// One passed mark as [`retrospect`] reads it, listing the items that read
/// `not_done` and `no_record` and, when asked, the ones that read `done`.
#[derive(Debug, Serialize, Clone)]
pub struct PassedMilestone {
    /// The read, with the items it lists narrowed to the ones asked for.
    #[serde(flatten)]
    pub read: MilestoneRetrospect,
    /// How many items read each result, counting the ones left out of the
    /// lists.
    pub counts: ResultCounts,
    /// Where the records start, when that explains a `no_record` item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub records_start_note: Option<String>,
    /// Where the records end, when that explains a `no_record` item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub records_end_note: Option<String>,
    /// How many services no odometer reading can place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unplaced_note: Option<String>,
}

impl PassedMilestone {
    /// Takes one read and leaves out its items that read `done` unless
    /// `include_done` is true.
    #[must_use]
    pub fn from_retrospect(mut read: MilestoneRetrospect, include_done: bool) -> Self {
        let counts = read.counts();
        let records_start_note = read.records_start_note();
        let records_end_note = read.records_end_note();
        let unplaced_note = read.unplaced_note();
        if !include_done {
            read.factory_items.retain(|i| i.result != SlotResult::Done);
            read.other_items.retain(|i| i.result != SlotResult::Done);
        }
        Self {
            read,
            counts,
            records_start_note,
            records_end_note,
            unplaced_note,
        }
    }
}

/// Lists the passed milestones of vehicle `vehicle_id`, newest first, each as
/// [`retrospect`] reads it. The list starts at the first multiple of the mark
/// step at or above the start of the records minus one step, and holds every
/// mark from there up, however many. With `mark` it lists that one mark.
/// Items that read `done` are listed only when `include_done` is true, and the
/// counts cover every item either way. A car with no passed mark gives an
/// empty list.
///
/// # Errors
/// `NotFound` for a vehicle that does not exist, and `Invalid` for a `mark`
/// that [`retrospect`] refuses.
pub async fn list_passed(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    mark: Option<i32>,
    include_done: bool,
    today: NaiveDate,
) -> DomainResult<Vec<PassedMilestone>> {
    let reads = match mark {
        Some(mark) => vec![retrospect(db, vehicle_id, mark, today).await?],
        None => passed_milestones(db, vehicle_id, today).await?,
    };
    Ok(reads
        .into_iter()
        .map(|r| PassedMilestone::from_retrospect(r, include_done))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        error::DomainError,
        services::milestone::fixtures::{car_with_an_oil_gap, log, today},
        test_support::{VehicleFixture, assert_empty, test_db},
    };

    fn oil(m: &PassedMilestone) -> SlotResult {
        m.read.factory_items[0].result
    }

    #[tokio::test]
    async fn an_oil_gap_across_two_marks_reads_not_done_between_two_done_marks() {
        let db = test_db().await;
        let v = car_with_an_oil_gap(&db).await;

        let listed = list_passed(&db, v, None, true, today()).await.unwrap();

        let marks: Vec<i32> = listed.iter().map(|m| m.read.mark_miles).collect();
        assert_eq!(marks, [70_000, 60_000, 50_000, 40_000, 30_000]);
        assert_eq!(oil(&listed[0]), SlotResult::Done);
        assert_eq!(oil(&listed[1]), SlotResult::NotDone);
        assert_eq!(oil(&listed[2]), SlotResult::NotDone);
        assert_eq!(oil(&listed[3]), SlotResult::Done);
        // The records start at 40,000 mi, so nothing says what happened at 30,000.
        assert_eq!(oil(&listed[4]), SlotResult::NoRecord);
        assert_eq!(
            listed[4].records_start_note.as_deref(),
            Some("The records start at 40,000 mi.")
        );
    }

    #[tokio::test]
    async fn each_listed_mark_has_the_items_retrospect_reads_for_that_mark() {
        let db = test_db().await;
        let v = car_with_an_oil_gap(&db).await;

        let listed = list_passed(&db, v, None, true, today()).await.unwrap();

        for m in &listed {
            let read = retrospect(&db, v, m.read.mark_miles, today())
                .await
                .unwrap();
            assert_eq!(m.counts, read.counts());
            let items = |r: &MilestoneRetrospect| {
                serde_json::to_value((&r.factory_items, &r.other_items)).unwrap()
            };
            assert_eq!(items(&m.read), items(&read), "mark {}", m.read.mark_miles);
        }
    }

    #[tokio::test]
    async fn the_default_leaves_out_done_items_and_counts_every_item() {
        let db = test_db().await;
        let v = car_with_an_oil_gap(&db).await;

        let listed = list_passed(&db, v, None, false, today()).await.unwrap();

        assert_empty(&listed[0].read.factory_items);
        assert_eq!(
            listed[0].counts,
            ResultCounts {
                done: 1,
                not_done: 0,
                no_record: 0
            }
        );
        assert_eq!(listed[1].read.factory_items.len(), 1);
        assert_eq!(listed[1].counts.not_done, 1);
        assert_eq!(listed[4].counts.no_record, 1);
    }

    #[tokio::test]
    async fn one_mark_narrows_the_list_and_a_refused_mark_is_invalid() {
        let db = test_db().await;
        let v = car_with_an_oil_gap(&db).await;

        let one = list_passed(&db, v, Some(50_000), false, today())
            .await
            .unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].read.mark_miles, 50_000);

        for mark in [55_000, 80_000] {
            let err = list_passed(&db, v, Some(mark), false, today())
                .await
                .unwrap_err();
            assert!(
                matches!(err, DomainError::Invalid { .. }),
                "{mark}: {err:?}"
            );
        }
    }

    // The History tab links at most PASSED_MARKS_SHOWN marks, and a gap lower
    // down is still a gap.
    #[tokio::test]
    async fn the_list_is_not_cut_to_the_marks_the_history_tab_links() {
        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;
        log(&db, v, 20_000, "2024-01-01").await;
        log(&db, v, 150_000, "2026-11-01").await;

        let listed = list_passed(&db, v, None, false, today()).await.unwrap();

        let marks: Vec<i32> = listed.iter().map(|m| m.read.mark_miles).collect();
        let expected: Vec<i32> = (1..=15).rev().map(|n| n * 10_000).collect();
        assert_eq!(marks, expected);
        assert!(marks.len() > super::super::PASSED_MARKS_SHOWN);
    }

    #[tokio::test]
    async fn a_car_with_no_record_lists_nothing_and_a_missing_car_is_not_found() {
        let db = test_db().await;
        let v = VehicleFixture::new().insert_id(&db).await;

        assert_empty(&list_passed(&db, v, None, true, today()).await.unwrap());
        let err = list_passed(&db, v + 100, None, true, today())
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::NotFound { .. }), "{err:?}");
    }
}
