use chrono::NaiveDate;

/// A day the owner holds a part from, or the fact that nobody knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    On(NaiveDate),
    UnknownDay,
}

impl Arrival {
    /// Reads what the owner typed for `field`: a day, or `unknown`.
    ///
    /// # Errors
    /// `Invalid` on `field` for any other text.
    pub fn parse(field: &str, text: &str) -> DomainResult<Self> {
        if text == dates::UNKNOWN {
            return Ok(Self::UnknownDay);
        }
        dates::parse_date(field, text).map(Self::On).map_err(|_| {
            DomainError::invalid(
                field,
                format!(
                    "must be a date like 2027-05-01, or `{}` when nobody knows",
                    dates::UNKNOWN
                ),
            )
        })
    }
}

use crate::{
    dates,
    entities::part::{self, InstallBasis, PartStatus, Supplier},
    error::{DomainError, DomainResult},
};

/// How the owner knows a part is on the car, with the day the owner looked
/// when that is known.
// `parts.install_basis` and `parts.install_verified_on` are written only
// through this enum, so the pair always holds a state the CHECK constraints accept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HowKnown {
    /// Nobody has said.
    #[default]
    NotRecorded,
    InvoiceListsPart,
    InvoiceMentionsCustomerParts,
    OwnerVerified(Option<NaiveDate>),
}

impl HowKnown {
    /// What `p` records.
    #[must_use]
    pub fn of(p: &part::Model) -> Self {
        Self::read(p.install_basis, p.install_verified_on)
    }

    // The one place a stored pair becomes a state, with `fields` the one place
    // a state becomes the pair. A day that goes with no `owner_verified` is
    // dropped here, and `from_fields` is where one is refused.
    fn read(basis: Option<InstallBasis>, day: Option<NaiveDate>) -> Self {
        match basis {
            None => Self::NotRecorded,
            Some(InstallBasis::InvoiceListsPart) => Self::InvoiceListsPart,
            Some(InstallBasis::InvoiceMentionsCustomerParts) => Self::InvoiceMentionsCustomerParts,
            Some(InstallBasis::OwnerVerified) => Self::OwnerVerified(day),
        }
    }

    /// The basis and the day the state stores, `None` for what nobody said.
    #[must_use]
    pub fn fields(self) -> (Option<InstallBasis>, Option<NaiveDate>) {
        match self {
            Self::NotRecorded => (None, None),
            Self::InvoiceListsPart => (Some(InstallBasis::InvoiceListsPart), None),
            Self::InvoiceMentionsCustomerParts => {
                (Some(InstallBasis::InvoiceMentionsCustomerParts), None)
            }
            Self::OwnerVerified(day) => (Some(InstallBasis::OwnerVerified), day),
        }
    }

    /// The stored basis, `None` when nobody has said.
    #[must_use]
    pub fn basis(self) -> Option<InstallBasis> {
        self.fields().0
    }

    /// The day the owner looked at the car, when it is known.
    #[must_use]
    pub fn verified_on(self) -> Option<NaiveDate> {
        self.fields().1
    }

    /// The state a basis and a day describe.
    ///
    /// # Errors
    /// `Invalid` on `install_verified_on` for a day sent with any basis but
    /// `owner_verified`, or with none.
    pub fn from_fields(basis: Option<InstallBasis>, day: Option<NaiveDate>) -> DomainResult<Self> {
        if day.is_some() && basis != Some(InstallBasis::OwnerVerified) {
            return Err(DomainError::invalid(
                "install_verified_on",
                "is the day the owner looked at the car, so it goes with a basis of owner_verified",
            ));
        }
        Ok(Self::read(basis, day))
    }

    /// What is left of this state once the part leaves the service that
    /// installed it: the owner's own check, and nothing an invoice said.
    #[must_use]
    pub fn without_invoice(self) -> Self {
        match self {
            checked @ Self::OwnerVerified(_) => checked,
            _ => Self::NotRecorded,
        }
    }

