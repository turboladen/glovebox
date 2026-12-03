use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// One change to a schedule item's mileage or time interval: the intervals
/// before and after, the day it changed, and why.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "schedule_interval_changes")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub schedule_item_id: i32,
    pub changed_on: chrono::NaiveDate,
    pub old_interval_miles: Option<i32>,
    pub old_interval_months: Option<i32>,
    pub new_interval_miles: Option<i32>,
    pub new_interval_months: Option<i32>,
    pub reason: Option<String>,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::maintenance_schedule_item::Entity",
        from = "Column::ScheduleItemId",
        to = "super::maintenance_schedule_item::Column::Id"
    )]
    MaintenanceScheduleItem,
}

impl Related<super::maintenance_schedule_item::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::MaintenanceScheduleItem.def()
    }
}

super::stamp_on_insert!(created_at);
