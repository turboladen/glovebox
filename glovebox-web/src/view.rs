//! The values the checklist templates read, built from what the shared
//! services return. A template only prints these; every decision about what
//! to show is made here.

use std::collections::{HashMap, HashSet};

mod retrospect;

pub use retrospect::{MilestoneLink, RetrospectPageView};

use chrono::NaiveDate;
use glovebox_shared::{
    dates::EventDate,
    entities::{
        job_need::Approach,
        need_option::{self, Fitment},
        part::{self, PartStatus, Supplier},
        part_content,
        service_record::{self, Payer, Performer},
        shop, todo,
        work_item::JobStatus,
    },
    money::format_cents,
    services::{
        activity::{ActivityItem, ActivityKind},
        appointment::{self, AppointmentPhase},
        budget::{BudgetForecast, months_label},
        checklist::{self, Checklist, HomeAppointment, JobView, NeedView, StepRow, VehicleHome},
        costs::CostSummary,
        date_label,
        disclosures::{DisclosedIncident, DisclosedRecall, Disclosures, Section},
        history::VehicleHistory,
        incident::ServiceRef,
        milestone::{self, Milestone},
        need::{self, Stage},
        part as part_svc,
        parts_history::{HistoryPart, PartsHistory},
        recall,
        reminders::{self, DueStatus},
        schedule::IntervalChange,
        service_detail::ServiceDetail,
        service_record::{IncidentRef, ServiceRecordWithLinks},
        shop::{ShopHistory, ShopLinks, ShopListing, ShopRef},
        trim_to_none, vehicle as vehicle_svc,
        vehicle_detail::{VehicleHead, VehicleRecords},
        waiting::{Waiting, booked_note},
        warranty::ListedWarranty,
        wear::{self, WearOutlook, WearReading},
        work_item::WorkItemRef,
        work_sheet::{SheetLine, WorkSheet},
    },
    vocab::Vocabulary,
};

/// Why a write failed, and what the owner had typed, so a page can show the
/// message in the row it concerns and keep the form as it was.
#[derive(Clone, Debug)]
pub struct Failure {
    pub target: Target,
    /// The form that was submitted, such as `order` or `return`.
    pub form: &'static str,
    pub message: String,
    /// The form input to mark invalid, when the error names one.
    pub field: Option<&'static str>,
    /// What each form input held when it was submitted.
    pub values: HashMap<String, String>,
}

/// The row a failure belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Need(i32),
    TodoAdd,
    /// A to-do that already exists; its error has no row of its own.
    Todo,
}

impl Failure {
    fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }
}

/// The undo strip shown after a tick, a "received" or a delete.
pub struct Banner {
    pub message: String,
    /// Where the undo form posts.
    pub action: String,
    pub back: String,
}

/// A number with its noun, such as `2 needs open`.
pub struct Count {
    pub n: usize,
    pub text: String,
}

impl Count {
    pub fn new(n: usize, singular: &str, plural: &str) -> Self {
        Self {
            n,
            text: (if n == 1 { singular } else { plural }).to_owned(),
        }
    }
}

/// An error shown inside the form it came from.
#[derive(Clone)]
struct FormError {
    form: &'static str,
    message: String,
    field: Option<&'static str>,
}

/// One researched option as the decision form lists it.
#[derive(Clone)]
pub struct OptionCard {
    pub id: i32,
    pub manufacturer: Option<String>,
    /// The part number, or the description when the option has no number.
    pub title: String,
    /// The description, when `title` is the part number.
    pub description: Option<String>,
    pub seller: Option<String>,
    pub price: Option<String>,
    /// The option's listing, when it is an `http` or `https` address.
    pub link: Option<String>,
    pub fit_kind: &'static str,
    pub fit_text: &'static str,
    pub fit_note: Option<String>,
    pub rejected_reason: Option<String>,
    pub checked: bool,
    /// True for an option that does not fit or was rejected and is not the
    /// current choice; its radio button is disabled.
    pub blocked: bool,
}

impl OptionCard {
    fn new(option: &need_option::Model, checked: bool) -> Self {
        let rejected = need::is_rejected(option);
        let has_number = option.part_number.is_some();
        let fit_text = match option.fitment {
            Fitment::Confirmed => "Confirmed",
            Fitment::DoesNotFit => "Does not fit",
            Fitment::Unconfirmed => "Unconfirmed",
        };
        Self {
            id: option.id,
            manufacturer: option.manufacturer.clone(),
            title: option
                .part_number
                .clone()
                .unwrap_or_else(|| option.description.clone()),
            description: has_number.then(|| option.description.clone()),
            seller: option.seller.clone(),
            price: option.price_cents.map(format_cents),
            link: option
                .url
                .as_deref()
                .filter(|u| is_web_address(u))
                .map(str::to_owned),
            fit_kind: PillKind::of_fit(option.fitment).class(),
            fit_text,
            fit_note: option.fitment_note.clone(),
            rejected_reason: rejected.then(|| option.rejected_reason.clone().unwrap_or_default()),
            checked,
            blocked: !checked && need::is_ruled_out(option),
        }
    }
}

/// The part linked to a need, as the row's part columns show it.
#[derive(Clone)]
pub struct LinkedPart {
    pub manufacturer: Option<String>,
    /// The part number, or the part's name when it has no number.
    pub title: String,
    /// The part's name, when `title` is the part number.
    pub description: Option<String>,
    pub seller: Option<String>,
    /// What the whole purchase cost.
    pub price: Option<String>,
}

impl LinkedPart {
    // Returns the need's part when no option is chosen, because a chosen
    // option fills the row's part columns itself.
    fn of(view: &NeedView) -> Option<Self> {
        view.linked_part()
            .filter(|_| view.chosen.is_none())
            .map(Self::new)
    }

    fn new(part: &part::Model) -> Self {
        Self {
            manufacturer: part.manufacturer.clone(),
            title: part
                .part_number
                .clone()
                .unwrap_or_else(|| part.name.clone()),
            description: part.part_number.is_some().then(|| part.name.clone()),
            seller: part.seller.clone(),
            price: part.cost_cents.map(format_cents),
        }
    }
}

// Only a web address becomes a link, so a stored `javascript:` or `data:`
// value is never something the owner can click.
fn is_web_address(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// What the "mark ordered" form holds.
#[derive(Clone)]
pub struct OrderValues {
    pub seller: String,
    pub date: String,
    /// The price of the whole quantity: the option's price times the need's
    /// quantity, unless the owner typed one.
    pub cost: String,
    /// The price field's label, which names the quantity when it is above 1.
    pub cost_label: String,
    /// The count and the price of one, such as `2 × $74.99`, when the need
    /// is for more than one and the option has a price.
    pub unit_note: Option<String>,
    pub order_ref: String,
}

/// One need: its stage, its part, its options and the values of its forms.
// The flags are independent facts a template tests one by one, so grouping
// them into enums would only add indirection.
#[derive(Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct NeedCard {
    pub vid: i32,
    pub id: i32,
    pub name: String,
    /// How many are needed, such as `× 2`, when that is more than one.
    pub quantity: Option<String>,
    /// The page the forms return to.
    pub back: String,
    /// True while no part is chosen, which greys the row's status line.
    pub undecided: bool,
    pub stage_kind: &'static str,
    pub stage_text: &'static str,
    /// What the row adds on a page that groups needs by stage. None on a
    /// job's own ledger.
    pub staged: Option<Staged>,
    /// What a row with no chosen option and no linked part shows in place of
    /// the part: the sentence the need's row under Next steps shows, then the
    /// options note when the need has options.
    pub status_line: String,
    /// Whether the need's details start open.
    pub open: bool,
    pub chosen: Option<OptionCard>,
    /// The linked part, when the need has one and no chosen option. The row
    /// then shows the part where it would show the option.
    pub linked: Option<LinkedPart>,
    /// Every option, the chosen one included, for the decision form.
    pub options: Vec<OptionCard>,
    pub none_checked: bool,
    /// The choices of the supplier and approach selects, "Not decided" first.
    pub supplier_choices: Vec<Choice>,
    pub approach_choices: Vec<Choice>,
    /// The stored supplier and approach as their tags read, when decided.
    pub supplier_kind: Option<String>,
    pub approach_kind: Option<String>,
    pub decision_reason: Option<String>,
    pub reason_value: String,
    /// The stored reason, sent back with the decision form so the action can
    /// tell an edited reason from the prefilled one.
    pub stored_reason: String,
    pub purchase: Option<String>,
    /// The items inside the linked part when it is a kit, shown whether or
    /// not an option is chosen.
    pub kit: Vec<KitItemCard>,
    /// The need's notes, without the one `no_decision` stands for.
    pub notes: Vec<String>,
    /// True when a part is linked and no decision is recorded. The row shows
    /// it as a pill.
    pub no_decision: bool,
    pub order: OrderValues,
    pub return_reason: String,
    pub option_was_wrong: bool,
    pub can_decide: bool,
    pub can_order: bool,
    pub can_receive: bool,
    pub can_unreceive: bool,
    pub can_return: bool,
    error: Option<FormError>,
}

/// What a supplier or an approach reads as while the owner has not chosen one.
const NOT_DECIDED: &str = "Not decided";

impl NeedCard {
    pub fn supplier_text(&self) -> &str {
        self.supplier_kind.as_deref().unwrap_or(NOT_DECIDED)
    }

    pub fn approach_text(&self) -> &str {
        self.approach_kind.as_deref().unwrap_or(NOT_DECIDED)
    }

    /// True when the order form shows open: its write failed, or the row was
    /// opened from a stage's link, which on a need to order is the order link.
    pub fn order_open(&self) -> bool {
        self.error_in("order").is_some()
            || (self.open && self.staged.as_ref().is_some_and(|s| s.go().is_some()))
    }

    /// True when the supplier form shows open: its write failed, or the row
    /// was opened from a stage's link that names it.
    pub fn supplier_open(&self) -> bool {
        self.error_in("supplier").is_some()
            || (self.open
                && self
                    .staged
                    .as_ref()
                    .and_then(Staged::go)
                    .is_some_and(|go| go.form == SUPPLIER_FORM))
    }

    /// The message of a failure of `form`, when that is the form that failed.
    pub fn error_in(&self, form: &str) -> Option<&str> {
        self.error
            .as_ref()
            .filter(|e| e.form == form)
            .map(|e| e.message.as_str())
    }

    /// The message of a failure that no form on the card shows: the form has
    /// no place for one, or the need has moved on and the card leaves that
    /// form out (an order lost to another order, a return of a part that is
    /// already gone).
    pub fn error_elsewhere(&self) -> Option<&str> {
        self.error
            .as_ref()
            .filter(|e| !self.shows_form(e.form))
            .map(|e| e.message.as_str())
    }

    // Returns true when the card renders `form`, which then shows its own error.
    fn shows_form(&self, form: &str) -> bool {
        match form {
            "order" => self.can_order,
            "return" => self.can_return,
            "decide" => self.can_decide,
            "supplier" => true,
            _ => false,
        }
    }

