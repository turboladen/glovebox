//! Made-up data for a test environment, so the web page can be developed and
//! shown without the owner's real records.

use sea_orm::*;
use serde::Serialize;

use crate::{
    dates::EventDate,
    entities::{
        self,
        incident::IncidentCategory,
        job_need::Approach,
        need_option::Fitment,
        part::Supplier,
        service_record::{Payer, Performer},
        service_record_line_item::WorkKind,
        wear_reading::{
            Axle, LengthUnit, WearComponent,
            WearComponent::{BrakePads, BrakeRotors, TireTread},
        },
        work_item::JobStatus,
    },
    error::{DomainError, DomainResult},
    inputs::{
        appointment::{NewAppointment, StatusChange, UpdateAppointment},
        incident::{NewIncident, When},
        mileage::NewMileageEntry,
        need::{NewNeed, NewOption, OrderDetails, ReturnInput, UpdateOption},
        part::{
            Fitting, Install, InstallPatch, NewFitting, NewPart, NewPartContent, ReplacePatch,
            UpdatePart,
        },
        schedule::{NewScheduleItem, UpdateScheduleItem},
        service_record::{NewLineItem, NewServiceRecord},
        shop::{NewShop, ShopChoice},
        todo::NewTodo,
        vehicle::NewVehicle,
        warranty::NewWarranty,
        wear::NewWearReading,
        work_item::{NewWorkItem, UpdateWorkItem},
    },
    services::{
        appointment, incident, mileage, model_template, need, nhtsa::RecallInfo, part, research,
        schedule, service_record, shop, todo, vehicle, warranty, wear, work_item,
    },
    units::Measure,
};

/// The word every purpose, title, name, description and note of the second
/// demo car's records carries, always in lower case. Its one record with no
/// text is the odometer reading its service logs. No record of the first
/// car carries the word in any case, and neither vehicle's own fields do, so
/// a page that prints it shows a record of the second car.
pub const SECOND_CAR_WORD: &str = "wagon";

/// How many rows of each kind [`demo`] created, counted across both vehicles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeedSummary {
    pub vehicles: u64,
    pub appointments: u64,
    pub jobs: u64,
    pub needs: u64,
    pub options: u64,
    pub parts: u64,
    pub todos: u64,
    pub services: u64,
    /// Counts every odometer reading, the ones the services logged included.
    pub readings: u64,
    /// Counts the incidents that are not notes.
    pub incidents: u64,
    pub notes: u64,
    pub recalls: u64,
}

/// Fills an empty non-live database with made-up data for two vehicles.
///
/// `Demo GTI` is created first and holds a need in every stage. `Demo
/// Alltrack` uses the same shop, and the text of its records carries
/// [`SECOND_CAR_WORD`].
///
/// Every date is counted from `today`, so two runs given the same day write
/// the same records. Everything is written in one transaction through the
/// same services the tools use, which refuse a day after the machine's day,
/// so a failure leaves the database empty. The caller is responsible for
/// never pointing this at the live database.
///
/// # Errors
///
/// `BadRequest` when any vehicle exists. `Invalid` when a day the demo writes,
/// counted from `today`, falls after the machine's day.
pub async fn demo<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    today: chrono::NaiveDate,
) -> DomainResult<SeedSummary> {
    let txn = crate::services::begin_write(db).await?;
    if entities::vehicle::Entity::find().count(&txn).await? > 0 {
        return Err(DomainError::BadRequest(
            "this database already has a vehicle; seed an empty environment".into(),
        ));
    }
    build(&txn, today).await?;
    let notes = entities::incident::Entity::find()
        .filter(entities::incident::Column::Category.eq(IncidentCategory::Note))
        .count(&txn)
        .await?;
    let summary = SeedSummary {
        vehicles: entities::vehicle::Entity::find().count(&txn).await?,
        appointments: entities::appointment::Entity::find().count(&txn).await?,
        jobs: entities::work_item::Entity::find().count(&txn).await?,
        needs: entities::job_need::Entity::find().count(&txn).await?,
        options: entities::need_option::Entity::find().count(&txn).await?,
        parts: entities::part::Entity::find().count(&txn).await?,
        todos: entities::todo::Entity::find().count(&txn).await?,
        services: entities::service_record::Entity::find().count(&txn).await?,
        readings: entities::mileage_log::Entity::find().count(&txn).await?,
        incidents: entities::incident::Entity::find().count(&txn).await? - notes,
        notes,
        recalls: entities::research_finding::Entity::find()
            .filter(
                entities::research_finding::Column::Category
                    .eq(entities::research_finding::FindingCategory::Recall),
            )
            .count(&txn)
            .await?,
    };
    txn.commit().await?;
    Ok(summary)
}

// One researched candidate with the fields the sentences are built from.
fn option(description: &str, manufacturer: &str, part_number: &str, price_cents: i32) -> NewOption {
    NewOption {
        description: description.into(),
        manufacturer: Some(manufacturer.into()),
        part_number: Some(part_number.into()),
        seller: Some("FCP Euro".into()),
        price_cents: Some(price_cents),
        fitment: Some(Fitment::Confirmed),
        ..Default::default()
    }
}

async fn job(
    db: &(impl ConnectionTrait + TransactionTrait),
    vehicle_id: i32,
    input: NewWorkItem,
) -> DomainResult<i32> {
    Ok(work_item::create(db, vehicle_id, input).await?.id)
}

async fn self_need(
    db: &(impl ConnectionTrait + TransactionTrait),
    vehicle_id: i32,
    job_id: i32,
    name: &str,
) -> DomainResult<i32> {
    let created = need::add(
        db,
        vehicle_id,
        job_id,
        NewNeed {
            name: name.into(),
            supplied_by: Some(Supplier::Owner),
            approach: Some(Approach::Replacement),
            ..Default::default()
        },
    )
    .await?;
    Ok(created.id)
}

// Adds `candidate` to the need and chooses it on `on`.
async fn choose(
    db: &(impl ConnectionTrait + TransactionTrait),
    vehicle_id: i32,
    need_id: i32,
    candidate: NewOption,
    reason: &str,
    on: chrono::NaiveDate,
) -> DomainResult<i32> {
    let added = need::add_option(db, vehicle_id, need_id, candidate).await?;
    need::decide_on(
        db,
        vehicle_id,
        need_id,
        Some(added.id),
        Some(reason.into()),
        on,
    )
    .await?;
    Ok(added.id)
}

// The days of one purchase, in the order they must fall.
#[derive(Clone, Copy)]
struct Bought {
    decided: chrono::NaiveDate,
    ordered: chrono::NaiveDate,
    received: chrono::NaiveDate,
}

// Chooses `candidate`, orders it from FCP Euro and records its arrival, each
// on its day of `days`. The result is the id of the part the order created.
async fn order_and_receive(
    db: &(impl ConnectionTrait + TransactionTrait),
    vehicle_id: i32,
    need_id: i32,
    candidate: NewOption,
    order_ref: &str,
    contents: Vec<NewPartContent>,
    days: Bought,
) -> DomainResult<i32> {
    choose(
        db,
        vehicle_id,
        need_id,
        candidate,
        "Matches the original part.",
        days.decided,
    )
    .await?;
    order(db, vehicle_id, need_id, order_ref, contents, days.ordered).await?;
    let received = need::mark_received(
        db,
        vehicle_id,
        need_id,
        Some(part::Arrival::On(days.received)),
    )
    .await?;
    Ok(received.part.part.id)
}

async fn order(
    db: &(impl ConnectionTrait + TransactionTrait),
    vehicle_id: i32,
    need_id: i32,
    order_ref: &str,
    contents: Vec<NewPartContent>,
    on: chrono::NaiveDate,
) -> DomainResult<()> {
    let details = OrderDetails {
        order_ref: Some(order_ref.into()),
        purchase_date: Some(on),
        contents,
        ..Default::default()
    };
    need::mark_ordered(db, vehicle_id, need_id, details).await?;
    Ok(())
}

// One demo car, its open appointment and the day every date counts from.
struct Visit {
    vehicle: i32,
    appointment: i32,
    today: chrono::NaiveDate,
}

impl Visit {
    // The day `days` before the demo's day.
    fn days_ago(&self, days: i64) -> chrono::NaiveDate {
        self.today - chrono::Duration::days(days)
    }
}

// The second car comes last, so the first car's records hold the lowest ids.
async fn build(
    db: &(impl ConnectionTrait + TransactionTrait),
    today: chrono::NaiveDate,
) -> DomainResult<()> {
    let shop = first_car(db, today).await?;
    second_car(db, today, shop).await
}

