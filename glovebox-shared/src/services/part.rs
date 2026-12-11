use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use sea_orm::{sea_query::Expr, *};
use serde::Serialize;

use crate::{
    entities::{
        job_need,
        part::{self, InstallBasis, PartStatus, Supplier},
        part_content, service_record, vehicle,
    },
    error::{DomainError, DomainResult},
    inputs::{
        part::{
            Fitting, Install, NewFitting, NewPart, NewPartContent, PartFilter, UpdatePart,
            refuse_basis_off_car,
        },
        wear::WearTag,
    },
    services::{detail::Detail, service_record::CompletedWork, warranty::WarrantyBounds},
};

/// A part's manufacturer and number joined by a space, such as
/// `ATE 13.0460-2788.2`, or `None` without a number. Blank text counts as
/// absent.
pub fn label(manufacturer: Option<&str>, part_number: Option<&str>) -> Option<String> {
    fn nonblank(s: Option<&str>) -> Option<&str> {
        s.map(str::trim).filter(|s| !s.is_empty())
    }
    let number = nonblank(part_number)?;
    Some(match nonblank(manufacturer) {
        Some(m) => format!("{m} {number}"),
        None => number.to_owned(),
    })
}

/// Whether `p` was sent back from its need.
pub(crate) fn is_returned(p: &part::Model) -> bool {
    p.status == PartStatus::Returned
}

/// Whether `p` has been on the car: it is installed, or it was installed and
/// later replaced.
pub(crate) fn was_fitted(p: &part::Model) -> bool {
    matches!(p.status, PartStatus::Installed | PartStatus::Replaced)
}

/// Marks `p` returned on `on` for `reason`, remembering the need it was
/// returned from.
pub(crate) async fn mark_returned(
    db: &impl ConnectionTrait,
    p: part::Model,
    reason: String,
    need_id: i32,
    on: NaiveDate,
) -> DomainResult<part::Model> {
    let mut active: part::ActiveModel = p.into();
    PartState::Returned {
        on,
        reason,
        need_id: Some(need_id),
    }
    .write(&mut active);
    active.updated_at = Set(super::now());
    Ok(active.update(db).await?)
}

/// The ids of the parts returned from need `need_id`, in id order.
pub(crate) async fn returned_from(
    db: &impl ConnectionTrait,
    need_id: i32,
) -> DomainResult<Vec<i32>> {
    Ok(part::Entity::find()
        .select_only()
        .column(part::Column::Id)
        .filter(part::Column::ReturnedFromNeedId.eq(need_id))
        .order_by_asc(part::Column::Id)
        .into_tuple()
        .all(db)
        .await?)
}

/// Names need `need_id` again as the one each of `part_ids` was returned
/// from, for each part that is still returned from no need, and returns the
/// ids it did not link.
pub(crate) async fn relink_returned(
    db: &impl ConnectionTrait,
    part_ids: &[i32],
    need_id: i32,
) -> DomainResult<Vec<i32>> {
    if part_ids.is_empty() {
        return Ok(Vec::new());
    }
    let parts = part::Entity::find()
        .filter(part::Column::Id.is_in(part_ids.iter().copied()))
        .all(db)
        .await?;
    let mut linked = Vec::new();
    for p in parts {
        let PartState::Returned {
            on,
            reason,
            need_id: None,
        } = PartState::of(&p)?
        else {
            continue;
        };
        linked.push(p.id);
        let mut active: part::ActiveModel = p.into();
        PartState::Returned {
            on,
            reason,
            need_id: Some(need_id),
        }
        .write(&mut active);
        active.updated_at = Set(super::now());
        active.update(db).await?;
    }
    Ok(part_ids
        .iter()
        .copied()
        .filter(|id| !linked.contains(id))
        .collect())
}

pub use crate::inputs::part::{Arrival, HowKnown};

/// Whether a part has arrived, and the day when that is known.
// Every write of `received` and `received_on` goes through `Receipt::write`,
// so the pair always holds a state the CHECK on `parts` accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Receipt {
    NotReceived,
    Received(Arrival),
}

impl From<Arrival> for Receipt {
    fn from(arrival: Arrival) -> Self {
        Self::Received(arrival)
    }
}

impl Receipt {
    /// The receipt `p` holds. A stored day reads as received on that day.
    #[must_use]
    pub fn of(p: &part::Model) -> Self {
        match (p.received, p.received_on) {
            (_, Some(day)) => Self::Received(Arrival::On(day)),
            (true, None) => Self::Received(Arrival::UnknownDay),
            (false, None) => Self::NotReceived,
        }
    }

    /// The receipt that results from writing `arrival` over `self`: the
    /// arrival, except that an unknown day never replaces a known one.
    #[must_use]
    pub fn after(self, arrival: Arrival) -> Self {
        match (arrival, self) {
            (Arrival::UnknownDay, held @ Self::Received(Arrival::On(_))) => held,
            (arrival, _) => Self::Received(arrival),
        }
    }

    /// The day the part arrived, when it is known.
    #[must_use]
    pub fn day(self) -> Option<NaiveDate> {
        match self {
            Self::Received(Arrival::On(day)) => Some(day),
            Self::Received(Arrival::UnknownDay) | Self::NotReceived => None,
        }
    }

    /// The day the part arrived as a page prints it: the date, or
    /// `day unknown`. `None` for a part that has not arrived.
    #[must_use]
    pub fn day_text(self) -> Option<String> {
        match self {
            Self::Received(Arrival::On(day)) => Some(super::date_label(day)),
            Self::Received(Arrival::UnknownDay) => Some("day unknown".to_owned()),
            Self::NotReceived => None,
        }
    }

    /// The receipt as a need's sentence says it, without the need's name.
    /// `None` for a part that has not arrived.
    #[must_use]
    pub fn sentence(self) -> Option<String> {
        match self {
            Self::Received(Arrival::On(day)) => {
                Some(format!("received on {}", super::date_label(day)))
            }
            Self::Received(Arrival::UnknownDay) => {
                Some("received, on a day nobody knows".to_owned())
            }
            Self::NotReceived => None,
        }
    }