    /// This state with the fields a correction sends put in place: an absent
    /// field keeps the stored value, and changing the basis drops the stored
    /// day, so clearing the basis clears the day.
    ///
    /// # Errors
    /// `Invalid` on `install_verified_on` when the correction sends a day
    /// and the basis, once it is applied, is not `owner_verified`.
    pub(crate) fn patched(
        self,
        basis: Option<Option<InstallBasis>>,
        day: Option<Option<NaiveDate>>,
    ) -> DomainResult<Self> {
        let next = basis.unwrap_or(self.basis());
        let kept = if next == self.basis() {
            self.verified_on()
        } else {
            None
        };
        Self::from_fields(next, day.unwrap_or(kept))
    }

    /// Refuses a verified day after today.
    pub(crate) fn refuse_future_day(self) -> DomainResult<()> {
        self.verified_on().map_or(Ok(()), |day| {
            crate::services::refuse_after_today("install_verified_on", day)
        })
    }

    /// The line a page prints under a fitted part, or `None` when nobody has
    /// said how the install is known.
    #[must_use]
    pub fn text(self) -> Option<String> {
        match self {
            Self::NotRecorded => None,
            Self::InvoiceListsPart => Some("The invoice lists this part.".to_owned()),
            Self::InvoiceMentionsCustomerParts => Some(
                "The invoice says the shop fitted the customer's parts and names none.".to_owned(),
            ),
            Self::OwnerVerified(None) => Some("The owner checked it on the car.".to_owned()),
            Self::OwnerVerified(Some(day)) => Some(format!(
                "The owner checked it on the car on {}.",
                crate::services::date_label(day)
            )),
        }
    }
}

/// Refuses a basis on a part that is not on the car, which only an
/// installed or replaced part takes.
///
/// # Errors
/// `Invalid` on `install_basis` when `sets_basis` is true.
pub(crate) fn refuse_basis_off_car(sets_basis: bool) -> DomainResult<()> {
    if sets_basis {
        return Err(DomainError::invalid(
            "install_basis",
            "can only be recorded for an installed or replaced part",
        ));
    }
    Ok(())
}

/// The service, date and odometer reading a part was installed with, and
/// how the owner knows it is on the car. Each may be unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Install {
    pub service_id: Option<i32>,
    pub date: Option<NaiveDate>,
    pub odometer: Option<i32>,
    pub how_known: HowKnown,
}

impl Install {
    /// Whether the service, date and odometer are all unknown.
    // The basis is not among them: a purchased part is judged on it apart, so
    // that a basis on one is `Invalid` and not a `BadRequest` about details.
    pub(crate) fn lacks_details(&self) -> bool {
        self.service_id.is_none() && self.date.is_none() && self.odometer.is_none()
    }

    /// These details once the service that installed the part is dropped:
    /// the service is cleared and an invoice basis goes with it.
    pub(crate) fn leaving_service(self) -> Self {
        Self {
            service_id: None,
            how_known: self.how_known.without_invoice(),
            ..self
        }
    }

    /// These details with each field `patch` sends put in place. A part moved
    /// to another service, or off every service, keeps no invoice basis unless
    /// the patch sends one.
    pub(crate) fn patched(self, patch: InstallPatch) -> DomainResult<Self> {
        let service_id = patch.service_id.unwrap_or(self.service_id);
        let held = if service_id == self.service_id || patch.basis.is_some() {
            self.how_known
        } else {
            self.how_known.without_invoice()
        };
        Ok(Self {
            service_id,
            date: patch.date.unwrap_or(self.date),
            odometer: patch.odometer.unwrap_or(self.odometer),
            how_known: held.patched(patch.basis, patch.verified_on)?,
        })
    }
}

/// Install details a correction sends: an absent field keeps the stored
/// value, and `Some(None)` clears it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstallPatch {
    pub service_id: Option<Option<i32>>,
    pub date: Option<Option<NaiveDate>>,
    pub odometer: Option<Option<i32>>,
    pub basis: Option<Option<InstallBasis>>,
    pub verified_on: Option<Option<NaiveDate>>,
}

impl InstallPatch {
    pub(crate) fn sets_any(&self) -> bool {
        matches!(self.service_id, Some(Some(_)))
            || matches!(self.date, Some(Some(_)))
            || matches!(self.odometer, Some(Some(_)))
    }

