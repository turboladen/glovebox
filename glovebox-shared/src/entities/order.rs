use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// One purchase from a seller: its number, its day and the totals it states.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "orders")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub seller: String,
    pub order_number: Option<String>,
    pub ordered_on: Option<chrono::NaiveDate>,
    pub subtotal_cents: Option<i32>,
    pub tax_cents: Option<i32>,
    pub shipping_cents: Option<i32>,
    pub total_cents: Option<i32>,
    pub notes: Option<String>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::order_line::Entity")]
    Lines,
}

impl Related<super::order_line::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Lines.def()
    }
}

super::stamp_on_insert!(created_at, updated_at);