    /// Sets `received` and `received_on` of `active` from this receipt.
    pub(crate) fn write(self, active: &mut part::ActiveModel) {
        active.received = Set(self != Self::NotReceived);
        active.received_on = Set(self.day());
    }
}

/// Where a part stands, with the details its status takes.
// Every write of the status, install, replacement and return columns of
// `parts` goes through `PartState::write`, except the bulk write that moves
// the install date and odometer of fitted parts (`follow_service`) and the `ON DELETE SET NULL` keys, which the CHECK constraints keep
// inside a state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PartState {
    Purchased,
    Installed(Install),
    Replaced {
        install: Install,
        on: Option<NaiveDate>,
        odometer: Option<i32>,
    },
    /// `need_id` is cleared when the need is deleted.
    Returned {
        on: NaiveDate,
        reason: String,
        need_id: Option<i32>,
    },
}

impl PartState {
    /// The state `p` holds.
    ///
    /// # Errors
    /// `Internal`, naming the part, for a row whose columns no state holds.
    pub(crate) fn of(p: &part::Model) -> DomainResult<Self> {
        let install = Install {
            service_id: p.installed_service_id,
            date: p.installed_date,
            odometer: p.installed_odometer,
            how_known: HowKnown::of(p),
        };
        let replaced = p.replaced_date.is_some() || p.replaced_odometer.is_some();
        let returned = p.returned_on.is_some()
            || p.return_reason.is_some()
            || p.returned_from_need_id.is_some();
        let off_car = install.lacks_details() && install.how_known == HowKnown::NotRecorded;
        let state = match p.status {
            PartStatus::Purchased if off_car && !replaced && !returned => Some(Self::Purchased),
            PartStatus::Installed if !replaced && !returned => Some(Self::Installed(install)),
            PartStatus::Replaced if !returned => Some(Self::Replaced {
                install,
                on: p.replaced_date,
                odometer: p.replaced_odometer,
            }),
            PartStatus::Returned if off_car && !replaced => {
                match (p.returned_on, &p.return_reason) {
                    (Some(on), Some(reason)) => Some(Self::Returned {
                        on,
                        reason: reason.clone(),
                        need_id: p.returned_from_need_id,
                    }),
                    _ => None,
                }
            }
            _ => None,
        };
        state.ok_or_else(|| {
            DomainError::Internal(format!(
                "part {} is {} but its install, replacement or return details do not fit that \
                 status",
                p.id, p.status
            ))
        })
    }

    /// The state a new part starts in.
    fn new(fitting: NewFitting) -> Self {
        match fitting {
            NewFitting::Purchased => Self::Purchased,
            NewFitting::Installed(install) => Self::Installed(install),
            NewFitting::Replaced(install) => Self::Replaced {
                install,
                on: None,
                odometer: None,
            },
        }
    }

    /// The install details of a fitted part, and `None` for one off the car.
    fn install(&self) -> Option<Install> {
        match self {
            Self::Installed(install) | Self::Replaced { install, .. } => Some(*install),
            Self::Purchased | Self::Returned { .. } => None,
        }
    }

    /// Refuses a verified day after today.
    fn check_basis(&self) -> DomainResult<()> {
        self.install()
            .map_or(Ok(()), |install| install.how_known.refuse_future_day())
    }

    fn status(&self) -> PartStatus {
        match self {
            Self::Purchased => PartStatus::Purchased,
            Self::Installed(_) => PartStatus::Installed,
            Self::Replaced { .. } => PartStatus::Replaced,
            Self::Returned { .. } => PartStatus::Returned,
        }
    }

    /// Sets the status and every install, replacement and return column of
    /// `active` from this state.
    pub(crate) fn write(self, active: &mut part::ActiveModel) {
        active.status = Set(self.status());
        let (install, (replaced_on, replaced_odometer), (returned_on, reason, need_id)) = match self
        {
            Self::Purchased => (Install::default(), (None, None), (None, None, None)),
            Self::Installed(install) => (install, (None, None), (None, None, None)),
            Self::Replaced {
                install,
                on,
                odometer,
            } => (install, (on, odometer), (None, None, None)),
            Self::Returned {
                on,
                reason,
                need_id,
            } => (
                Install::default(),
                (None, None),
                (Some(on), Some(reason), need_id),
            ),
        };
        active.installed_service_id = Set(install.service_id);
        active.installed_date = Set(install.date);
        active.installed_odometer = Set(install.odometer);
        (active.install_basis, active.install_verified_on) = {
            let (basis, day) = install.how_known.fields();
            (Set(basis), Set(day))
        };
        active.replaced_date = Set(replaced_on);
        active.replaced_odometer = Set(replaced_odometer);
        active.returned_on = Set(returned_on);
        active.return_reason = Set(reason);
        active.returned_from_need_id = Set(need_id);
    }

