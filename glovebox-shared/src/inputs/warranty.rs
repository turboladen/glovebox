use chrono::NaiveDate;

/// A warranty to record on a vehicle. `expires_on` and `expires_miles` are
/// the absolute end, a day and an odometer reading, and at least one is set.
#[derive(Clone, Debug, Default)]
pub struct NewWarranty {
    /// What the warranty covers, such as `Vehicle` for the car's own
    /// coverage or the component a coverage extension names.
    pub covers: String,
    pub granted_by: Option<String>,
    pub starts_on: Option<NaiveDate>,
    pub expires_on: Option<NaiveDate>,
    pub expires_miles: Option<i32>,
    pub conditions: Option<String>,
    pub notes: Option<String>,
}

/// A correction to a vehicle's warranty. A field left `None` keeps its
/// value, and `Some(None)` clears a field that may be empty.
#[derive(Clone, Debug, Default)]
pub struct UpdateWarranty {
    pub covers: Option<String>,
    pub granted_by: Option<Option<String>>,
    pub starts_on: Option<Option<NaiveDate>>,
    pub expires_on: Option<Option<NaiveDate>>,
    pub expires_miles: Option<Option<i32>>,
    pub conditions: Option<Option<String>>,
    pub notes: Option<Option<String>>,
}
