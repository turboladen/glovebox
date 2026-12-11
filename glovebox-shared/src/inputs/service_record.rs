use crate::{
    entities::{
        service_record::{DocumentKind, Payer, Performer},
        service_record_line_item::WorkKind,
    },
    inputs::{part::NewPart, shop::ShopChoice},
};

pub struct NewLineItem {
    pub description: String,
    pub work_kind: WorkKind,
    /// `None` means the line follows the service's payer.
    pub paid_by: Option<Payer>,
    pub quantity: Option<f64>,
    pub unit_cost_cents: Option<i32>,
    pub cost_cents: Option<i32>,
}

#[derive(Default)]
pub struct NewServiceRecord {
    pub service_date: chrono::NaiveDate,
    /// Last day of the work for multi-day jobs; never before `service_date`.
    pub end_date: Option<chrono::NaiveDate>,
    /// Defaults to the shop.
    pub performed_by: Option<Performer>,
    pub mileage: Option<i32>,
    pub description: Option<String>,
    pub parts_cost_cents: Option<i32>,
    pub labor_cost_cents: Option<i32>,
    pub total_cost_cents: Option<i32>,
    /// What the owner paid of the total when the invoice states a flat amount,
    /// such as a deductible, that fits no line. Never negative or above the
    /// total, and needs a total.
    pub owner_paid_cents: Option<i32>,
    /// The kind of document the service is recorded from.
    pub document_kind: Option<DocumentKind>,
    /// The total the document prints as an estimate, never negative. No sum
    /// counts it, and it holds beside a total.
    pub estimated_total_cents: Option<i32>,
    /// The shop that did the work; a blank name names none.
    pub shop: Option<ShopChoice>,
    pub notes: Option<String>,
    /// Defaults to the owner.
    pub paid_by: Option<Payer>,
    pub payer_note: Option<String>,
    pub schedule_item_ids: Option<Vec<i32>>,
    pub part_ids: Option<Vec<i32>>,
    /// How the invoice backs the parts named in `part_ids`, each one that the
    /// record does not install yet and that the owner has not checked. Needs
    /// `part_ids`; never `owner_verified`.
    pub fitted_parts_basis: Option<crate::entities::part::InstallBasis>,
    /// Parts created and installed by this record.
    pub parts: Option<Vec<NewPart>>,
    pub line_items: Option<Vec<NewLineItem>>,
    /// Invoice/receipt number. When present, the record is hard-idempotent on
    /// `(vehicle_id, invoice_ref)`: re-recording the same ref returns the
    /// existing record instead of creating a duplicate.
    pub invoice_ref: Option<String>,
    /// To-do items this service completes. Each must be an open item on the
    /// same vehicle; its schedule item, if any, is linked so the reminder
    /// clears.
    pub work_item_ids: Option<Vec<i32>>,
    /// Same-vehicle incidents this service fixed. Each is marked resolved.
    pub resolved_incident_ids: Option<Vec<i32>>,
    /// Same-vehicle incidents first noticed during this service. An incident
    /// can be noticed during only one service.
    pub noticed_incident_ids: Option<Vec<i32>>,
    /// Same-vehicle recalls (research findings with category `recall`) this
    /// service performed.
    pub recall_finding_ids: Option<Vec<i32>>,
    /// The appointment this invoice settles. It must belong to the same
    /// vehicle and be neither cancelled nor closed. Naming it installs and
    /// completes nothing; `work_item_ids` and `part_ids` do that.
    pub appointment_id: Option<i32>,
    /// Wear readings the service took. Each takes the service's date and
    /// mileage unless it gives its own.
    pub wear_readings: Option<Vec<crate::inputs::wear::NewWearReading>>,
}

#[derive(Default)]
pub struct UpdateServiceRecord {
    pub service_date: Option<chrono::NaiveDate>,
    pub end_date: Option<Option<chrono::NaiveDate>>,
    /// Plain option: the column is non-nullable, so there is no "clear" case.
    pub performed_by: Option<Performer>,
    pub mileage: Option<Option<i32>>,
    pub description: Option<Option<String>>,
    pub parts_cost_cents: Option<Option<i32>>,
    pub labor_cost_cents: Option<Option<i32>>,
    pub total_cost_cents: Option<Option<i32>>,
    /// Set, change or clear the owner's share of the total. The final state
    /// must hold the same rules as `NewServiceRecord::owner_paid_cents`.
    pub owner_paid_cents: Option<Option<i32>>,
    /// Set, change or clear the kind of document.
    pub document_kind: Option<Option<DocumentKind>>,
    /// Set, change or clear the estimated total. It must hold the same rules
    /// as `NewServiceRecord::estimated_total_cents`.
    pub estimated_total_cents: Option<Option<i32>>,
    pub shop: Option<Option<ShopChoice>>,
    pub notes: Option<Option<String>>,
    /// Plain option: the column is non-nullable, so there is no "clear" case.
    pub paid_by: Option<Payer>,
    pub payer_note: Option<Option<String>>,
    pub schedule_item_ids: Option<Vec<i32>>,
    pub part_ids: Option<Vec<i32>>,
    /// How the invoice backs each part this update adds through `part_ids`.
    /// Needs `part_ids`; never `owner_verified`.
    pub fitted_parts_basis: Option<crate::entities::part::InstallBasis>,
    pub line_items: Option<Vec<NewLineItem>>,
    /// Set, change or clear the invoice number. A blank value clears it.
    pub invoice_ref: Option<Option<String>>,
    /// When present, replaces the recalls this service performed.
    pub recall_finding_ids: Option<Vec<i32>>,
    /// When present, replaces the jobs this service completed. A job added
    /// must be planned.
    pub work_item_ids: Option<Vec<i32>>,
    /// When present, replaces the same-vehicle incidents this service's
    /// invoice names as fixed. Each one the list adds is marked resolved,
    /// and one named beside the job filed from it stays resolved by this
    /// service when that job is taken off. The incident of a job the same
    /// call takes off is ignored unless the invoice already names it.
    pub resolved_incident_ids: Option<Vec<i32>>,
    /// What happened to the work this update takes off the service: the
    /// jobs, fitted parts, recalls and incidents its lists leave out.
    /// Required when it takes any off, and ignored otherwise.
    pub completed_work: Option<crate::services::service_record::CompletedWork>,
    /// Set, change or clear the appointment this invoice settles. The same
    /// rules as `NewServiceRecord::appointment_id` apply to a new value.
    pub appointment_id: Option<Option<i32>>,
}

/// Which of a vehicle's services a list keeps. An empty field keeps all.
#[derive(Default)]
pub struct ServiceFilter {
    /// The earliest service date kept.
    pub from: Option<chrono::NaiveDate>,
    /// The latest service date kept.
    pub to: Option<chrono::NaiveDate>,
    /// Keeps the services at this shop. The id must name a shop.
    pub shop_id: Option<i32>,
    /// Keeps the services with at least one line of this kind.
    pub work_kind: Option<WorkKind>,
    /// The most services returned, counted from the newest.
    pub limit: Option<u32>,
}