    /// The state `change` moves `existing`, a part in this state, to. A part
    /// that comes off the car also returns the date it reads as received.
    ///
    /// `supplied_by` and `purchase_date` are the values the part has once
    /// the same correction is applied, and `received` is the receipt it
    /// sends.
    fn apply(
        self,
        change: Fitting,
        existing: &part::Model,
        supplied_by: Supplier,
        purchase_date: Option<NaiveDate>,
        received: Option<Receipt>,
    ) -> DomainResult<(Self, Option<Receipt>)> {
        let id = existing.id;
        let refused = |message: String| Err(DomainError::BadRequest(message));
        // A fitted part's install details are the base a change patches.
        let base = self.install().unwrap_or_default();
        // A part off the car takes no basis, whichever of the arms below it meets.
        if let (Self::Purchased | Self::Returned { .. }, Fitting::Keep(install, _)) =
            (&self, &change)
        {
            refuse_basis_off_car(install.sets_basis())?;
        }
        let next = match (self, change) {
            (Self::Returned { .. } | Self::Purchased, Fitting::Purchased) => Self::Purchased,
            (Self::Returned { .. }, Fitting::Installed(..) | Fitting::Replaced(..)) => {
                return refused(format!(
                    "Part {id} was returned; its status can only change back to purchased"
                ));
            }
            (returned @ Self::Returned { .. }, Fitting::Keep(install, replace)) => {
                if install.sets_any() || replace.sets_any() {
                    return refused(format!(
                        "Part {id} was returned and cannot be given install details"
                    ));
                }
                returned
            }
            (Self::Purchased, Fitting::Keep(install, replace)) => {
                if install.sets_any() || replace.sets_any() {
                    return refused(format!(
                        "Part {id} is purchased, so it takes no install or replacement details; \
                         set its status to installed or replaced with them"
                    ));
                }
                Self::Purchased
            }
            (Self::Installed(_), Fitting::Keep(_, replace)) if replace.sets_any() => {
                return refused(format!(
                    "Part {id} is installed, so it takes no replacement details; set its status \
                     to replaced with them"
                ));
            }
            (
                Self::Purchased | Self::Installed(_),
                Fitting::Installed(install, _) | Fitting::Keep(install, _),
            ) => Self::Installed(base.patched(install)?),
            (Self::Purchased | Self::Installed(_), Fitting::Replaced(install, replace)) => {
                Self::Replaced {
                    install: base.patched(install)?,
                    on: replace.date.flatten(),
                    odometer: replace.odometer.flatten(),
                }
            }
            (
                Self::Replaced { on, odometer, .. },
                Fitting::Keep(install, replace) | Fitting::Replaced(install, replace),
            ) => Self::Replaced {
                install: base.patched(install)?,
                on: replace.date.unwrap_or(on),
                odometer: replace.odometer.unwrap_or(odometer),
            },
            (Self::Replaced { on, odometer, .. }, Fitting::Installed(install, cleared)) => {
                // Going back to installed says the part was never replaced, so
                // the details of the replacement must be cleared with it.
                // `cleared` holds no value but `Some(None)`.
                if cleared.date.unwrap_or(on).is_some()
                    || cleared.odometer.unwrap_or(odometer).is_some()
                {
                    return refused(format!(
                        "Part {id} was replaced; clear its replacement date and odometer in the \
                         same change to set it back to installed"
                    ));
                }
                Self::Installed(base.patched(install)?)
            }
            (Self::Installed(_) | Self::Replaced { .. }, Fitting::Purchased) => {
                let receipt = coming_off(existing, supplied_by, purchase_date, received)?;
                return Ok((Self::Purchased, Some(receipt)));
            }
        };
        Ok((next, None))
    }
}

// A part set back to `purchased` from the car is one the owner holds: a part
// the shop fitted never was, so saying it was not fitted is a correction to
// the service or a deleted part.
//
// Returns the receipt the part reads as having: its own when it has one, else
// its install date, else today.
fn coming_off(
    existing: &part::Model,
    supplied_by: Supplier,
    purchase_date: Option<NaiveDate>,
    received: Option<Receipt>,
) -> DomainResult<Receipt> {
    if supplied_by == Supplier::Shop {
        // Dropping a replaced part from its service leaves it replaced, so
        // only deleting it applies.
        let instead = if existing.status == PartStatus::Installed {
            "correct the service that installed it or delete the part"
        } else {
            "delete the part"
        };
        return Err(DomainError::BadRequest(format!(
            "Part {} was supplied by the shop, so it cannot go back to purchased. To record that \
             it was not fitted, {instead}",
            existing.id
        )));
    }
    if received == Some(Receipt::NotReceived) {
        return Err(DomainError::BadRequest(format!(
            "Part {} goes back to purchased in the owner's hands, so its received date cannot be \
             cleared",
            existing.id
        )));
    }
    // A part is never received before it was bought.
    let not_before_purchase = |d: NaiveDate| Ord::max(d, purchase_date.unwrap_or(d));
    let own = Receipt::of(existing);
    if own != Receipt::NotReceived {
        return Ok(own);
    }
    let day = existing
        .installed_date
        .map_or_else(|| not_before_purchase(super::today()), not_before_purchase);
    Ok(Receipt::Received(Arrival::On(day)))
}

/// Sets whether the part has arrived, and the day when that is known.
///
/// # Errors
/// `Invalid` for a day before `purchase_date`, the date the part has once
/// the caller's write is applied.
pub(crate) fn set_receipt(
    active: &mut part::ActiveModel,
    receipt: Receipt,
    purchase_date: Option<NaiveDate>,
) -> DomainResult<()> {
    if let (Some(received), Some(bought)) = (receipt.day(), purchase_date)
        && received < bought
    {
        return Err(DomainError::invalid(
            "received_on",
            format!(
                "is before the purchase date {bought}; correct the purchase date first if it is \
                 wrong"
            ),
        ));
    }
    receipt.write(active);
    Ok(())
}

/// A part with the items inside it, when it was bought as a kit.
#[derive(Debug, Serialize)]
pub struct PartView {
    #[serde(flatten)]
    pub part: part::Model,
    /// The kit's items in print order; empty for a part that is not a kit.
    pub contents: Vec<part_content::Model>,
}

/// A part in a list, with how its warranty reads on the day of the list.
#[derive(Debug, Serialize)]
pub struct ListedPart {
    #[serde(flatten)]
    pub view: PartView,
    /// The part's warranty bounds as of the list's day and the vehicle's
    /// estimated mileage on it, or for a sold car the highest of its sale
    /// reading, its newest logged reading and its purchase mileage. The
    /// reading names that odometer in `judged_at_miles`. The key is left out for a part with no warranty
    /// expiry date and no expiry reading. It reads the bounds alone, so a
    /// part that is off the car can still show `in_force`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warranty: Option<WarrantyBounds>,
}

/// Whether a part counts as under warranty: it is purchased or installed and
/// its warranty is in force.
#[must_use]
pub fn is_under_warranty(part: &part::Model, warranty: Option<&WarrantyBounds>) -> bool {
    matches!(part.status, PartStatus::Purchased | PartStatus::Installed)
        && warranty.is_some_and(|w| w.in_force)
}

