//! The short form of a `record_service` or `correct_service` reply.

use serde::Serialize;

use super::{
    InvoiceOnOtherVehicle, OpenIncident, PossibleDuplicate, ServiceRecordWithLinks, UnfittedNeed,
};
use crate::{
    entities::service_record::DocumentKind,
    services::{detail::Detail, part::SameOrderPart, work_item::WorkItemRef},
};

#[cfg(any(test, feature = "test-support"))]
use crate::{
    entities::part::PartStatus,
    inputs::service_record::NewServiceRecord,
    test_support::{date, seed_vehicle, test_db},
};

/// A service write's reply in the detail the caller asked for.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ServiceReply {
    Short(Box<ShortServiceReply>),
    Full(Box<ServiceRecordWithLinks>),
}

/// What a service write reports in its short form: the record's headline
/// figures, the ids of what the call wrote or linked, and every follow-up key
/// of [`ServiceRecordWithLinks`] with the same name, value and presence rule.
/// The lines, parts, incidents and recalls themselves are read with
/// `get_service`.
#[derive(Debug, Serialize)]
pub struct ShortServiceReply {
    pub id: i32,
    pub vehicle_id: i32,
    pub service_date: chrono::NaiveDate,
    pub description: Option<String>,
    pub total_cost_cents: Option<i32>,
    pub owner_paid_cents: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_kind: Option<DocumentKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_total_cents: Option<i32>,
    pub lines_total_cents: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub appointment_id: Option<i32>,
    pub line_item_count: usize,
    pub part_ids: Vec<i32>,
    pub schedule_item_ids: Vec<i32>,
    pub completed_work_item_ids: Vec<i32>,
    pub resolved_incident_ids: Vec<i32>,
    pub noticed_incident_ids: Vec<i32>,
    pub performed_recall_ids: Vec<i32>,
    pub wear_reading_ids: Vec<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quoted_work_items: Vec<WorkItemRef>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub already_recorded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub possible_duplicates: Vec<PossibleDuplicate>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub invoice_on_other_vehicles: Vec<InvoiceOnOtherVehicle>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub same_order_parts: Vec<SameOrderPart>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unfitted_needs: Vec<UnfittedNeed>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reopened_appointment_ids: Vec<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unassigned_job_ids: Vec<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub released_schedule_item_ids: Vec<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recalls_kept_not_applicable: Vec<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recalls_still_done_elsewhere: Vec<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recalls_done_by_a_job: Vec<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub incidents_kept_resolved: Vec<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub incident_names_ignored: Vec<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_incidents: Option<Vec<OpenIncident>>,
}

impl ServiceRecordWithLinks {
    /// The reply a service write sends: this read as it is for `full`, and
    /// the [`ShortServiceReply`] built from it for `short`.
    #[must_use]
    pub fn into_reply(self, detail: Detail) -> ServiceReply {
        match detail {
            Detail::Full => ServiceReply::Full(Box::new(self)),
            Detail::Short => ServiceReply::Short(Box::new(self.into_short())),
        }
    }

    fn into_short(self) -> ShortServiceReply {
        ShortServiceReply {
            id: self.record.id,
            vehicle_id: self.record.vehicle_id,
            service_date: self.record.service_date,
            description: self.record.description,
            total_cost_cents: self.record.total_cost_cents,
            owner_paid_cents: self.record.owner_paid_cents,
            document_kind: self.record.document_kind,
            estimated_total_cents: self.record.estimated_total_cents,
            lines_total_cents: self.lines_total_cents,
            note: self.note,
            appointment_id: self.record.appointment_id,
            line_item_count: self.line_items.len(),
            part_ids: self.part_ids,
            schedule_item_ids: self.schedule_item_ids,
            completed_work_item_ids: self.completed_work_items.iter().map(|j| j.id).collect(),
            resolved_incident_ids: self.resolved_incidents.iter().map(|i| i.id).collect(),
            noticed_incident_ids: self.noticed_incidents.iter().map(|i| i.id).collect(),
            performed_recall_ids: self
                .performed_recalls
                .iter()
                .map(|r| r.finding_id)
                .collect(),
            wear_reading_ids: self.wear_readings.iter().map(|w| w.id).collect(),
            quoted_work_items: self.quoted_work_items,
            already_recorded: self.already_recorded,
            message: self.message,
            possible_duplicates: self.possible_duplicates,
            invoice_on_other_vehicles: self.invoice_on_other_vehicles,
            same_order_parts: self.same_order_parts,
            unfitted_needs: self.unfitted_needs,
            reopened_appointment_ids: self.reopened_appointment_ids,
            unassigned_job_ids: self.unassigned_job_ids,
            released_schedule_item_ids: self.released_schedule_item_ids,
            recalls_kept_not_applicable: self.recalls_kept_not_applicable,
            recalls_still_done_elsewhere: self.recalls_still_done_elsewhere,
            recalls_done_by_a_job: self.recalls_done_by_a_job,
            incidents_kept_resolved: self.incidents_kept_resolved,
            incident_names_ignored: self.incident_names_ignored,
            open_incidents: self.open_incidents,
        }
    }
}

