use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

crate::vocab::vocabulary! {
    /// The kind of record a delete removed and can put back.
    pub enum DeletedKind {
        Todo => "todo",
        Mileage => "mileage",
        WearReading => "wear_reading",
        IncidentFollowup => "incident_followup",
        NeedOption => "need_option",
        Need => "need",
    }
}

/// A record a delete removed, kept as JSON so the delete can be undone.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "deleted_records")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub vehicle_id: i32,
    pub kind: DeletedKind,
    pub record_id: i32,
    pub payload: String,
    pub deleted_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::vehicle::Entity",
        from = "Column::VehicleId",
        to = "super::vehicle::Column::Id"
    )]
    Vehicle,
}

impl Related<super::vehicle::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Vehicle.def()
    }
}

super::stamp_on_insert!(deleted_at);