// The first car gets a year of odometer readings, one open appointment with
// four jobs, a past appointment closed by hand and a cancelled one, two
// unscheduled jobs, needs in all six stages, a replaced part, two services,
// incidents that are open and resolved, a note, an open recall and a year of
// brake and tire wear readings. Returns the id of the demo shop.
async fn first_car(
    db: &(impl ConnectionTrait + TransactionTrait),
    today: chrono::NaiveDate,
) -> DomainResult<i32> {
    let template = template(db, "Golf GTI").await?;
    // Bought just under two years back, so the 24-month items are due soon,
    // the 12-month items are overdue and the rest are not due. The odometer
    // on the demo's day is about 60,050 miles: the last reading is
    // 59,900 miles twelve days back, at 13 or so miles a day.
    let car = vehicle::create(
        db,
        NewVehicle {
            name: "Demo GTI".into(),
            model_template_id: Some(template),
            color: Some("Demo gray".into()),
            purchase_date: Some(today - chrono::Duration::days(710)),
            purchase_mileage: Some(52_000),
            notes: Some("Made-up vehicle for trying out the checklist.".into()),
            ..Default::default()
        },
    )
    .await?;
    let v = car.id;
    let shop = demo_shop(db).await?;
    let visit = appointment::create(
        db,
        v,
        NewAppointment {
            purpose: "60k service + loose ends".into(),
            shop: Some(ShopChoice::Id(shop)),
            planned_date: Some(today + chrono::Duration::days(14)),
            ..Default::default()
        },
    )
    .await?;
    let at = Visit {
        vehicle: v,
        appointment: visit.id,
        today,
    };
    price_schedule(db, v).await?;
    shorten_wiper_interval(db, &at).await?;
    registration(db, &at).await?;
    warranties(db, &at).await?;
    readings(db, &at, &GTI_READINGS).await?;
    gauged_by_hand(db, &at).await?;
    shop_service(db, &at, shop).await?;
    brakes(db, &at).await?;
    oil_change(db, &at).await?;
    small_jobs(db, &at).await?;
    incidents(db, &at).await?;
    recall(db, v).await?;
    todos(db, &at).await?;
    battery_visit(db, &at, shop).await?;
    tint_visit(db, &at, shop).await?;
    unscheduled(db, v).await?;
    Ok(shop)
}

// The id of the seeded model template for `model`.
async fn template(db: &impl ConnectionTrait, model: &str) -> DomainResult<i32> {
    model_template::list(db)
        .await?
        .into_iter()
        .find(|t| t.model.as_deref() == Some(model))
        .map(|t| t.id)
        .ok_or_else(|| DomainError::Internal(format!("the {model} template is not seeded")))
}

// The shop directory is not per vehicle, so an earlier demo car may have left
// its shop behind.
async fn demo_shop(db: &(impl ConnectionTrait + TransactionTrait)) -> DomainResult<i32> {
    let existing = shop::list(db)
        .await?
        .into_iter()
        .find(|s| s.shop.name == "Demo Auto Works");
    if let Some(listed) = existing {
        return Ok(listed.shop.id);
    }
    let created = shop::create(
        db,
        NewShop {
            name: "Demo Auto Works".into(),
            address: Some("1 Example Way".into()),
            ..Default::default()
        },
    )
    .await?;
    Ok(created.id)
}

// The template's items carry no cost, so the car gets its own priced copy of
// three of them and the forecast has both priced and unpriced maintenance.
async fn price_schedule(
    db: &(impl ConnectionTrait + TransactionTrait),
    v: i32,
) -> DomainResult<()> {
    for (name, cents) in [
        ("Oil & Filter Change", 9_500),
        ("Tire Rotation", 4_000),
        ("Brake Fluid Flush", 14_000),
    ] {
        schedule::create_for_vehicle(
            db,
            v,
            NewScheduleItem {
                name: name.into(),
                est_cost_cents: Some(cents),
                ..Default::default()
            },
        )
        .await?;
    }
    Ok(())
}

// The owner halves the wiper blades' interval, so the History page lists one
// schedule change. The blades are overdue at either interval.
async fn shorten_wiper_interval(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
) -> DomainResult<()> {
    let wipers = schedule_item(db, at.vehicle, "Wiper Blades").await?;
    schedule::update_for_vehicle_on(
        db,
        at.vehicle,
        wipers,
        UpdateScheduleItem {
            interval_months: Some(Some(6)),
            reason: Some("The blades streak by spring".into()),
            ..Default::default()
        },
        at.today - chrono::Duration::days(60),
    )
    .await?;
    Ok(())
}

// A yearly registration renewal whose next date the owner stated from the
// card, so the forecast holds a renewal and `list_schedule` a stated date.
async fn registration(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
) -> DomainResult<()> {
    schedule::create_for_vehicle_on(
        db,
        at.vehicle,
        NewScheduleItem {
            name: "Registration renewal".into(),
            interval_months: Some(12),
            est_cost_cents: Some(18_500),
            next_due_on: Some(at.today + chrono::Duration::days(120)),
            is_renewal: true,
            ..Default::default()
        },
        at.today,
    )
    .await?;
    Ok(())
}

// The car's own warranty, ended at its mileage bound although its date is
// ahead, and a component's extended coverage about 950 miles short of its
// mileage bound on the demo's day.
async fn warranties(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
) -> DomainResult<()> {
    let car = NewWarranty {
        covers: "Vehicle".into(),
        granted_by: Some("Volkswagen".into()),
        starts_on: Some(at.days_ago(1_100)),
        expires_on: Some(at.today + chrono::Duration::days(360)),
        expires_miles: Some(50_000),
        conditions: Some(
            "Four years or 50,000 miles from the in-service date, whichever comes first.".into(),
        ),
        ..Default::default()
    };
    warranty::create(db, at.vehicle, car).await?;
    let pump = NewWarranty {
        covers: "Water pump".into(),
        granted_by: Some("Volkswagen".into()),
        starts_on: Some(at.days_ago(1_100)),
        expires_on: Some(at.today + chrono::Duration::days(1_455)),
        expires_miles: Some(61_000),
        conditions: Some(
            "Coverage extension: seven years or 61,000 miles from the in-service date. Repair at \
             a dealer."
                .into(),
        ),
        notes: Some("Letter received with the demo records.".into()),
    };
    warranty::create(db, at.vehicle, pump).await?;
    Ok(())
}

// The id of the schedule item the car tracks under `name`.
async fn schedule_item(db: &impl ConnectionTrait, v: i32, name: &str) -> DomainResult<i32> {
    schedule::resolve(db, v)
        .await?
        .into_iter()
        .find(|r| r.effective_item.name == name)
        .map(|r| r.effective_item.id)
        .ok_or_else(|| DomainError::Internal(format!("the demo car has no {name} item")))
}