/// The vehicle's parts, newest first, each with its kit contents. A filter on
/// `under_warranty` is judged as of the day the server runs.
pub async fn list(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    filter: PartFilter,
) -> DomainResult<Vec<PartView>> {
    let listed = list_on(db, vehicle_id, filter, crate::services::today()).await?;
    Ok(listed.into_iter().map(|p| p.view).collect())
}

/// The vehicle's parts, most recently recorded first, each with its kit
/// contents and its warranty as of `today`. `filter.limit` keeps that many
/// from the top of the filtered list, and a limit of zero is `Invalid`. A
/// mileage bound is compared with the vehicle's estimated mileage on that
/// day, or for a sold car with the highest of its sale reading, its newest
/// logged reading and its purchase mileage.
pub async fn list_on(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    filter: PartFilter,
    today: NaiveDate,
) -> DomainResult<Vec<ListedPart>> {
    let (parts, warranties): (Vec<_>, Vec<_>) = judged_parts(db, vehicle_id, filter, today)
        .await?
        .into_iter()
        .unzip();
    Ok(views(db, parts)
        .await?
        .into_iter()
        .zip(warranties)
        .map(|(view, warranty)| ListedPart { view, warranty })
        .collect())
}

/// A part in a short list: what a caller needs to pick the part out.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ShortPart {
    pub id: i32,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part_number: Option<String>,
    pub status: PartStatus,
    /// The day the status records: the purchase day of a purchased part, the
    /// install day of an installed one (else the date of the service that
    /// installed it), the replacement day or the return day, falling back to
    /// the install day and then the purchase day. Left out when the part
    /// records none of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_on: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_ref: Option<String>,
    /// The warranty reading of [`ListedPart::warranty`], left out for a part
    /// with no warranty bound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warranty: Option<WarrantyBounds>,
}

/// A list of parts in the detail the caller asked for.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PartList {
    Short(Vec<ShortPart>),
    Full(Vec<ListedPart>),
}

/// [`list_on`] in the detail asked for: `short` rows by default, and the
/// whole part with its kit contents for `full`. The filters, the warranty
/// judgment and the limit behave the same for both.
pub async fn list_detail_on(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    filter: PartFilter,
    detail: Detail,
    today: NaiveDate,
) -> DomainResult<PartList> {
    if detail == Detail::Full {
        return Ok(PartList::Full(
            list_on(db, vehicle_id, filter, today).await?,
        ));
    }
    let judged = judged_parts(db, vehicle_id, filter, today).await?;
    let days = installing_service_days(db, judged.iter().map(|(p, _)| p)).await?;
    Ok(PartList::Short(
        judged
            .into_iter()
            .map(|(p, warranty)| ShortPart {
                status_on: status_day(&p, installed_on(&p, &days)),
                id: p.id,
                name: p.name,
                part_number: p.part_number,
                status: p.status,
                order_ref: p.order_ref,
                warranty,
            })
            .collect(),
    ))
}

/// The day a part went on the car: its own install date, else the date of the
/// service that installed it, looked up in `service_days`.
pub(crate) fn installed_on(
    p: &part::Model,
    service_days: &HashMap<i32, NaiveDate>,
) -> Option<NaiveDate> {
    p.installed_date.or_else(|| {
        p.installed_service_id
            .and_then(|id| service_days.get(&id).copied())
    })
}

// Gives the day the part's status records, which orders its group. A part
// that records no such day falls back to its install day, then its purchase
// day, so an undated replacement still sorts near its era.
pub(crate) fn status_day(p: &part::Model, installed_on: Option<NaiveDate>) -> Option<NaiveDate> {
    let own = match p.status {
        PartStatus::Purchased => p.purchase_date,
        PartStatus::Installed => installed_on,
        PartStatus::Replaced => p.replaced_date,
        PartStatus::Returned => p.returned_on,
    };
    own.or(installed_on).or(p.purchase_date)
}