    /// Whether `input` is the field the failure names.
    pub fn invalid(&self, input: &str) -> bool {
        self.error.as_ref().and_then(|e| e.field) == Some(input)
    }
}

/// A to-do row.
pub struct TodoCard {
    pub vid: i32,
    pub id: i32,
    pub title: String,
    pub back: String,
    pub done: bool,
}

impl TodoCard {
    /// The row of to-do `t` of vehicle `vid`, on the page at `back`.
    pub fn of(vid: i32, back: &str, t: &todo::Model) -> Self {
        Self {
            vid,
            id: t.id,
            title: t.title.clone(),
            back: back.to_owned(),
            done: t.done_on.is_some(),
        }
    }
}

/// The add-a-to-do form, with its error and what was typed.
pub struct TodoForm {
    pub vid: i32,
    /// The appointment a new to-do goes on, or none.
    pub appointment_id: Option<i32>,
    /// The page the form returns to.
    pub back: String,
    pub error: Option<String>,
    pub title: String,
}

impl TodoForm {
    /// The form for `vid`'s to-dos as `failure` left it, when the failure is a
    /// to-do add, or empty otherwise.
    pub fn after(
        vid: i32,
        appointment_id: Option<i32>,
        back: &str,
        failure: Option<&Failure>,
    ) -> Self {
        let own = failure.filter(|f| f.target == Target::TodoAdd);
        Self {
            vid,
            appointment_id,
            back: back.to_owned(),
            error: own.map(|f| f.message.clone()),
            title: own
                .and_then(|f| f.value("title"))
                .map_or_default(str::to_owned),
        }
    }
}

/// What a need's row adds on a page that groups needs by stage.
#[derive(Clone)]
pub struct Staged {
    /// The job's title, which the row prints where a job's own ledger
    /// prints the stage.
    pub job_title: String,
    /// The sentence that says where the need stands. The opened row prints
    /// it.
    pub step: String,
    pub next: Next,
}

impl Staged {
    /// The link at the end of the row, when the need's next action is a form
    /// on the page.
    pub fn go(&self) -> Option<&Go> {
        match &self.next {
            Next::Go(go) => Some(go),
            Next::AskForOptions | Next::Nothing => None,
        }
    }

    /// True for a need to decide that has no researched option, whose row
    /// says how to get one.
    pub fn asks_for_options(&self) -> bool {
        matches!(self.next, Next::AskForOptions)
    }
}

/// What the owner does next about a need, as its row in a stage ends.
#[derive(Clone)]
pub enum Next {
    Go(Go),
    AskForOptions,
    Nothing,
}

/// The link at the end of a need's row that opens the row at a form.
#[derive(Clone)]
pub struct Go {
    pub href: String,
    pub label: &'static str,
    /// What follows the row's id in the id of the form the link leads to,
    /// and nothing for the row itself.
    pub form: &'static str,
}

/// The suffix of the supplier form's id, which a link to it ends with.
const SUPPLIER_FORM: &str = "-supplier";

/// One checklist warning with the need and job it belongs to.
pub struct CheckRow {
    pub need_id: i32,
    pub name: String,
    pub note: String,
    pub job_title: String,
}

/// A job with its needs.
pub struct JobCard {
    pub vid: i32,
    pub id: i32,
    pub title: String,
    pub status_kind: &'static str,
    pub status_text: String,
    pub open: Count,
    pub needs: Vec<NeedCard>,
    /// The service that completed the job, which the job's page links to.
    pub completed_by: Option<ServiceLink>,
}

/// One stage of an appointment's parts: its heading and the needs in it.
pub struct StagePanel {
    /// The fragment the panel's heading carries, such as `g-decide`.
    pub id: &'static str,
    pub title: &'static str,
    /// True for a stage that waits on the owner, whose count is boxed.
    pub waits_on_owner: bool,
    pub needs: Vec<NeedCard>,
}

/// An appointment's needs grouped by stage, in the order a part moves, and
/// its to-dos.
pub struct Steps {
    pub check: Vec<CheckRow>,
    /// The stages that hold a need. An empty stage is left out.
    pub stages: Vec<StagePanel>,
    pub todos: Vec<TodoCard>,
    pub done_todos: Vec<TodoCard>,
}

impl Steps {
    /// How many needs the stages hold between them.
    pub fn need_count(&self) -> usize {
        self.stages.iter().map(|s| s.needs.len()).sum()
    }
}

/// Describes an open appointment as a car's Open work page lists it.
pub struct HomeAppointmentRow {
    pub id: i32,
    pub purpose: String,
    pub shop: Option<ShopLink>,
    /// The planned date, or the words the shared row gives when there is none.
    pub when: String,
    pub dated: bool,
    pub status: Tag,
    pub jobs: usize,
    pub needs_open: usize,
    pub todos_open: usize,
}

impl From<&HomeAppointment> for HomeAppointmentRow {
    fn from(a: &HomeAppointment) -> Self {
        Self {
            id: a.id,
            purpose: a.purpose.clone(),
            shop: ShopLink::of(a.shop.as_ref()),
            when: a.when.clone(),
            dated: a.dated,
            status: Tag::of_phase(a.phase),
            jobs: a.jobs,
            needs_open: a.needs_open,
            todos_open: a.todos_open,
        }
    }
}

/// The kind of a pill, which picks its tint and mark: `todo` needs the owner,
/// `wait` is on its way, `ok` is settled, `bad` is a problem and `plain` is a
/// fact.
// Each typed value maps to a kind with an exhaustive match, so a new variant
// needs a kind before it compiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillKind {
    Todo,
    Wait,
    Ok,
    Bad,
    Plain,
}

impl PillKind {
    /// The class suffix the stylesheet keys on.
    pub fn class(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Wait => "wait",
            Self::Ok => "ok",
            Self::Bad => "bad",
            Self::Plain => "plain",
        }
    }

    fn of_stage(stage: Stage) -> Self {
        match stage {
            Stage::Undecided | Stage::ToOrder => Self::Todo,
            Stage::Ordered => Self::Wait,
            Stage::ShopSupplies | Stage::Received | Stage::Installed => Self::Ok,
        }
    }

    fn of_fit(fit: Fitment) -> Self {
        match fit {
            Fitment::Unconfirmed => Self::Todo,
            Fitment::Confirmed => Self::Ok,
            Fitment::DoesNotFit => Self::Bad,
        }
    }

    fn of_job(status: JobStatus) -> Self {
        match status {
            JobStatus::Done => Self::Ok,
            JobStatus::Planned | JobStatus::Dropped => Self::Plain,
        }
    }

    fn of_phase(phase: AppointmentPhase) -> Self {
        match phase {
            AppointmentPhase::Done => Self::Ok,
            AppointmentPhase::Booked | AppointmentPhase::InShop => Self::Wait,
            AppointmentPhase::Planning | AppointmentPhase::Cancelled => Self::Plain,
        }
    }

    fn of_due(status: DueStatus) -> Self {
        match status {
            DueStatus::Overdue => Self::Bad,
            DueStatus::DueSoon => Self::Todo,
            DueStatus::NotDue => Self::Plain,
        }
    }
}

/// A tag for a status: the kind that picks its tint and mark, and its words.
pub struct Tag {
    pub kind: &'static str,
    pub text: String,
}

impl Tag {
    /// Builds the tag a due status shows, such as "Due soon".
    fn of(status: DueStatus) -> Self {
        Self {
            kind: PillKind::of_due(status).class(),
            text: match status {
                DueStatus::Overdue => "Overdue",
                DueStatus::DueSoon => "Due soon",
                DueStatus::NotDue => "Ok",
            }
            .to_owned(),
        }
    }

    /// Builds the tag an appointment's phase shows, such as "In the shop".
    pub fn of_phase(phase: AppointmentPhase) -> Self {
        Self {
            kind: PillKind::of_phase(phase).class(),
            text: match phase {
                AppointmentPhase::Planning => "Planning",
                AppointmentPhase::Booked => "Booked",
                AppointmentPhase::InShop => "In the shop",
                AppointmentPhase::Done => "Done",
                AppointmentPhase::Cancelled => "Cancelled",
            }
            .to_owned(),
        }
    }
}

/// A schedule item that is due, as a car's Open work page lists it.
pub struct DueRow {
    pub name: String,
    pub status: Tag,
    pub due_at: String,
    pub how_far: String,
    pub last_done: Option<String>,
    pub job_id: Option<i32>,
}

/// A planned job on no appointment, as a car's Open work page lists it.
pub struct WaitingJobRow {
    pub id: i32,
    pub title: String,
    /// The revisit tag, for a job whose revisit is overdue or due soon.
    pub revisit: Option<Tag>,
    pub estimate: Option<String>,
    pub needs_open: usize,
}

/// An open recall, as a car's Open work page lists it.
pub struct RecallRow {
    pub title: String,
    pub campaign: Option<String>,
    /// Says the recall was listed for a model line, when it was.
    pub line_note: Option<String>,
    pub job_id: Option<i32>,
}

/// An open incident, as a car's Open work page lists it.
pub struct IncidentRow {
    pub title: String,
    pub category: String,
    /// The day, month or year the incident is dated; none when nobody knows.
    pub date: Option<String>,
    pub job_id: Option<i32>,
}

/// The date column of a record that may be dated to a month, a year or not at
/// all: the day of an exact date, the month or year of a coarse one, and none
/// for an unknown date.
fn event_date_label(at: Option<EventDate>) -> Option<String> {
    at.map(|at| match at {
        EventDate::Exact(at) => date_label(at.day()),
        coarse => coarse.to_string(),
    })
}

/// What is waiting on one vehicle, as its Open work page lists it.
pub struct WaitingRows {
    /// The odometer reading the maintenance was judged against.
    pub judged_at: String,
    pub due: Vec<DueRow>,
    /// Says how many due items are left out, when any are.
    pub due_note: Option<String>,
    pub jobs: Vec<WaitingJobRow>,
    pub recalls: Vec<RecallRow>,
    /// Says how many open recalls are left out, when any are.
    pub recalls_note: Option<String>,
    pub incidents: Vec<IncidentRow>,
    /// Says how many open incidents are left out, when any are.
    pub incidents_note: Option<String>,
}

// The maintenance that is overdue or due soon, as a row each.
fn due_rows(w: &Waiting) -> Vec<DueRow> {
    w.maintenance
        .iter()
        .map(|m| DueRow {
            name: m.name.clone(),
            status: Tag::of(m.status),
            due_at: reminders::due_at(m.due_at_miles, m.due_at_date),
            how_far: m.how_far.clone(),
            last_done: m.last_done.map(date_label),
            job_id: m.job_id,
        })
        .collect()
}

