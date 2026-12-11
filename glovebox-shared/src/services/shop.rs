//! The shop directory: one record per shop that services and appointments
//! name, with merging for duplicates and each shop's history.

use std::collections::HashMap;

use sea_orm::{sea_query::Expr, *};
use serde::{Serialize, Serializer, ser::SerializeMap};

use crate::{
    entities::{appointment, service_record, shop, vehicle},
    error::{DomainError, DomainResult},
    inputs::shop::{NewShop, ShopChoice, UpdateShop},
};

use super::{appointment::AppointmentSummary, trim_to_none};

/// The form of a shop's name or address that the directory compares: ASCII
/// case and surrounding whitespace do not matter.
fn text_key(text: &str) -> String {
    text.trim().to_ascii_lowercase()
}

/// The shop a record names: its id in the shop directory and its name there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShopRef {
    pub id: i32,
    pub name: String,
}

#[expect(
    clippy::ref_option,
    reason = "serde hands a `serialize_with` function a reference to the field"
)]
impl ShopRef {
    /// Serializes a record's shop as the keys `shop_id` and `shop_name` of the
    /// record itself, both null when it names no shop. Use it on a field that also carries
    /// `#[serde(flatten)]`.
    ///
    /// # Errors
    /// Whatever the serializer returns.
    pub(crate) fn id_and_shop_name<S: Serializer>(
        shop: &Option<Self>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        Self::flat(shop.as_ref(), "shop_name", serializer)
    }

    /// Serializes like [`Self::id_and_shop_name`] with the name under `shop`.
    ///
    /// # Errors
    /// Whatever the serializer returns.
    pub(crate) fn id_and_shop<S: Serializer>(
        shop: &Option<Self>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        Self::flat(shop.as_ref(), "shop", serializer)
    }

    /// Serializes a record's shop as its name alone, or null, for a record
    /// that prints the id from its own `shop_id` column.
    ///
    /// # Errors
    /// Whatever the serializer returns.
    pub(crate) fn name_only<S: Serializer>(
        shop: &Option<Self>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        shop.as_ref().map(|s| s.name.as_str()).serialize(serializer)
    }

    /// Serializes shops as a list of objects with the keys `shop_id` and
    /// `shop_name`.
    ///
    /// # Errors
    /// Whatever the serializer returns.
    #[expect(
        clippy::ptr_arg,
        reason = "serde hands a `serialize_with` function a reference to the field"
    )]
    pub(crate) fn each_id_and_shop_name<S: Serializer>(
        shops: &Vec<Self>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        struct Flat<'a>(&'a ShopRef);
        impl Serialize for Flat<'_> {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                ShopRef::flat(Some(self.0), "shop_name", serializer)
            }
        }
        serializer.collect_seq(shops.iter().map(Flat))
    }

    fn flat<S: Serializer>(
        shop: Option<&Self>,
        name_key: &'static str,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("shop_id", &shop.map(|s| s.id))?;
        map.serialize_entry(name_key, &shop.map(|s| s.name.as_str()))?;
        map.end()
    }
}

/// A shop with how much of the records names it.
#[derive(Debug, Serialize)]
pub struct ShopListing {
    #[serde(flatten)]
    pub shop: shop::Model,
    pub service_count: u64,
    pub appointment_count: u64,
    /// The date of the newest service at this shop; `None` when it has none.
    pub last_service_on: Option<chrono::NaiveDate>,
    #[serde(flatten)]
    pub links: ShopLinks,
}

/// The shops a shop is linked to as successive owners of the same premises.
#[derive(Debug, Default, Serialize)]
pub struct ShopLinks {
    /// The shop that came before this one. It serializes as
    /// `predecessor_shop_name`, beside the `predecessor_shop_id` of the shop's
    /// own row; both are null when none is recorded.
    #[serde(
        rename = "predecessor_shop_name",
        serialize_with = "ShopRef::name_only"
    )]
    pub predecessor: Option<ShopRef>,
    /// The shops that name this one as their predecessor, as `shop_id` and
    /// `shop_name` objects in name order; the key is left out when there are
    /// none.
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "ShopRef::each_id_and_shop_name"
    )]
    pub successors: Vec<ShopRef>,
}

/// What a shop has done across every vehicle.
#[derive(Debug, Serialize)]
pub struct ShopHistory {
    #[serde(flatten)]
    pub shop: shop::Model,
    /// The shop's services, newest first.
    pub services: Vec<ShopService>,
    /// The shop's appointments, soonest planned date first, then those with
    /// no date.
    pub appointments: Vec<ShopAppointment>,
    /// The sum of the services' `total_cost_cents`.
    pub total_cost_cents: i64,
    /// The owner's share of those totals.
    pub out_of_pocket_cents: i64,
    #[serde(flatten)]
    pub links: ShopLinks,
}

/// One service in a shop's history.
#[derive(Debug, Serialize)]
pub struct ShopService {
    pub id: i32,
    pub vehicle_id: i32,
    pub vehicle_name: String,
    pub service_date: chrono::NaiveDate,
    pub description: Option<String>,
    pub total_cost_cents: Option<i32>,
    /// The owner's share of the total; `None` when the service has no total.
    pub out_of_pocket_cents: Option<i64>,
}

/// One appointment in a shop's history, as every appointment read summarizes
/// it, with its vehicle's name.
#[derive(Debug, Serialize)]
pub struct ShopAppointment {
    #[serde(flatten)]
    pub summary: AppointmentSummary,
    pub vehicle_name: String,
}

/// Whether a merge may fold together shops that the predecessor links join.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuccessiveOwners {
    /// Refuse a merge of shops recorded as successive owners.
    Refuse,
    /// Fold them together, because the owner says they are one business.
    Merge,
}

/// The result of merging shops into one.
#[derive(Debug, Serialize)]
pub struct MergedShops {
    /// The shop that was kept, with the fields it took from the others.
    pub shop: shop::Model,
    pub merged_shop_ids: Vec<i32>,
    /// The services that now name the kept shop.
    pub moved_service_ids: Vec<i32>,
    /// The appointments that now name the kept shop.
    pub moved_appointment_ids: Vec<i32>,
    /// Values of the merged shops that the kept shop did not take, because it
    /// already had a different one.
    pub discarded: Vec<DiscardedValue>,
}

/// A field value a merge left behind.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct DiscardedValue {
    pub shop_id: i32,
    pub field: &'static str,
    pub value: String,
}

fn not_found(id: i32) -> DomainError {
    DomainError::NotFound(format!("Shop {id} not found"))
}

/// Loads a shop.
///
/// # Errors
/// `NotFound` when no shop has this id.
pub async fn get(db: &impl ConnectionTrait, id: i32) -> DomainResult<shop::Model> {
    shop::Entity::find_by_id(id)
        .one(db)
        .await?
        .ok_or_else(|| not_found(id))
}

