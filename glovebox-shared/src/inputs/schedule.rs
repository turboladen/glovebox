#[derive(Default)]
pub struct NewScheduleItem {
    pub platform_id: Option<i32>,
    pub model_template_id: Option<i32>,
    pub vehicle_id: Option<i32>,
    pub overrides_item_id: Option<i32>,
    pub name: String,
    pub description: Option<String>,
    pub interval_miles: Option<i32>,
    pub interval_months: Option<i32>,
    pub warning_miles: Option<i32>,
    pub warning_days: Option<i32>,
    pub enabled: Option<bool>,
    pub source: Option<String>,
    pub notes: Option<String>,
    pub is_factory_recommended: Option<bool>,
    pub labor_categories: Option<String>,
    /// Estimated cost per occurrence, integer cents. Feeds the budget
    /// forecast.
    pub est_cost_cents: Option<i32>,
    /// A due date the owner states for a vehicle's own item. Only a vehicle's
    /// own item holds one.
    pub next_due_on: Option<chrono::NaiveDate>,
    /// Paperwork such as registration, an inspection sticker or insurance,
    /// not work on the car. Only a vehicle's own item is one.
    pub is_renewal: bool,
    /// Why the interval the vehicle tracks under the name changed, when the
    /// new item replaces an inherited one with different intervals. A blank
    /// reason is stored as absent.
    pub reason: Option<String>,
}

#[derive(Default)]
pub struct UpdateScheduleItem {
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub interval_miles: Option<Option<i32>>,
    pub interval_months: Option<Option<i32>>,
    pub warning_miles: Option<Option<i32>>,
    pub warning_days: Option<Option<i32>>,
    pub enabled: Option<bool>,
    pub source: Option<Option<String>>,
    pub notes: Option<Option<String>>,
    pub is_factory_recommended: Option<Option<bool>>,
    pub labor_categories: Option<Option<String>>,
    pub est_cost_cents: Option<Option<i32>>,
    pub next_due_on: Option<Option<chrono::NaiveDate>>,
    pub is_renewal: Option<bool>,
    /// Why the interval changed, kept with the change. A blank reason is
    /// stored as absent.
    pub reason: Option<String>,
}