impl From<&Waiting> for WaitingRows {
    fn from(w: &Waiting) -> Self {
        Self {
            judged_at: reminders::judged_at(w.estimated_mileage, w.mileage_is_estimate),
            due_note: booked_note(w.maintenance_booked),
            recalls_note: booked_note(w.recalls_booked),
            incidents_note: booked_note(w.incidents_booked),
            due: due_rows(w),
            jobs: w
                .jobs
                .iter()
                .map(|j| WaitingJobRow {
                    id: j.id,
                    title: j.title.clone(),
                    revisit: j
                        .revisit_status
                        .filter(|status| status.is_due())
                        .map(Tag::of),
                    estimate: j.est_cost_cents.map(format_cents),
                    needs_open: j.needs_open,
                })
                .collect(),
            recalls: w
                .recalls
                .iter()
                .map(|r| RecallRow {
                    title: r.title.clone(),
                    campaign: r.campaign_number.clone(),
                    line_note: r.searched_model.as_deref().map(recall::line_note),
                    job_id: r.job_id,
                })
                .collect(),
            incidents: w
                .incidents
                .iter()
                .map(|i| IncidentRow {
                    title: i.title.clone(),
                    category: vocab_label(i.category),
                    date: event_date_label(i.occurred_at),
                    job_id: i.job_id,
                })
                .collect(),
        }
    }
}

/// A list of a car's Open work page that has no row, as the page's closing
/// panel names it.
pub struct EmptyList {
    /// The element id the list is linked by, whether or not it has rows.
    pub id: &'static str,
    pub label: &'static str,
    pub sentence: &'static str,
    /// What the list's head would say beside its count.
    pub notes: Vec<String>,
}

impl EmptyList {
    fn new(id: &'static str, label: &'static str, sentence: &'static str) -> Self {
        Self {
            id,
            label,
            sentence,
            notes: Vec::new(),
        }
    }

    // A list that leaves out items whose job is on an appointment says so,
    // because its plain sentence would read as if nothing were open.
    fn booked(
        id: &'static str,
        label: &'static str,
        sentence: &'static str,
        note: Option<&String>,
    ) -> Self {
        match note {
            Some(note) => Self {
                notes: vec![note.clone()],
                ..Self::new(id, label, "None waiting for an appointment.")
            },
            None => Self::new(id, label, sentence),
        }
    }
}

/// The lists of a car's Open work page that have no row, in the page's
/// order. The to-dos are never among them, because their panel holds the add
/// form.
pub fn empty_lists(w: &WaitingRows, appointments: &[HomeAppointmentRow]) -> Vec<EmptyList> {
    let mut maintenance = EmptyList::booked(
        "maintenance",
        "Maintenance due",
        "No maintenance is due.",
        w.due_note.as_ref(),
    );
    maintenance.notes.push(format!("Judged at {}", w.judged_at));
    let lists = [
        (w.due.is_empty(), maintenance),
        (
            w.jobs.is_empty(),
            EmptyList::new(
                "jobs",
                "Jobs not scheduled",
                "No jobs waiting for an appointment.",
            ),
        ),
        (
            w.recalls.is_empty(),
            EmptyList::booked(
                "recalls",
                "Open recalls",
                "No open recalls.",
                w.recalls_note.as_ref(),
            ),
        ),
        (
            w.incidents.is_empty(),
            EmptyList::booked(
                "incidents",
                "Open incidents",
                "No open incidents.",
                w.incidents_note.as_ref(),
            ),
        ),
        (
            appointments.is_empty(),
            EmptyList::new("appointments", "Appointments", "No open appointments."),
        ),
    ];
    lists
        .into_iter()
        .filter_map(|(empty, list)| empty.then_some(list))
        .collect()
}

/// Capitalizes the first letter, as the stage and status tags read.
pub fn sentence_case(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map_or_default(|c| c.to_uppercase().chain(chars).collect())
}

// A vocabulary value as a page prints it, such as "Third party".
fn vocab_label(value: impl Vocabulary) -> String {
    sentence_case(&value.as_str().replace('_', " "))
}

fn stage_text(stage: Stage) -> &'static str {
    match stage {
        Stage::Undecided => "Undecided",
        Stage::ToOrder => "To order",
        Stage::ShopSupplies => "Shop supplies",
        Stage::Ordered => "Ordered",
        Stage::Received => "Received",
        Stage::Installed => "Installed",
    }
}

/// What a need card is built from besides the need itself.
#[derive(Clone, Copy)]
pub struct CardContext<'a> {
    pub vid: i32,
    pub back: &'a str,
    pub today: &'a str,
    pub failure: Option<&'a Failure>,
    /// The need whose details start open, from the `open` query value.
    pub open: Option<i32>,
}

// Splits the need's notes into the missing-decision note, which the row shows
// as a pill, and the notes it prints as sentences.
fn split_notes(view: &NeedView) -> (Vec<String>, Vec<String>) {
    view.notes
        .iter()
        .cloned()
        .partition(|n| n == checklist::NO_DECISION_NOTE)
}

// Every option of the need in id order, the chosen one included, with the
// selected one checked.
fn option_cards(view: &NeedView, selected: Option<i32>) -> Vec<OptionCard> {
    let mut all: Vec<&need_option::Model> = view.chosen.iter().chain(&view.other_options).collect();
    all.sort_by_key(|o| o.id);
    all.into_iter()
        .map(|o| OptionCard::new(o, Some(o.id) == selected))
        .collect()
}

/// Builds the card of one need. `failure` applies when it names this need.
pub fn need_card(view: &NeedView, job_status: JobStatus, ctx: &CardContext<'_>) -> NeedCard {
    let need = &view.need;
    let failure = ctx.failure.filter(|f| f.target == Target::Need(need.id));
    let typed = |key: &str| failure.and_then(|f| f.value(key));
    let supplier = need.supplied_by.map(Supplier::as_str);
    let approach = need.approach.map(Approach::as_str);

    let selected: Option<i32> = match typed("option_id") {
        Some(text) => text.parse().ok(),
        None => need.chosen_option_id,
    };
    let options = option_cards(view, selected);
    let chosen = view.chosen.as_ref().map(|o| OptionCard::new(o, true));

    let stage = view.stage;
    let (undecided, stage_kind) = stage_look(view, job_status);
    let several = need.quantity > 1;
    let order = OrderValues {
        seller: typed("seller")
            .map(str::to_owned)
            .or_else(|| chosen.as_ref().and_then(|c| c.seller.clone()))
            .unwrap_or_default(),
        date: typed("purchase_date").map_or_else(|| ctx.today.to_owned(), str::to_owned),
        cost: typed("cost")
            .map(str::to_owned)
            .or_else(|| {
                view.chosen
                    .as_ref()
                    .and_then(|c| need::order_cost_cents(need, c))
                    .map(format_cents)
            })
            .unwrap_or_default(),
        cost_label: if several {
            format!("Price for {}", need.quantity)
        } else {
            "Price".to_owned()
        },
        unit_note: chosen
            .as_ref()
            .and_then(|c| c.price.as_ref())
            .filter(|_| several)
            .map(|unit| format!("{} \u{d7} {unit}", need.quantity)),
        order_ref: typed("order_ref").unwrap_or_default().to_owned(),
    };

    let (unrecorded, notes) = split_notes(view);
    let mut status_line = checklist::need_detail(view, job_status);
    if !options.is_empty() {
        status_line = format!("{status_line}, {}", view.options_note());
    }
    NeedCard {
        vid: ctx.vid,
        id: need.id,
        name: need.name.clone(),
        quantity: several.then(|| format!("\u{d7} {}", need.quantity)),
        status_line,
        back: ctx.back.to_owned(),
        undecided,
        stage_kind,
        stage_text: stage_text(stage),
        staged: None,
        open: failure.is_some() || ctx.open == Some(need.id),
        none_checked: !options.iter().any(|o| o.checked),
        // A shop-supplied need holds a reason with no chosen option, so it
        // takes one even with no researched options.
        can_decide: view.part.is_none()
            && (!options.is_empty() || need.supplied_by == Some(Supplier::Shop)),
        linked: LinkedPart::of(view),
        chosen,
        options,
        supplier_choices: choices::<Supplier>(typed("supplied_by").or(supplier)),
        approach_choices: choices::<Approach>(typed("approach").or(approach)),
        supplier_kind: supplier.map(sentence_case),
        approach_kind: approach.map(sentence_case),
        decision_reason: need.decision_reason.clone(),
        stored_reason: need.decision_reason.clone().unwrap_or_default(),
        // The return form also has a `reason` input, so only a failed
        // decision brings back what was typed here.
        reason_value: typed("reason")
            .filter(|_| failure.is_some_and(|f| f.form == "decide"))
            .map(str::to_owned)
            .or_else(|| need.decision_reason.clone())
            .unwrap_or_default(),
        purchase: view.purchase_summary.clone(),
        kit: kit_items(view),
        notes,
        no_decision: !unrecorded.is_empty(),
        order,
        return_reason: if failure.is_some_and(|f| f.form == "return") {
            typed("reason").unwrap_or_default().to_owned()
        } else {
            String::new()
        },
        option_was_wrong: typed("option_was_wrong").is_some(),
        can_order: stage.can_order(),
        can_receive: stage.can_receive(),
        can_unreceive: stage.can_unreceive(),
        can_return: stage.has_unfitted_part(),
        error: failure.map(|f| FormError {
            form: f.form,
            message: f.message.clone(),
            field: f.field,
        }),
    }
}

/// One choice of a select: the value it posts, its words, and whether it is
/// the one shown.
#[derive(Clone)]
pub struct Choice {
    pub value: &'static str,
    pub label: String,
    pub selected: bool,
}

/// The choices of a select over `V`, with "Not decided" first. `current` is
/// the text the owner sent when the form failed, else the stored value.
fn choices<V: Vocabulary>(current: Option<&str>) -> Vec<Choice> {
    let current = current.unwrap_or_default();
    let blank = std::iter::once(("", NOT_DECIDED.to_owned()));
    let listed = V::ALL
        .iter()
        .map(|v| (v.as_str(), sentence_case(v.as_str())));
    blank
        .chain(listed)
        .map(|(value, label)| Choice {
            value,
            label,
            selected: value == current,
        })
        .collect()
}

// Whether a need's row reads as undecided, and its stage pill's kind. A need
// still open on a done or dropped job asks nothing of the owner, so it is
// neither undecided nor a pill that asks for something.
fn stage_look(view: &NeedView, job_status: JobStatus) -> (bool, &'static str) {
    if checklist::open_on_closed_job(view, job_status) {
        return (false, PillKind::Plain.class());
    }
    (
        view.stage == Stage::Undecided,
        PillKind::of_stage(view.stage).class(),
    )
}

/// Builds the card of a job from its view.
pub fn job_card(job: &JobView, ctx: &CardContext<'_>) -> JobCard {
    let needs: Vec<NeedCard> = job
        .needs
        .iter()
        .map(|n| need_card(n, job.job.status, ctx))
        .collect();
    let open = job.open_needs();
    JobCard {
        vid: ctx.vid,
        id: job.job.id,
        title: job.job.title.clone(),
        status_kind: PillKind::of_job(job.job.status).class(),
        status_text: sentence_case(job.job.status.as_str()),
        open: Count::new(open, "need open", "needs open"),
        needs,
        completed_by: job
            .completed_by
            .as_ref()
            .map(|s| ServiceLink::new(ctx.vid, s)),
    }
}

