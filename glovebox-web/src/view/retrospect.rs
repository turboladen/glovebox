//! The values a passed milestone's page prints.

use glovebox_shared::services::{
    milestone::{self, MilestoneRetrospect, RetrospectItem, SlotResult, SlotService},
    reminders,
};

use super::{PillKind, Tag, VehicleLink};

impl PillKind {
    fn of_slot(result: SlotResult) -> Self {
        match result {
            SlotResult::Done => Self::Ok,
            SlotResult::NotDone => Self::Todo,
            SlotResult::NoRecord => Self::Plain,
        }
    }
}

impl Tag {
    /// Builds the tag one item of a passed milestone shows, such as "Not
    /// done".
    fn of_slot(result: SlotResult) -> Self {
        Self {
            kind: PillKind::of_slot(result).class(),
            text: match result {
                SlotResult::Done => "Done",
                SlotResult::NotDone => "Not done",
                SlotResult::NoRecord => "No record",
            }
            .to_owned(),
        }
    }
}

/// A passed milestone's page.
pub struct RetrospectPageView {
    /// The milestone's name, such as `60k service`.
    pub title: String,
    pub vehicle: VehicleLink,
    /// The mark as a mileage, such as `60,000 mi`.
    pub mark: String,
    /// Says when the car passed the mark; none when no recorded reading is
    /// at or above it.
    pub passed: Option<String>,
    /// The results counted on one line.
    pub summary: String,
    /// Where the records start and end, printed only when that explains an
    /// item with no record.
    pub records: Option<String>,
    /// The factory items, then the others; a group with no item is left out.
    pub groups: Vec<RetrospectGroup>,
    /// Names the items counted only by time, which the page leaves out.
    pub time_only_note: Option<String>,
    /// Counts the services no odometer reading could place.
    pub unplaced_note: Option<String>,
}

/// One panel of a passed milestone's items.
pub struct RetrospectGroup {
    /// The heading's id, which names the panel.
    pub id: &'static str,
    pub heading: &'static str,
    pub rows: Vec<RetrospectRow>,
}

/// One item of a passed milestone.
pub struct RetrospectRow {
    pub name: String,
    /// The item's mileage interval, such as `10,000 mi`.
    pub interval: String,
    pub result: Tag,
    /// The page of the service that did the item, for a done item.
    pub service_href: Option<String>,
    /// The service's odometer and day.
    pub service: Option<String>,
    /// How far from the mark the service read.
    pub distance: Option<String>,
    /// How many other services in the window did the item.
    pub others: Option<String>,
}

impl RetrospectRow {
    fn of(vid: i32, item: &RetrospectItem) -> Self {
        let s = item.service.as_ref();
        Self {
            name: item.name.clone(),
            interval: reminders::judged_at(item.interval_miles, false),
            result: Tag::of_slot(item.result),
            service_href: s.map(|s| crate::pages::service_path(vid, s.service_id)),
            service: s.map(SlotService::odometer_text),
            distance: s.map(SlotService::distance_text),
            others: s.and_then(SlotService::others_text),
        }
    }
}

impl From<&MilestoneRetrospect> for RetrospectPageView {
    fn from(r: &MilestoneRetrospect) -> Self {
        let vid = r.vehicle_id;
        let rows = |items: &[RetrospectItem]| -> Vec<RetrospectRow> {
            items.iter().map(|i| RetrospectRow::of(vid, i)).collect()
        };
        let groups = [
            ("milestone-factory", "Factory items", rows(&r.factory_items)),
            ("milestone-other", "Other items", rows(&r.other_items)),
        ]
        .into_iter()
        .filter(|(_, _, rows)| !rows.is_empty())
        .map(|(id, heading, rows)| RetrospectGroup { id, heading, rows })
        .collect();
        Self {
            title: r.name.clone(),
            vehicle: VehicleLink::new(vid, &r.vehicle_name),
            mark: reminders::judged_at(r.mark_miles, false),
            passed: r.passed_text(),
            summary: r.summary(),
            records: records_text(r),
            groups,
            time_only_note: r.time_only_note(),
            unplaced_note: r.unplaced_note(),
        }
    }
}

fn records_text(r: &MilestoneRetrospect) -> Option<String> {
    let notes: Vec<String> = [r.records_start_note(), r.records_end_note()]
        .into_iter()
        .flatten()
        .collect();
    (!notes.is_empty()).then(|| notes.join(" "))
}

/// A passed milestone linked to its page, as a car's History page lists it.
pub struct MilestoneLink {
    pub name: String,
    pub href: String,
}

impl MilestoneLink {
    /// The link to vehicle `vid`'s milestone at `mark_miles`.
    pub fn new(vid: i32, mark_miles: i32) -> Self {
        Self {
            name: milestone::label(mark_miles),
            href: crate::pages::milestone_path(vid, mark_miles),
        }
    }
}