// Reads the date of each service that installed a part with no install date
// of its own, keyed by service id, in one query made only when such a part
// exists.
pub(crate) async fn installing_service_days<'a>(
    db: &impl ConnectionTrait,
    parts: impl Iterator<Item = &'a part::Model>,
) -> DomainResult<HashMap<i32, NaiveDate>> {
    let ids: Vec<i32> = parts
        .filter(|p| p.installed_date.is_none())
        .filter_map(|p| p.installed_service_id)
        .collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(service_record::Entity::find()
        .filter(service_record::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .map(|s| (s.id, s.service_date))
        .collect())
}

// The vehicle's filtered parts, newest first, each with its warranty as of
// `today`.
async fn judged_parts(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    filter: PartFilter,
    today: NaiveDate,
) -> DomainResult<Vec<(part::Model, Option<WarrantyBounds>)>> {
    let vehicle = super::vehicle::require(db, vehicle_id).await?;
    super::validate_limit(filter.limit)?;
    let mut query = part::Entity::find().filter(part::Column::VehicleId.eq(vehicle_id));

    if let Some(status) = filter.status {
        query = query.filter(part::Column::Status.eq(status));
    }
    if let Some(basis) = filter.install_basis {
        query = query.filter(part::Column::InstallBasis.eq(basis));
    }
    if let Some(service_id) = filter.installed_service_id {
        query = query.filter(part::Column::InstalledServiceId.eq(service_id));
    }
    if let Some(order_ref) = &filter.order_ref {
        let Some(condition) = order_ref_condition([Some(order_ref.as_str())]) else {
            return Ok(Vec::new());
        };
        query = query.filter(condition);
    }

    // Stamps hold whole seconds, so the id orders parts recorded together.
    let parts = query
        .order_by_desc(part::Column::CreatedAt)
        .order_by_desc(part::Column::Id)
        .all(db)
        .await?;
    let mileage = if parts.iter().any(|p| p.warranty_expires_miles.is_some()) {
        super::warranty::odometer_on(db, &vehicle, None, today)
            .await?
            .0
    } else {
        0
    };
    let mut judged: Vec<(part::Model, Option<WarrantyBounds>)> = parts
        .into_iter()
        .map(|p| {
            let bounds = super::warranty::read(
                p.warranty_expires_on,
                p.warranty_expires_miles,
                mileage,
                today,
            );
            (p, bounds)
        })
        .collect();
    if let Some(wanted) = filter.under_warranty {
        judged.retain(|(p, bounds)| is_under_warranty(p, bounds.as_ref()) == wanted);
    }
    // The warranty filter is judged in memory, so the limit is applied after it.
    if let Some(limit) = filter.limit {
        judged.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    }

    Ok(judged)
}

/// Each part with its kit contents, in the order given, from one query.
pub(crate) async fn views(
    db: &impl ConnectionTrait,
    parts: Vec<part::Model>,
) -> DomainResult<Vec<PartView>> {
    let mut contents = contents_by_part(db, parts.iter().map(|p| p.id)).await?;
    Ok(parts
        .into_iter()
        .map(|part| PartView {
            contents: contents.remove(&part.id).unwrap_or_default(),
            part,
        })
        .collect())
}

/// One part with its kit contents.
pub(crate) async fn view(db: &impl ConnectionTrait, part: part::Model) -> DomainResult<PartView> {
    let contents = contents_by_part(db, [part.id])
        .await?
        .remove(&part.id)
        .unwrap_or_default();
    Ok(PartView { part, contents })
}

/// The kit contents of each named part, in print order. A part with no
/// contents has no entry.
pub(crate) async fn contents_by_part(
    db: &impl ConnectionTrait,
    part_ids: impl IntoIterator<Item = i32>,
) -> DomainResult<HashMap<i32, Vec<part_content::Model>>> {
    let ids: Vec<i32> = part_ids.into_iter().collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = part_content::Entity::find()
        .filter(part_content::Column::PartId.is_in(ids))
        .order_by_asc(part_content::Column::PartId)
        .order_by_asc(part_content::Column::Position)
        .all(db)
        .await?;
    let mut out: HashMap<i32, Vec<part_content::Model>> = HashMap::new();
    for row in rows {
        out.entry(row.part_id).or_default().push(row);
    }
    Ok(out)
}

/// A part another write found on the same order, on any vehicle.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct SameOrderPart {
    pub part_id: i32,
    pub vehicle_id: i32,
    pub vehicle_name: String,
    pub name: String,
    pub part_number: Option<String>,
    pub status: PartStatus,
}

/// A part a write stored, with its kit contents and the other parts that
/// carry its order reference.
#[derive(Debug, Serialize)]
pub struct WrittenPart {
    #[serde(flatten)]
    pub view: PartView,
    /// The parts already recorded under the same `order_ref`, as the owner
    /// may be recording one of them again. Left out of the JSON when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub same_order_parts: Vec<SameOrderPart>,
}

// The characters an order reference is stripped of at both ends before it is
// compared: a space, a tab, a line feed and a carriage return. The SQL below
// strips the same set, because SQLite's `trim` takes spaces only by default
// and Rust's `trim` takes every Unicode whitespace character.
const ORDER_REF_PADDING: [char; 4] = [' ', '\t', '\n', '\r'];

/// The form of an order reference that compares: ASCII case and surrounding
/// spaces, tabs and line breaks do not count. `None` for a blank reference,
/// which matches nothing.
pub(crate) fn order_ref_key(order_ref: &str) -> Option<String> {
    let key = order_ref.trim_matches(ORDER_REF_PADDING);
    (!key.is_empty()).then(|| key.to_ascii_lowercase())
}

/// The SQL form of [`order_ref_key`] applied to `column`, a quoted column
/// name such as `"parts"."order_ref"`. A NULL column gives NULL, which equals
/// no key.
// SQLite's `lower` changes ASCII letters only, as `to_ascii_lowercase` does,
// and `trim` is given the padding characters, because by default it takes
// spaces only.
pub(crate) fn order_ref_key_sql(column: &str) -> String {
    format!("lower(trim({column}, char(32, 9, 10, 13)))")
}

// The condition holds a part whose stored reference equals any of
// `order_refs`, or is `None` when none of them is worth matching.
fn order_ref_condition<'a>(
    order_refs: impl IntoIterator<Item = Option<&'a str>>,
) -> Option<sea_query::SimpleExpr> {
    let mut keys: Vec<String> = order_refs
        .into_iter()
        .flatten()
        .filter_map(order_ref_key)
        .collect();
    keys.sort_unstable();
    keys.dedup();
    if keys.is_empty() {
        return None;
    }
    let marks = vec!["?"; keys.len()].join(", ");
    Some(Expr::cust_with_values(
        format!(
            "{} IN ({marks})",
            order_ref_key_sql("\"parts\".\"order_ref\"")
        ),
        keys,
    ))
}

/// The parts of any vehicle, except those in `leave_out`, whose `order_ref`
/// equals one of `order_refs` ignoring ASCII case and surrounding spaces,
/// tabs and line breaks,
/// ordered by id, from one query. Blank and missing references match nothing,
/// and a call with none left runs no query.
pub(crate) async fn on_same_orders<'a>(
    db: &impl ConnectionTrait,
    order_refs: impl IntoIterator<Item = Option<&'a str>>,
    leave_out: &[i32],
) -> DomainResult<Vec<SameOrderPart>> {
    let Some(condition) = order_ref_condition(order_refs) else {
        return Ok(Vec::new());
    };
    Ok(part::Entity::find()
        .find_also_related(vehicle::Entity)
        .filter(condition)
        .filter(part::Column::Id.is_not_in(leave_out.iter().copied()))
        .order_by_asc(part::Column::Id)
        .all(db)
        .await?
        .into_iter()
        .filter_map(|(p, owner)| {
            owner.map(|owner| SameOrderPart {
                part_id: p.id,
                vehicle_id: owner.id,
                vehicle_name: owner.name,
                name: p.name,
                part_number: p.part_number,
                status: p.status,
            })
        })
        .collect())
}