    /// Whether the patch sets a basis or a verified day.
    pub(crate) fn sets_basis(&self) -> bool {
        matches!(self.basis, Some(Some(_))) || matches!(self.verified_on, Some(Some(_)))
    }
}

/// Replacement details a correction sends, read as [`InstallPatch`] is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplacePatch {
    pub date: Option<Option<NaiveDate>>,
    pub odometer: Option<Option<i32>>,
}

impl ReplacePatch {
    pub(crate) fn sets_any(&self) -> bool {
        matches!(self.date, Some(Some(_))) || matches!(self.odometer, Some(Some(_)))
    }
}

/// Where a correction puts a part: its status, with the details that status
/// takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fitting {
    /// The status stays, and the details change the ones the part holds.
    Keep(InstallPatch, ReplacePatch),
    /// Off the car, or back from a return.
    Purchased,
    /// On the car. The replacement details hold only the ones the change
    /// clears, which a replaced part needs to become installed again.
    Installed(InstallPatch, ReplacePatch),
    Replaced(InstallPatch, ReplacePatch),
}

impl Default for Fitting {
    fn default() -> Self {
        Self::Keep(InstallPatch::default(), ReplacePatch::default())
    }
}

/// The message for a status of `returned`, which only returning a part from
/// its need sets.
fn returned_refused() -> DomainError {
    DomainError::BadRequest(
        "A part is marked returned by returning it from its need (return_part)".into(),
    )
}

impl Fitting {
    /// The change a correction's status and details describe.
    ///
    /// # Errors
    /// `BadRequest` for the status `returned`, for install or replacement
    /// details sent with `purchased`, and for replacement details sent with
    /// `installed`. Clearing a detail is never refused here.
    pub fn from_fields(
        status: Option<PartStatus>,
        install: InstallPatch,
        replace: ReplacePatch,
    ) -> DomainResult<Self> {
        match status {
            None => Ok(Self::Keep(install, replace)),
            Some(PartStatus::Returned) => Err(returned_refused()),
            Some(PartStatus::Purchased) if install.sets_any() || replace.sets_any() => {
                Err(DomainError::BadRequest(
                    "A part cannot go back to purchased and be given install or replacement \
                     details at once"
                        .into(),
                ))
            }
            Some(PartStatus::Purchased) => {
                refuse_basis_off_car(install.sets_basis())?;
                Ok(Self::Purchased)
            }
            Some(PartStatus::Installed) if replace.sets_any() => Err(DomainError::BadRequest(
                "An installed part takes no replacement details; set its status to replaced with \
                 them"
                    .into(),
            )),
            Some(PartStatus::Installed) => Ok(Self::Installed(install, replace)),
            Some(PartStatus::Replaced) => Ok(Self::Replaced(install, replace)),
        }
    }

    /// The installing service the change names, if any.
    pub(crate) fn service_id(&self) -> Option<i32> {
        match self {
            Self::Keep(install, _) | Self::Installed(install, _) | Self::Replaced(install, _) => {
                install.service_id.flatten()
            }
            Self::Purchased => None,
        }
    }
}

/// Where a new part starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewFitting {
    #[default]
    Purchased,
    Installed(Install),
    /// Already off the car, with the details of the install it came off.
    Replaced(Install),
}

impl NewFitting {
    /// The state a new part's status and install details describe, with
    /// `purchased` when no status is given.
    ///
    /// # Errors
    /// `BadRequest` for the status `returned`, and for install details on a
    /// part that is purchased.
    pub fn from_fields(status: Option<PartStatus>, install: Install) -> DomainResult<Self> {
        match status.unwrap_or(PartStatus::Purchased) {
            PartStatus::Returned => Err(returned_refused()),
            PartStatus::Purchased if !install.lacks_details() => Err(DomainError::BadRequest(
                "A purchased part takes no install details; record it as installed with them"
                    .into(),
            )),
            PartStatus::Purchased => {
                refuse_basis_off_car(install.how_known != HowKnown::NotRecorded)?;
                Ok(Self::Purchased)
            }
            PartStatus::Installed => Ok(Self::Installed(install)),
            PartStatus::Replaced => Ok(Self::Replaced(install)),
        }
    }
}