/// The id of the shop `choice` names, or `None` for no choice or a blank
/// name. An id must name a shop, and a name must match exactly one shop's
/// name, ignoring ASCII case and surrounding spaces.
///
/// # Errors
/// `NotFound` for an id that names no shop; `BadRequest` for a name that
/// matches no shop or several.
pub(crate) async fn resolve(
    db: &impl ConnectionTrait,
    choice: Option<&ShopChoice>,
) -> DomainResult<Option<i32>> {
    let name = match choice {
        None => return Ok(None),
        Some(ShopChoice::Id(id)) => return Ok(Some(get(db, *id).await?.id)),
        Some(ShopChoice::Name(name)) => name.trim(),
    };
    if name.is_empty() {
        return Ok(None);
    }
    match same_name(db, name, None).await?.as_slice() {
        [only] => Ok(Some(only.id)),
        [] => Err(DomainError::BadRequest(format!(
            "No shop in the directory is named {name}. Add the shop to the directory first, or \
             name one the directory holds"
        ))),
        several => Err(DomainError::BadRequest(format!(
            "Several shops are named {name}: {}. Name the one meant by its id",
            several
                .iter()
                .map(|s| match &s.address {
                    Some(a) => format!("shop {} at {a}", s.id),
                    None => format!("shop {} with no address", s.id),
                })
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// [`resolve`] for an update: `None` leaves the shop alone and `Some(None)`
/// clears it.
pub(crate) async fn resolve_change(
    db: &impl ConnectionTrait,
    change: Option<&Option<ShopChoice>>,
) -> DomainResult<Option<Option<i32>>> {
    match change {
        Some(choice) => Ok(Some(resolve(db, choice.as_ref()).await?)),
        None => Ok(None),
    }
}

// The shops whose name matches `name` by `text_key`, in id order, leaving out
// `except_id`.
async fn same_name(
    db: &impl ConnectionTrait,
    name: &str,
    except_id: Option<i32>,
) -> DomainResult<Vec<shop::Model>> {
    let key = text_key(name);
    Ok(shop::Entity::find()
        .order_by_asc(shop::Column::Id)
        .all(db)
        .await?
        .into_iter()
        .filter(|s| Some(s.id) != except_id && text_key(&s.name) == key)
        .collect())
}

/// The shop `shop_id` names, for a read that prints one record.
pub(crate) async fn ref_of(
    db: &impl ConnectionTrait,
    shop_id: Option<i32>,
) -> DomainResult<Option<ShopRef>> {
    Ok(refs(db, shop_id).await?.into_values().next())
}

/// The shops `ids` name, by id, for a read that prints a record's shop.
pub(crate) async fn refs(
    db: &impl ConnectionTrait,
    ids: impl IntoIterator<Item = i32>,
) -> DomainResult<HashMap<i32, ShopRef>> {
    let ids: std::collections::BTreeSet<i32> = ids.into_iter().collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(shop::Entity::find()
        .select_only()
        .column(shop::Column::Id)
        .column(shop::Column::Name)
        .filter(shop::Column::Id.is_in(ids))
        .into_tuple::<(i32, String)>()
        .all(db)
        .await?
        .into_iter()
        .map(|(id, name)| (id, ShopRef { id, name }))
        .collect())
}

// Two shops are the same when their names match by `text_key` and their
// addresses match the same way or either has none. Two locations of one
// chain, each with its address, are two shops.
async fn refuse_duplicate(
    db: &impl ConnectionTrait,
    name: &str,
    address: Option<&str>,
    except_id: Option<i32>,
) -> DomainResult<()> {
    let address_key = address.map(text_key);
    let same = same_name(db, name, except_id).await?.into_iter().find(|s| {
        match (&address_key, &s.address) {
            (Some(a), Some(b)) => *a == text_key(b),
            _ => true,
        }
    });
    let Some(s) = same else {
        return Ok(());
    };
    // A shop with no address matches every address, so only giving it one
    // makes room for a second location.
    Err(DomainError::BadRequest(match &s.address {
        Some(a) => format!(
            "Shop {} is already {} at {a}. Use that shop, or give this one a different address",
            s.id, s.name
        ),
        None => format!(
            "Shop {} is already {}, with no address. Use that shop, or give it its address first \
             so this one can be told apart by a different address",
            s.id, s.name
        ),
    }))
}

fn trimmed(value: Option<&str>) -> Option<String> {
    value.and_then(trim_to_none)
}

fn required_name(name: &str) -> DomainResult<String> {
    trim_to_none(name).ok_or_else(|| DomainError::invalid("name", "must not be blank"))
}

// Every shop's predecessor, by shop id.
async fn predecessor_map(db: &impl ConnectionTrait) -> DomainResult<HashMap<i32, Option<i32>>> {
    Ok(shop::Entity::find()
        .select_only()
        .column(shop::Column::Id)
        .column(shop::Column::PredecessorShopId)
        .into_tuple::<(i32, Option<i32>)>()
        .all(db)
        .await?
        .into_iter()
        .collect())
}

// True when walking from `from` through its predecessors reaches `target`.
// The walk stops at a shop it has seen, so it ends even over a loop that
// does not pass through `target`.
fn reaches(predecessors: &HashMap<i32, Option<i32>>, from: i32, target: i32) -> bool {
    let mut seen = std::collections::HashSet::new();
    let mut at = predecessors.get(&from).copied().flatten();
    while let Some(current) = at {
        if current == target {
            return true;
        }
        if !seen.insert(current) {
            return false;
        }
        at = predecessors.get(&current).copied().flatten();
    }
    false
}

fn comes_before_itself(predecessors: &HashMap<i32, Option<i32>>, id: i32) -> bool {
    reaches(predecessors, id, id)
}

// Refuses a predecessor that names no shop, or that would make `own_id`
// (`None` for a shop being added) come before itself through any chain.
async fn check_predecessor(
    db: &impl ConnectionTrait,
    own_id: Option<i32>,
    predecessor_id: i32,
) -> DomainResult<()> {
    get(db, predecessor_id).await?;
    let Some(id) = own_id else {
        return Ok(());
    };
    let mut predecessors = predecessor_map(db).await?;
    predecessors.insert(id, Some(predecessor_id));
    if comes_before_itself(&predecessors, id) {
        return Err(DomainError::invalid(
            "predecessor_shop_id",
            format!("this link would make shop {id} come before itself"),
        ));
    }
    Ok(())
}

/// Adds a shop to the directory. Blank optional fields are stored as absent.
///
/// # Errors
/// `NotFound` for a predecessor that is not a shop; `Invalid` for a blank
/// name; `BadRequest` when the directory already holds
/// this shop: the same name, ignoring case and surrounding spaces, at the same
/// address or with either address unknown.
pub async fn create<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    input: NewShop,
) -> DomainResult<shop::Model> {
    let name = required_name(&input.name)?;
    let address = trimmed(input.address.as_deref());
    let txn = super::begin_write(db).await?;
    refuse_duplicate(&txn, &name, address.as_deref(), None).await?;
    if let Some(predecessor_id) = input.predecessor_shop_id {
        check_predecessor(&txn, None, predecessor_id).await?;
    }
    let created = shop::ActiveModel {
        name: Set(name),
        address: Set(address),
        phone: Set(trimmed(input.phone.as_deref())),
        website: Set(trimmed(input.website.as_deref())),
        specialty: Set(trimmed(input.specialty.as_deref())),
        notes: Set(trimmed(input.notes.as_deref())),
        predecessor_shop_id: Set(input.predecessor_shop_id),
        ..Default::default()
    }
    .insert(&txn)
    .await?;
    txn.commit().await?;
    Ok(created)
}

/// Changes a shop's details. Blank optional fields are stored as absent.
///
/// # Errors
/// `NotFound` for a shop or a predecessor that does not exist; `Invalid` for
/// a blank name, or for a predecessor that would make the shop come before
/// itself through any chain of predecessors; `BadRequest` when the change would
/// make it a duplicate of another shop, as [`create`] judges one.
pub async fn update<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    id: i32,
    input: UpdateShop,
) -> DomainResult<shop::Model> {
    let name = input.name.as_deref().map(required_name).transpose()?;
    let address = input.address.map(|a| trimmed(a.as_deref()));
    let txn = super::begin_write(db).await?;
    let existing = get(&txn, id).await?;
    if let Some(Some(predecessor_id)) = input.predecessor_shop_id {
        check_predecessor(&txn, Some(id), predecessor_id).await?;
    }
    if name.is_some() || address.is_some() {
        let new_name = name.as_deref().unwrap_or(&existing.name);
        let new_address = address
            .as_ref()
            .map_or(existing.address.as_deref(), Option::as_deref);
        refuse_duplicate(&txn, new_name, new_address, Some(id)).await?;
    }
    let mut active: shop::ActiveModel = existing.into();
    if let Some(v) = name {
        active.name = Set(v);
    }
    if let Some(v) = address {
        active.address = Set(v);
    }
    if let Some(v) = input.phone {
        active.phone = Set(trimmed(v.as_deref()));
    }
    if let Some(v) = input.website {
        active.website = Set(trimmed(v.as_deref()));
    }
    if let Some(v) = input.specialty {
        active.specialty = Set(trimmed(v.as_deref()));
    }
    if let Some(v) = input.notes {
        active.notes = Set(trimmed(v.as_deref()));
    }
    if let Some(v) = input.predecessor_shop_id {
        active.predecessor_shop_id = Set(v);
    }
    active.updated_at = Set(super::now());
    let updated = active.update(&txn).await?;
    txn.commit().await?;
    Ok(updated)
}

// The links of each shop of `shops`, read from the shops themselves, so a
// list needs no query for them. `shops` holds the whole directory, so every
// predecessor and successor is in it.
fn links_among(shops: &[shop::Model]) -> HashMap<i32, ShopLinks> {
    let refs: HashMap<i32, ShopRef> = shops
        .iter()
        .map(|s| {
            (
                s.id,
                ShopRef {
                    id: s.id,
                    name: s.name.clone(),
                },
            )
        })
        .collect();
    let mut links: HashMap<i32, ShopLinks> = HashMap::new();
    for s in shops {
        let Some(predecessor) = s.predecessor_shop_id.and_then(|p| refs.get(&p)) else {
            continue;
        };
        links.entry(s.id).or_default().predecessor = Some(predecessor.clone());
        links
            .entry(predecessor.id)
            .or_default()
            .successors
            .push(refs[&s.id].clone());
    }
    links
}

// The links of one shop, read from the shop, its predecessor and its
// successors in one query and judged by the function a list uses.
async fn links_of(db: &impl ConnectionTrait, shop: &shop::Model) -> DomainResult<ShopLinks> {
    let related = Condition::any()
        .add(shop::Column::Id.eq(shop.id))
        .add(shop::Column::PredecessorShopId.eq(shop.id))
        .add_option(shop.predecessor_shop_id.map(|p| shop::Column::Id.eq(p)));
    let rows = shop::Entity::find()
        .filter(related)
        .order_by_asc(Expr::cust("name COLLATE NOCASE"))
        .order_by_asc(shop::Column::Id)
        .all(db)
        .await?;
    Ok(links_among(&rows).remove(&shop.id).unwrap_or_default())
}

/// Every shop in name order, with its service and appointment counts and the
/// date of its newest service.
pub async fn list(db: &impl ConnectionTrait) -> DomainResult<Vec<ShopListing>> {
    let shops = shop::Entity::find()
        .order_by_asc(Expr::cust("name COLLATE NOCASE"))
        .order_by_asc(shop::Column::Id)
        .all(db)
        .await?;
    let services: HashMap<i32, (i64, Option<chrono::NaiveDate>)> = service_record::Entity::find()
        .select_only()
        .column(service_record::Column::ShopId)
        .column_as(service_record::Column::Id.count(), "count")
        .column_as(service_record::Column::ServiceDate.max(), "last")
        .filter(service_record::Column::ShopId.is_not_null())
        .group_by(service_record::Column::ShopId)
        .into_tuple::<(i32, i64, Option<chrono::NaiveDate>)>()
        .all(db)
        .await?
        .into_iter()
        .map(|(id, count, last)| (id, (count, last)))
        .collect();
    let appointments: HashMap<i32, i64> = appointment::Entity::find()
        .select_only()
        .column(appointment::Column::ShopId)
        .column_as(appointment::Column::Id.count(), "count")
        .filter(appointment::Column::ShopId.is_not_null())
        .group_by(appointment::Column::ShopId)
        .into_tuple::<(i32, i64)>()
        .all(db)
        .await?
        .into_iter()
        .collect();
    let mut links = links_among(&shops);
    Ok(shops
        .into_iter()
        .map(|shop| {
            let (service_count, last_service_on) =
                services.get(&shop.id).copied().unwrap_or((0, None));
            ShopListing {
                service_count: service_count.unsigned_abs(),
                appointment_count: appointments
                    .get(&shop.id)
                    .copied()
                    .unwrap_or(0)
                    .unsigned_abs(),
                last_service_on,
                links: links.remove(&shop.id).unwrap_or_default(),
                shop,
            }
        })
        .collect())
}

async fn vehicle_names(
    db: &impl ConnectionTrait,
    ids: impl IntoIterator<Item = i32>,
) -> DomainResult<HashMap<i32, String>> {
    let ids: std::collections::BTreeSet<i32> = ids.into_iter().collect();
    Ok(vehicle::Entity::find()
        .select_only()
        .column(vehicle::Column::Id)
        .column(vehicle::Column::Name)
        .filter(vehicle::Column::Id.is_in(ids))
        .into_tuple::<(i32, String)>()
        .all(db)
        .await?
        .into_iter()
        .collect())
}

/// A shop with every service and appointment that names it, across all
/// vehicles, and what those services cost. `today` sets each appointment's
/// phase.
///
/// # Errors
/// `NotFound` for a shop that does not exist.
pub async fn history(
    db: &impl ConnectionTrait,
    id: i32,
    today: chrono::NaiveDate,
) -> DomainResult<ShopHistory> {
    let shop = get(db, id).await?;
    let links = links_of(db, &shop).await?;
    let services = service_record::Entity::find()
        .filter(service_record::Column::ShopId.eq(id))
        .order_by_desc(service_record::Column::ServiceDate)
        .order_by_desc(service_record::Column::Id)
        .all(db)
        .await?;
    let appointments = super::appointment::at_shop(db, id, today).await?;
    let names = vehicle_names(
        db,
        services
            .iter()
            .map(|s| s.vehicle_id)
            .chain(appointments.iter().map(|a| a.appointment.vehicle_id)),
    )
    .await?;
    let name_of = |vehicle_id: i32| names.get(&vehicle_id).cloned().unwrap_or_default();
    let out_of_pocket = super::costs::out_of_pocket(db, &services).await?;
    let total_cost_cents = services
        .iter()
        .filter_map(|s| s.total_cost_cents)
        .map(i64::from)
        .sum();
    Ok(ShopHistory {
        shop,
        total_cost_cents,
        out_of_pocket_cents: out_of_pocket.values().sum(),
        links,
        services: services
            .into_iter()
            .map(|s| ShopService {
                out_of_pocket_cents: out_of_pocket.get(&s.id).copied(),
                vehicle_name: name_of(s.vehicle_id),
                id: s.id,
                vehicle_id: s.vehicle_id,
                service_date: s.service_date,
                description: s.description,
                total_cost_cents: s.total_cost_cents,
            })
            .collect(),
        appointments: appointments
            .into_iter()
            .map(|summary| ShopAppointment {
                vehicle_name: name_of(summary.appointment.vehicle_id),
                summary,
            })
            .collect(),
    })
}

// Folds the merged shops' details into the kept one: an empty field takes
// the first merged value, notes are joined, and every other value that
// differs is reported, the merged shop's name included, so nothing the owner
// typed goes missing unsaid.
fn fold_details(kept: &mut shop::Model, merged: &[shop::Model]) -> Vec<DiscardedValue> {
    let mut discarded = Vec::new();
    for other in merged {
        if text_key(&other.name) != text_key(&kept.name) {
            discarded.push(DiscardedValue {
                shop_id: other.id,
                field: "name",
                value: other.name.clone(),
            });
        }
        let mut take = |field: &'static str, slot: &mut Option<String>, value: &Option<String>| {
            let Some(value) = value.clone() else {
                return;
            };
            match slot {
                None => *slot = Some(value),
                Some(current) if text_key(current) == text_key(&value) => {}
                Some(_) => discarded.push(DiscardedValue {
                    shop_id: other.id,
                    field,
                    value,
                }),
            }
        };
        take("address", &mut kept.address, &other.address);
        take("phone", &mut kept.phone, &other.phone);
        take("website", &mut kept.website, &other.website);
        take("specialty", &mut kept.specialty, &other.specialty);
        if let Some(notes) = &other.notes {
            kept.notes = Some(match kept.notes.take() {
                Some(current)
                    if current
                        .split("\n\n")
                        .any(|piece| text_key(piece) == text_key(notes)) =>
                {
                    current
                }
                Some(current) => format!("{current}\n\n{notes}"),
                None => notes.clone(),
            });
        }
    }
    discarded
}

// Refuses a merge of two of its shops, the kept one and every merged one,
// that the predecessor links join in either direction at any distance.
fn refuse_successive_owners(
    predecessors: &HashMap<i32, Option<i32>>,
    kept: &shop::Model,
    merged: &[shop::Model],
) -> DomainResult<()> {
    let group: Vec<&shop::Model> = std::iter::once(kept).chain(merged).collect();
    for (i, x) in group.iter().enumerate() {
        for y in &group[i + 1..] {
            if reaches(predecessors, x.id, y.id) || reaches(predecessors, y.id, x.id) {
                return Err(DomainError::BadRequest(format!(
                    "{} (shop {}) and {} (shop {}) are recorded as successive owners of the same \
                     premises, so they are kept apart. Merge them only when the owner says the \
                     two are one business",
                    x.name, x.id, y.name, y.id
                )));
            }
        }
    }
    Ok(())
}

// Works out the predecessor the kept shop has after the merge. A shop outside
// the merge that named a merged shop names the kept one. The kept shop then
// takes the first predecessor, its own and then each merged shop's in order,
// that lies outside the merge and does not put the kept shop before itself.
// Every other candidate is reported in `discarded`.
async fn merged_predecessor(
    db: &impl ConnectionTrait,
    predecessors: &HashMap<i32, Option<i32>>,
    kept: &shop::Model,
    merged: &[shop::Model],
    discarded: &mut Vec<DiscardedValue>,
) -> DomainResult<Option<i32>> {
    let merge_ids: Vec<i32> = merged.iter().map(|m| m.id).collect();
    let mut after: HashMap<i32, Option<i32>> = predecessors
        .iter()
        .filter(|(id, _)| !merge_ids.contains(id))
        .map(|(id, predecessor)| {
            let remapped = predecessor.map(|p| if merge_ids.contains(&p) { kept.id } else { p });
            (*id, remapped)
        })
        .collect();
    after.insert(kept.id, None);
    let candidates = std::iter::once((kept.id, kept.predecessor_shop_id))
        .chain(merged.iter().map(|m| (m.id, m.predecessor_shop_id)));
    let mut taken = None;
    for (owner, candidate) in candidates {
        let Some(candidate) = candidate.filter(|c| *c != kept.id && !merge_ids.contains(c)) else {
            continue;
        };
        if taken == Some(candidate) {
            continue;
        }
        if taken.is_none() {
            after.insert(kept.id, Some(candidate));
            if !comes_before_itself(&after, kept.id) {
                taken = Some(candidate);
                continue;
            }
            after.insert(kept.id, None);
        }
        discarded.push(DiscardedValue {
            shop_id: owner,
            field: "predecessor",
            value: get(db, candidate).await?.name,
        });
    }
    Ok(taken)
}

/// Folds duplicate shops into one: every service and appointment that names a
/// merged shop names the kept one, the kept shop takes the details it lacks,
/// and the merged shops are deleted, all in one transaction. The kept shop
/// keeps its name.
///
/// A shop outside the merge that named a merged shop as its predecessor names
/// the kept shop. The kept shop's predecessor is the first of its own and
/// then each merged shop's, in `merge_ids` order, that lies outside the merge
/// and does not put the kept shop before itself, and every other one is
/// listed in `discarded`. The result holds no loop and no self-link, whichever
/// shop is kept.
///
/// # Errors
/// `BadRequest` when `merge_ids` is empty or names the kept shop, when the
/// address the kept shop would take makes it a duplicate of another shop, or
/// when `successive_owners` is `Refuse` and two of the shops, the kept one
/// included, are joined through the predecessor links; `NotFound` for a shop
/// that does not exist. A refused merge writes nothing.
pub async fn merge<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    keep_id: i32,
    merge_ids: &[i32],
    successive_owners: SuccessiveOwners,
) -> DomainResult<MergedShops> {
    let merge_ids = super::dedup_ids(merge_ids);
    if merge_ids.is_empty() {
        return Err(DomainError::BadRequest(
            "Name at least one shop to merge into the kept one".into(),
        ));
    }
    if merge_ids.contains(&keep_id) {
        return Err(DomainError::BadRequest(format!(
            "Shop {keep_id} is the one being kept, so it cannot also be merged"
        )));
    }
    let txn = super::begin_write(db).await?;
    let mut kept = get(&txn, keep_id).await?;
    let mut merged = Vec::with_capacity(merge_ids.len());
    for id in &merge_ids {
        merged.push(get(&txn, *id).await?);
    }
    let predecessors = predecessor_map(&txn).await?;
    if successive_owners == SuccessiveOwners::Refuse {
        refuse_successive_owners(&predecessors, &kept, &merged)?;
    }
    let mut discarded = Vec::new();
    kept.predecessor_shop_id =
        merged_predecessor(&txn, &predecessors, &kept, &merged, &mut discarded).await?;
    let now = super::now();
    // The shops that named a merged shop are repointed before it is deleted,
    // because the key would clear them.
    shop::Entity::update_many()
        .col_expr(shop::Column::PredecessorShopId, Expr::value(keep_id))
        .col_expr(shop::Column::UpdatedAt, Expr::value(now))
        .filter(shop::Column::PredecessorShopId.is_in(merge_ids.iter().copied()))
        .filter(shop::Column::Id.is_not_in(merge_ids.iter().copied()))
        .filter(shop::Column::Id.ne(keep_id))
        .exec(&txn)
        .await?;
    let mut moved_service_ids: Vec<i32> = service_record::Entity::update_many()
        .col_expr(service_record::Column::ShopId, Expr::value(keep_id))
        .col_expr(service_record::Column::UpdatedAt, Expr::value(now))
        .filter(service_record::Column::ShopId.is_in(merge_ids.iter().copied()))
        .exec_with_returning(&txn)
        .await?
        .into_iter()
        .map(|s| s.id)
        .collect();
    moved_service_ids.sort_unstable();
    let mut moved_appointment_ids: Vec<i32> = appointment::Entity::update_many()
        .col_expr(appointment::Column::ShopId, Expr::value(keep_id))
        .col_expr(appointment::Column::UpdatedAt, Expr::value(now))
        .filter(appointment::Column::ShopId.is_in(merge_ids.iter().copied()))
        .exec_with_returning(&txn)
        .await?
        .into_iter()
        .map(|a| a.id)
        .collect();
    moved_appointment_ids.sort_unstable();
    let had_address = kept.address.is_some();
    discarded.extend(fold_details(&mut kept, &merged));
    shop::Entity::delete_many()
        .filter(shop::Column::Id.is_in(merge_ids.iter().copied()))
        .exec(&txn)
        .await?;
    // An address the kept shop takes from a merged one could make it the
    // same shop as another one left in the directory.
    if !had_address && kept.address.is_some() {
        refuse_duplicate(&txn, &kept.name, kept.address.as_deref(), Some(keep_id)).await?;
    }
    let mut active = shop::ActiveModel::from(kept).reset_all();
    active.updated_at = Set(now);
    let shop = active.update(&txn).await?;
    txn.commit().await?;
    Ok(MergedShops {
        shop,
        merged_shop_ids: merge_ids,
        moved_service_ids,
        moved_appointment_ids,
        discarded,
    })
}

/// Deletes a shop that no service or appointment names. A shop that names it
/// as its predecessor is left with none.
///
/// # Errors
/// `NotFound` for a shop that does not exist; `BadRequest` while a service or
/// appointment names it, since deleting it would leave them naming no shop.
pub async fn delete<C: ConnectionTrait + TransactionTrait>(db: &C, id: i32) -> DomainResult<()> {
    let txn = super::begin_write(db).await?;
    let existing = get(&txn, id).await?;
    let services = service_record::Entity::find()
        .filter(service_record::Column::ShopId.eq(id))
        .count(&txn)
        .await?;
    let appointments = appointment::Entity::find()
        .filter(appointment::Column::ShopId.eq(id))
        .count(&txn)
        .await?;
    if services + appointments > 0 {
        return Err(DomainError::BadRequest(format!(
            "{} is named by {services} service(s) and {appointments} appointment(s). Merge it \
             into the shop that replaces it instead, so that history keeps its shop",
            existing.name
        )));
    }
    shop::Entity::delete_by_id(id).exec(&txn).await?;
    txn.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entities::{service_record::Payer, service_record_line_item},
        test_support::{
            VehicleFixture, add_shop, assert_empty, date, race, race_pools, row_count, test_db,
        },
    };

    fn named(name: &str, address: Option<&str>) -> NewShop {
        NewShop {
            name: name.into(),
            address: address.map(Into::into),
            ..Default::default()
        }
    }

    async fn service_at(
        db: &impl ConnectionTrait,
        vehicle_id: i32,
        shop_id: i32,
        on: &str,
        total: Option<i32>,
    ) -> service_record::Model {
        service_record::ActiveModel {
            vehicle_id: Set(vehicle_id),
            service_date: Set(date(on)),
            shop_id: Set(Some(shop_id)),
            total_cost_cents: Set(total),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap()
    }

    async fn appointment_at(
        db: &impl ConnectionTrait,
        vehicle_id: i32,
        shop_id: i32,
    ) -> appointment::Model {
        appointment::ActiveModel {
            vehicle_id: Set(vehicle_id),
            purpose: Set("Brakes".into()),
            shop_id: Set(Some(shop_id)),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn get_missing_is_not_found() {
        let db = test_db().await;
        assert!(matches!(
            get(&db, 999).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn create_trims_and_refuses_a_blank_name() {
        let db = test_db().await;
        let shop = create(
            &db,
            NewShop {
                name: "  KW Automotive ".into(),
                phone: Some("  ".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(shop.name, "KW Automotive");
        assert_eq!(shop.phone, None);

        let err = create(&db, named(" ", None)).await.unwrap_err();
        assert!(matches!(err, DomainError::Invalid { ref field, .. } if field == "name"));
    }

    #[tokio::test]
    async fn a_second_shop_of_the_same_name_needs_its_own_address() {
        let db = test_db().await;
        let first = create(&db, named("America's Tire", Some("433 E Shaw Ave")))
            .await
            .unwrap();
        create(&db, named("america's tire", Some("833 E Shaw Ave")))
            .await
            .unwrap();
        for address in [None, Some(" 433 e shaw ave ")] {
            let err = create(&db, named("AMERICA'S TIRE ", address))
                .await
                .unwrap_err();
            assert!(
                matches!(err, DomainError::BadRequest(ref m) if m.contains(&format!("Shop {}", first.id))),
                "{err}"
            );
        }
    }

    #[tokio::test]
    async fn a_shop_with_no_address_must_get_one_before_a_second_location() {
        let db = test_db().await;
        create(&db, named("Kurata's", None)).await.unwrap();
        let err = create(&db, named("Kurata's", Some("606 Divisadero St")))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("with no address"), "{err}");
    }

    #[tokio::test]
    async fn update_refuses_becoming_a_duplicate_but_not_staying_itself() {
        let db = test_db().await;
        let kw = create(&db, named("KW Automotive", None)).await.unwrap();
        let other = create(&db, named("Kurata's", None)).await.unwrap();

        let same = update(
            &db,
            kw.id,
            UpdateShop {
                name: Some("kw automotive".into()),
                phone: Some(Some("555-0100".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(same.name, "kw automotive");
        assert_eq!(same.phone.as_deref(), Some("555-0100"));

        let err = update(
            &db,
            other.id,
            UpdateShop {
                name: Some("KW Automotive".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DomainError::BadRequest(_)), "{err}");

        let cleared = update(
            &db,
            kw.id,
            UpdateShop {
                phone: Some(None),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(cleared.phone, None);
        assert!(matches!(
            update(&db, 999, UpdateShop::default()).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn two_adds_of_one_shop_at_once_store_one_shop() {
        let (_dir, pools) = race_pools().await;
        let results = race(&pools, |_, db| async move {
            create(&db, named("Tint Pros", None)).await
        })
        .await;
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!(row_count::<shop::Entity>(&pools[0]).await, 1);
    }

    #[tokio::test]
    async fn list_counts_what_names_each_shop() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let busy = create(&db, named("busy", None)).await.unwrap();
        let idle = create(&db, named("Idle", None)).await.unwrap();
        service_at(&db, vid, busy.id, "2025-01-02", None).await;
        service_at(&db, vid, busy.id, "2025-06-30", None).await;
        appointment_at(&db, vid, busy.id).await;

        let listed = list(&db).await.unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|l| (
                    l.shop.id,
                    l.service_count,
                    l.appointment_count,
                    l.last_service_on
                ))
                .collect::<Vec<_>>(),
            [
                (busy.id, 2, 1, Some(date("2025-06-30"))),
                (idle.id, 0, 0, None)
            ]
        );
    }

    #[tokio::test]
    async fn history_reports_a_stated_share_as_the_owners_part() {
        let db = test_db().await;
        let golf = VehicleFixture::new().name("Golf").insert_id(&db).await;
        let shop = create(&db, named("Clovis VW", None)).await.unwrap();
        let claim = service_at(&db, golf, shop.id, "2025-01-02", Some(50_000)).await;
        crate::services::service_record::update(
            &db,
            golf,
            claim.id,
            crate::inputs::service_record::UpdateServiceRecord {
                owner_paid_cents: Some(Some(12_500)),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let got = history(&db, shop.id, date("2026-11-13")).await.unwrap();
        assert_eq!(got.services[0].out_of_pocket_cents, Some(12_500));
        assert_eq!(got.out_of_pocket_cents, 12_500);
    }

    #[tokio::test]
    async fn history_lists_the_shops_work_and_the_owners_share() {
        let db = test_db().await;
        let golf = VehicleFixture::new().name("Golf").insert_id(&db).await;
        let alltrack = VehicleFixture::new().name("Alltrack").insert_id(&db).await;
        let shop = create(&db, named("Clovis VW", None)).await.unwrap();
        let older = service_at(&db, golf, shop.id, "2025-01-02", Some(10_000)).await;
        let newer = service_at(&db, alltrack, shop.id, "2025-06-30", Some(30_000)).await;
        // A covered line comes off the owner's share.
        service_record_line_item::ActiveModel {
            service_record_id: Set(newer.id),
            description: Set("Recall".into()),
            work_kind: Set(service_record_line_item::WorkKind::Recall),
            cost_cents: Set(Some(20_000)),
            paid_by: Set(Some(Payer::Manufacturer)),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        let elsewhere = create(&db, named("Elsewhere", None)).await.unwrap();
        service_at(&db, golf, elsewhere.id, "2025-03-01", Some(99)).await;
        let visit = appointment_at(&db, golf, shop.id).await;

        let got = history(&db, shop.id, date("2026-11-13")).await.unwrap();
        assert_eq!(
            got.services
                .iter()
                .map(|s| (s.id, s.vehicle_name.as_str(), s.out_of_pocket_cents))
                .collect::<Vec<_>>(),
            [
                (newer.id, "Alltrack", Some(10_000)),
                (older.id, "Golf", Some(10_000))
            ]
        );
        assert_eq!(got.total_cost_cents, 40_000);
        assert_eq!(got.out_of_pocket_cents, 20_000);
        assert_eq!(
            got.appointments
                .iter()
                .map(|a| a.summary.appointment.id)
                .collect::<Vec<_>>(),
            [visit.id]
        );
        assert!(matches!(
            history(&db, 999, date("2026-11-13")).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn merge_moves_the_records_and_keeps_every_detail() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let kept = create(
            &db,
            NewShop {
                name: "Clovis Volkswagen".into(),
                phone: Some("555-0100".into()),
                notes: Some("Ask for Sam".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let dup = create(
            &db,
            NewShop {
                name: "Volkswagen of Clovis".into(),
                address: Some("Clovis Ave".into()),
                phone: Some("555-0199".into()),
                notes: Some("Loaner cars".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let moved = service_at(&db, vid, dup.id, "2025-01-02", None).await;
        let stays = service_at(&db, vid, kept.id, "2025-02-02", None).await;
        let visit = appointment_at(&db, vid, dup.id).await;

        let got = merge(&db, kept.id, &[dup.id, dup.id], SuccessiveOwners::Refuse)
            .await
            .unwrap();
        assert_eq!(got.merged_shop_ids, [dup.id]);
        assert_eq!(got.moved_service_ids, [moved.id]);
        assert_eq!(got.moved_appointment_ids, [visit.id]);
        assert_eq!(got.shop.name, "Clovis Volkswagen");
        assert_eq!(got.shop.address.as_deref(), Some("Clovis Ave"));
        assert_eq!(got.shop.phone.as_deref(), Some("555-0100"));
        assert_eq!(
            got.shop.notes.as_deref(),
            Some("Ask for Sam\n\nLoaner cars")
        );
        assert_eq!(
            got.discarded,
            [
                DiscardedValue {
                    shop_id: dup.id,
                    field: "name",
                    value: "Volkswagen of Clovis".into()
                },
                DiscardedValue {
                    shop_id: dup.id,
                    field: "phone",
                    value: "555-0199".into()
                }
            ]
        );
        assert_eq!(get(&db, kept.id).await.unwrap(), got.shop);
        assert!(matches!(
            get(&db, dup.id).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
        let history = history(&db, kept.id, date("2026-11-13")).await.unwrap();
        assert_eq!(
            history.services.iter().map(|s| s.id).collect::<Vec<_>>(),
            [stays.id, moved.id]
        );
    }

    #[tokio::test]
    async fn merge_refuses_a_bad_request_and_writes_nothing() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let kept = create(&db, named("A", None)).await.unwrap();
        let dup = create(&db, named("B", None)).await.unwrap();
        service_at(&db, vid, dup.id, "2025-01-02", None).await;

        for ids in [vec![], vec![kept.id]] {
            assert!(matches!(
                merge(&db, kept.id, &ids, SuccessiveOwners::Refuse)
                    .await
                    .unwrap_err(),
                DomainError::BadRequest(_)
            ));
        }
        let err = merge(&db, kept.id, &[dup.id, 999], SuccessiveOwners::Refuse)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Shop 999 not found");
        assert_eq!(
            history(&db, dup.id, date("2026-11-13"))
                .await
                .unwrap()
                .services
                .len(),
            1
        );
        assert!(matches!(
            merge(&db, 999, &[dup.id], SuccessiveOwners::Refuse)
                .await
                .unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn a_merge_that_would_make_a_duplicate_is_refused() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        // Stored before the duplicate rule, as the upgrade can leave them.
        let bare = shop::ActiveModel {
            name: Set("America's Tire".into()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        shop::ActiveModel {
            name: Set("America's Tire".into()),
            address: Set(Some("433 E Shaw Ave".into())),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        let typo = create(&db, named("Americas Tire", Some("433 E Shaw Ave")))
            .await
            .unwrap();
        service_at(&db, vid, typo.id, "2025-01-02", None).await;

        let err = merge(&db, bare.id, &[typo.id], SuccessiveOwners::Refuse)
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::BadRequest(_)), "{err}");
        // A merge that leaves the kept shop with no address changes nothing a
        // duplicate is judged by, so it goes ahead.
        let no_address = create(&db, named("America Tire", None)).await.unwrap();
        merge(&db, bare.id, &[no_address.id], SuccessiveOwners::Refuse)
            .await
            .unwrap();
        assert_eq!(get(&db, bare.id).await.unwrap().address, None);
        assert_eq!(
            history(&db, typo.id, date("2026-11-13"))
                .await
                .unwrap()
                .services
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn delete_refuses_a_shop_the_records_name() {
        let db = test_db().await;
        let vid = VehicleFixture::new().insert_id(&db).await;
        let used = create(&db, named("Used", None)).await.unwrap();
        let unused = create(&db, named("Unused", None)).await.unwrap();
        appointment_at(&db, vid, used.id).await;

        let err = delete(&db, used.id).await.unwrap_err();
        assert!(
            matches!(err, DomainError::BadRequest(ref m) if m.contains("1 appointment")),
            "{err}"
        );
        delete(&db, unused.id).await.unwrap();
        assert!(matches!(
            delete(&db, unused.id).await.unwrap_err(),
            DomainError::NotFound(_)
        ));
    }

    // The shops named, in order, each created with no address.
    async fn shops_named(db: &DatabaseConnection, names: &[&str]) -> Vec<i32> {
        let mut ids = Vec::new();
        for name in names {
            ids.push(add_shop(db, name).await);
        }
        ids
    }

    async fn set_predecessor(db: &DatabaseConnection, id: i32, predecessor: Option<i32>) {
        update(
            db,
            id,
            UpdateShop {
                predecessor_shop_id: Some(predecessor),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }

    async fn predecessor_of(db: &DatabaseConnection, id: i32) -> Option<i32> {
        get(db, id).await.unwrap().predecessor_shop_id
    }

    // What a merge reports about predecessors; a merged shop's name is
    // reported too when it differs, which these tests do not look at.
    fn predecessor_discards(merged: &MergedShops) -> Vec<&DiscardedValue> {
        merged
            .discarded
            .iter()
            .filter(|d| d.field == "predecessor")
            .collect()
    }

    fn invalid_on_predecessor(err: &DomainError) -> bool {
        matches!(err, DomainError::Invalid { field, .. } if field == "predecessor_shop_id")
    }

    #[tokio::test]
    async fn create_stores_the_predecessor_and_refuses_a_missing_one() {
        let db = test_db().await;
        let old = shops_named(&db, &["Clovis Volkswagen"]).await[0];
        let new = create(
            &db,
            NewShop {
                predecessor_shop_id: Some(old),
                ..named("Volkswagen of Clovis", None)
            },
        )
        .await
        .unwrap();
        assert_eq!(new.predecessor_shop_id, Some(old));
        let err = create(
            &db,
            NewShop {
                predecessor_shop_id: Some(999),
                ..named("Elsewhere", None)
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DomainError::NotFound(ref m) if m == "Shop 999 not found"));
        assert_eq!(list(&db).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn update_sets_clears_and_leaves_the_predecessor() {
        let db = test_db().await;
        let ids = shops_named(&db, &["Old", "New"]).await;
        let (old, new) = (ids[0], ids[1]);
        set_predecessor(&db, new, Some(old)).await;
        assert_eq!(predecessor_of(&db, new).await, Some(old));
        // An update that does not mention the link leaves it.
        update(
            &db,
            new,
            UpdateShop {
                phone: Some(Some("555-0100".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(predecessor_of(&db, new).await, Some(old));
        set_predecessor(&db, new, None).await;
        assert_eq!(predecessor_of(&db, new).await, None);
        let err = update(
            &db,
            new,
            UpdateShop {
                predecessor_shop_id: Some(Some(999)),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DomainError::NotFound(ref m) if m == "Shop 999 not found"));
    }

    #[tokio::test]
    async fn a_shop_cannot_come_before_itself_through_any_chain() {
        let db = test_db().await;
        let ids = shops_named(&db, &["A", "B", "C"]).await;
        let (a, b, c) = (ids[0], ids[1], ids[2]);
        set_predecessor(&db, b, Some(a)).await;
        set_predecessor(&db, c, Some(b)).await;
        for (id, predecessor) in [(a, a), (a, b), (a, c)] {
            let err = update(
                &db,
                id,
                UpdateShop {
                    predecessor_shop_id: Some(Some(predecessor)),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
            assert!(invalid_on_predecessor(&err), "{err}");
        }
        assert_eq!(predecessor_of(&db, a).await, None);
        assert_eq!(predecessor_of(&db, c).await, Some(b));
    }

    #[tokio::test]
    async fn two_shops_may_name_the_same_predecessor() {
        let db = test_db().await;
        let ids = shops_named(&db, &["Whole", "Half One", "Half Two"]).await;
        set_predecessor(&db, ids[1], Some(ids[0])).await;
        set_predecessor(&db, ids[2], Some(ids[0])).await;
        let got = history(&db, ids[0], date("2026-12-11")).await.unwrap();
        assert_eq!(
            got.links
                .successors
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            [ids[1], ids[2]]
        );
    }

    #[tokio::test]
    async fn reads_carry_the_predecessor_and_the_successors_by_name() {
        let db = test_db().await;
        let ids = shops_named(&db, &["Old", "Middle", "New", "Alone"]).await;
        set_predecessor(&db, ids[1], Some(ids[0])).await;
        set_predecessor(&db, ids[2], Some(ids[1])).await;
        let listed = list(&db).await.unwrap();
        let by_name = |name: &str| listed.iter().find(|l| l.shop.name == name).unwrap();
        let shop_ref = |i: usize, name: &str| ShopRef {
            id: ids[i],
            name: name.into(),
        };
        assert_eq!(by_name("Old").links.predecessor, None);
        assert_eq!(by_name("Old").links.successors, [shop_ref(1, "Middle")]);
        assert_eq!(
            by_name("Middle").links.predecessor,
            Some(shop_ref(0, "Old"))
        );
        assert_eq!(by_name("Middle").links.successors, [shop_ref(2, "New")]);
        assert_eq!(
            by_name("New").links.predecessor,
            Some(shop_ref(1, "Middle"))
        );
        assert_eq!(by_name("Alone").links.predecessor, None);
        assert_empty(&by_name("Alone").links.successors);

        let got = history(&db, ids[1], date("2026-12-11")).await.unwrap();
        assert_eq!(got.links.predecessor, Some(shop_ref(0, "Old")));
        assert_eq!(got.links.successors, [shop_ref(2, "New")]);
        // A predecessor reads null when there is none, and the successors key
        // is left out when there are none.
        let alone =
            serde_json::to_value(history(&db, ids[3], date("2026-12-11")).await.unwrap()).unwrap();
        assert_eq!(alone["predecessor_shop_id"], serde_json::Value::Null);
        assert_eq!(alone["predecessor_shop_name"], serde_json::Value::Null);
        assert!(alone.get("successors").is_none());
        assert!(alone.get("predecessor").is_none());
        let json = serde_json::to_value(got).unwrap();
        assert_eq!(json["predecessor_shop_id"], ids[0]);
        assert_eq!(json["predecessor_shop_name"], "Old");
        assert_eq!(
            json["successors"],
            serde_json::json!([{"shop_id": ids[2], "shop_name": "New"}])
        );
    }

    // Three shops in a chain: the second came after the first, and the third
    // after the second.
    async fn chain(db: &DatabaseConnection) -> [i32; 3] {
        let ids = shops_named(db, &["A", "B", "C"]).await;
        set_predecessor(db, ids[1], Some(ids[0])).await;
        set_predecessor(db, ids[2], Some(ids[1])).await;
        [ids[0], ids[1], ids[2]]
    }

    fn refused_as_successive_owners(err: &DomainError, names: [&str; 2]) -> bool {
        matches!(err, DomainError::BadRequest(m)
            if m.contains("successive owners") && names.iter().all(|n| m.contains(n)))
    }

    fn discarded_names(merged: &MergedShops) -> Vec<&str> {
        predecessor_discards(merged)
            .into_iter()
            .map(|d| d.value.as_str())
            .collect()
    }

    #[tokio::test]
    async fn merging_shops_the_link_joins_is_refused_unless_insisted_on() {
        let db = test_db().await;
        let ids = shops_named(&db, &["Old", "New"]).await;
        let (old, new) = (ids[0], ids[1]);
        set_predecessor(&db, new, Some(old)).await;
        // Either shop may be the one kept, and the refusal writes nothing.
        for (keep, other) in [(new, old), (old, new)] {
            let err = merge(&db, keep, &[other], SuccessiveOwners::Refuse)
                .await
                .unwrap_err();
            assert!(refused_as_successive_owners(&err, ["Old", "New"]), "{err}");
        }
        assert_eq!(list(&db).await.unwrap().len(), 2);
        assert_eq!(predecessor_of(&db, new).await, Some(old));
    }

    #[tokio::test]
    async fn the_refusal_covers_shops_a_chain_joins_at_any_distance() {
        let db = test_db().await;
        let [a, b, c] = chain(&db).await;
        for (keep, other, names) in [(a, c, ["A", "C"]), (c, a, ["A", "C"])] {
            let err = merge(&db, keep, &[other], SuccessiveOwners::Refuse)
                .await
                .unwrap_err();
            assert!(refused_as_successive_owners(&err, names), "{err}");
        }
        assert_eq!(list(&db).await.unwrap().len(), 3);
        assert_eq!(predecessor_of(&db, b).await, Some(a));
        assert_eq!(predecessor_of(&db, c).await, Some(b));
    }

    #[tokio::test]
    async fn the_refusal_covers_two_merged_shops_the_link_joins() {
        let db = test_db().await;
        let ids = shops_named(&db, &["Dup", "Old", "New"]).await;
        let (dup, old, new) = (ids[0], ids[1], ids[2]);
        set_predecessor(&db, new, Some(old)).await;
        for merge_ids in [[old, new], [new, old]] {
            let err = merge(&db, dup, &merge_ids, SuccessiveOwners::Refuse)
                .await
                .unwrap_err();
            assert!(refused_as_successive_owners(&err, ["Old", "New"]), "{err}");
        }
        assert_eq!(list(&db).await.unwrap().len(), 3);
        // Insisting folds all three.
        merge(&db, dup, &[old, new], SuccessiveOwners::Merge)
            .await
            .unwrap();
        assert_eq!(list(&db).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_insisted_merge_of_a_chains_ends_gives_the_mirror_result_whichever_is_kept() {
        for keep_the_first in [true, false] {
            let db = test_db().await;
            let [a, b, c] = chain(&db).await;
            let (keep, other) = if keep_the_first { (a, c) } else { (c, a) };
            let got = merge(&db, keep, &[other], SuccessiveOwners::Merge)
                .await
                .unwrap();
            // The shop between names the kept shop, and the kept shop names
            // nothing: the link it dropped is reported.
            assert_eq!(predecessor_of(&db, b).await, Some(keep));
            assert_eq!(predecessor_of(&db, keep).await, None);
            assert_eq!(discarded_names(&got), ["B"]);
        }
    }

    #[tokio::test]
    async fn an_insisted_merge_of_a_whole_chain_leaves_the_kept_shop_with_none() {
        for keep_index in 0..3 {
            let db = test_db().await;
            let ids = chain(&db).await;
            let others: Vec<i32> = ids
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != keep_index)
                .map(|(_, id)| *id)
                .collect();
            let got = merge(&db, ids[keep_index], &others, SuccessiveOwners::Merge)
                .await
                .unwrap();
            assert_eq!(got.shop.predecessor_shop_id, None);
            assert_eq!(list(&db).await.unwrap().len(), 1);
            assert_empty(&predecessor_discards(&got));
        }
    }

    #[tokio::test]
    async fn an_insisted_merge_of_linked_shops_leaves_no_self_link() {
        for keep_the_newer in [true, false] {
            let db = test_db().await;
            let ids = shops_named(&db, &["Before", "Old", "New", "After"]).await;
            let (before, old, new, after) = (ids[0], ids[1], ids[2], ids[3]);
            set_predecessor(&db, old, Some(before)).await;
            set_predecessor(&db, new, Some(old)).await;
            set_predecessor(&db, after, Some(new)).await;
            let (keep, other) = if keep_the_newer {
                (new, old)
            } else {
                (old, new)
            };
            let got = merge(&db, keep, &[other], SuccessiveOwners::Merge)
                .await
                .unwrap();
            assert_eq!(got.shop.id, keep);
            // The shop after the pair names the kept shop, and the shop
            // before the pair is the kept shop's predecessor, whichever of
            // the two held it.
            assert_eq!(predecessor_of(&db, after).await, Some(keep));
            assert_eq!(predecessor_of(&db, keep).await, Some(before));
            assert_empty(&predecessor_discards(&got));
        }
    }

    #[tokio::test]
    async fn an_insisted_merge_of_two_linked_shops_alone_leaves_the_kept_one_with_none() {
        for keep_the_newer in [true, false] {
            let db = test_db().await;
            let ids = shops_named(&db, &["Old", "New"]).await;
            set_predecessor(&db, ids[1], Some(ids[0])).await;
            let (keep, other) = if keep_the_newer {
                (ids[1], ids[0])
            } else {
                (ids[0], ids[1])
            };
            let got = merge(&db, keep, &[other], SuccessiveOwners::Merge)
                .await
                .unwrap();
            assert_eq!(got.shop.predecessor_shop_id, None);
            assert_eq!(predecessor_of(&db, keep).await, None);
            assert_empty(&predecessor_discards(&got));
        }
    }

    #[tokio::test]
    async fn merging_unlinked_shops_moves_the_links_that_named_the_discarded_one() {
        let db = test_db().await;
        let ids = shops_named(&db, &["Kept", "Dup", "Later"]).await;
        let (kept, dup, later) = (ids[0], ids[1], ids[2]);
        set_predecessor(&db, later, Some(dup)).await;
        let got = merge(&db, kept, &[dup], SuccessiveOwners::Refuse)
            .await
            .unwrap();
        assert_eq!(predecessor_of(&db, later).await, Some(kept));
        assert_empty(&predecessor_discards(&got));
    }

    #[tokio::test]
    async fn merging_gives_a_kept_shop_with_no_predecessor_the_discarded_ones() {
        let db = test_db().await;
        let ids = shops_named(&db, &["Origin", "Kept", "Dup"]).await;
        let (origin, kept, dup) = (ids[0], ids[1], ids[2]);
        set_predecessor(&db, dup, Some(origin)).await;
        let got = merge(&db, kept, &[dup], SuccessiveOwners::Refuse)
            .await
            .unwrap();
        assert_eq!(got.shop.predecessor_shop_id, Some(origin));
        assert_eq!(predecessor_of(&db, kept).await, Some(origin));
        assert_empty(&predecessor_discards(&got));
    }

    #[tokio::test]
    async fn merging_reports_a_predecessor_the_kept_shop_did_not_take() {
        let db = test_db().await;
        let ids = shops_named(&db, &["Mine", "Theirs", "Kept", "Dup"]).await;
        let (mine, theirs, kept, dup) = (ids[0], ids[1], ids[2], ids[3]);
        set_predecessor(&db, kept, Some(mine)).await;
        set_predecessor(&db, dup, Some(theirs)).await;
        let got = merge(&db, kept, &[dup], SuccessiveOwners::Refuse)
            .await
            .unwrap();
        assert_eq!(predecessor_of(&db, kept).await, Some(mine));
        assert_eq!(
            predecessor_discards(&got),
            [&DiscardedValue {
                shop_id: dup,
                field: "predecessor",
                value: "Theirs".into()
            }]
        );
        // The same predecessor on both is nothing to report.
        let pair = shops_named(&db, &["K2", "D2"]).await;
        set_predecessor(&db, pair[0], Some(mine)).await;
        set_predecessor(&db, pair[1], Some(mine)).await;
        let got = merge(&db, pair[0], &[pair[1]], SuccessiveOwners::Refuse)
            .await
            .unwrap();
        assert_empty(&predecessor_discards(&got));
    }

    #[tokio::test]
    async fn the_kept_shop_takes_the_first_predecessor_in_merge_order() {
        let db = test_db().await;
        let ids = shops_named(&db, &["Y", "Z", "Kept", "First", "Second"]).await;
        let (y, z, kept, first, second) = (ids[0], ids[1], ids[2], ids[3], ids[4]);
        set_predecessor(&db, first, Some(y)).await;
        set_predecessor(&db, second, Some(z)).await;
        let got = merge(&db, kept, &[second, first], SuccessiveOwners::Refuse)
            .await
            .unwrap();
        assert_eq!(predecessor_of(&db, kept).await, Some(z));
        assert_eq!(discarded_names(&got), ["Y"]);
    }

    #[tokio::test]
    async fn an_insisted_merge_that_would_make_a_loop_drops_the_kept_shops_own_predecessor() {
        let db = test_db().await;
        // Dup came before Between, and Between came before Kept. Folding Dup
        // into Kept puts Between after Kept, so Kept cannot also follow it.
        let ids = shops_named(&db, &["Dup", "Between", "Kept"]).await;
        let (dup, between, kept) = (ids[0], ids[1], ids[2]);
        set_predecessor(&db, between, Some(dup)).await;
        set_predecessor(&db, kept, Some(between)).await;
        let err = merge(&db, kept, &[dup], SuccessiveOwners::Refuse)
            .await
            .unwrap_err();
        assert!(refused_as_successive_owners(&err, ["Dup", "Kept"]), "{err}");
        assert_eq!(list(&db).await.unwrap().len(), 3);

        let got = merge(&db, kept, &[dup], SuccessiveOwners::Merge)
            .await
            .unwrap();
        assert_eq!(predecessor_of(&db, kept).await, None);
        assert_eq!(predecessor_of(&db, between).await, Some(kept));
        assert_eq!(discarded_names(&got), ["Between"]);
    }

    #[tokio::test]
    async fn a_predecessor_that_would_make_a_loop_is_not_taken() {
        let db = test_db().await;
        // Dup's predecessor is Later, which Kept came before: taking it would
        // make Kept come before itself.
        let ids = shops_named(&db, &["Kept", "Later", "Dup"]).await;
        let (kept, later, dup) = (ids[0], ids[1], ids[2]);
        set_predecessor(&db, later, Some(kept)).await;
        set_predecessor(&db, dup, Some(later)).await;
        let got = merge(&db, kept, &[dup], SuccessiveOwners::Merge)
            .await
            .unwrap();
        assert_eq!(predecessor_of(&db, kept).await, None);
        assert_eq!(predecessor_of(&db, later).await, Some(kept));
        assert_eq!(
            predecessor_discards(&got),
            [&DiscardedValue {
                shop_id: dup,
                field: "predecessor",
                value: "Later".into()
            }]
        );
    }

    #[tokio::test]
    async fn a_shop_that_is_only_a_predecessor_can_be_deleted() {
        let db = test_db().await;
        let ids = shops_named(&db, &["Old", "New"]).await;
        set_predecessor(&db, ids[1], Some(ids[0])).await;
        delete(&db, ids[0]).await.unwrap();
        assert_eq!(predecessor_of(&db, ids[1]).await, None);
    }
}