// The link that opens `need`'s row at the form named by the fragment suffix
// `form`. It names the page's own path, because a failed write shows the
// page at the form's address, where a bare `?open=` would lead.
fn go_to(need: &NeedCard, back: &str, form: &'static str, label: &'static str) -> Next {
    Next::Go(Go {
        href: format!("{back}?open=need-{id}#need-{id}{form}", id = need.id),
        label,
        form,
    })
}

fn next_to_decide(need: &NeedCard, back: &str) -> Next {
    if need.chosen.is_some() {
        go_to(need, back, SUPPLIER_FORM, "Set the supplier")
    } else if need.options.is_empty() {
        Next::AskForOptions
    } else {
        go_to(need, back, "-decide", "Choose a part")
    }
}

// The cards of `rows` as a stage prints them, each with its job, its step
// sentence and the action `next` gives it.
fn staged_cards<'a>(
    rows: impl IntoIterator<Item = &'a StepRow>,
    cards: &HashMap<i32, &NeedCard>,
    back: &str,
    next: fn(&NeedCard, &str) -> Next,
) -> Vec<NeedCard> {
    rows.into_iter()
        .filter_map(|row| {
            let mut need = (*cards.get(&row.need_id)?).clone();
            need.staged = Some(Staged {
                job_title: row.job_title.clone(),
                step: row.detail.clone(),
                next: next(&need, back),
            });
            Some(need)
        })
        .collect()
}

/// Splits a checklist into the groups the appointment page prints.
pub fn steps(list: &Checklist, jobs: &[JobCard], ctx: &CardContext<'_>) -> Steps {
    let cards: HashMap<i32, &NeedCard> = jobs
        .iter()
        .flat_map(|j| &j.needs)
        .map(|n| (n.id, n))
        .collect();
    let back = ctx.back;
    let steps = &list.next_steps;
    // The checklist's done group holds three things the page tells apart: a
    // part on the car, a need of a finished job whose part is not on the car
    // (the shop supplied it, or it was never fitted), and a part that waits
    // for the shop.
    let finished_jobs: HashSet<i32> = list
        .jobs
        .iter()
        .filter(|j| j.job.status == JobStatus::Done)
        .map(|j| j.job.id)
        .collect();
    let done = |keep: fn(&StepRow, bool) -> bool| {
        let rows = steps
            .done
            .iter()
            .filter(|r| keep(r, finished_jobs.contains(&r.job_id)));
        staged_cards(rows, &cards, back, |_, _| Next::Nothing)
    };
    let stage = |id, title, waits_on_owner, needs: Vec<NeedCard>| StagePanel {
        id,
        title,
        waits_on_owner,
        needs,
    };
    let stages = [
        stage(
            "g-decide",
            "To decide",
            true,
            staged_cards(&steps.decide, &cards, back, next_to_decide),
        ),
        stage(
            "g-order",
            "To order",
            true,
            staged_cards(&steps.order, &cards, back, |n, b| {
                go_to(n, b, "", "Mark ordered")
            }),
        ),
        stage(
            "g-arriving",
            "Arriving",
            false,
            staged_cards(&steps.arriving, &cards, back, |n, b| {
                go_to(n, b, "", "Mark received")
            }),
        ),
        stage(
            "g-ready",
            "Ready for the shop",
            false,
            done(|r, finished| !finished && r.stage != Stage::Installed),
        ),
        stage(
            "g-fitted",
            "Fitted",
            false,
            done(|r, _| r.stage == Stage::Installed),
        ),
        stage(
            "g-finished",
            "On finished jobs",
            false,
            done(|r, finished| finished && r.stage != Stage::Installed),
        ),
    ]
    .into_iter()
    .filter(|s| !s.needs.is_empty())
    .collect();

    // A missing decision is a fact about the record that the need's own row
    // states, so the group keeps to what could go wrong at the shop.
    let check = list
        .checks
        .iter()
        .filter(|c| c.note != checklist::NO_DECISION_NOTE)
        .map(|c| CheckRow {
            need_id: c.need_id,
            name: c.need_name.clone(),
            note: c.note.clone(),
            job_title: c.job_title.clone(),
        })
        .collect();

    let todo_card = |t: &todo::Model| TodoCard::of(ctx.vid, ctx.back, t);
    Steps {
        check,
        stages,
        todos: list.next_steps.todos.iter().map(todo_card).collect(),
        done_todos: list
            .todos
            .iter()
            .filter(|t| t.done_on.is_some())
            .map(todo_card)
            .collect(),
    }
}

/// What identifies the car, under the work sheet's heading.
pub struct SheetCar {
    /// The year, make, model and trim on one line.
    pub description: Option<String>,
    /// Each detail the vehicle has, as a label and its value.
    pub facts: Vec<(&'static str, String)>,
}

/// The symptom a job on the work sheet answers.
pub struct SymptomCard {
    pub title: String,
    pub description: Option<String>,
}

/// One job on the work sheet.
pub struct SheetJobCard {
    pub title: String,
    /// One symptom for each unresolved incident the job addresses that is
    /// not a note.
    pub symptoms: Vec<SymptomCard>,
    /// The job's notes for the shop.
    pub notes: Option<String>,
    pub owner: Vec<SheetLineCard>,
    pub shop: Vec<SheetLineCard>,
}

/// One part line on the work sheet.
pub struct SheetLineCard {
    /// The part's name, with " × N" when more than one is needed.
    pub text: String,
    /// The manufacturer and part number, printed apart from the name.
    pub label: Option<String>,
    /// The part's notes, such as install instructions.
    pub notes: Option<String>,
    /// The items inside a kit the owner brings.
    pub contents: Vec<KitItemCard>,
}

// The linked kit's items, in print order; none when the need has no part or
// the part is not a kit.
fn kit_items(view: &NeedView) -> Vec<KitItemCard> {
    view.part
        .as_ref()
        .map_or_else(Vec::new, |p| kit_cards(&p.contents))
}

// A kit's items, in print order.
fn kit_cards(contents: &[part_content::Model]) -> Vec<KitItemCard> {
    contents
        .iter()
        .map(|item| {
            KitItemCard::new(
                &item.name,
                item.quantity,
                part_svc::label(item.manufacturer.as_deref(), item.part_number.as_deref()),
            )
        })
        .collect()
}

/// One item inside a kit, on the work sheet, a need's row or a service's part.
#[derive(Clone)]
pub struct KitItemCard {
    /// The item's name, with " × N" when the kit holds more than one.
    pub text: String,
    pub label: Option<String>,
}

impl KitItemCard {
    fn new(name: &str, quantity: i32, label: Option<String>) -> Self {
        KitItemCard {
            text: count_text(name, quantity),
            label,
        }
    }
}

fn count_text(name: &str, quantity: i32) -> String {
    if quantity > 1 {
        format!("{name} \u{d7} {quantity}")
    } else {
        name.to_owned()
    }
}

/// A need the work sheet leaves off until the owner settles it.
pub struct UnsettledRow {
    pub need_id: i32,
    pub name: String,
    pub job_title: String,
    pub detail: String,
    /// The need on its job's page, where it is decided.
    pub decide_href: String,
    pub error: Option<String>,
}

/// The sheet's heading: the vehicle, then the shop and the date when the
/// appointment has them.
pub fn sheet_heading(sheet: &WorkSheet) -> String {
    let mut parts = vec![sheet.vehicle.clone()];
    parts.extend(sheet.shop.as_ref().map(|s| s.name.clone()));
    parts.extend(sheet.date.map(date_label));
    parts.join(" \u{2014} ")
}

pub fn sheet_car(sheet: &WorkSheet) -> SheetCar {
    let facts = [
        ("VIN", sheet.vin.clone()),
        ("Plate", sheet.license_plate.clone()),
        ("Odometer", sheet.odometer_text()),
    ];
    SheetCar {
        description: sheet.vehicle_description.clone(),
        facts: facts
            .into_iter()
            .filter_map(|(label, value)| Some((label, value?)))
            .collect(),
    }
}

pub fn sheet_jobs(sheet: &WorkSheet) -> Vec<SheetJobCard> {
    let card = |line: &SheetLine| SheetLineCard {
        text: count_text(&line.name, line.quantity),
        label: line.label.clone(),
        notes: line.notes.clone(),
        contents: line
            .contents
            .iter()
            .map(|item| KitItemCard::new(&item.name, item.quantity, item.label.clone()))
            .collect(),
    };
    sheet
        .jobs
        .iter()
        .map(|job| SheetJobCard {
            title: job.title.clone(),
            symptoms: job
                .symptoms
                .iter()
                .map(|s| SymptomCard {
                    title: s.title.clone(),
                    description: s.description.clone(),
                })
                .collect(),
            notes: job.notes.clone(),
            owner: job.owner_supplies.iter().map(card).collect(),
            shop: job.shop_supplies.iter().map(card).collect(),
        })
        .collect()
}

pub fn unsettled_rows(sheet: &WorkSheet, vid: i32, failure: Option<&Failure>) -> Vec<UnsettledRow> {
    sheet
        .unsettled
        .iter()
        .map(|u| UnsettledRow {
            need_id: u.need_id,
            name: u.name.clone(),
            job_title: u.job_title.clone(),
            detail: u.detail.clone(),
            decide_href: format!(
                "{}?open=need-{id}#need-{id}",
                crate::pages::job_path(vid, u.job_id),
                id = u.need_id
            ),
            error: failure
                .filter(|f| f.target == Target::Need(u.need_id))
                .map(|f| f.message.clone()),
        })
        .collect()
}

/// A shop's name linked to its page.
pub struct ShopLink {
    pub name: String,
    pub href: String,
}

impl ShopLink {
    /// The link to shop `id`, named `name`.
    pub fn new(id: i32, name: &str) -> Self {
        Self {
            name: name.to_owned(),
            href: crate::pages::shop_path(id),
        }
    }