/// Records a part as [`create`] does and returns it with its kit contents.
/// `same_order_parts` lists the other parts that carry its `order_ref`.
pub async fn record<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    input: NewPart,
) -> DomainResult<WrittenPart> {
    let txn = super::begin_write(db).await?;
    let (part, contents) = insert_part(&txn, vehicle_id, input).await?;
    // Read before the commit: a call that fails after it is sent again, and
    // the repeat would find the first copy as the part on the same order.
    let same_order_parts = on_same_orders(&txn, [part.order_ref.as_deref()], &[part.id]).await?;
    txn.commit().await?;
    Ok(WrittenPart {
        view: PartView { part, contents },
        same_order_parts,
    })
}

/// Corrects a part as [`update`] does and returns it with its kit contents.
/// A call that sets `order_ref` to a value fills `same_order_parts` with the
/// other parts that carry it.
pub async fn correct<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    id: i32,
    input: UpdatePart,
) -> DomainResult<WrittenPart> {
    let sets_order_ref = input.order_ref.as_ref().is_some_and(Option::is_some);
    let txn = super::begin_write(db).await?;
    let part = apply_update(&txn, vehicle_id, id, input).await?;
    let same_order_parts = if sets_order_ref {
        on_same_orders(&txn, [part.order_ref.as_deref()], &[id]).await?
    } else {
        Vec::new()
    };
    let out = view(&txn, part).await?;
    txn.commit().await?;
    Ok(WrittenPart {
        view: out,
        same_order_parts,
    })
}

// The messages count items from 1, as the owner would, and name no argument
// syntax, because they reach the web page as well as a tool result.
pub(crate) fn validate_contents(field: &str, contents: &[NewPartContent]) -> DomainResult<()> {
    for (n, item) in (1..).zip(contents) {
        if item.name.trim().is_empty() {
            return Err(DomainError::invalid(
                field,
                format!("item {n} needs a name"),
            ));
        }
        if item.quantity.is_some_and(|q| q < 1) {
            return Err(DomainError::invalid(
                field,
                format!("item {n}'s quantity must be at least 1"),
            ));
        }
    }
    Ok(())
}

// Kits hold a handful of items, so the rows go in one at a time, which lets
// each insert stamp itself. The items take positions from `first` on.
async fn insert_contents(
    db: &impl ConnectionTrait,
    part_id: i32,
    first: i32,
    contents: Vec<NewPartContent>,
) -> DomainResult<Vec<part_content::Model>> {
    let mut rows = Vec::with_capacity(contents.len());
    for (position, item) in (first..).zip(contents) {
        let row = part_content::ActiveModel {
            part_id: Set(part_id),
            position: Set(position),
            name: Set(item.name.trim().to_owned()),
            manufacturer: Set(item.manufacturer.as_deref().and_then(super::trim_to_none)),
            part_number: Set(item.part_number.as_deref().and_then(super::trim_to_none)),
            quantity: Set(item.quantity.unwrap_or(1)),
            ..Default::default()
        }
        .insert(db)
        .await?;
        rows.push(row);
    }
    Ok(rows)
}

// Removes the named items of the part, then appends the new ones after the
// last remaining item, so the kept items keep their order and the unique
// (part_id, position) index never sees two rows in one place.
async fn edit_contents(
    db: &impl ConnectionTrait,
    part_id: i32,
    remove: &[i32],
    add: Vec<NewPartContent>,
) -> DomainResult<()> {
    if !remove.is_empty() {
        let found: HashSet<i32> = part_content::Entity::find()
            .select_only()
            .column(part_content::Column::Id)
            .filter(part_content::Column::PartId.eq(part_id))
            .filter(part_content::Column::Id.is_in(remove.iter().copied()))
            .into_tuple::<i32>()
            .all(db)
            .await?
            .into_iter()
            .collect();
        // Another part's item reads as a missing one, so an id reveals nothing
        // about parts the caller did not name.
        if let Some(missing) = remove.iter().find(|id| !found.contains(id)) {
            return Err(DomainError::NotFound(format!(
                "Kit item {missing} not found"
            )));
        }
        part_content::Entity::delete_many()
            .filter(part_content::Column::Id.is_in(found))
            .exec(db)
            .await?;
    }
    if !add.is_empty() {
        let last: Option<i32> = part_content::Entity::find()
            .select_only()
            .column_as(part_content::Column::Position.max(), "last")
            .filter(part_content::Column::PartId.eq(part_id))
            .into_tuple::<Option<i32>>()
            .one(db)
            .await?
            .flatten();
        insert_contents(db, part_id, last.map_or(0, |p| p + 1), add).await?;
    }
    Ok(())
}

pub async fn get(db: &impl ConnectionTrait, vehicle_id: i32, id: i32) -> DomainResult<part::Model> {
    part::Entity::find_by_id(id)
        .filter(part::Column::VehicleId.eq(vehicle_id))
        .one(db)
        .await?
        .ok_or_else(|| DomainError::NotFound(format!("Part {id} not found")))
}

/// Records a part, with its kit contents, in one transaction.
///
/// # Errors
/// `NotFound` for a vehicle or an installing service that is not the
/// vehicle's; `Invalid` for a kit item with a blank name or a quantity below
/// 1, or a `received_on` before the purchase date.
pub async fn create<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    input: NewPart,
) -> DomainResult<part::Model> {
    let txn = super::begin_write(db).await?;
    let (part, _) = insert_part(&txn, vehicle_id, input).await?;
    txn.commit().await?;
    Ok(part)
}

// The tag's two columns are written only here, so they always hold a pair
// `WearTag` can read back.
fn write_wear_tag(active: &mut part::ActiveModel, tag: Option<WearTag>) {
    active.wears_component = Set(tag.map(WearTag::component));
    active.wears_axle = Set(tag.and_then(WearTag::axle));
}

