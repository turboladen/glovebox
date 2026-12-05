//! Inputs for the undo tools.

use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UndoDeleteInput {
    /// Vehicle id, from `list_vehicles`.
    pub vehicle_id: i32,
    /// The `undo_id` a delete replied with, or one from `list_deleted`.
    pub undo_id: i32,
}
