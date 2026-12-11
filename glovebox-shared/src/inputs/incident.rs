//! Domain inputs for incidents and their followups.

use crate::{dates::EventDate, entities::incident::IncidentCategory};

/// When a new incident happened, as the caller states it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    /// The current local date and time on the server's clock.
    #[default]
    Now,
    /// The owner does not know when it happened; the incident has no date.
    Unknown,
    /// A day, a date and time, a month or a year.
    At(EventDate),
}

impl When {
    /// The date stored for the incident: `None` for an unknown date.
    #[must_use]
    pub fn resolve(self) -> Option<EventDate> {
        match self {
            Self::Now => Some(crate::dates::local_now().into()),
            Self::Unknown => None,
            Self::At(at) => Some(at),
        }
    }
}

/// A date as `At`, and none as `Unknown`.
impl From<Option<EventDate>> for When {
    fn from(at: Option<EventDate>) -> Self {
        at.map_or(Self::Unknown, Self::At)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl From<crate::dates::DayOrTime> for When {
    fn from(at: crate::dates::DayOrTime) -> Self {
        Self::At(at.into())
    }
}

impl From<chrono::NaiveDate> for When {
    fn from(day: chrono::NaiveDate) -> Self {
        Self::At(day.into())
    }
}

pub struct NewIncident {
    pub category: IncidentCategory,
    pub title: String,
    pub description: Option<String>,
    pub odometer: Option<i32>,
    /// When it happened; [`When::Now`] by default.
    pub occurred_at: When,
    pub obd_codes: Option<String>,
    pub notes: Option<String>,
    pub fault: Option<String>,
    pub other_party_name: Option<String>,
    pub other_party_phone: Option<String>,
    pub other_party_email: Option<String>,
    pub other_party_insurance: Option<String>,
    pub other_party_policy_number: Option<String>,
    pub insurance_claim_number: Option<String>,
    pub insurance_adjuster: Option<String>,
    pub insurance_adjuster_phone: Option<String>,
    /// Earlier same-vehicle incident this one is a recurrence of.
    pub recurrence_of_id: Option<i32>,
    /// Same-vehicle service where this incident was noticed.
    pub noticed_during_service_id: Option<i32>,
    /// Same-vehicle services that resolved this incident. Linking any marks
    /// the incident resolved.
    pub resolved_by_service_ids: Option<Vec<i32>>,
}

impl Default for NewIncident {
    fn default() -> Self {
        NewIncident {
            category: IncidentCategory::General,
            title: String::new(),
            description: None,
            odometer: None,
            occurred_at: When::Now,
            obd_codes: None,
            notes: None,
            fault: None,
            other_party_name: None,
            other_party_phone: None,
            other_party_email: None,
            other_party_insurance: None,
            other_party_policy_number: None,
            insurance_claim_number: None,
            insurance_adjuster: None,
            insurance_adjuster_phone: None,
            recurrence_of_id: None,
            noticed_during_service_id: None,
            resolved_by_service_ids: None,
        }
    }
}

#[derive(Default)]
pub struct UpdateIncident {
    pub category: Option<IncidentCategory>,
    pub title: Option<String>,
    pub description: Option<Option<String>>,
    pub odometer: Option<Option<i32>>,
    /// `Some(None)` marks the date unknown.
    pub occurred_at: Option<Option<EventDate>>,
    pub obd_codes: Option<Option<String>>,
    pub resolved: Option<bool>,
    pub notes: Option<Option<String>>,
    pub fault: Option<Option<String>>,
    pub other_party_name: Option<Option<String>>,
    pub other_party_phone: Option<Option<String>>,
    pub other_party_email: Option<Option<String>>,
    pub other_party_insurance: Option<Option<String>>,
    pub other_party_policy_number: Option<Option<String>>,
    pub insurance_claim_number: Option<Option<String>>,
    pub insurance_adjuster: Option<Option<String>>,
    pub insurance_adjuster_phone: Option<Option<String>>,
    pub total_repair_cost_cents: Option<Option<i32>>,
    pub deductible_cents: Option<Option<i32>>,
    pub insurance_payout_cents: Option<Option<i32>>,
    pub recurrence_of_id: Option<Option<i32>>,
    /// When present, replaces the services that resolved the incident
    /// wholesale and marks it resolved unless `resolved` says otherwise. An
    /// empty list removes every resolving service and marks the incident
    /// unresolved unless `resolved` says otherwise. The service that noticed
    /// the incident is left alone.
    pub resolved_by_service_ids: Option<Vec<i32>>,
    /// Set, change or clear the same-vehicle service during which the
    /// incident was noticed.
    pub noticed_during_service_id: Option<Option<i32>>,
}

pub struct NewFollowup {
    pub occurred_at: crate::dates::DayOrTime,
    pub contact_method: Option<String>,
    pub contact_with: Option<String>,
    pub summary: String,
    pub notes: Option<String>,
}

/// A correction to a followup. A field left `None` keeps its stored value, and
/// `Some(None)` clears a field that may be empty.
#[derive(Default)]
pub struct UpdateFollowup {
    pub occurred_at: Option<crate::dates::DayOrTime>,
    pub summary: Option<String>,
    pub contact_method: Option<Option<String>>,
    pub contact_with: Option<Option<String>>,
    pub notes: Option<Option<String>>,
}

/// Which of a vehicle's incidents a list keeps. An empty field keeps all.
#[derive(Default)]
pub struct IncidentFilter {
    /// `Some(true)` keeps the resolved incidents and `Some(false)` the
    /// unresolved ones.
    pub resolved: Option<bool>,
    pub category: Option<IncidentCategory>,
    /// The most incidents returned, counted from the newest.
    pub limit: Option<u32>,
}