async fn insert_part(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    input: NewPart,
) -> DomainResult<(part::Model, Vec<part_content::Model>)> {
    validate_contents("contents", &input.contents)?;
    super::vehicle::require(db, vehicle_id).await?;
    let supplied_by = input.supplied_by.unwrap_or(Supplier::Owner);
    let state = PartState::new(input.fitting);
    state.check_basis()?;
    if let Some(Install {
        service_id: Some(service_id),
        ..
    }) = state.install()
    {
        super::service_record::require(db, vehicle_id, service_id).await?;
    }

    let mut model = part::ActiveModel {
        vehicle_id: Set(vehicle_id),
        name: Set(input.name),
        manufacturer: Set(input.manufacturer),
        part_number: Set(input.part_number),
        oe_part_number_replaced: Set(input.oe_part_number_replaced),
        seller: Set(input.seller),
        purchase_date: Set(input.purchase_date),
        cost_cents: Set(input.cost_cents),
        // The column defaults to 'USD'. No input names a currency, and every
        // other currency column holds NULL, so a part's does too.
        cost_currency: Set(None),
        manufacturer_url: Set(input.manufacturer_url),
        retailer_url: Set(input.retailer_url),
        notes: Set(input.notes),
        location: Set(input.location),
        warranty_expires_on: Set(input.warranty_expires_on),
        warranty_expires_miles: Set(input.warranty_expires_miles),
        supplied_by: Set(supplied_by),
        order_ref: Set(input.order_ref),
        ..Default::default()
    };
    write_wear_tag(&mut model, input.wears_as);
    state.write(&mut model);
    Receipt::NotReceived.write(&mut model);
    let out = model.insert(db).await?;
    let contents = insert_contents(db, out.id, 0, input.contents).await?;
    Ok((out, contents))
}

/// Corrects a part's fields, in one transaction.
///
/// # Errors
/// `NotFound` for a part or an installing service that is not the vehicle's,
/// and for a kit item to remove that is not the part's; `Invalid` for an
/// added kit item with a blank name or a quantity below 1, and for a
/// `received_on` before the purchase date. `BadRequest` when `fitting` does
/// not fit the part: a returned part only goes back to `purchased` and takes
/// no details; a purchased part takes no install or replacement details and
/// an installed one no replacement details while its status stays; a
/// replaced part goes back to `installed` only when the same change clears
/// its replacement date and odometer; and each refusal of the change to
/// `purchased` described below.
///
/// Removed kit items go first, and added ones follow the items that remain.
///
/// Changing an installed or replaced part to `purchased` clears its install
/// and replace details and, when the part has no received date, sets it to
/// the install date, or to today when there is no install date, and never to
/// a day before the purchase date. The change is refused for a part the shop
/// supplied and when it clears the received date.
pub async fn update<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    id: i32,
    input: UpdatePart,
) -> DomainResult<part::Model> {
    let txn = super::begin_write(db).await?;
    let part = apply_update(&txn, vehicle_id, id, input).await?;
    txn.commit().await?;
    Ok(part)
}

async fn apply_update(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    id: i32,
    input: UpdatePart,
) -> DomainResult<part::Model> {
    validate_contents("add_contents", &input.add_contents)?;
    let existing = get(db, vehicle_id, id).await?;

    if let Some(service_id) = input.fitting.service_id() {
        super::service_record::require(db, vehicle_id, service_id).await?;
    }

    let purchase_date = input.purchase_date.unwrap_or(existing.purchase_date);
    let (state, shelved) = PartState::of(&existing)?.apply(
        input.fitting,
        &existing,
        input.supplied_by.unwrap_or(existing.supplied_by),
        purchase_date,
        input
            .received
            .map(|r| r.map_or(Receipt::NotReceived, Receipt::from)),
    )?;
    let sent = input
        .received
        .map(|r| r.map_or(Receipt::NotReceived, Receipt::from));
    let receipt = match sent.or(shelved) {
        Some(receipt) => receipt,
        None => Receipt::of(&existing),
    };

    let mut active: part::ActiveModel = existing.into();
    state.check_basis()?;
    state.write(&mut active);
    set_receipt(&mut active, receipt, purchase_date)?;

    if let Some(v) = input.supplied_by {
        active.supplied_by = Set(v);
    }
    if let Some(v) = input.name {
        active.name = Set(v);
    }
    if let Some(v) = input.manufacturer {
        active.manufacturer = Set(v);
    }
    if let Some(v) = input.part_number {
        active.part_number = Set(v);
    }
    if let Some(v) = input.oe_part_number_replaced {
        active.oe_part_number_replaced = Set(v);
    }
    if let Some(v) = input.seller {
        active.seller = Set(v);
    }
    if let Some(v) = input.purchase_date {
        active.purchase_date = Set(v);
    }
    if let Some(v) = input.cost_cents {
        active.cost_cents = Set(v);
    }
    if let Some(v) = input.manufacturer_url {
        active.manufacturer_url = Set(v);
    }
    if let Some(v) = input.retailer_url {
        active.retailer_url = Set(v);
    }
    if let Some(v) = input.notes {
        active.notes = Set(v);
    }
    if let Some(v) = input.location {
        active.location = Set(v);
    }
    if let Some(v) = input.warranty_expires_on {
        active.warranty_expires_on = Set(v);
    }
    if let Some(v) = input.warranty_expires_miles {
        active.warranty_expires_miles = Set(v);
    }
    if let Some(v) = input.order_ref {
        active.order_ref = Set(v);
    }
    if let Some(v) = input.wears_as {
        write_wear_tag(&mut active, v);
    }

    active.updated_at = Set(super::now());
    let updated = active.update(db).await?;
    edit_contents(db, id, &input.remove_contents, input.add_contents).await?;
    Ok(updated)
}

/// The state a service's invoice records for a part it fitted.
///
/// # Errors
/// `Invalid` on `field` for `owner_verified`.
// Only the owner looking at the car records `owner_verified`, so an invoice
// cannot name it. The message reads after "part N's" for an inline part.
pub(crate) fn invoice_basis(field: &str, basis: InstallBasis) -> DomainResult<HowKnown> {
    if basis == InstallBasis::OwnerVerified {
        return Err(DomainError::invalid(
            field,
            "install basis cannot be owner_verified, because a service's invoice cannot verify \
             that the part is on the car; correct the part itself once the owner has looked",
        ));
    }
    HowKnown::from_fields(Some(basis), None)
}