    /// The link to the shop a record names, or `None` when it names no shop.
    pub fn of(shop: Option<&ShopRef>) -> Option<Self> {
        shop.map(|s| Self::new(s.id, &s.name))
    }
}

/// One shop as the shops page lists it.
pub struct ShopRow {
    pub link: ShopLink,
    pub address: Option<String>,
    pub services: u64,
    pub appointments: u64,
    /// The date of the newest service, when there is one.
    pub last_visit: Option<String>,
}

impl From<&ShopListing> for ShopRow {
    fn from(l: &ShopListing) -> Self {
        Self {
            link: ShopLink::new(l.shop.id, &l.shop.name),
            address: l.shop.address.clone(),
            services: l.service_count,
            appointments: l.appointment_count,
            last_visit: l.last_service_on.map(date_label),
        }
    }
}

/// A shop's own details, as the head of its page shows them.
pub struct ShopDetails {
    pub name: String,
    pub address: Option<String>,
    pub phone: Option<String>,
    pub website: Option<String>,
    /// True when the website is an `http` or `https` address, which the page
    /// shows as a link.
    pub website_is_link: bool,
    pub specialty: Option<String>,
    pub notes: Option<String>,
    /// The shop that ran the same premises before this one.
    pub before: Option<ShopLink>,
    /// The shops that name this one as their predecessor.
    pub after: Vec<ShopLink>,
}

impl ShopDetails {
    fn new(s: &shop::Model, links: &ShopLinks) -> Self {
        Self {
            name: s.name.clone(),
            address: s.address.clone(),
            phone: s.phone.clone(),
            website: s.website.clone(),
            website_is_link: s.website.as_deref().is_some_and(is_web_address),
            specialty: s.specialty.clone(),
            notes: s.notes.clone(),
            before: ShopLink::of(links.predecessor.as_ref()),
            after: links
                .successors
                .iter()
                .map(|s| ShopLink::new(s.id, &s.name))
                .collect(),
        }
    }
}

/// One service in a shop's history.
pub struct ShopServiceRow {
    /// The path of the service's page.
    pub href: String,
    pub date: String,
    pub vehicle: VehicleLink,
    pub description: Option<String>,
    /// The invoice's total, when the service records one.
    pub total: Option<String>,
    /// The owner's share of the total, when there is a total.
    pub paid: Option<String>,
}

/// One appointment of any status in a ledger of appointments.
pub struct AppointmentRow {
    pub href: String,
    pub purpose: String,
    /// The planned date, or on a car's History page the day the appointment
    /// was put away, as the shared layer words them, or its words for no date.
    pub when: String,
    pub dated: bool,
    pub status: Tag,
}

impl From<&appointment::AppointmentSummary> for AppointmentRow {
    fn from(s: &appointment::AppointmentSummary) -> Self {
        let a = &s.appointment;
        Self {
            href: crate::pages::appointment_path(a.vehicle_id, a.id),
            purpose: a.purpose.clone(),
            when: appointment::when(a.planned_date),
            dated: a.planned_date.is_some(),
            status: Tag::of_phase(s.phase),
        }
    }
}

impl AppointmentRow {
    /// The row as a vehicle's history of appointments prints it, with the
    /// day that history orders it by.
    fn in_history(s: &appointment::AppointmentSummary) -> Self {
        Self {
            when: s.history_when(),
            dated: s.history_day().is_some(),
            ..Self::from(s)
        }
    }
}

/// One appointment in a shop's history.
pub struct ShopAppointmentRow {
    pub row: AppointmentRow,
    pub vehicle: VehicleLink,
}

/// One appointment on a car's History page.
pub struct VehicleAppointmentRow {
    pub row: AppointmentRow,
    pub shop: Option<ShopLink>,
}

/// The rows and totals of a shop's page.
pub struct ShopPageView {
    pub details: ShopDetails,
    pub total: String,
    pub paid: String,
    pub services: Vec<ShopServiceRow>,
    pub appointments: Vec<ShopAppointmentRow>,
}

impl From<&ShopHistory> for ShopPageView {
    fn from(h: &ShopHistory) -> Self {
        Self {
            details: ShopDetails::new(&h.shop, &h.links),
            total: format_cents(h.total_cost_cents),
            paid: format_cents(h.out_of_pocket_cents),
            services: h
                .services
                .iter()
                .map(|s| ShopServiceRow {
                    href: crate::pages::service_path(s.vehicle_id, s.id),
                    date: date_label(s.service_date),
                    vehicle: VehicleLink::new(s.vehicle_id, &s.vehicle_name),
                    description: s.description.clone(),
                    total: s.total_cost_cents.map(format_cents),
                    paid: s.out_of_pocket_cents.map(format_cents),
                })
                .collect(),
            appointments: h
                .appointments
                .iter()
                .map(|a| ShopAppointmentRow {
                    row: AppointmentRow::from(&a.summary),
                    vehicle: VehicleLink::new(a.summary.appointment.vehicle_id, &a.vehicle_name),
                })
                .collect(),
        }
    }
}

/// One line of a service's invoice.
pub struct ServiceLineRow {
    pub description: String,
    pub kind: String,
    /// Who paid for the line, when someone other than the owner paid for it
    /// or for the service.
    pub paid_by: Option<String>,
    /// The stored quantity and unit cost, such as `5 × $9.00`.
    pub quantity: Option<String>,
    pub cost: Option<String>,
}

// A line's quantity and unit cost as stored, side by side: `5 × $9.00`,
// `× 5` with no unit cost, or `$9.00 each` with no quantity.
fn line_quantity(quantity: Option<f64>, unit_cost_cents: Option<i32>) -> Option<String> {
    match (quantity, unit_cost_cents.map(format_cents)) {
        (Some(q), Some(unit)) => Some(format!("{q} \u{d7} {unit}")),
        (Some(q), None) => Some(format!("\u{d7} {q}")),
        (None, Some(unit)) => Some(format!("{unit} each")),
        (None, None) => None,
    }
}

/// A job's title linked to its page.
pub struct JobLink {
    pub title: String,
    pub href: String,
}

impl JobLink {
    fn new(vid: i32, id: i32, title: &str) -> Self {
        Self {
            title: title.to_owned(),
            href: crate::pages::job_path(vid, id),
        }
    }
}

/// One part a service installed.
pub struct ServicePartRow {
    pub name: String,
    /// The manufacturer and part number.
    pub label: Option<String>,
    /// The items inside the part when it is a kit.
    pub kit: Vec<KitItemCard>,
}

/// One recall a service performed.
pub struct ServiceRecallRow {
    pub title: String,
    pub campaign: Option<String>,
    /// Says the recall was listed for a model line, when it was.
    pub line_note: Option<String>,
}

/// A service's date linked to that service's page.
pub struct ServiceLink {
    pub date: String,
    pub href: String,
}

impl ServiceLink {
    fn new(vid: i32, service: &ServiceRef) -> Self {
        Self {
            date: date_label(service.service_date),
            href: crate::pages::service_path(vid, service.id),
        }
    }
}

/// One incident a service resolved or noticed.
pub struct ServiceIncidentRow {
    pub title: String,
    pub category: String,
    pub status: Tag,
    /// The service at the other end of the incident: the one that noticed an
    /// incident this service resolved, or the one that resolved an incident
    /// this service noticed. It is `None` when that service is this one.
    pub other: Option<ServiceLink>,
}

impl ServiceIncidentRow {
    fn new(vid: i32, service_id: i32, incident: &IncidentRef) -> Self {
        let (kind, text) = if incident.resolved {
            (PillKind::Ok, "Resolved")
        } else {
            (PillKind::Plain, "Open")
        };
        Self {
            title: incident.title.clone(),
            category: vocab_label(incident.category),
            status: Tag {
                kind: kind.class(),
                text: text.to_owned(),
            },
            other: incident
                .other_service
                .as_ref()
                .filter(|s| s.id != service_id)
                .map(|s| ServiceLink::new(vid, s)),
        }
    }
}

/// The head and the rows of a service's page.
pub struct ServicePageView {
    /// The service's description, or "Service" when it has none or a blank one.
    pub title: String,
    pub vehicle: VehicleLink,
    /// The service's day, or its first and last day when they differ.
    pub date: String,
    pub shop: Option<ShopLink>,
    /// True for a service the owner performed, which names no shop.
    pub self_performed: bool,
    pub odometer: Option<String>,
    /// The kind of document the service came from, such as "Work order".
    pub document: Option<String>,
    pub invoice: Option<String>,
    /// Who paid for the service, when it was not the owner.
    pub paid_by: Option<String>,
    pub payer_note: Option<String>,
    pub parts_cost: Option<String>,
    pub labor_cost: Option<String>,
    pub total: Option<String>,
    /// The total the document prints as an estimate. It is no total.
    pub estimate: Option<String>,
    pub lines_total: Option<String>,
    /// The owner's share of the total.
    pub paid: Option<String>,
    /// What others paid of the total, when they paid anything.
    pub covered: Option<String>,
    pub lines_note: Option<String>,
    pub notes: Option<String>,
    pub lines: Vec<ServiceLineRow>,
    pub jobs: Vec<JobLink>,
    pub quotes: Vec<JobLink>,
    pub parts: Vec<ServicePartRow>,
    /// The names of the schedule items the service counts toward.
    pub schedule: Vec<String>,
    pub recalls: Vec<ServiceRecallRow>,
    pub resolved: Vec<ServiceIncidentRow>,
    pub noticed: Vec<ServiceIncidentRow>,
    /// The wear readings the service took, in the order they were recorded.
    pub wear: Vec<WearReadingRow>,
}

impl ServicePageView {
    /// True when the service recorded anything beside its lines: a job, a
    /// quote, a part, a schedule item, a recall, an incident or a wear
    /// reading.
    pub fn has_work(&self) -> bool {
        !(self.jobs.is_empty()
            && self.quotes.is_empty()
            && self.parts.is_empty()
            && self.schedule.is_empty()
            && self.recalls.is_empty()
            && self.resolved.is_empty()
            && self.noticed.is_empty()
            && self.wear.is_empty())
    }
}

// Who paid, as a line or the head prints it. The owner reads "You", as in
// "You paid".
fn payer_label(payer: Payer) -> String {
    match payer {
        Payer::Owner => "You".to_owned(),
        other => vocab_label(other),
    }
}

// A service's day, or its first and last day when they differ.
fn service_dates(r: &service_record::Model) -> String {
    match r.end_date {
        Some(end) if end != r.service_date => {
            format!("{} to {}", date_label(r.service_date), date_label(end))
        }
        _ => date_label(r.service_date),
    }
}

impl From<&ServiceDetail> for ServicePageView {
    fn from(d: &ServiceDetail) -> Self {
        let s = &d.service;
        let r = &s.record;
        let vid = r.vehicle_id;
        let covered_service = r.paid_by.is_covered();
        let job_links = |jobs: &[WorkItemRef]| {
            jobs.iter()
                .map(|j| JobLink::new(vid, j.id, &j.title))
                .collect()
        };
        let incidents = |refs: &[IncidentRef]| {
            refs.iter()
                .map(|i| ServiceIncidentRow::new(vid, r.id, i))
                .collect()
        };
        Self {
            title: r
                .description
                .as_deref()
                .and_then(trim_to_none)
                .unwrap_or_else(|| "Service".to_owned()),
            vehicle: VehicleLink::new(vid, &d.vehicle_name),
            date: service_dates(r),
            shop: ShopLink::of(s.shop.as_ref()),
            self_performed: r.performed_by == Performer::Owner,
            odometer: r.mileage.map(|miles| reminders::judged_at(miles, false)),
            document: r.document_kind.map(vocab_label),
            invoice: r.invoice_ref.clone(),
            paid_by: covered_service.then(|| payer_label(r.paid_by)),
            payer_note: r.payer_note.clone(),
            parts_cost: r.parts_cost_cents.map(format_cents),
            labor_cost: r.labor_cost_cents.map(format_cents),
            total: r.total_cost_cents.map(format_cents),
            estimate: r.estimated_total_cents.map(format_cents),
            lines_total: s.lines_total_cents.map(format_cents),
            paid: d.out_of_pocket_cents.map(format_cents),
            covered: d.covered_cents.filter(|c| *c > 0).map(format_cents),
            lines_note: d.lines_note.clone(),
            notes: r.notes.clone(),
            lines: s
                .line_items
                .iter()
                .map(|l| ServiceLineRow {
                    description: l.description.clone(),
                    kind: vocab_label(l.work_kind),
                    paid_by: (!r.states_share()
                        && (covered_service || l.effective_paid_by.is_covered()))
                    .then(|| payer_label(l.effective_paid_by)),
                    quantity: line_quantity(l.quantity, l.unit_cost_cents),
                    cost: l.cost_cents.map(format_cents),
                })
                .collect(),
            jobs: job_links(&s.completed_work_items),
            quotes: job_links(&s.quoted_work_items),
            parts: s
                .parts
                .iter()
                .map(|p| ServicePartRow {
                    name: p.part.name.clone(),
                    label: part_svc::label(
                        p.part.manufacturer.as_deref(),
                        p.part.part_number.as_deref(),
                    ),
                    kit: kit_cards(&p.contents),
                })
                .collect(),
            schedule: d.schedule_items.iter().map(|i| i.name.clone()).collect(),
            recalls: s
                .performed_recalls
                .iter()
                .map(|c| ServiceRecallRow {
                    title: c.title.clone(),
                    campaign: c.campaign_number.clone(),
                    line_note: c.searched_model.as_deref().map(recall::line_note),
                })
                .collect(),
            resolved: incidents(&s.resolved_incidents),
            noticed: incidents(&s.noticed_incidents),
            wear: s.wear_readings.iter().map(Into::into).collect(),
        }
    }
}

/// A vehicle's name linked to one of its pages.
pub struct VehicleLink {
    pub name: String,
    pub href: String,
}

impl VehicleLink {
    /// The link to the Open work page of vehicle `id`, named `name`.
    pub fn new(id: i32, name: &str) -> Self {
        Self {
            name: name.to_owned(),
            href: crate::pages::vehicle_path(id),
        }
    }
}

/// One row of a table of figures: a cost summary's or a forecast's.
pub struct FigureRow {
    pub label: String,
    pub figure: Figure,
}

/// What a row of a table of figures prints beside its label.
pub enum Figure {
    /// An amount, with what it counts or covers when the row says so.
    Amount {
        note: Option<String>,
        amount: String,
    },
    /// A sentence in place of an amount.
    Sentence(String),
}

impl FigureRow {
    /// A row that prints an amount.
    fn amount(label: &str, note: Option<String>, amount: String) -> Self {
        Self {
            label: label.to_owned(),
            figure: Figure::Amount { note, amount },
        }
    }