/// A read with every follow-up filled, so each follow-up key serializes.
#[cfg(any(test, feature = "test-support"))]
pub async fn read_with_every_follow_up() -> ServiceRecordWithLinks {
    let db = test_db().await;
    let vehicle_id = seed_vehicle(&db).await;
    let mut read = super::create(
        &db,
        vehicle_id,
        NewServiceRecord {
            service_date: date("2024-03-01"),
            mileage: None,
            description: Some("Brakes".into()),
            parts_cost_cents: None,
            labor_cost_cents: None,
            total_cost_cents: Some(5_000),
            owner_paid_cents: None,
            document_kind: Some(DocumentKind::Invoice),
            estimated_total_cents: Some(4_000),
            shop: None,
            notes: None,
            paid_by: None,
            payer_note: None,
            schedule_item_ids: None,
            part_ids: None,
            fitted_parts_basis: None,
            line_items: None,
            invoice_ref: Some("INV-1".into()),
            end_date: None,
            performed_by: None,
            work_item_ids: None,
            resolved_incident_ids: None,
            noticed_incident_ids: None,
            recall_finding_ids: None,
            parts: None,
            appointment_id: None,
            wear_readings: None,
        },
    )
    .await
    .unwrap();
    read.quoted_work_items = vec![WorkItemRef {
        id: 1,
        title: "Quote".into(),
    }];
    read.note = Some("The total and the lines differ.".into());
    read.already_recorded = true;
    read.message = Some("Nothing was applied.".into());
    read.possible_duplicates = vec![PossibleDuplicate {
        id: 2,
        service_date: date("2024-03-01"),
        description: None,
        total_cost_cents: None,
    }];
    read.invoice_on_other_vehicles = vec![InvoiceOnOtherVehicle {
        vehicle_id: 2,
        vehicle_name: "Other".into(),
        service_id: 1,
        service_date: date("2024-03-01"),
    }];
    read.same_order_parts = vec![SameOrderPart {
        part_id: 3,
        vehicle_id: 2,
        vehicle_name: "Other".into(),
        name: "Pads".into(),
        part_number: None,
        status: PartStatus::Purchased,
    }];
    read.unfitted_needs = vec![UnfittedNeed {
        need_id: 4,
        name: "Pads".into(),
        job_title: "Brakes".into(),
        part_id: 3,
    }];
    read.reopened_appointment_ids = vec![5];
    read.unassigned_job_ids = vec![6];
    read.released_schedule_item_ids = vec![7];
    read.recalls_kept_not_applicable = vec![8];
    read.recalls_still_done_elsewhere = vec![9];
    read.recalls_done_by_a_job = vec![10];
    read.incidents_kept_resolved = vec![11];
    read.incident_names_ignored = vec![12];
    read.open_incidents = Some(Vec::new());
    read
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    // The keys of a full read that only the full form carries: the record's
    // other columns and the rows behind the short form's ids.
    const FULL_ONLY: &[&str] = &[
        "mileage",
        "parts_cost_cents",
        "parts_cost_currency",
        "labor_cost_cents",
        "labor_cost_currency",
        "total_cost_currency",
        "notes",
        "created_at",
        "updated_at",
        "shop_id",
        "shop_name",
        "paid_by",
        "payer_note",
        "invoice_ref",
        "performed_by",
        "end_date",
        "parts",
        "wear_readings",
        "line_items",
        "noticed_incidents",
        "resolved_incidents",
        "performed_recalls",
        "completed_work_items",
    ];

    fn keys(value: &serde_json::Value) -> BTreeSet<String> {
        value
            .as_object()
            .expect("a JSON object")
            .keys()
            .cloned()
            .collect()
    }

    #[tokio::test]
    async fn the_short_form_keeps_every_follow_up_key_of_the_full_read() {
        let read = read_with_every_follow_up().await;
        let ServiceRecordWithLinks {
            record: _,
            shop: _,
            schedule_item_ids: _,
            part_ids: _,
            parts: _,
            wear_readings: _,
            line_items: _,
            noticed_incidents: _,
            resolved_incidents: _,
            performed_recalls: _,
            completed_work_items: _,
            quoted_work_items: _,
            already_recorded: _,
            message: _,
            lines_total_cents: _,
            note: _,
            possible_duplicates: _,
            invoice_on_other_vehicles: _,
            same_order_parts: _,
            unfitted_needs: _,
            reopened_appointment_ids: _,
            unassigned_job_ids: _,
            released_schedule_item_ids: _,
            recalls_kept_not_applicable: _,
            recalls_still_done_elsewhere: _,
            recalls_done_by_a_job: _,
            incidents_kept_resolved: _,
            incident_names_ignored: _,
            open_incidents: _,
        } = &read;
        let full = serde_json::to_value(&read).unwrap();
        let short = serde_json::to_value(read.into_reply(Detail::Short)).unwrap();

        // The full read's own keys minus the ones only it carries are the
        // short form's, whatever else the short form adds.
        let kept: BTreeSet<String> = keys(&full)
            .into_iter()
            .filter(|k| !FULL_ONLY.contains(&k.as_str()))
            .collect();
        let short_keys = keys(&short);
        let missing: Vec<_> = kept.difference(&short_keys).collect();
        assert!(
            missing.is_empty(),
            "the short form drops {missing:?}: add each to ShortServiceReply or to FULL_ONLY"
        );
        let added: BTreeSet<&str> = short_keys
            .iter()
            .map(String::as_str)
            .filter(|k| !kept.contains(*k))
            .collect();
        let expected_added: BTreeSet<&str> = [
            "line_item_count",
            "completed_work_item_ids",
            "resolved_incident_ids",
            "noticed_incident_ids",
            "performed_recall_ids",
            "wear_reading_ids",
        ]
        .into_iter()
        .collect();
        assert_eq!(added, expected_added);
        for key in &kept {
            assert_eq!(short[key], full[key], "{key} reads the same in both forms");
        }
    }

    #[tokio::test]
    async fn the_full_form_is_the_read_unchanged() {
        let read = read_with_every_follow_up().await;
        let direct = serde_json::to_value(&read).unwrap();
        let full = serde_json::to_value(read.into_reply(Detail::Full)).unwrap();
        assert_eq!(full, direct);
    }
}