/// Marks a vehicle's part as installed by `record` on the record's date.
/// `odometer` patches `installed_odometer`, so `None` keeps the reading the
/// part already has. A part another service installed and a later one
/// replaced becomes installed again, with its replacement details cleared; a
/// replaced part this record already installed stays replaced. A part of another vehicle reads as
/// nonexistent, and a `returned` part is refused with `BadRequest`.
pub(crate) async fn install(
    db: &impl ConnectionTrait,
    vehicle_id: i32,
    part_id: i32,
    record: &service_record::Model,
    odometer: Option<Option<i32>>,
    basis: Option<InstallBasis>,
) -> DomainResult<()> {
    let existing = get(db, vehicle_id, part_id).await?;
    let state = PartState::of(&existing)?;
    if matches!(state, PartState::Returned { .. }) {
        return Err(DomainError::BadRequest(format!(
            "Part {part_id} was returned and cannot be installed"
        )));
    }
    let held = state.install().unwrap_or_default();
    // A part this service already installs keeps what it has, and the owner's
    // own check stands whichever service the part is filed under. Any other
    // part takes the invoice's basis and drops an older invoice's.
    let how_known = match (held.how_known, basis) {
        (checked @ HowKnown::OwnerVerified(_), _) => checked,
        (known, _) if held.service_id == Some(record.id) => known,
        (_, Some(basis)) => invoice_basis("fitted_parts_basis", basis)?,
        (known, None) => known.without_invoice(),
    };
    let install = Install {
        service_id: Some(record.id),
        date: Some(record.service_date),
        odometer: odometer.unwrap_or(held.odometer),
        how_known,
    };
    let fitted = match state {
        // A later service took off a part this record put on, so the
        // replacement stands.
        PartState::Replaced {
            install: before,
            on,
            odometer,
        } if before.service_id == Some(record.id) => PartState::Replaced {
            install,
            on,
            odometer,
        },
        _ => PartState::Installed(install),
    };
    let mut active: part::ActiveModel = existing.into();
    fitted.write(&mut active);
    active.updated_at = Set(super::now());
    active.update(db).await?;
    Ok(())
}

/// Moves the install date of every part `record` installed to the record's
/// date, and their install odometer to its mileage when it has one. A record
/// with no mileage leaves each part's own reading.
// A part that names its installing service is installed or replaced, which
// both take install details, so the write needs no `PartState`.
pub(crate) async fn follow_service(
    db: &impl ConnectionTrait,
    record: &service_record::Model,
) -> DomainResult<()> {
    let mut changes = part::ActiveModel {
        installed_date: Set(Some(record.service_date)),
        updated_at: Set(super::now()),
        ..Default::default()
    };
    if let Some(miles) = record.mileage {
        changes.installed_odometer = Set(Some(miles));
    }
    part::Entity::update_many()
        .set(changes)
        .filter(part::Column::InstalledServiceId.eq(record.id))
        .exec(db)
        .await?;
    Ok(())
}

/// Releases `parts` from the service that installed them, on the caller's
/// transaction. After `did_not_happen` an installed part goes back to
/// `purchased` with its install fields cleared and, when the shop supplied
/// it, leaves its need; a replaced or returned part keeps its status and its
/// need. After `done_another_way` every part keeps its status and install
/// date. Either way no part names the service any more.
pub(crate) async fn release_from_service(
    db: &impl ConnectionTrait,
    parts: Vec<part::Model>,
    completed: CompletedWork,
) -> DomainResult<()> {
    if parts.is_empty() {
        return Ok(());
    }
    if completed == CompletedWork::DoneAnotherWay {
        // Every part keeps its state. The invoice that named it is dropped, so
        // it leaves the service and an invoice basis, and the owner's own check
        // stays.
        for p in parts {
            let next = match PartState::of(&p)? {
                PartState::Installed(install) => PartState::Installed(install.leaving_service()),
                PartState::Replaced {
                    install,
                    on,
                    odometer,
                } => PartState::Replaced {
                    install: install.leaving_service(),
                    on,
                    odometer,
                },
                other => other,
            };
            let mut active: part::ActiveModel = p.into();
            next.write(&mut active);
            active.updated_at = Set(super::now());
            active.update(db).await?;
        }
        return Ok(());
    }
    // Only an installed part goes back to purchased. A part a later service
    // replaced did come off the car, so it stays as it is.
    let reverts = |p: &part::Model| p.status == PartStatus::Installed;
    // The owner never held a shop-supplied part, so its need falls back to
    // `shop_supplies` and a re-filed invoice can link a new part to it.
    let shop_ids: Vec<i32> = parts
        .iter()
        .filter(|p| reverts(p) && p.supplied_by == Supplier::Shop)
        .map(|p| p.id)
        .collect();
    if !shop_ids.is_empty() {
        job_need::Entity::update_many()
            .col_expr(job_need::Column::PartId, Expr::value(None::<i32>))
            .col_expr(job_need::Column::UpdatedAt, Expr::value(super::now()))
            .filter(job_need::Column::PartId.is_in(shop_ids))
            .exec(db)
            .await?;
    }
    for p in parts {
        let next = match PartState::of(&p)? {
            PartState::Installed(_) => PartState::Purchased,
            // The invoice that named the part is gone, and the owner's own look
            // at the car still stands.
            PartState::Replaced {
                install,
                on,
                odometer,
            } => PartState::Replaced {
                install: Install {
                    how_known: install.how_known.without_invoice(),
                    ..Install::default()
                },
                on,
                odometer,
            },
            other => other,
        };
        let mut active: part::ActiveModel = p.into();
        next.write(&mut active);
        active.updated_at = Set(super::now());
        active.update(db).await?;
    }
    Ok(())
}

/// Delete a part.
pub async fn delete<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    vehicle_id: i32,
    id: i32,
) -> DomainResult<()> {
    let txn = super::begin_write(db).await?;
    let db = &txn;
    get(db, vehicle_id, id).await?.delete(db).await?;
    txn.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests;