    /// A row that prints a sentence in place of an amount.
    fn sentence(label: &str, sentence: String) -> Self {
        Self {
            label: label.to_owned(),
            figure: Figure::Sentence(sentence),
        }
    }
}

/// One recent record on a car's History page.
pub struct ActivityRow {
    /// The record's text, or none for an odometer reading with no notes,
    /// whose kind and odometer columns say everything it records.
    pub summary: Option<String>,
    /// The path of the record's page, which only a service has.
    pub href: Option<String>,
    pub kind: &'static str,
    pub odometer: Option<String>,
    /// The record's day, or an incident's month or year; none for an
    /// incident whose date nobody knows.
    pub date: Option<String>,
    pub total: Option<String>,
}

impl From<&ActivityItem> for ActivityRow {
    fn from(a: &ActivityItem) -> Self {
        let summary = Some(a.summary.clone());
        let (kind, summary, href) = match a.kind {
            ActivityKind::Service => (
                "Service",
                summary,
                Some(crate::pages::service_path(a.vehicle_id, a.id)),
            ),
            ActivityKind::Incident => ("Incident", summary, None),
            ActivityKind::Mileage => ("Odometer reading", a.reading_notes.clone(), None),
        };
        Self {
            summary,
            href,
            kind,
            odometer: a.mileage.map(|miles| reminders::judged_at(miles, false)),
            date: event_date_label(a.date),
            total: a.total_cost_cents.map(format_cents),
        }
    }
}

/// The figures of a vehicle's forecast.
pub struct BudgetLine {
    /// The panel's heading, such as `12-month forecast`.
    pub heading: String,
    /// The label of the total, such as `Next 12 months`.
    pub period: String,
    /// The total, written as a floor (`At least $650.00`) when it leaves out
    /// an item with no estimate.
    pub total: String,
    /// The total, its two parts, then a sentence for the items with no
    /// estimate and one for the planned jobs dated after the horizon, each
    /// when there are any. A job dated later does not make the total a floor.
    pub rows: Vec<FigureRow>,
}

impl BudgetLine {
    /// The figures of forecast `b`, or none when there is nothing to
    /// forecast.
    pub fn of(b: &BudgetForecast) -> Option<Self> {
        (!b.is_empty()).then(|| {
            let unpriced = b.unestimated_note();
            let months = b.horizon_months;
            let period = format!("Next {}", months_label(months));
            let total = format_cents(b.total_cents);
            let total = if unpriced.is_some() {
                format!("At least {total}")
            } else {
                total
            };
            let mut rows = vec![
                FigureRow::amount(&period, None, total.clone()),
                FigureRow::amount(
                    "Scheduled maintenance",
                    None,
                    format_cents(b.projected_maintenance_cents),
                ),
                FigureRow::amount("Planned work", None, format_cents(b.planned_work_cents)),
            ];
            rows.extend(unpriced.map(|n| FigureRow::sentence("Not in the total", n)));
            rows.extend(
                b.after_horizon_note()
                    .map(|n| FigureRow::sentence("Dated later", n)),
            );
            Self {
                heading: format!("{months}-month forecast"),
                period,
                total,
                rows,
            }
        })
    }
}

/// The next milestone service, as a car's Coming up page prints it.
pub struct MilestoneView {
    /// The milestone's name, such as `70k service`.
    pub name: String,
    /// Where it falls, such as `at 70,000 mi, around 2029-08-03`.
    pub when: String,
    /// The factory items first, then the others, then the factory items done
    /// recently.
    pub rows: Vec<MilestoneRow>,
    /// How many items are due by the milestone.
    pub due: usize,
    /// The page of the milestone, for a passed one.
    pub href: Option<String>,
}

/// One item of the next milestone.
pub struct MilestoneRow {
    pub name: String,
    pub status: Tag,
    pub due_at: String,
    /// `Factory` or `Not factory`.
    pub package: &'static str,
    pub last_done: Option<String>,
}

impl MilestoneView {
    /// The view of vehicle `vid`'s milestone `m`. Only a passed milestone
    /// links to its page, because a coming one has nothing to read back.
    pub fn of(vid: i32, m: &Milestone) -> Self {
        let row = |item: &milestone::MilestoneItem, package, status| MilestoneRow {
            name: item.name.clone(),
            status,
            due_at: reminders::due_at(item.due_at_miles, item.due_at_date),
            package,
            last_done: item.last_service.as_ref().map(milestone::last_done),
        };
        // An item not due yet is listed because it falls due by the mark.
        let by_mark = |status| match status {
            DueStatus::NotDue => Tag {
                kind: PillKind::Plain.class(),
                text: "By the mark".to_owned(),
            },
            due => Tag::of(due),
        };
        let done = || Tag {
            kind: PillKind::Ok.class(),
            text: "Done recently".to_owned(),
        };
        let rows = m
            .factory_items
            .iter()
            .map(|i| row(i, "Factory", by_mark(i.status)))
            .chain(
                m.other_items
                    .iter()
                    .map(|i| row(i, "Not factory", by_mark(i.status))),
            )
            .chain(m.done_recently.iter().map(|i| row(i, "Factory", done())))
            .collect();
        Self {
            name: m.name.clone(),
            when: milestone::when(m),
            rows,
            due: m.due_count(),
            href: m
                .passed
                .then(|| crate::pages::milestone_path(vid, m.mark_miles)),
        }
    }
}

/// One series of wear readings, as a car's Coming up page prints it.
pub struct WearRow {
    pub name: String,
    pub status: Tag,
    /// The newest reading with its day.
    pub latest: String,
    /// None when no limit is known.
    pub limit: Option<String>,
    /// How far the limit is, none when the series is not projected.
    pub how_far: Option<String>,
    pub due_on: Option<String>,
    /// Why the series is not projected, when it is not.
    pub note: Option<String>,
}

impl WearRow {
    /// The row for outlook `o` on the page's day `today`.
    pub fn of(o: &WearOutlook, today: NaiveDate) -> Self {
        // A series that is not judged is neither due nor fine, so its pill
        // says only that.
        let status = if o.is_judged() {
            Tag::of(o.status)
        } else {
            Tag {
                kind: PillKind::Plain.class(),
                text: "Not judged".to_owned(),
            }
        };
        Self {
            name: o.name(),
            status,
            latest: o.latest_text(),
            limit: o.limit_text(),
            how_far: o.miles_left_text(),
            due_on: o.due_on_from(today).map(date_label),
            note: o.note.clone(),
        }
    }
}

/// One wear reading on a car's History page or a service's page.
pub struct WearReadingRow {
    pub name: String,
    pub reading: String,
    /// The minimum the shop stated beside the reading.
    pub limit: Option<String>,
    /// The path of the page of the service that took the reading.
    pub service_href: Option<String>,
    pub odometer: Option<String>,
    pub date: String,
    pub notes: Option<String>,
}

impl From<&WearReading> for WearReadingRow {
    fn from(r: &WearReading) -> Self {
        Self {
            name: r.name(),
            reading: r.reading.text(),
            limit: r.limit.map(glovebox_shared::units::Measure::text),
            service_href: r
                .service_id
                .map(|id| crate::pages::service_path(r.vehicle_id, id)),
            odometer: r.odometer.map(|miles| reminders::judged_at(miles, false)),
            date: date_label(r.measured_on),
            notes: r.notes.clone(),
        }
    }
}

/// One of a car's warranties on its History page.
pub struct WarrantyRow {
    pub covers: String,
    pub granted_by: Option<String>,
    /// The bounds it ends at, such as `61,000 mi or 2030-12-01`.
    pub ends: String,
    /// How it reads on the page's day, such as `Ended at 50,000 mi`.
    pub reading: String,
    pub conditions: Option<String>,
}

impl From<&ListedWarranty> for WarrantyRow {
    fn from(w: &ListedWarranty) -> Self {
        Self {
            covers: w.row.covers.clone(),
            granted_by: w.row.granted_by.clone(),
            ends: w.bounds_text(),
            reading: w.reading_text(),
            conditions: w.row.conditions.clone(),
        }
    }
}

/// One change to a schedule item's interval on a car's History page.
pub struct IntervalChangeRow {
    pub name: String,
    pub date: String,
    /// The intervals before the change, such as `every 10,000 mi`.
    pub old: String,
    /// The intervals after the change.
    pub new: String,
    pub reason: Option<String>,
}

impl From<&IntervalChange> for IntervalChangeRow {
    fn from(c: &IntervalChange) -> Self {
        Self {
            name: c.schedule_item_name.clone(),
            date: date_label(c.change.changed_on),
            old: c.old_text(),
            new: c.new_text(),
            reason: c.change.reason.clone(),
        }
    }
}

/// One count on a car's card of the Garage page: a link to the list it
/// counts, whose text is the label and the number.
pub struct CountLink {
    pub label: &'static str,
    pub n: usize,
    /// The list the count links to, on one of the car's tabs.
    pub href: String,
    /// What the list's head says beside its count, when it leaves items out.
    pub note: Option<String>,
}

impl CountLink {
    fn new(label: &'static str, n: usize, href: String) -> Self {
        Self {
            label,
            n,
            href,
            note: None,
        }
    }

