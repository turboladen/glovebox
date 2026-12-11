use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// One warranty a vehicle holds, the car's own or a component's: what it
/// covers, who grants it and the bounds it ends at. It has an expiry date, an
/// expiry odometer reading or both.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "vehicle_warranties")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub vehicle_id: i32,
    pub covers: String,
    pub granted_by: Option<String>,
    pub starts_on: Option<chrono::NaiveDate>,
    pub expires_on: Option<chrono::NaiveDate>,
    pub expires_miles: Option<i32>,
    pub conditions: Option<String>,
    pub notes: Option<String>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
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

super::stamp_on_insert!(created_at, updated_at);
