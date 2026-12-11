use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

crate::vocab::vocabulary! {
    /// Where a part stands, from bought to off the car.
    pub enum PartStatus {
        Purchased => "purchased",
        Installed => "installed",
        Replaced => "replaced",
        // The part went back to the seller.
        Returned => "returned",
    }
}

crate::vocab::vocabulary! {
    /// Who brings a part to the job.
    pub enum Supplier {
        // The tools call the owner `self`.
        Owner => "self",
        Shop => "shop",
    }
}

crate::vocab::vocabulary! {
    /// How the owner knows a part is on the car.
    pub enum InstallBasis {
        // The invoice names this part.
        InvoiceListsPart => "invoice_lists_part",
        // The invoice says the shop fitted the customer's parts and names none.
        InvoiceMentionsCustomerParts => "invoice_mentions_customer_parts",
        // The owner looked at the car and the part is on it.
        OwnerVerified => "owner_verified",
    }
}

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "parts")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub vehicle_id: i32,
    pub name: String,
    pub manufacturer: Option<String>,
    pub part_number: Option<String>,
    pub oe_part_number_replaced: Option<String>,
    pub seller: Option<String>,
    pub purchase_date: Option<chrono::NaiveDate>,
    pub cost_cents: Option<i32>,
    pub cost_currency: Option<String>,
    pub status: PartStatus,
    pub installed_date: Option<chrono::NaiveDate>,
    pub installed_odometer: Option<i32>,
    pub installed_service_id: Option<i32>,
    pub replaced_date: Option<chrono::NaiveDate>,
    pub replaced_odometer: Option<i32>,
    pub notes: Option<String>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
    pub manufacturer_url: Option<String>,
    pub retailer_url: Option<String>,
    pub location: Option<String>,
    pub warranty_expires_on: Option<chrono::NaiveDate>,
    pub warranty_expires_miles: Option<i32>,
    pub supplied_by: Supplier,
    pub received_on: Option<chrono::NaiveDate>,
    pub returned_on: Option<chrono::NaiveDate>,
    pub return_reason: Option<String>,
    pub order_ref: Option<String>,
    pub returned_from_need_id: Option<i32>,
    pub wears_component: Option<super::wear_reading::WearComponent>,
    pub wears_axle: Option<super::wear_reading::Axle>,
    /// Whether the part has arrived. `received_on` is the day when it is known.
    pub received: bool,
    /// How the owner knows the part is on the car; NULL when nobody has said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_basis: Option<InstallBasis>,
    /// The day the owner looked at the car, with `owner_verified` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_verified_on: Option<chrono::NaiveDate>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::job_need::Entity",
        from = "Column::ReturnedFromNeedId",
        to = "super::job_need::Column::Id"
    )]
    ReturnedFromNeed,
    #[sea_orm(
        belongs_to = "super::vehicle::Entity",
        from = "Column::VehicleId",
        to = "super::vehicle::Column::Id"
    )]
    Vehicle,
    #[sea_orm(
        belongs_to = "super::service_record::Entity",
        from = "Column::InstalledServiceId",
        to = "super::service_record::Column::Id"
    )]
    ServiceRecord,
    #[sea_orm(has_many = "super::part_content::Entity")]
    Contents,
}

impl Related<super::vehicle::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Vehicle.def()
    }
}

impl Related<super::service_record::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ServiceRecord.def()
    }
}

impl Related<super::part_content::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Contents.def()
    }
}

super::stamp_on_insert!(created_at, updated_at);