    fn noted(self, note: Option<String>) -> Self {
        Self { note, ..self }
    }
}

/// One car's card on the Garage page: its counts, its open appointments,
/// its milestone and its forecast.
pub struct CarCard {
    pub id: i32,
    pub car: VehicleLink,
    /// The year, make, model and trim on one line.
    pub description: Option<String>,
    /// The odometer reading the car's lists are judged at.
    pub judged_at: String,
    /// The maintenance that is overdue or due soon, as the car's Open work
    /// page lists it.
    pub due: Vec<DueRow>,
    /// Says how many due items are left out, when any are.
    pub due_note: Option<String>,
    /// The maintenance list of the car's Open work page.
    pub due_href: String,
    /// What is on no appointment, in the order of the table's columns: jobs,
    /// recalls, incidents, to-dos and the wear series that are overdue or
    /// due soon, which a car whose wear outlook has no series leaves out.
    pub counts: Vec<CountLink>,
    pub appointments: Vec<HomeAppointmentRow>,
    /// None for a car whose Coming up page shows no milestone.
    pub milestone: Option<MilestoneView>,
    /// The milestone panel of the car's Coming up page.
    pub milestone_href: String,
    /// None for a car whose Coming up page shows no forecast.
    pub budget: Option<BudgetLine>,
    /// The forecast panel of the car's Coming up page.
    pub budget_href: String,
}

impl CarCard {
    /// The card of the car `home` describes.
    pub fn of(home: &VehicleHome) -> Self {
        let vid = home.vehicle.id;
        let (open, coming) = (&home.open, &home.coming);
        let w = &open.waiting;
        let open_work = |list: &str| format!("{}#{list}", crate::pages::vehicle_path(vid));
        let coming_up = |panel: &str| format!("{}#{panel}", crate::pages::coming_up_path(vid));
        let mut counts = vec![
            CountLink::new("Jobs", w.jobs.len(), open_work("jobs")),
            CountLink::new("Recalls", w.recalls.len(), open_work("recalls"))
                .noted(booked_note(w.recalls_booked)),
            CountLink::new("Incidents", w.incidents.len(), open_work("incidents"))
                .noted(booked_note(w.incidents_booked)),
            CountLink::new("To-dos", open.todos.len(), open_work("todos")),
        ];
        if !coming.wear.is_empty() {
            counts.push(CountLink::new(
                "Wear due",
                wear::due_count(&coming.wear),
                coming_up("wear"),
            ));
        }
        Self {
            id: vid,
            car: VehicleLink::new(vid, &home.vehicle.name),
            description: vehicle_svc::description(&home.vehicle),
            judged_at: reminders::judged_at(w.estimated_mileage, w.mileage_is_estimate),
            due: due_rows(w),
            due_note: booked_note(w.maintenance_booked),
            due_href: open_work("maintenance"),
            counts,
            appointments: open.appointments.iter().map(Into::into).collect(),
            milestone: coming.milestone.as_ref().map(|m| MilestoneView::of(vid, m)),
            milestone_href: coming_up("milestone"),
            budget: BudgetLine::of(&coming.budget),
            budget_href: coming_up("forecast"),
        }
    }
}

/// One of the five pages a car's records are split over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    OpenWork,
    ComingUp,
    History,
    Parts,
    Costs,
}

impl Tab {
    const ALL: [Self; 5] = [
        Self::OpenWork,
        Self::ComingUp,
        Self::History,
        Self::Parts,
        Self::Costs,
    ];

    /// The tab's name, as its link and its page's heading print it.
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenWork => "Open work",
            Self::ComingUp => "Coming up",
            Self::History => "History",
            Self::Parts => "Parts",
            Self::Costs => "Costs",
        }
    }

    /// The path of the tab's page for vehicle `vid`.
    pub fn path(self, vid: i32) -> String {
        match self {
            Self::OpenWork => crate::pages::vehicle_path(vid),
            Self::ComingUp => crate::pages::coming_up_path(vid),
            Self::History => crate::pages::history_path(vid),
            Self::Parts => crate::pages::parts_path(vid),
            Self::Costs => crate::pages::costs_path(vid),
        }
    }

    /// Whether the car `head` describes has the tab. An archived car has only
    /// the tabs that read its records back.
    pub fn shown_for(self, head: &VehicleHead) -> bool {
        // Nothing is judged for a sold car.
        head.vehicle.archived_at.is_none()
            || matches!(self, Self::History | Self::Parts | Self::Costs)
    }
}

/// One tab's link in a car's strip.
pub struct TabLink {
    pub label: &'static str,
    pub href: String,
    /// True on the tab whose page this is.
    pub current: bool,
}

/// The strip every page of a car shows under the site header: the car, the
/// facts a shop asks for, each only when the car has it, and the car's tabs.
pub struct CarStrip {
    pub name: String,
    /// The year, make, model and trim on one line.
    pub description: Option<String>,
    pub vin: Option<String>,
    pub plate: Option<String>,
    /// The last logged reading with the day it was read.
    pub odometer: Option<String>,
    /// The projected mileage, marked as an estimate.
    pub estimate: Option<String>,
    /// The five tabs, or for an archived car the three that read its
    /// records back.
    pub tabs: Vec<TabLink>,
    /// The heading and browser title of the page when it is one of the tabs,
    /// such as `Demo GTI: Open work`.
    pub heading: Option<String>,
}

impl CarStrip {
    /// The strip of the car `head` describes, with `current` marked when the
    /// page is one of the car's tabs.
    pub fn of(head: &VehicleHead, current: Option<Tab>) -> Self {
        let v = &head.vehicle;
        let text = |value: &Option<String>| value.as_deref().and_then(trim_to_none);
        Self {
            name: v.name.clone(),
            description: head.description.clone(),
            vin: text(&v.vin),
            plate: text(&v.license_plate),
            odometer: head.odometer_text(),
            estimate: head.estimate_text(),
            tabs: Tab::ALL
                .into_iter()
                .filter(|tab| tab.shown_for(head))
                .map(|tab| TabLink {
                    label: tab.label(),
                    href: tab.path(v.id),
                    current: current == Some(tab),
                })
                .collect(),
            heading: current.map(|tab| format!("{}: {}", v.name, tab.label())),
        }
    }

    /// Whether the car has any of the facts the strip prints.
    pub fn has_facts(&self) -> bool {
        self.vin.is_some()
            || self.plate.is_some()
            || self.odometer.is_some()
            || self.estimate.is_some()
    }
}