#[derive(Default)]
pub struct NewPart {
    pub name: String,
    pub manufacturer: Option<String>,
    pub part_number: Option<String>,
    pub oe_part_number_replaced: Option<String>,
    pub seller: Option<String>,
    pub purchase_date: Option<chrono::NaiveDate>,
    pub cost_cents: Option<i32>,
    pub manufacturer_url: Option<String>,
    pub retailer_url: Option<String>,
    /// The status and install details it starts with.
    pub fitting: NewFitting,
    pub notes: Option<String>,
    pub location: Option<String>,
    /// Warranty expiry: date and/or mileage.
    pub warranty_expires_on: Option<chrono::NaiveDate>,
    pub warranty_expires_miles: Option<i32>,
    /// Defaults to the owner.
    pub supplied_by: Option<Supplier>,
    /// The seller's order or confirmation number.
    pub order_ref: Option<String>,
    /// A need this part fills, honored only for a part created inline on a
    /// service invoice (`NewServiceRecord::parts`): the part is linked to the
    /// need in the same transaction. The need must be on the same vehicle and
    /// have no part linked. Plain part creation ignores this field.
    pub need_id: Option<i32>,
    /// How the invoice backs a part created inline on a service invoice,
    /// honored there only; plain part creation ignores it. Never
    /// `owner_verified`.
    pub install_basis: Option<InstallBasis>,
    /// The items inside a part bought as a kit, in the order they print.
    pub contents: Vec<NewPartContent>,
    /// What the part replaces, so its install starts a new wear series.
    pub wears_as: Option<crate::inputs::wear::WearTag>,
}

/// One item inside a kit, with the number printed on its own packaging.
#[derive(Clone, Debug, Default)]
pub struct NewPartContent {
    pub name: String,
    pub manufacturer: Option<String>,
    pub part_number: Option<String>,
    /// Defaults to 1.
    pub quantity: Option<i32>,
}

#[derive(Default)]
pub struct UpdatePart {
    pub name: Option<String>,
    pub manufacturer: Option<Option<String>>,
    pub part_number: Option<Option<String>>,
    pub oe_part_number_replaced: Option<Option<String>>,
    pub seller: Option<Option<String>>,
    pub purchase_date: Option<Option<chrono::NaiveDate>>,
    pub cost_cents: Option<Option<i32>>,
    pub manufacturer_url: Option<Option<String>>,
    pub retailer_url: Option<Option<String>>,
    /// The status and the install and replacement details.
    pub fitting: Fitting,
    pub notes: Option<Option<String>>,
    pub location: Option<Option<String>>,
    pub warranty_expires_on: Option<Option<chrono::NaiveDate>>,
    pub warranty_expires_miles: Option<Option<i32>>,
    /// Plain option: the column is non-nullable, so there is no "clear" case.
    pub supplied_by: Option<Supplier>,
    pub order_ref: Option<Option<String>>,
    /// Whether the part has arrived: absent leaves the receipt, `Some(None)`
    /// clears it, and `Some(Some(arrival))` sets it.
    pub received: Option<Option<Arrival>>,
    /// Kit items to add after the ones the kit already holds.
    pub add_contents: Vec<NewPartContent>,
    /// Ids of the kit items to remove.
    pub remove_contents: Vec<i32>,
    /// What the part replaces; `Some(None)` clears the tag.
    pub wears_as: Option<Option<crate::inputs::wear::WearTag>>,
}

/// Filter for listing parts within a vehicle.
#[derive(Default)]
pub struct PartFilter {
    pub status: Option<PartStatus>,
    /// `Some(true)` keeps the parts under warranty, as
    /// `services::part::is_under_warranty` judges them, and `Some(false)`
    /// keeps every other part.
    pub under_warranty: Option<bool>,
    /// Only the parts the service with this id installed. An id that names no
    /// service of the vehicle matches nothing.
    pub installed_service_id: Option<i32>,
    /// Only the parts whose order reference equals this one, ignoring ASCII
    /// case and surrounding spaces, tabs and line breaks. A blank reference
    /// matches nothing.
    pub order_ref: Option<String>,
    /// Only the parts recorded with this install basis.
    pub install_basis: Option<InstallBasis>,
    /// The most parts returned, counted from the newest.
    pub limit: Option<u32>,
}