// One reading the owner logged by hand: how many days back, the miles and
// the notes.
type Logged = (i64, i32, Option<&'static str>);

// The first car's two services log a reading each, and with these four they
// give the daily rate behind the page's mileage estimate.
const GTI_READINGS: [Logged; 4] = [
    (330, 55_600, None),
    (240, 56_500, Some("Before the road trip")),
    (90, 58_300, None),
    (35, 59_500, None),
];

// Logs each reading of `logged` by hand on the visit's car.
async fn readings(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
    logged: &[Logged],
) -> DomainResult<()> {
    for &(age, miles, notes) in logged {
        mileage::create(
            db,
            at.vehicle,
            NewMileageEntry {
                mileage: miles,
                recorded_at: Some(at.days_ago(age).into()),
                source: None,
                notes: notes.map(Into::into),
            },
        )
        .await?;
    }
    Ok(())
}

const MM: LengthUnit = LengthUnit::Millimeter;
const IN32: LengthUnit = LengthUnit::ThirtySecondInch;

// A reading with no day or odometer of its own: a service gives it the
// service's, and `gauged_by_hand` sets them.
fn gauge(component: WearComponent, axle: Axle, value: f64, unit: LengthUnit) -> NewWearReading {
    NewWearReading {
        component,
        axle,
        reading: Measure::new(value, unit),
        limit: None,
        measured_on: None,
        odometer: None,
        service_id: None,
        notes: None,
    }
}

fn with_limit(reading: NewWearReading, value: f64, unit: LengthUnit) -> NewWearReading {
    NewWearReading {
        limit: Some(Measure::new(value, unit)),
        ..reading
    }
}

// The owner gauged the pads and the tread on the day of the first logged
// reading. With the two services' readings, the front pads are projected to
// reach the shop's 3 mm within the warning, the rear pads and the tires are
// not due, and the front rotors, one reading with no stated limit, show the
// note that says why they are not projected.
async fn gauged_by_hand(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
) -> DomainResult<()> {
    for reading in [
        gauge(BrakePads, Axle::Front, 9.0, MM),
        gauge(BrakePads, Axle::Rear, 7.5, MM),
        gauge(TireTread, Axle::Front, 8.0, IN32),
        gauge(TireTread, Axle::Rear, 9.0, IN32),
    ] {
        let by_hand = NewWearReading {
            measured_on: Some(at.days_ago(330)),
            odometer: Some(55_600),
            ..reading
        };
        wear::create(db, at.vehicle, by_hand).await?;
    }
    Ok(())
}

// One invoice line with its price and, when the owner did not pay, its payer.
fn line(
    description: &str,
    work_kind: WorkKind,
    cost_cents: i32,
    paid_by: Option<Payer>,
) -> NewLineItem {
    NewLineItem {
        description: description.into(),
        work_kind,
        paid_by,
        quantity: None,
        unit_cost_cents: None,
        cost_cents: Some(cost_cents),
    }
}

// An invoice from the demo shop with lines of three kinds, one of them paid
// by the manufacturer, which resolves an incident reported before it. The
// shop measured the brakes and the tires.
async fn shop_service(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
    shop: i32,
) -> DomainResult<()> {
    let v = at.vehicle;
    let smell = incident::create(
        db,
        v,
        NewIncident {
            category: IncidentCategory::Leak,
            title: "Coolant smell after a long drive".into(),
            description: Some("Sweet smell from the engine bay, no puddle under the car.".into()),
            occurred_at: at.days_ago(175).into(),
            ..Default::default()
        },
    )
    .await?;
    service_record::create(
        db,
        v,
        NewServiceRecord {
            service_date: at.days_ago(160),
            performed_by: Some(Performer::Shop),
            shop: Some(ShopChoice::Id(shop)),
            mileage: Some(57_400),
            description: Some("Coolant leak repair and state inspection".into()),
            invoice_ref: Some("DAW-2291".into()),
            total_cost_cents: Some(45_500),
            line_items: Some(vec![
                line(
                    "Replace the coolant hose clamp",
                    WorkKind::Repair,
                    18_000,
                    None,
                ),
                line("State inspection", WorkKind::Inspection, 3_500, None),
                line(
                    "Rear wiper motor, replaced under warranty",
                    WorkKind::Repair,
                    24_000,
                    Some(Payer::Manufacturer),
                ),
            ]),
            resolved_incident_ids: Some(vec![smell.incident.id]),
            wear_readings: Some(vec![
                with_limit(gauge(BrakePads, Axle::Front, 6.5, MM), 3.0, MM),
                with_limit(gauge(BrakePads, Axle::Rear, 7.0, MM), 3.0, MM),
                gauge(BrakeRotors, Axle::Front, 24.6, MM),
                gauge(TireTread, Axle::Front, 7.0, IN32),
                gauge(TireTread, Axle::Rear, 8.0, IN32),
            ]),
            ..Default::default()
        },
    )
    .await?;
    Ok(())
}

// Four open incidents and a note. The clunk has a job on the appointment, so
// the work sheet prints it as the reported symptom, and the rock chip has no
// job, so the Open work page lists it. The seat squeak is dated only to a
// month and the whistle has no date, so the page prints both kinds of date.
// They come last, so the other incidents keep their ids.
async fn incidents(db: &(impl ConnectionTrait + TransactionTrait), at: &Visit) -> DomainResult<()> {
    let v = at.vehicle;
    let clunk = incident::create(
        db,
        v,
        NewIncident {
            category: IncidentCategory::Noise,
            title: "Clunk over bumps, front left".into(),
            description: Some(
                "Loudest over speed bumps taken slowly with the wheel turned.".into(),
            ),
            occurred_at: at.days_ago(9).into(),
            ..Default::default()
        },
    )
    .await?;
    job(
        db,
        v,
        NewWorkItem {
            title: "Find the front-end clunk".into(),
            incident_ids: vec![clunk.incident.id],
            est_cost_cents: Some(15_000),
            appointment_id: Some(at.appointment),
            ..Default::default()
        },
    )
    .await?;
    for (category, title, age) in [
        (IncidentCategory::Damage, "Rock chip in the windshield", 40),
        (
            IncidentCategory::Note,
            "Winter wheels are in the garage loft",
            60,
        ),
    ] {
        incident::create(
            db,
            v,
            NewIncident {
                category,
                title: title.into(),
                occurred_at: at.days_ago(age).into(),
                ..Default::default()
            },
        )
        .await?;
    }
    for (title, occurred_at) in [
        (
            "Driver's seat squeaks on cold mornings",
            When::At(EventDate::month_of(at.days_ago(120))),
        ),
        ("Faint whistle at highway speed", When::Unknown),
    ] {
        incident::create(
            db,
            v,
            NewIncident {
                category: IncidentCategory::Noise,
                title: title.into(),
                occurred_at,
                ..Default::default()
            },
        )
        .await?;
    }
    Ok(())
}

// A recall stored the way a recall check stores what NHTSA lists. NHTSA lists
// a Golf GTI's recalls under the Golf line, so the recall records that line.
// The campaign number is made up.
async fn recall(db: &(impl ConnectionTrait + TransactionTrait), v: i32) -> DomainResult<()> {
    let found = RecallInfo {
        campaign_number: "00V000000".into(),
        manufacturer: Some("Demo Motors".into()),
        title: "Fuel System, Gasoline: Delivery: Fuel Pump".into(),
        summary: Some("The fuel pump control module may fail (made-up recall).".into()),
        consequence: Some("The engine may stall.".into()),
        remedy: Some("The dealer replaces the module at no charge.".into()),
        report_date: None,
        component: Some("FUEL SYSTEM, GASOLINE:DELIVERY:FUEL PUMP".into()),
        action_number: None,
    };
    research::record_recalls_under(db, v, &[found], Some("Golf")).await?;
    Ok(())
}

// A pair, with three candidates: one chosen, one that does not fit and one
// rejected.
async fn rear_rotors(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
    brakes: i32,
) -> DomainResult<()> {
    let v = at.vehicle;
    let rear_rotors = need::add(
        db,
        v,
        brakes,
        NewNeed {
            name: "Rear rotors".into(),
            quantity: Some(2),
            supplied_by: Some(Supplier::Owner),
            approach: Some(Approach::Replacement),
        },
    )
    .await?
    .id;
    let chosen = need::add_option(
        db,
        v,
        rear_rotors,
        option(
            "Rear rotor, 310 x 22 mm",
            "Volkswagen",
            "5Q0615601E",
            13_800,
        ),
    )
    .await?;
    need::add_option(
        db,
        v,
        rear_rotors,
        NewOption {
            fitment: Some(Fitment::DoesNotFit),
            fitment_note: Some("272 x 10 mm, for cars without the Performance Pack".into()),
            ..option(
                "Rear rotor, 272 x 10 mm",
                "Zimmermann",
                "600.3241.20",
                11_200,
            )
        },
    )
    .await?;
    let cheap = need::add_option(
        db,
        v,
        rear_rotors,
        option("Uncoated rear rotor, 310 x 22 mm", "Pagid", "55155", 7_900),
    )
    .await?;
    need::update_option(
        db,
        v,
        cheap.id,
        UpdateOption {
            rejected_reason: Some(Some("Uncoated hats rust within a season.".into())),
            ..Default::default()
        },
    )
    .await?;
    need::decide_on(
        db,
        v,
        rear_rotors,
        Some(chosen.id),
        Some("Coated hats resist rust.".into()),
        at.days_ago(2),
    )
    .await?;
    Ok(())
}

async fn brakes(db: &(impl ConnectionTrait + TransactionTrait), at: &Visit) -> DomainResult<()> {
    let (v, a) = (at.vehicle, Some(at.appointment));

    let brakes = job(
        db,
        v,
        NewWorkItem {
            title: "Brakes".into(),
            notes: Some("Check the pad wear sensors while the wheels are off.".into()),
            est_cost_cents: Some(65_000),
            appointment_id: a,
            ..Default::default()
        },
    )
    .await?;
    rear_rotors(db, at, brakes).await?;

    let rear_pads = need::add(
        db,
        v,
        brakes,
        NewNeed {
            name: "Rear pads".into(),
            ..Default::default()
        },
    )
    .await?
    .id;
    need::add_option(
        db,
        v,
        rear_pads,
        NewOption {
            fitment: Some(Fitment::Unconfirmed),
            ..option("Ceramic rear pads", "Akebono", "ACT1760", 5_400)
        },
    )
    .await?;

    let front_pads = self_need(db, v, brakes, "Front pads").await?;
    choose(
        db,
        v,
        front_pads,
        option("Ceramic front pads", "Akebono", "ACT1633", 7_499),
        "Quiet and low dust.",
        at.days_ago(3),
    )
    .await?;

    let front_rotors = self_need(db, v, brakes, "Front rotors").await?;
    // The kit's number is the seller's, so the order lists what is in the box
    // with the numbers printed on each item, and the work sheet prints them.
    let rotor_kit = order_and_receive(
        db,
        v,
        front_rotors,
        option(
            "Front rotor kit, 312 mm, with hardware",
            "FCP Euro",
            "KIT-10458",
            16_200,
        ),
        "FCP-10458",
        rotor_kit_contents(),
        Bought {
            decided: at.days_ago(6),
            ordered: at.days_ago(5),
            received: at.days_ago(2),
        },
    )
    .await?;
    part::update(
        db,
        v,
        rotor_kit,
        UpdatePart {
            notes: Some(Some("Torque the retaining screws to 4 Nm.".into())),
            ..Default::default()
        },
    )
    .await?;

    need::add(
        db,
        v,
        brakes,
        NewNeed {
            name: "Brake fluid".into(),
            supplied_by: Some(Supplier::Shop),
            ..Default::default()
        },
    )
    .await?;

    Ok(())
}

// What is in the box of the front rotor kit.
fn rotor_kit_contents() -> Vec<NewPartContent> {
    vec![
        NewPartContent {
            name: "Front rotor".into(),
            manufacturer: Some("Zimmermann".into()),
            part_number: Some("100.3367.20".into()),
            quantity: Some(2),
        },
        NewPartContent {
            name: "Rotor retaining screw".into(),
            manufacturer: Some("Volkswagen".into()),
            part_number: Some("N 911 568 01".into()),
            quantity: Some(2),
        },
    ]
}

async fn oil_change(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
) -> DomainResult<()> {
    let (v, a) = (at.vehicle, Some(at.appointment));
    // The job names the schedule item, so the service that completes it is
    // the item's last service and the item is not due.
    let oil = job(
        db,
        v,
        NewWorkItem {
            title: "Oil change".into(),
            schedule_item_id: Some(schedule_item(db, v, "Oil & Filter Change").await?),
            appointment_id: a,
            ..Default::default()
        },
    )
    .await?;
    let filter = self_need(db, v, oil, "Oil filter").await?;
    order_and_receive(
        db,
        v,
        filter,
        option("Oil filter cartridge", "Mann", "HU 7008 z", 1_299),
        "FCP-10459",
        Vec::new(),
        // The filter arrived before the service that fitted it.
        Bought {
            decided: at.days_ago(22),
            ordered: at.days_ago(20),
            received: at.days_ago(15),
        },
    )
    .await?;
    let filter_part = need::require(db, v, filter).await?.part_id;
    service_record::create(
        db,
        v,
        NewServiceRecord {
            service_date: at.days_ago(12),
            performed_by: Some(Performer::Owner),
            mileage: Some(59_900),
            description: Some("Oil and filter change".into()),
            part_ids: filter_part.map(|id| vec![id]),
            work_item_ids: Some(vec![oil]),
            wear_readings: Some(vec![
                gauge(BrakePads, Axle::Front, 4.0, MM),
                gauge(BrakePads, Axle::Rear, 6.5, MM),
            ]),
            ..Default::default()
        },
    )
    .await?;

    Ok(())
}

async fn small_jobs(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
) -> DomainResult<()> {
    let (v, a) = (at.vehicle, Some(at.appointment));
    // The cabin filter is due and its job is on the appointment, so the Open
    // work page counts the item as booked. The job has no estimate.
    let small = job(
        db,
        v,
        NewWorkItem {
            title: "Cabin filter and wipers".into(),
            schedule_item_id: Some(schedule_item(db, v, "Cabin Air Filter").await?),
            appointment_id: a,
            ..Default::default()
        },
    )
    .await?;
    let cabin = self_need(db, v, small, "Cabin air filter").await?;
    choose(
        db,
        v,
        cabin,
        option("Pollen cabin air filter", "Mann", "CUK 26 009", 2_150),
        "Matches the original part.",
        at.days_ago(4),
    )
    .await?;
    order(db, v, cabin, "FCP-10460", Vec::new(), at.days_ago(3)).await?;
    let wipers = self_need(db, v, small, "Wiper blades").await?;
    choose(
        db,
        v,
        wipers,
        NewOption {
            seller: Some("Amazon".into()),
            ..option(
                "Wiper blade set, 24 in. and 19 in.",
                "Bosch",
                "3397118938",
                3_299,
            )
        },
        "Best reviews for this car.",
        at.days_ago(8),
    )
    .await?;
    order(db, v, wipers, "AMZ-77120", Vec::new(), at.days_ago(7)).await?;
    need::return_part_on(
        db,
        v,
        wipers,
        ReturnInput {
            reason: "The driver-side blade is 2 in. too long.".into(),
            option_was_wrong: true,
        },
        at.days_ago(1),
    )
    .await?;

    Ok(())
}

async fn todos(db: &(impl ConnectionTrait + TransactionTrait), at: &Visit) -> DomainResult<()> {
    let (v, a) = (at.vehicle, Some(at.appointment));
    for (title, appointment_id, done) in [
        ("Ask the shop to save the old rotors", a, false),
        ("Bring the locking wheel nut key", a, true),
        ("Renew the registration", None, false),
    ] {
        let created = todo::add(
            db,
            v,
            NewTodo {
                title: title.into(),
                appointment_id,
                ..Default::default()
            },
        )
        .await?;
        if done {
            todo::complete(db, v, created.id, Some(at.days_ago(1))).await?;
        }
    }

    Ok(())
}

// Records a past appointment that was closed by hand. The owner bought a
// battery for its job and fitted it, so the battery the car came with reads
// replaced.
async fn battery_visit(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
    shop: i32,
) -> DomainResult<()> {
    let v = at.vehicle;
    let visit = appointment::create(
        db,
        v,
        NewAppointment {
            purpose: "Battery replacement".into(),
            shop: Some(ShopChoice::Id(shop)),
            planned_date: Some(at.days_ago(100)),
            ..Default::default()
        },
    )
    .await?;
    let swap = job(
        db,
        v,
        NewWorkItem {
            title: "Replace the battery".into(),
            appointment_id: Some(visit.id),
            ..Default::default()
        },
    )
    .await?;
    let battery = self_need(db, v, swap, "Battery").await?;
    let fitted = order_and_receive(
        db,
        v,
        battery,
        option("AGM battery, 68 Ah", "Varta", "570 901 076", 21_999),
        "FCP-10233",
        Vec::new(),
        Bought {
            decided: at.days_ago(110),
            ordered: at.days_ago(108),
            received: at.days_ago(104),
        },
    )
    .await?;
    let on_car = InstallPatch {
        service_id: None,
        date: Some(Some(at.days_ago(100))),
        odometer: Some(Some(57_900)),
        ..InstallPatch::default()
    };
    part::update(
        db,
        v,
        fitted,
        UpdatePart {
            fitting: Fitting::Installed(on_car, ReplacePatch::default()),
            warranty_expires_on: Some(Some(at.days_ago(108) + chrono::Duration::days(3 * 365))),
            ..Default::default()
        },
    )
    .await?;
    original_battery(db, at).await?;
    work_item::update(
        db,
        v,
        swap,
        UpdateWorkItem {
            status: Some(JobStatus::Done),
            ..Default::default()
        },
    )
    .await?;
    appointment::update_with_status(
        db,
        v,
        visit.id,
        UpdateAppointment::default(),
        Some(StatusChange::Close),
        at.days_ago(99),
    )
    .await?;
    Ok(())
}

// Records the battery the car came with, which stayed on the car from the day
// it was bought until the battery visit.
async fn original_battery(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
) -> DomainResult<()> {
    let v = at.vehicle;
    let bought = at.days_ago(710);
    let original = part::create(
        db,
        v,
        NewPart {
            name: "Battery the car came with".into(),
            manufacturer: Some("Varta".into()),
            part_number: Some("5K0 915 105".into()),
            purchase_date: Some(bought),
            fitting: NewFitting::Replaced(Install {
                service_id: None,
                date: Some(bought),
                odometer: Some(52_000),
                ..Install::default()
            }),
            ..Default::default()
        },
    )
    .await?;
    part::update(
        db,
        v,
        original.id,
        UpdatePart {
            received: Some(Some(part::Arrival::On(bought))),
            fitting: Fitting::Keep(
                InstallPatch::default(),
                ReplacePatch {
                    date: Some(Some(at.days_ago(100))),
                    odometer: Some(Some(57_900)),
                },
            ),
            ..Default::default()
        },
    )
    .await?;
    Ok(())
}

// Records an appointment that was cancelled. The owner dropped its one job
// first, so the job stays on it.
async fn tint_visit(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
    shop: i32,
) -> DomainResult<()> {
    let v = at.vehicle;
    let visit = appointment::create(
        db,
        v,
        NewAppointment {
            purpose: "Window tint".into(),
            shop: Some(ShopChoice::Id(shop)),
            planned_date: Some(at.days_ago(40)),
            ..Default::default()
        },
    )
    .await?;
    let tint = job(
        db,
        v,
        NewWorkItem {
            title: "Tint the side windows".into(),
            appointment_id: Some(visit.id),
            est_cost_cents: Some(30_000),
            ..Default::default()
        },
    )
    .await?;
    work_item::update(
        db,
        v,
        tint,
        UpdateWorkItem {
            status: Some(JobStatus::Dropped),
            ..Default::default()
        },
    )
    .await?;
    appointment::update_with_status(
        db,
        v,
        visit.id,
        UpdateAppointment::default(),
        Some(StatusChange::Cancel),
        at.days_ago(45),
    )
    .await?;
    Ok(())
}

async fn unscheduled(db: &(impl ConnectionTrait + TransactionTrait), v: i32) -> DomainResult<()> {
    job(
        db,
        v,
        NewWorkItem {
            title: "Air filter".into(),
            schedule_item_id: Some(schedule_item(db, v, "Air Filter").await?),
            est_cost_cents: Some(6_000),
            ..Default::default()
        },
    )
    .await?;
    let washer = job(
        db,
        v,
        NewWorkItem {
            title: "Washer pump".into(),
            est_cost_cents: Some(9_000),
            ..Default::default()
        },
    )
    .await?;
    let pump = need::add(
        db,
        v,
        washer,
        NewNeed {
            name: "Washer pump".into(),
            ..Default::default()
        },
    )
    .await?;
    need::add_option(
        db,
        v,
        pump.id,
        option("Windshield washer pump", "VAICO", "V10-0207", 2_800),
    )
    .await?;
    Ok(())
}

// With the reading its service logs, these put the second car's odometer on
// the demo's day near 38,600 miles, at 19 or so miles a day.
const ALLTRACK_READINGS: [Logged; 4] = [
    (320, 32_400, Some("Read while gauging the wagon's pads")),
    (230, 34_300, Some("After the wagon's trip north")),
    (60, 37_500, Some("The wagon at the fuel stop")),
    (18, 38_300, Some("Checking the wagon's tire pressures")),
];

// A second car with a short history of its own, so a page of one car can be
// checked for a record of the other: a VIN, a plate, odometer readings, a
// service at the first car's shop with a fitted part, an open appointment
// whose job has two needs, a planned job, a to-do and an open incident on no
// appointment, and two front pad readings. Every text written for its
// records carries `SECOND_CAR_WORD`, and the car's own fields leave the word
// out, because a list of every car prints them beside the first car's.
async fn second_car(
    db: &(impl ConnectionTrait + TransactionTrait),
    today: chrono::NaiveDate,
    shop: i32,
) -> DomainResult<()> {
    let car = vehicle::create(
        db,
        NewVehicle {
            name: "Demo Alltrack".into(),
            model_template_id: Some(template(db, "Golf Alltrack").await?),
            // Both are made up. The VIN has the 17 characters of a real one.
            vin: Some("3VWH17AU5HM000002".into()),
            license_plate: Some("DEMO 002".into()),
            color: Some("Demo green".into()),
            purchase_date: Some(today - chrono::Duration::days(400)),
            purchase_mileage: Some(31_000),
            notes: Some("Made-up second vehicle for telling two cars' records apart.".into()),
            ..Default::default()
        },
    )
    .await?;
    let visit = appointment::create(
        db,
        car.id,
        NewAppointment {
            purpose: "Haldex service for the wagon".into(),
            shop: Some(ShopChoice::Id(shop)),
            planned_date: Some(today + chrono::Duration::days(21)),
            ..Default::default()
        },
    )
    .await?;
    let at = Visit {
        vehicle: car.id,
        appointment: visit.id,
        today,
    };
    readings(db, &at, &ALLTRACK_READINGS).await?;
    wagon_service(db, &at, shop).await?;
    haldex_job(db, &at).await?;
    wagon_loose_ends(db, &at).await
}

// An invoice from the first car's shop, so the shop's page lists a service of
// each car. The shop fitted a part of its own and measured the front pads,
// which the owner had gauged once before, so the pads have an outlook.
async fn wagon_service(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
    shop: i32,
) -> DomainResult<()> {
    let v = at.vehicle;
    let by_hand = NewWearReading {
        measured_on: Some(at.days_ago(320)),
        odometer: Some(32_400),
        notes: Some("Gauged through the wagon's wheel spokes".into()),
        ..gauge(BrakePads, Axle::Front, 9.5, MM)
    };
    wear::create(db, v, by_hand).await?;
    let service_day = at.days_ago(150);
    let blade = NewPart {
        name: "Rear wiper blade for the wagon".into(),
        manufacturer: Some("Volkswagen".into()),
        part_number: Some("5G9 955 427".into()),
        purchase_date: Some(service_day),
        cost_cents: Some(1_900),
        supplied_by: Some(Supplier::Shop),
        ..Default::default()
    };
    service_record::create(
        db,
        v,
        NewServiceRecord {
            service_date: service_day,
            performed_by: Some(Performer::Shop),
            shop: Some(ShopChoice::Id(shop)),
            mileage: Some(35_900),
            description: Some("Oil service on the wagon".into()),
            invoice_ref: Some("DAW-2417".into()),
            total_cost_cents: Some(14_400),
            schedule_item_ids: Some(vec![schedule_item(db, v, "Oil & Filter Change").await?]),
            parts: Some(vec![blade]),
            line_items: Some(vec![
                line(
                    "Oil and filter change on the wagon",
                    WorkKind::Maintenance,
                    11_500,
                    None,
                ),
                line(
                    "Replace the wagon's torn rear wiper blade",
                    WorkKind::Repair,
                    2_900,
                    None,
                ),
            ]),
            wear_readings: Some(vec![NewWearReading {
                notes: Some("Measured with the wagon on the lift".into()),
                ..with_limit(gauge(BrakePads, Axle::Front, 8.5, MM), 3.0, MM)
            }]),
            ..Default::default()
        },
    )
    .await?;
    Ok(())
}

// The job on the second car's appointment. The owner ordered its filter, so
// the need reads ordered and the parts page holds a purchased part, and the
// shop brings the fluid.
async fn haldex_job(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
) -> DomainResult<()> {
    let v = at.vehicle;
    let haldex = job(
        db,
        v,
        NewWorkItem {
            title: "Haldex fluid and filter for the wagon".into(),
            schedule_item_id: Some(schedule_item(db, v, "Haldex Fluid & Filter").await?),
            est_cost_cents: Some(22_000),
            appointment_id: Some(at.appointment),
            ..Default::default()
        },
    )
    .await?;
    let filter = self_need(db, v, haldex, "Haldex filter for the wagon").await?;
    choose(
        db,
        v,
        filter,
        option(
            "Haldex filter with seal for the wagon",
            "Volkswagen",
            "0CQ 598 305",
            3_900,
        ),
        "The wagon's coupling takes this filter.",
        at.days_ago(6),
    )
    .await?;
    order(db, v, filter, "FCP-10502", Vec::new(), at.days_ago(5)).await?;
    need::add(
        db,
        v,
        haldex,
        NewNeed {
            name: "Haldex fluid for the wagon".into(),
            supplied_by: Some(Supplier::Shop),
            ..Default::default()
        },
    )
    .await?;
    Ok(())
}

// What the second car has on no appointment: a planned job, an open to-do
// and an open incident with no job, so the Open work page lists all three.
async fn wagon_loose_ends(
    db: &(impl ConnectionTrait + TransactionTrait),
    at: &Visit,
) -> DomainResult<()> {
    let v = at.vehicle;
    job(
        db,
        v,
        NewWorkItem {
            title: "Replace the wagon's hatch struts".into(),
            est_cost_cents: Some(14_000),
            ..Default::default()
        },
    )
    .await?;
    todo::add(
        db,
        v,
        NewTodo {
            title: "Find the wagon's roof rack key".into(),
            ..Default::default()
        },
    )
    .await?;
    incident::create(
        db,
        v,
        NewIncident {
            category: IncidentCategory::Noise,
            title: "Rattle from the wagon's cargo cover".into(),
            description: Some("The wagon's cargo cover buzzes over rough pavement.".into()),
            occurred_at: at.days_ago(25).into(),
            ..Default::default()
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        error::DomainError,
        services::{
            appointment, checklist, need::Stage, reminders::DueStatus, service_detail,
            vehicle_detail, waiting, wear::WearOutlook,
        },
        test_support::{VehicleFixture, test_db},
    };

    // The day the tests seed for. It is fixed, so the real clock decides
    // nothing the tests assert.
    fn day() -> chrono::NaiveDate {
        crate::test_support::date("2026-11-13")
    }

    async fn named(db: &DatabaseConnection, name: &str) -> entities::vehicle::Model {
        entities::vehicle::Entity::find()
            .filter(entities::vehicle::Column::Name.eq(name))
            .one(db)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("no vehicle named {name}"))
    }

    // Seeds the demo and gives the first car's id.
    async fn seeded_vehicle(db: &DatabaseConnection) -> i32 {
        demo(db, day()).await.unwrap();
        named(db, "Demo GTI").await.id
    }

    // Seeds the demo and gives the second car's id.
    async fn second_vehicle(db: &DatabaseConnection) -> i32 {
        demo(db, day()).await.unwrap();
        named(db, "Demo Alltrack").await.id
    }

    // The first car's open appointment, which is the first one the seed makes.
    async fn first_appointment(db: &DatabaseConnection) -> entities::appointment::Model {
        entities::appointment::Entity::find()
            .order_by_asc(entities::appointment::Column::Id)
            .one(db)
            .await
            .unwrap()
            .unwrap()
    }

    // Every row the seed writes for vehicle `v`, the vehicle's own row aside.
    // Each row is JSON, so a test can search all of a car's text at once.
    async fn records(db: &DatabaseConnection, v: i32) -> Vec<serde_json::Value> {
        use entities::{
            appointment, incident, job_need, maintenance_schedule_item as schedule_item,
            mileage_log, need_option, part, part_content, research_finding, research_report,
            schedule_interval_change as interval_change, service_record, service_record_line_item,
            todo, wear_reading, work_item,
        };
        fn json<M: serde::Serialize>(rows: &[M]) -> Vec<serde_json::Value> {
            rows.iter()
                .map(|row| serde_json::to_value(row).unwrap())
                .collect()
        }
        macro_rules! rows {
            ($entity:ident, $filter:expr) => {
                $entity::Entity::find()
                    .filter($filter)
                    .all(db)
                    .await
                    .unwrap()
            };
        }
        let jobs = rows!(work_item, work_item::Column::VehicleId.eq(v));
        let job_ids = jobs.iter().map(|j| j.id);
        let needs = rows!(job_need, job_need::Column::WorkItemId.is_in(job_ids));
        let need_ids = needs.iter().map(|n| n.id);
        let parts = rows!(part, part::Column::VehicleId.eq(v));
        let part_ids = parts.iter().map(|p| p.id);
        let services = rows!(service_record, service_record::Column::VehicleId.eq(v));
        let service_ids = services.iter().map(|s| s.id);
        let lines = service_record_line_item::Column::ServiceRecordId.is_in(service_ids);
        let reports = rows!(research_report, research_report::Column::VehicleId.eq(v));
        let findings = research_finding::Column::ReportId.is_in(reports.iter().map(|r| r.id));
        let items = rows!(schedule_item, schedule_item::Column::VehicleId.eq(v));
        let changes = interval_change::Column::ScheduleItemId.is_in(items.iter().map(|i| i.id));
        [
            json(&rows!(interval_change, changes)),
            json(&items),
            json(&rows!(appointment, appointment::Column::VehicleId.eq(v))),
            json(&rows!(
                need_option,
                need_option::Column::NeedId.is_in(need_ids)
            )),
            json(&rows!(
                part_content,
                part_content::Column::PartId.is_in(part_ids)
            )),
            json(&rows!(service_record_line_item, lines)),
            json(&rows!(todo, todo::Column::VehicleId.eq(v))),
            json(&rows!(incident, incident::Column::VehicleId.eq(v))),
            json(&rows!(mileage_log, mileage_log::Column::VehicleId.eq(v))),
            json(&rows!(wear_reading, wear_reading::Column::VehicleId.eq(v))),
            json(&rows!(research_finding, findings)),
            json(&jobs),
            json(&needs),
            json(&parts),
            json(&services),
        ]
        .concat()
    }

    // The Open work page's maintenance list is a mix, and no item reads overdue
    // only because the car has no purchase date.
    #[tokio::test]
    async fn demo_seed_shows_a_mix_of_due_maintenance() {
        let db = test_db().await;
        let v = seeded_vehicle(&db).await;

        let waiting = waiting::waiting(&db, v, day()).await.unwrap();

        let listed: Vec<(&str, DueStatus, bool)> = waiting
            .maintenance
            .iter()
            .map(|m| (m.name.as_str(), m.status, m.job_id.is_some()))
            .collect();
        assert_eq!(
            listed,
            [
                ("Tire Rotation", DueStatus::Overdue, false),
                ("Wiper Blades", DueStatus::Overdue, false),
                ("Air Filter", DueStatus::DueSoon, true),
                ("Brake Fluid Flush", DueStatus::DueSoon, false),
            ]
        );
        // The cabin filter's job is on the appointment.
        assert_eq!(waiting.maintenance_booked, 1);
        assert!(waiting.mileage_is_estimate);
        assert!(
            (60_000..60_200).contains(&waiting.estimated_mileage),
            "{}",
            waiting.estimated_mileage
        );
    }

    #[tokio::test]
    async fn demo_seed_states_a_registration_date_the_reminder_reads() {
        let db = test_db().await;
        let v = seeded_vehicle(&db).await;
        let rems = crate::services::reminders::calculate_reminders_on(&db, v, day())
            .await
            .unwrap();
        let r = rems
            .reminders
            .iter()
            .find(|r| r.schedule_item.name == "Registration renewal")
            .unwrap();
        let due = day() + chrono::Duration::days(120);
        assert_eq!(r.stated_due_on, Some(due));
        assert_eq!(r.due_at_date, Some(due));
        assert!(r.item.is_renewal);
        assert_eq!(r.status, DueStatus::NotDue);
    }

    // The car's own warranty has passed its mileage bound, and the water
    // pump's coverage is in force a little short of its bound, so the pages
    // show both readings.
    #[tokio::test]
    async fn demo_seed_holds_an_ended_warranty_and_one_near_its_bound() {
        let db = test_db().await;
        let v = seeded_vehicle(&db).await;
        let listed = warranty::list_on(&db, v, day()).await.unwrap();
        let read: Vec<(&str, bool)> = listed
            .iter()
            .map(|w| (w.row.covers.as_str(), w.warranty.in_force))
            .collect();
        assert_eq!(read, [("Water pump", true), ("Vehicle", false)]);
        let pump = &listed[0].warranty;
        assert!(
            pump.miles_left
                .is_some_and(|left| (0..1_500).contains(&left)),
            "{pump:?}"
        );
        assert_eq!(listed[1].warranty.mileage_passed, Some(true));
    }

    #[tokio::test]
    async fn demo_seed_names_the_next_milestone() {
        let db = test_db().await;
        let v = seeded_vehicle(&db).await;

        let rems = crate::services::reminders::calculate_reminders_on(&db, v, day())
            .await
            .unwrap();
        let m = crate::services::milestone::from_reminders(&rems, day())
            .expect("the demo car has items due by its next milestone");

        let names = |items: &[crate::services::milestone::MilestoneItem]| -> Vec<String> {
            items.iter().map(|i| i.name.clone()).collect()
        };
        // The car is past 60,000 mi with its tire rotation overdue since
        // 57,000, so the 60k service is still open. The oil change at 59,900
        // is in the 60k package and was done recently.
        assert_eq!(m.name, "60k service");
        assert!(m.passed);
        assert_eq!(
            names(&m.factory_items),
            [
                "Tire Rotation",
                "Wiper Blades",
                "Air Filter",
                "Brake Fluid Flush",
                "Cabin Air Filter",
            ]
        );
        crate::test_support::assert_empty(&m.other_items);
        assert_eq!(names(&m.done_recently), ["Oil & Filter Change"]);
    }

    // The passed 60k service reads back as a mix: the oil change done just
    // before the mark and the rest with no record. The records start at the
    // purchase reading of 52,000 mi, after the lower edge of every other
    // window, and the 5,000-mile tire rotation's window runs past the last
    // recorded reading. The 50k service reads its two items with no record.
    #[tokio::test]
    async fn demo_seed_reads_the_passed_milestone_back_as_a_mix() {
        use crate::services::milestone::{self, RetrospectItem, SlotResult};
        let db = test_db().await;
        let v = seeded_vehicle(&db).await;

        let records = vehicle_detail::history(&db, v, day()).await.unwrap();
        assert_eq!(records.passed_marks, [60_000, 50_000]);
        let r = milestone::retrospect(&db, v, 60_000, day()).await.unwrap();

        let rows = |items: &[RetrospectItem]| -> Vec<(String, SlotResult)> {
            items.iter().map(|i| (i.name.clone(), i.result)).collect()
        };
        let row = |name: &str, result| (name.to_owned(), result);
        assert_eq!(
            rows(&r.factory_items),
            [
                row("Air Filter", SlotResult::NoRecord),
                row("Cabin Air Filter", SlotResult::NoRecord),
                row("Oil & Filter Change", SlotResult::Done),
                row("Spark Plugs", SlotResult::NoRecord),
                row("Tire Rotation", SlotResult::NoRecord),
            ]
        );
        assert_eq!(
            rows(&r.other_items),
            [row("Manual Transmission Fluid", SlotResult::NoRecord)]
        );
        assert_eq!(r.summary(), "1 done, 5 with no record");
        assert_eq!(
            r.records_start_note().as_deref(),
            Some("The records start at 52,000 mi.")
        );
        assert_eq!(
            r.records_end_note().as_deref(),
            Some("The last recorded reading is 59,900 mi.")
        );
        assert_eq!(r.time_only_items, ["Brake Fluid Flush", "Wiper Blades"]);

        let at_50k = milestone::retrospect(&db, v, 50_000, day()).await.unwrap();
        assert_eq!(at_50k.summary(), "2 with no record");
        assert_eq!(
            at_50k.records_start_note().as_deref(),
            Some("The records start at 52,000 mi.")
        );
        assert_eq!(at_50k.records_end_note(), None);
    }

    // The front pads are projected and due soon, and the front rotors, which
    // are not judged, come last with the note that says why.
    #[tokio::test]
    async fn demo_seed_projects_a_brake_series_and_notes_one_it_cannot() {
        let db = test_db().await;
        seeded_vehicle(&db).await;

        let homes = checklist::home(&db, day()).await.unwrap();

        let wear = &homes[0].coming.wear;
        let names: Vec<String> = wear.iter().map(WearOutlook::name).collect();
        assert_eq!(
            names,
            [
                "Front brake pads",
                "Rear brake pads",
                "Tires",
                "Front brake rotors"
            ]
        );
        assert_eq!(wear[0].status, DueStatus::DueSoon);
        assert!(wear[0].miles_left.is_some_and(|m| (0..1_000).contains(&m)));
        assert_eq!(wear[0].limit_text().as_deref(), Some("3 mm"));
        assert_eq!(wear[1].status, DueStatus::NotDue);
        assert!(wear[1].due_on.is_some());
        assert_eq!(wear[2].limit_text().as_deref(), Some("2/32 in (default)"));
        assert_eq!(wear[2].status, DueStatus::NotDue);
        assert!(!wear[3].is_judged());
        assert!(
            wear[3]
                .note
                .as_deref()
                .is_some_and(|n| n.starts_with("No limit is known"))
        );

        let records = vehicle_detail::history(&db, homes[0].vehicle.id, day())
            .await
            .unwrap();
        assert_eq!(records.wear_readings.len(), 11);
    }

    #[tokio::test]
    async fn demo_seed_fills_the_recall_incident_and_job_lists() {
        let db = test_db().await;
        let v = seeded_vehicle(&db).await;

        let waiting = waiting::waiting(&db, v, day()).await.unwrap();

        assert_eq!(waiting.recalls.len(), 1);
        assert_eq!(
            waiting.recalls[0].campaign_number.as_deref(),
            Some("00V000000")
        );
        assert_eq!(waiting.recalls[0].searched_model.as_deref(), Some("Golf"));
        let incidents: Vec<&str> = waiting.incidents.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(
            incidents,
            [
                "Rock chip in the windshield",
                "Driver's seat squeaks on cold mornings",
                "Faint whistle at highway speed"
            ]
        );
        let dates: Vec<Option<String>> = waiting
            .incidents
            .iter()
            .map(|i| i.occurred_at.map(|at| at.to_string()))
            .collect();
        assert_eq!(dates[1].as_ref().map(String::len), Some(7));
        assert_eq!(dates[2], None);
        assert_eq!(waiting.incidents_booked, 1);
        let jobs: Vec<&str> = waiting.jobs.iter().map(|j| j.title.as_str()).collect();
        assert_eq!(jobs, ["Air filter", "Washer pump"]);
    }

    #[tokio::test]
    async fn demo_seed_gives_the_vehicle_an_estimate_and_a_history() {
        let db = test_db().await;
        let v = seeded_vehicle(&db).await;

        let head = vehicle_detail::head(&db, v, day()).await.unwrap();
        let records = vehicle_detail::history(&db, v, day()).await.unwrap();

        assert_eq!(head.odometer, Some(59_900));
        assert!(head.estimated_mileage.is_some(), "{head:?}");
        let kinds: std::collections::HashSet<&str> = records
            .recent_activity
            .iter()
            .map(|a| a.kind.as_str())
            .collect();
        assert_eq!(kinds.len(), 3, "{kinds:?}");
        let changes: Vec<(&str, String, String)> = records
            .interval_changes
            .iter()
            .map(|c| (c.schedule_item_name.as_str(), c.old_text(), c.new_text()))
            .collect();
        assert_eq!(
            changes,
            [(
                "Wiper Blades",
                "every 12 months".to_owned(),
                "every 6 months".to_owned()
            )]
        );
    }

    #[tokio::test]
    async fn demo_seed_records_a_shop_invoice_with_a_covered_line() {
        let db = test_db().await;
        let v = seeded_vehicle(&db).await;
        let shop = entities::shop::Entity::find()
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let invoice = entities::service_record::Entity::find()
            .filter(entities::service_record::Column::VehicleId.eq(v))
            .filter(entities::service_record::Column::ShopId.eq(shop.id))
            .one(&db)
            .await
            .unwrap()
            .expect("a service at the demo shop");

        let read = service_detail::get(&db, v, invoice.id).await.unwrap();

        let value = serde_json::to_value(&read).unwrap();
        let text = value.to_string();
        assert!(text.contains("\"manufacturer\""), "{text}");
        assert!(text.contains("\"inspection\""), "{text}");
        assert!(text.contains("Coolant smell after a long drive"), "{text}");
        assert_eq!(invoice.total_cost_cents, Some(45_500));
    }

    #[tokio::test]
    async fn demo_seed_prints_a_reported_symptom_on_the_work_sheet() {
        let db = test_db().await;
        let v = seeded_vehicle(&db).await;
        let appointment = first_appointment(&db).await;

        let sheet = crate::services::work_sheet::for_appointment(&db, v, appointment.id, day())
            .await
            .unwrap();

        let symptoms: Vec<&str> = sheet
            .jobs
            .iter()
            .flat_map(|j| &j.symptoms)
            .map(|s| s.title.as_str())
            .collect();
        assert_eq!(symptoms, ["Clunk over bumps, front left"]);
    }

    // No part is ordered before it was chosen, received before it was
    // ordered or fitted before it arrived, and no service fixes an incident
    // reported after it.
    #[tokio::test]
    async fn demo_seed_dates_every_record_in_a_possible_order() {
        let db = test_db().await;
        demo(&db, day()).await.unwrap();

        let parts = entities::part::Entity::find().all(&db).await.unwrap();
        let installed: Vec<_> = parts
            .iter()
            .filter(|p| p.status == entities::part::PartStatus::Installed)
            .collect();
        // The first car has two fitted parts and the second car has one.
        assert_eq!(installed.len(), 3, "{parts:?}");
        let replaced = parts
            .iter()
            .filter(|p| p.status == entities::part::PartStatus::Replaced);
        assert_eq!(replaced.count(), 1, "{parts:?}");
        for p in &parts {
            let bought = p
                .purchase_date
                .expect("every demo part has a purchase date");
            assert!(bought <= day(), "{p:?}");
            if let Some(received) = p.received_on {
                assert!(bought <= received && received <= day(), "{p:?}");
            }
            if let Some(fitted) = p.installed_date {
                assert!(bought <= fitted && fitted <= day(), "{p:?}");
                // A part the shop supplied never reached the owner, so only
                // a part the owner supplied records its arrival.
                if p.supplied_by == Supplier::Owner {
                    let received = p.received_on.expect("a fitted demo part was received");
                    assert!(received <= fitted, "{p:?}");
                }
            }
            if let Some(returned) = p.returned_on {
                assert!(bought <= returned && returned <= day(), "{p:?}");
            }
        }
        for n in entities::job_need::Entity::find().all(&db).await.unwrap() {
            let Some(decided) = n.decided_on else {
                continue;
            };
            assert!(decided <= day(), "{n:?}");
            if let Some(part) = parts.iter().find(|p| Some(p.id) == n.part_id) {
                assert!(Some(decided) <= part.purchase_date, "{n:?} {part:?}");
            }
        }
        let vehicles = entities::vehicle::Entity::find().all(&db).await.unwrap();
        let services = entities::service_record::Entity::find()
            .all(&db)
            .await
            .unwrap();
        assert_ne!(services.len(), 0);
        for service in services {
            let vehicle = vehicles
                .iter()
                .find(|v| v.id == service.vehicle_id)
                .expect("the service's vehicle");
            assert!(
                vehicle.purchase_date <= Some(service.service_date),
                "{service:?}"
            );
            assert!(service.service_date <= day(), "{service:?}");
        }
        let fixed = entities::incident::Entity::find()
            .filter(entities::incident::Column::Resolved.eq(true))
            .one(&db)
            .await
            .unwrap()
            .expect("a resolved incident");
        let shop_service = entities::service_record::Entity::find()
            .filter(entities::service_record::Column::VehicleId.eq(fixed.vehicle_id))
            .filter(entities::service_record::Column::ShopId.is_not_null())
            .one(&db)
            .await
            .unwrap()
            .expect("the shop's service");
        assert!(fixed.occurred_at.unwrap().first_day() <= shop_service.service_date);
    }

    // The same day gives the same dates, whatever the real clock says.
    #[tokio::test]
    async fn demo_seed_dates_everything_from_the_day_it_is_given() {
        let db = test_db().await;
        let long_ago = crate::test_support::date::<chrono::NaiveDate>("2020-03-01");
        demo(&db, long_ago).await.unwrap();

        let latest_part_day = entities::part::Entity::find()
            .all(&db)
            .await
            .unwrap()
            .into_iter()
            .flat_map(|p| {
                [
                    p.purchase_date,
                    p.received_on,
                    p.installed_date,
                    p.returned_on,
                ]
            })
            .flatten()
            .max();
        assert!(latest_part_day <= Some(long_ago), "{latest_part_day:?}");
        let needs = entities::job_need::Entity::find().all(&db).await.unwrap();
        assert!(needs.iter().all(|n| n.decided_on <= Some(long_ago)));
        let todos = entities::todo::Entity::find().all(&db).await.unwrap();
        assert!(todos.iter().all(|t| t.done_on <= Some(long_ago)));
        assert_eq!(
            first_appointment(&db).await.planned_date,
            Some(long_ago + chrono::Duration::days(14))
        );
        let second = named(&db, "Demo Alltrack").await;
        assert_eq!(
            second.purchase_date,
            Some(long_ago - chrono::Duration::days(400))
        );
    }

    #[tokio::test]
    async fn demo_seed_counts_the_records_beside_the_checklist() {
        let db = test_db().await;
        let summary = demo(&db, day()).await.unwrap();
        // Each count is the first car's plus the second car's: one service,
        // the five readings it and the owner logged, one incident and one
        // to-do. The second car has no note and no recall.
        assert_eq!(summary.services, 2 + 1);
        assert_eq!(summary.readings, 6 + 5);
        assert_eq!(summary.incidents, 5 + 1);
        assert_eq!(summary.notes, 1);
        assert_eq!(summary.recalls, 1);
        assert_eq!(summary.todos, 4 + 1);
    }

    // The History page lists a hand-closed and a cancelled appointment
    // after the open one.
    #[tokio::test]
    async fn demo_seed_puts_away_two_past_appointments() {
        let db = test_db().await;
        let v = seeded_vehicle(&db).await;
        let every = appointment::history(&db, v, day()).await.unwrap();
        let phases: Vec<(&str, appointment::AppointmentPhase)> = every
            .iter()
            .map(|a| (a.appointment.purpose.as_str(), a.phase))
            .collect();
        assert_eq!(
            phases,
            [
                (
                    "60k service + loose ends",
                    appointment::AppointmentPhase::Booked
                ),
                ("Window tint", appointment::AppointmentPhase::Cancelled),
                ("Battery replacement", appointment::AppointmentPhase::Done),
            ]
        );
    }

    #[tokio::test]
    async fn demo_seed_covers_every_stage() {
        let db = test_db().await;
        let summary = demo(&db, day()).await.unwrap();
        // The first car has three appointments and eight jobs, and the second
        // car one appointment and two jobs.
        assert_eq!(summary.vehicles, 2);
        assert_eq!(summary.appointments, 3 + 1);
        assert_eq!(summary.jobs, 8 + 2);

        let vehicle = named(&db, "Demo GTI").await;
        assert!(vehicle.vin.is_none() && vehicle.license_plate.is_none());
        // The Open work page lists only the open appointment.
        let appointments = appointment::list(&db, vehicle.id, false, day())
            .await
            .unwrap();
        assert_eq!(appointments.len(), 1);
        assert_eq!(
            appointments[0].appointment.purpose,
            "60k service + loose ends"
        );

        let list =
            checklist::for_appointment(&db, vehicle.id, appointments[0].appointment.id, day())
                .await
                .unwrap();
        let mut stages: Vec<Stage> = list
            .jobs
            .iter()
            .flat_map(|j| j.needs.iter().map(|n| n.stage))
            .collect();
        let unscheduled = checklist::for_unscheduled(&db, vehicle.id).await.unwrap();
        stages.extend(
            unscheduled
                .jobs
                .iter()
                .flat_map(|j| j.needs.iter().map(|n| n.stage)),
        );
        for wanted in [
            Stage::Undecided,
            Stage::ToOrder,
            Stage::ShopSupplies,
            Stage::Ordered,
            Stage::Received,
            Stage::Installed,
        ] {
            assert!(
                stages.contains(&wanted),
                "no need is {wanted:?}: {stages:?}"
            );
        }

        let options: Vec<_> = list
            .jobs
            .iter()
            .flat_map(|j| &j.needs)
            .flat_map(|n| n.chosen.iter().chain(&n.other_options))
            .collect();
        assert!(
            options
                .iter()
                .any(|o| o.fitment == Fitment::DoesNotFit && o.fitment_note.is_some())
        );
        assert!(options.iter().any(|o| o.rejected_reason.is_some()));
        assert!(
            list.todos
                .iter()
                .any(|t| { t.title == "Return Wiper blade set, 24 in. and 19 in. to Amazon" })
        );
        let rotor = |part_number: &str| {
            options
                .iter()
                .find(|o| o.part_number.as_deref() == Some(part_number))
                .unwrap_or_else(|| panic!("no option {part_number}"))
        };
        assert_eq!(rotor("5Q0615601E").fitment, Fitment::Confirmed);
        assert_eq!(
            rotor("600.3241.20").fitment_note.as_deref(),
            Some("272 x 10 mm, for cars without the Performance Pack")
        );
        assert!(list.todos.iter().any(|t| t.done_on.is_some()));
        assert!(
            list.todos
                .iter()
                .any(|t| t.done_on.is_none() && !t.title.starts_with("Return "))
        );
        // The air filter job has no needs, so the unscheduled checklist
        // leaves it out.
        assert_eq!(unscheduled.jobs.len(), 1);
        assert_eq!(unscheduled.jobs[0].needs.len(), 1);
        // A need for two shows its count on the page.
        let pair = list
            .jobs
            .iter()
            .flat_map(|j| &j.needs)
            .find(|n| n.need.name == "Rear rotors")
            .unwrap();
        assert_eq!(pair.need.quantity, 2);
    }

    #[tokio::test]
    async fn demo_seed_shows_a_kits_contents_on_the_work_sheet() {
        let db = test_db().await;
        demo(&db, day()).await.unwrap();
        let appointment = first_appointment(&db).await;

        let sheet = crate::services::work_sheet::for_appointment(
            &db,
            appointment.vehicle_id,
            appointment.id,
            day(),
        )
        .await
        .unwrap();

        assert!(
            sheet
                .jobs
                .iter()
                .flat_map(|j| &j.owner_supplies)
                .any(|line| line.contents.len() == 2),
            "{sheet:?}"
        );
        assert!(sheet.jobs.iter().any(|j| j.notes.is_some()), "{sheet:?}");
        assert!(
            sheet
                .jobs
                .iter()
                .flat_map(|j| &j.owner_supplies)
                .any(|line| line.notes.is_some()),
            "{sheet:?}"
        );
    }

    // `checklist::home` reads the appointments and the to-dos of every car in
    // one query each. Each car's entry holds what the car's own read lists,
    // over data that gives both cars an appointment and a to-do.
    #[tokio::test]
    async fn demo_seed_home_read_gives_each_car_its_own_appointments_and_todos() {
        fn json<T: serde::Serialize>(value: &T) -> serde_json::Value {
            serde_json::to_value(value).unwrap()
        }
        let db = test_db().await;
        demo(&db, day()).await.unwrap();

        let homes = checklist::home(&db, day()).await.unwrap();

        assert_eq!(homes.len(), 2);
        for home in &homes {
            let own = checklist::open_work(&db, home.vehicle.id, day())
                .await
                .unwrap();
            assert_ne!(own.appointments.len(), 0);
            assert_ne!(own.todos.len(), 0);
            assert_eq!(json(&own.appointments), json(&home.open.appointments));
            assert_eq!(own.todos, home.open.todos);
        }
    }

    // The second car has an open appointment whose job has
    // needs, a planned job on no appointment, an open to-do on no
    // appointment, an open incident and a brake series with an outlook.
    #[tokio::test]
    async fn demo_seed_fills_the_second_cars_lists() {
        let db = test_db().await;
        let v = second_vehicle(&db).await;

        let homes = checklist::home(&db, day()).await.unwrap();

        assert_eq!(homes.len(), 2);
        let home = &homes[1];
        let car = &home.vehicle;
        assert_eq!(car.id, v);
        assert_eq!(
            (car.year, car.model.as_deref()),
            (Some(2017), Some("Golf Alltrack"))
        );
        assert!(car.vin.is_some() && car.license_plate.is_some());
        let waiting = &home.open.waiting;
        assert!(waiting.mileage_is_estimate);
        assert!(
            (38_500..38_800).contains(&waiting.estimated_mileage),
            "{}",
            waiting.estimated_mileage
        );
        let jobs: Vec<&str> = waiting.jobs.iter().map(|j| j.title.as_str()).collect();
        assert_eq!(jobs, ["Replace the wagon's hatch struts"]);
        let incidents: Vec<&str> = waiting.incidents.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(incidents, ["Rattle from the wagon's cargo cover"]);
        let todos: Vec<&str> = home.open.todos.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(todos, ["Find the wagon's roof rack key"]);
        let wear: Vec<(String, bool, DueStatus)> = home
            .coming
            .wear
            .iter()
            .map(|w| (w.name(), w.is_judged(), w.status))
            .collect();
        assert_eq!(
            wear,
            [("Front brake pads".to_owned(), true, DueStatus::NotDue)]
        );

        let open: Vec<&str> = home
            .open
            .appointments
            .iter()
            .map(|a| a.purpose.as_str())
            .collect();
        assert_eq!(open, ["Haldex service for the wagon"]);
        let list = checklist::for_appointment(&db, v, home.open.appointments[0].id, day())
            .await
            .unwrap();
        let needs: Vec<(&str, Stage)> = list
            .jobs
            .iter()
            .flat_map(|j| &j.needs)
            .map(|n| (n.need.name.as_str(), n.stage))
            .collect();
        assert_eq!(
            needs,
            [
                ("Haldex filter for the wagon", Stage::Ordered),
                ("Haldex fluid for the wagon", Stage::ShopSupplies),
            ]
        );
    }

    // The second car's one service has lines, a part the shop fitted and a
    // wear reading, and the shop's page lists it beside the first car's.
    #[tokio::test]
    async fn demo_seed_files_the_second_cars_service_at_the_first_cars_shop() {
        let db = test_db().await;
        let v = second_vehicle(&db).await;
        let service = entities::service_record::Entity::find()
            .filter(entities::service_record::Column::VehicleId.eq(v))
            .one(&db)
            .await
            .unwrap()
            .expect("the second car's service");

        let read = service_detail::get(&db, v, service.id).await.unwrap();

        assert_eq!(read.service.line_items.len(), 2);
        let fitted: Vec<(&str, entities::part::PartStatus)> = read
            .service
            .parts
            .iter()
            .map(|p| (p.part.name.as_str(), p.part.status))
            .collect();
        assert_eq!(
            fitted,
            [(
                "Rear wiper blade for the wagon",
                entities::part::PartStatus::Installed
            )]
        );
        assert_eq!(read.service.wear_readings.len(), 1);
        let items: Vec<&str> = read
            .schedule_items
            .iter()
            .map(|i| i.name.as_str())
            .collect();
        assert_eq!(items, ["Oil & Filter Change"]);
        let shop = service.shop_id.expect("the service names the shop");
        let history = crate::services::shop::history(&db, shop, day())
            .await
            .unwrap();
        let cars: Vec<&str> = history
            .services
            .iter()
            .map(|s| s.vehicle_name.as_str())
            .collect();
        assert_eq!(cars, ["Demo Alltrack", "Demo GTI"]);
    }

    // The word is in every label and note of the second car's records and in
    // no row of the first car's, so a page of the first car that prints it
    // shows a record of the second. Neither car's own fields hold it.
    #[tokio::test]
    async fn demo_seed_marks_the_second_cars_records_and_none_of_the_first() {
        let db = test_db().await;
        demo(&db, day()).await.unwrap();
        let first = named(&db, "Demo GTI").await;
        let second = named(&db, "Demo Alltrack").await;

        let unmarked = records(&db, first.id).await;
        assert_ne!(unmarked.len(), 0);
        for row in unmarked {
            let text = row.to_string().to_lowercase();
            assert!(!text.contains(SECOND_CAR_WORD), "{row}");
        }
        let marked = records(&db, second.id).await;
        assert_ne!(marked.len(), 0);
        for row in &marked {
            let labels: Vec<&str> = ["purpose", "title", "name", "description", "notes"]
                .into_iter()
                .filter_map(|key| row.get(key)?.as_str())
                .collect();
            // No input gives a note to the odometer reading a service logs.
            let logged_by_service = row.get("source").and_then(|s| s.as_str())
                == Some(entities::mileage_log::SERVICE_SOURCE);
            assert!(logged_by_service || !labels.is_empty(), "{row}");
            for label in labels {
                assert!(label.contains(SECOND_CAR_WORD), "{label} in {row}");
            }
        }
        for vehicle in [first, second] {
            let text = serde_json::to_string(&vehicle).unwrap().to_lowercase();
            assert!(!text.contains(SECOND_CAR_WORD), "{text}");
        }
    }

    #[tokio::test]
    async fn demo_seed_reuses_the_shop_an_earlier_demo_left() {
        let db = test_db().await;
        demo(&db, day()).await.unwrap();
        entities::vehicle::Entity::delete_many()
            .exec(&db)
            .await
            .unwrap();
        demo(&db, day()).await.unwrap();
        assert_eq!(
            crate::test_support::row_count::<entities::shop::Entity>(&db).await,
            1
        );
    }

    #[tokio::test]
    async fn demo_seed_refuses_a_database_with_a_vehicle() {
        let db = test_db().await;
        VehicleFixture::new().insert(&db).await;
        let err = demo(&db, day()).await.unwrap_err();
        assert!(matches!(err, DomainError::BadRequest(_)), "{err:?}");
        assert_eq!(
            crate::test_support::row_count::<crate::entities::vehicle::Entity>(&db).await,
            1
        );
    }
}