/// The head and the rows of a car's History page.
pub struct CarHistoryView {
    /// What the head states about the car, as a label and its value: that it
    /// is archived, its sale, its color and its purchase.
    pub facts: Vec<(&'static str, String)>,
    /// Every warranty the car holds, in the order the shared list gives.
    pub warranties: Vec<WarrantyRow>,
    /// The path of the vehicle's printable service history.
    pub print_href: String,
    /// The path of the vehicle's printable disclosures.
    pub disclosures_href: String,
    pub activity: Vec<ActivityRow>,
    /// Every appointment, whatever its status, in the order the shared
    /// history gives.
    pub appointments: Vec<VehicleAppointmentRow>,
    /// The passed milestones the records can speak to, newest first.
    pub milestones: Vec<MilestoneLink>,
    /// Every wear reading, newest first.
    pub wear: Vec<WearReadingRow>,
    /// Every change to a schedule item's interval, newest first.
    pub interval_changes: Vec<IntervalChangeRow>,
}

impl CarHistoryView {
    /// The History page of the car `head` describes, over its records `r`.
    pub fn new(head: &VehicleHead, r: &VehicleRecords) -> Self {
        let v = &head.vehicle;
        let miles = |value: Option<i32>| value.map(|m| reminders::judged_at(m, false));
        let facts = [
            ("Garage", v.archived_at.map(|_| "Archived".to_owned())),
            ("Sold", v.sold_date.map(date_label)),
            ("Sold at", miles(v.sold_mileage)),
            ("Color", v.color.as_deref().and_then(trim_to_none)),
            ("Purchased", v.purchase_date.map(date_label)),
            ("Purchased at", miles(v.purchase_mileage)),
        ];
        Self {
            facts: facts
                .into_iter()
                .filter_map(|(label, value)| Some((label, value?)))
                .collect(),
            warranties: r.warranties.iter().map(Into::into).collect(),
            print_href: crate::pages::history_print_path(v.id),
            disclosures_href: crate::pages::disclosures_print_path(v.id),
            activity: r.recent_activity.iter().map(Into::into).collect(),
            appointments: r
                .appointments
                .iter()
                .map(|s| VehicleAppointmentRow {
                    row: AppointmentRow::in_history(s),
                    shop: ShopLink::of(s.shop.as_ref()),
                })
                .collect(),
            milestones: r
                .passed_marks
                .iter()
                .map(|mark| MilestoneLink::new(v.id, *mark))
                .collect(),
            wear: r.wear_readings.iter().map(Into::into).collect(),
            interval_changes: r.interval_changes.iter().map(Into::into).collect(),
        }
    }
}

/// The figures of a car's Costs page, or none for a vehicle with no service
/// and no part.
pub fn cost_rows(c: &CostSummary) -> Vec<FigureRow> {
    if c.service_count == 0 && c.part_count == 0 {
        return Vec::new();
    }
    let row = |label, note, cents: i64| FigureRow::amount(label, note, format_cents(cents));
    let services = Count::new(c.service_count, "service", "services");
    let mut rows = vec![
        row("Total spent", None, c.total_cost_cents),
        row(
            "Service invoices",
            Some(format!("{} {}", services.n, services.text)),
            c.service_totals_cents,
        ),
        row(
            "Parts bought outside an invoice",
            None,
            c.self_supplied_parts_cents,
        ),
        row("You paid", None, c.out_of_pocket_cents),
    ];
    if c.covered_cents > 0 {
        rows.push(row("Paid by others", None, c.covered_cents));
    }
    if let Some(rate) = c.cost_per_1000_miles_cents {
        rows.push(row("Per 1,000 miles", c.records_cover(), rate));
    }
    rows
}

/// One line of a service in a vehicle's history.
pub struct HistoryLine {
    pub description: String,
    pub kind: String,
}

/// One service in a vehicle's history.
pub struct HistoryServiceCard {
    /// The path of the service's page.
    pub href: String,
    /// The service's day, or its first and last day when they differ.
    pub date: String,
    pub description: Option<String>,
    pub odometer: Option<String>,
    pub shop: Option<ShopLink>,
    /// True for a service the owner performed, which names no shop.
    pub self_performed: bool,
    /// The invoice's total, when the service records one.
    pub total: Option<String>,
    pub lines: Vec<HistoryLine>,
}

impl From<&ServiceRecordWithLinks> for HistoryServiceCard {
    fn from(s: &ServiceRecordWithLinks) -> Self {
        let r = &s.record;
        Self {
            href: crate::pages::service_path(r.vehicle_id, r.id),
            date: service_dates(r),
            description: r.description.as_deref().and_then(trim_to_none),
            odometer: r.mileage.map(|miles| reminders::judged_at(miles, false)),
            shop: ShopLink::of(s.shop.as_ref()),
            self_performed: r.performed_by == Performer::Owner,
            total: r.total_cost_cents.map(format_cents),
            lines: s
                .line_items
                .iter()
                .map(|l| HistoryLine {
                    description: l.description.clone(),
                    kind: vocab_label(l.work_kind),
                })
                .collect(),
        }
    }
}

/// One part on the car in a vehicle's history.
pub struct HistoryPartRow {
    pub name: String,
    /// The manufacturer and part number.
    pub label: Option<String>,
    /// The install date, the odometer at the install, or both.
    pub installed: Option<String>,
}

impl From<&part_svc::PartView> for HistoryPartRow {
    fn from(p: &part_svc::PartView) -> Self {
        let part = &p.part;
        Self {
            name: part.name.clone(),
            label: part_svc::label(part.manufacturer.as_deref(), part.part_number.as_deref()),
            installed: match (part.installed_odometer, part.installed_date) {
                (Some(miles), Some(day)) => Some(reminders::reading_text(miles, day)),
                (Some(miles), None) => Some(reminders::judged_at(miles, false)),
                (None, Some(day)) => Some(date_label(day)),
                (None, None) => None,
            },
        }
    }
}

/// The head and the lists of a vehicle's printable service history.
pub struct HistoryPageView {
    /// The vehicle's name, which the browser's title shows.
    pub name: String,
    /// The year, make, model and trim, or the vehicle's name when it records
    /// none of them.
    pub car: String,
    /// What the head states about the car and the records, as a label and
    /// its value.
    pub facts: Vec<(&'static str, String)>,
    pub services: Vec<HistoryServiceCard>,
    pub parts: Vec<HistoryPartRow>,
}

impl HistoryPageView {
    /// The history as printed on `today`, a date as a page writes it.
    pub fn new(h: &VehicleHistory, today: &str) -> Self {
        let v = &h.vehicle;
        let facts = [
            ("VIN", v.vin.as_deref().and_then(trim_to_none)),
            ("Printed", Some(today.to_owned())),
            ("Services", Some(h.services.len().to_string())),
            ("Dates", h.dates_text()),
            ("Odometer", h.miles_text()),
        ];
        Self {
            name: v.name.clone(),
            car: car_line(h.description.as_deref(), &v.name),
            facts: facts
                .into_iter()
                .filter_map(|(label, value)| Some((label, value?)))
                .collect(),
            services: h.services.iter().map(Into::into).collect(),
            parts: h.installed_parts.iter().map(Into::into).collect(),
        }
    }
}

/// One item of a section of the printable disclosures page.
pub struct DisclosureItem {
    /// The day, month or year an incident is dated, or "Date unknown". A
    /// recall has none.
    pub when: Option<String>,
    pub title: String,
    /// What follows the title, such as a recall's campaign number.
    pub tag: Option<String>,
    /// The lines beneath the title: the description, how the incident stands
    /// and a recall's line note.
    pub notes: Vec<String>,
}

impl DisclosureItem {
    fn incident(i: &DisclosedIncident, with_standing: bool) -> Self {
        Self {
            when: Some(
                event_date_label(i.occurred_at).unwrap_or_else(|| "Date unknown".to_owned()),
            ),
            title: i.title.clone(),
            tag: None,
            notes: i
                .description
                .iter()
                .cloned()
                .chain(with_standing.then(|| i.status_line()))
                .collect(),
        }
    }

    fn recall(r: &DisclosedRecall) -> Self {
        Self {
            when: None,
            title: r.title.clone(),
            tag: r.campaign_number.as_ref().map(|c| format!("Campaign {c}")),
            notes: r.line_note.iter().cloned().collect(),
        }
    }
}

/// One section of the printable disclosures page.
pub struct DisclosureSection {
    /// The id of the section's heading.
    pub id: &'static str,
    pub heading: &'static str,
    /// Says that the section has no item, when it has none.
    pub empty: Option<&'static str>,
    pub items: Vec<DisclosureItem>,
}

/// The head and the three sections of a vehicle's printable disclosures.
pub struct DisclosuresPageView {
    /// The vehicle's name, which the browser's title shows.
    pub name: String,
    /// The year, make, model and trim, or the vehicle's name when it records
    /// none of them.
    pub car: String,
    pub vin: Option<String>,
    /// Says what the page lists and on which day.
    pub statement: String,
    pub sections: Vec<DisclosureSection>,
}

impl From<&Disclosures> for DisclosuresPageView {
    fn from(d: &Disclosures) -> Self {
        let section = |which, id, heading, items| DisclosureSection {
            id,
            heading,
            empty: d.empty_sentence(which),
            items,
        };
        let incidents = |list: &[DisclosedIncident], with_standing| {
            list.iter()
                .map(|i| DisclosureItem::incident(i, with_standing))
                .collect()
        };
        Self {
            name: d.name.clone(),
            car: car_line(d.description.as_deref(), &d.name),
            vin: d.vin.clone(),
            statement: d.statement(),
            sections: vec![
                section(
                    Section::Accidents,
                    "disclosures-accidents",
                    "Accidents",
                    incidents(&d.accidents, true),
                ),
                section(
                    Section::OpenIncidents,
                    "disclosures-incidents",
                    "Open incidents",
                    incidents(&d.open_incidents, false),
                ),
                section(
                    Section::OpenRecalls,
                    "disclosures-recalls",
                    "Open recalls",
                    d.open_recalls.iter().map(DisclosureItem::recall).collect(),
                ),
            ],
        }
    }
}

/// The year, make, model and trim of a car, or its name when it records
/// none of them.
fn car_line(description: Option<&str>, name: &str) -> String {
    description.unwrap_or(name).to_owned()
}

/// One day a part's record holds, with its label, such as "Installed".
pub struct PartDate {
    pub label: &'static str,
    pub text: String,
    /// The page of the service that installed the part, on its install entry.
    pub href: Option<String>,
}

/// The job a part was bought for, linked to its page while that page lists
/// the part.
pub struct PartJob {
    pub title: String,
    pub href: Option<String>,
}

/// One part on a car's Parts page.
pub struct PartRow {
    pub name: String,
    /// The manufacturer and part number.
    pub label: Option<String>,
    pub seller: Option<String>,
    pub cost: Option<String>,
    /// The purchase, arrival, install, replacement and return days the part
    /// records, in that order.
    pub dates: Vec<PartDate>,
    pub warranty: Option<String>,
    /// Why the part went back, for a returned part.
    pub return_reason: Option<String>,
    /// The job the part was bought for.
    pub job: Option<PartJob>,
    /// How the owner knows an installed or replaced part is on the car, when
    /// anyone has said.
    pub how_known_sentence: Option<String>,
    pub kit: Vec<KitItemCard>,
    pub notes: Option<String>,
}

impl PartRow {
    /// Whether the row has a line to print beneath its columns.
    pub fn has_memo(&self) -> bool {
        self.return_reason.is_some()
            || self.job.is_some()
            || self.how_known_sentence.is_some()
            || !self.kit.is_empty()
            || self.notes.is_some()
    }

    fn new(vid: i32, h: &HistoryPart) -> Self {
        let p = &h.listed.view.part;
        let day = |label, on: Option<NaiveDate>| {
            on.map(|on| PartDate {
                label,
                text: date_label(on),
                href: None,
            })
        };
        let installed = h.installed_text().map(|text| PartDate {
            label: "Installed",
            text,
            href: p
                .installed_service_id
                .map(|id| crate::pages::service_path(vid, id)),
        });
        let replaced = h.replaced_text().map(|text| PartDate {
            label: "Replaced",
            text,
            href: None,
        });
        let dates = [
            day("Bought", p.purchase_date),
            Some(part_svc::Receipt::of(p))
                .and_then(part_svc::Receipt::day_text)
                .map(|text| PartDate {
                    label: "Received",
                    text,
                    href: None,
                }),
            installed,
            replaced,
            day("Returned", p.returned_on),
        ];
        Self {
            name: p.name.clone(),
            label: part_svc::label(p.manufacturer.as_deref(), p.part_number.as_deref()),
            seller: p.seller.as_deref().and_then(trim_to_none),
            cost: p.cost_cents.map(format_cents),
            dates: dates.into_iter().flatten().collect(),
            warranty: h.warranty_text(),
            return_reason: p.return_reason.clone(),
            job: h.job.as_ref().map(|j| PartJob {
                title: j.title.clone(),
                // The job page lists the parts its needs hold, and a returned
                // part has left its need, so its title is not linked there.
                href: (p.status != PartStatus::Returned).then(|| crate::pages::job_path(vid, j.id)),
            }),
            how_known_sentence: part_svc::HowKnown::of(p).text(),
            kit: kit_cards(&h.listed.view.contents),
            notes: p.notes.as_deref().and_then(trim_to_none),
        }
    }
}

/// The parts of one status, as a panel of a car's Parts page.
pub struct PartGroupCard {
    /// The panel heading's element id.
    pub id: String,
    pub heading: String,
    pub parts: Vec<PartRow>,
}

/// The head and the panels of a car's Parts page.
pub struct PartsPageView {
    pub count: usize,
    /// What the parts the owner bought outside an invoice cost.
    pub bought_outside_invoices: String,
    /// Empty for a vehicle with no parts.
    pub groups: Vec<PartGroupCard>,
}

impl From<&PartsHistory> for PartsPageView {
    fn from(h: &PartsHistory) -> Self {
        let vid = h.vehicle.id;
        Self {
            count: h.part_count(),
            bought_outside_invoices: format_cents(h.bought_outside_invoices_cents),
            groups: h
                .groups
                .iter()
                .map(|g| PartGroupCard {
                    id: format!("parts-{}", g.status.as_str()),
                    heading: sentence_case(g.status.as_str()),
                    parts: g.parts.iter().map(|p| PartRow::new(vid, p)).collect(),
                })
                .collect(),
        }
    }
}
