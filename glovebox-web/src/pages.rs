//! The pages the server renders.

use askama::Template;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Redirect, Response},
};
use glovebox_shared::{
    entities::{job_need, todo},
    error::{DomainError, DomainResult},
    services::{
        appointment,
        checklist::{self, NeedView},
        costs, disclosures, history, milestone,
        need::{self, Stage},
        part, parts_history, service_detail, shop, todo as todo_svc, vehicle,
        vehicle_detail::{self, VehicleHead},
        work_sheet,
    },
};
use serde::Deserialize;

use crate::{
    AppState, DeletedTodo,
    view::{
        Banner, BudgetLine, CarCard, CarHistoryView, CarStrip, CardContext, CostRow, Count,
        DisclosuresPageView, EmptyList, Failure, HistoryPageView, HomeAppointmentRow, JobCard,
        MilestoneView, PartsPageView, RetrospectPageView, ServicePageView, SheetCar, SheetJobCard,
        ShopLink, ShopPageView, ShopRow, Steps, Tab, Tag, Target, TodoCard, TodoForm, UnsettledRow,
        VehicleLink, WaitingRows, WearRow, cost_rows, empty_lists, job_card, sheet_car,
        sheet_heading, sheet_jobs, steps, unsettled_rows,
    },
};

/// What `base.html` shows on every page.
struct Chrome {
    /// The environment's name, followed by the database file's name when
    /// `GLOVEBOX_DB_PATH` chose the file.
    environment: String,
    /// The environment tag's tooltip.
    environment_title: String,
    /// Today's date as the shared layer writes it.
    today: String,
    /// The cars that are not archived, which the site's navigation links.
    cars: Vec<VehicleLink>,
    /// The strip of the car a page under `/vehicles/{vid}/` belongs to.
    car: Option<CarStrip>,
}

impl Chrome {
    // The chrome of a page that belongs to no car.
    async fn of(state: &AppState) -> DomainResult<Self> {
        let cars = vehicle::list(&state.db, false).await?;
        let cars = cars
            .iter()
            .map(|car| VehicleLink::new(car.id, &car.name))
            .collect();
        Ok(Self::with_cars(state, cars))
    }

    // The chrome of a page that belongs to no car and has already read the
    // cars that are not archived, in the order `vehicle::list` gives them.
    fn with_cars(state: &AppState, cars: Vec<VehicleLink>) -> Self {
        let name = &state.env_name;
        let (environment, environment_title) = match &state.db_file {
            Some(file) => (
                format!("{name} \u{b7} {file}"),
                format!("This is the {name} environment, served from {file}"),
            ),
            None => (name.clone(), format!("This is the {name} database")),
        };
        Self {
            environment,
            environment_title,
            today: today_label(state),
            cars,
            car: None,
        }
    }

    // The heading and browser title of a tab's page, such as
    // `Demo GTI: Open work`. A page that is no tab has none.
    fn heading(&self) -> &str {
        self.car
            .as_ref()
            .and_then(|car| car.heading.as_deref())
            .unwrap_or_default()
    }

    // The name of the car the page belongs to, which opens the browser title
    // of a page that holds no name of its own. A page of no car has none.
    fn car_name(&self) -> &str {
        self.car.as_ref().map_or("", |car| &car.name)
    }
}

/// Why a page was not built.
enum Unbuilt {
    /// The car does not have the tab. The path is the page that shows the
    /// car's records in its place.
    Moved(String),
    Failed(DomainError),
}

impl From<DomainError> for Unbuilt {
    fn from(error: DomainError) -> Self {
        Self::Failed(error)
    }
}

type Built<T> = Result<T, Unbuilt>;

// Reads the car a page under `/vehicles/{vid}/` belongs to, with the chrome
// that shows its strip. A page that is a tab names it, and a car whose strip
// does not list that tab has the page at its History address.
async fn car_chrome(state: &AppState, vid: i32, tab: Option<Tab>) -> Built<(VehicleHead, Chrome)> {
    let head = vehicle_detail::head(&state.db, vid, (state.today)()).await?;
    if tab.is_some_and(|tab| !tab.shown_for(&head)) {
        return Err(Unbuilt::Moved(history_path(vid)));
    }
    let chrome = Chrome {
        car: Some(CarStrip::of(&head, tab)),
        ..Chrome::of(state).await?
    };
    Ok((head, chrome))
}

fn today_label(state: &AppState) -> String {
    glovebox_shared::services::date_label((state.today)())
}

#[derive(Template)]
#[template(path = "home.html")]
struct HomePage {
    chrome: Chrome,
    /// One card per car that is not archived.
    cards: Vec<CarCard>,
    /// The archived cars, each linked to its History page.
    archived: Vec<VehicleLink>,
}

#[derive(Template)]
#[template(path = "not_found.html")]
struct NotFoundPage {
    chrome: Chrome,
}

#[derive(Template)]
#[template(path = "failure.html")]
struct FailurePage {
    chrome: Chrome,
    message: String,
}

#[derive(Template)]
#[template(path = "appointment.html")]
struct AppointmentPage {
    chrome: Chrome,
    banner: Option<Banner>,
    top_error: Option<String>,
    /// The path the forms on this page return to.
    back: String,
    /// The path of the appointment's work sheet.
    sheet_href: String,
    vehicle: VehicleLink,
    purpose: String,
    shop: Option<ShopLink>,
    date: Option<String>,
    status: Tag,
    needs_open: Count,
    todos_open: Count,
    job_count: Count,
    steps: Steps,
    /// False for a closed or cancelled appointment, which shows no add form.
    takes_todos: bool,
    todo_form: TodoForm,
    jobs: Vec<JobCard>,
}

/// The appointment a job page links back to.
struct LinkedAppointment {
    id: i32,
    purpose: String,
}

#[derive(Template)]
#[template(path = "job.html")]
struct JobPage {
    chrome: Chrome,
    banner: Option<Banner>,
    top_error: Option<String>,
    vid: i32,
    vehicle: VehicleLink,
    appointment: Option<LinkedAppointment>,
    j: JobCard,
}

// Answers `status` with a rendered page, or a 500 when the template fails.
fn html(status: StatusCode, rendered: askama::Result<String>) -> Response {
    match rendered {
        Ok(body) => (status, Html(body)).into_response(),
        Err(e) => internal(&e),
    }
}

// Logs the detail and answers a 500 that does not repeat it.
fn internal(error: &dyn std::fmt::Display) -> Response {
    tracing::error!(%error, "could not render a page");
    (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong.\n").into_response()
}

// Answers `status` with the page that was built. A page that was not built
// answers `failure`, the refusal of the write that led to it, when there is
// one, because the reader still has to learn why the write did nothing.
// With no refusal, a tab the car does not have redirects to the page that
// shows its records, a missing record is the 404 page and anything else is
// a bare 500.
async fn respond<T: Template>(
    state: &AppState,
    status: StatusCode,
    built: Result<T, impl Into<Unbuilt>>,
    failure: Option<&Failure>,
) -> Response {
    match (built.map_err(Into::into), failure) {
        (Ok(page), _) => html(status, page.render()),
        (Err(unbuilt), Some(failure)) => {
            if let Unbuilt::Failed(error) = unbuilt
                && !matches!(error, DomainError::NotFound(_))
            {
                tracing::error!(%error, "could not load the page of a refused write");
            }
            failure_page(state, status, failure.message.clone()).await
        }
        (Err(Unbuilt::Moved(path)), None) => Redirect::to(&path).into_response(),
        (Err(Unbuilt::Failed(DomainError::NotFound(_))), None) => not_found_page(state).await,
        (Err(Unbuilt::Failed(other)), None) => internal(&other),
    }
}

// Answers `status` with a page that needs nothing but the chrome.
async fn chrome_page<T: Template>(
    state: &AppState,
    status: StatusCode,
    page: impl FnOnce(Chrome) -> T,
) -> Response {
    match Chrome::of(state).await {
        Ok(chrome) => html(status, page(chrome).render()),
        Err(e) => internal(&e),
    }
}

async fn not_found_page(state: &AppState) -> Response {
    chrome_page(state, StatusCode::NOT_FOUND, |chrome| NotFoundPage {
        chrome,
    })
    .await
}

async fn home_page(state: &AppState) -> DomainResult<HomePage> {
    let homes = checklist::home(&state.db, (state.today)()).await?;
    let archived = vehicle::list_archived(&state.db).await?;
    // The header links the cars the cards were read for, so the two agree.
    let cars = homes
        .iter()
        .map(|home| VehicleLink::new(home.vehicle.id, &home.vehicle.name))
        .collect();
    Ok(HomePage {
        chrome: Chrome::with_cars(state, cars),
        cards: homes.iter().map(CarCard::of).collect(),
        archived: archived
            .iter()
            .map(|car| VehicleLink {
                name: car.name.clone(),
                href: history_path(car.id),
            })
            .collect(),
    })
}

pub async fn get_home(State(state): State<AppState>) -> Response {
    let page = home_page(&state).await;
    respond(&state, StatusCode::OK, page, None).await
}

pub async fn not_found(State(state): State<AppState>) -> Response {
    not_found_page(&state).await
}

/// Renders a page saying `message` with `status`, for a failed write whose
/// own page cannot be shown.
pub async fn failure_page(state: &AppState, status: StatusCode, message: String) -> Response {
    chrome_page(state, status, |chrome| FailurePage { chrome, message }).await
}

/// The query string of a page that follows an action with an undo.
#[derive(Deserialize)]
pub struct PageQuery {
    done: Option<String>,
    /// `need-<id>`: the need whose details start open.
    open: Option<String>,
}

fn open_need(query: &PageQuery) -> Option<i32> {
    query.open.as_deref()?.strip_prefix("need-")?.parse().ok()
}

/// The record a `?done=` value names: `need-<id>`, `todo-<id>` or
/// `deleted-todo-<id>`.
enum Done {
    Need(i32),
    Todo(i32),
    DeletedTodo(i32),
}

impl Done {
    fn parse(done: Option<&str>) -> Option<Self> {
        let done = done?;
        if let Some(id) = done.strip_prefix("need-") {
            return id.parse().ok().map(Self::Need);
        }
        if let Some(id) = done.strip_prefix("deleted-todo-") {
            return id.parse().ok().map(Self::DeletedTodo);
        }
        done.strip_prefix("todo-")?.parse().ok().map(Self::Todo)
    }
}

// The undo strip for a need marked received, when it still reads received.
fn need_banner(vid: i32, back: &str, need: &job_need::Model, stage: Stage) -> Option<Banner> {
    (stage == Stage::Received).then(|| Banner {
        message: format!("Marked \u{201c}{}\u{201d} received.", need.name),
        action: format!("/vehicles/{vid}/needs/{}/received/undo", need.id),
        back: back.to_owned(),
    })
}

// The undo strip for a ticked to-do, when it is still done.
fn todo_banner(vid: i32, back: &str, todo: &todo::Model) -> Option<Banner> {
    todo.done_on.as_ref()?;
    Some(Banner {
        message: format!("Ticked \u{201c}{}\u{201d}.", todo.title),
        action: format!("/vehicles/{vid}/todos/{}/done/undo", todo.id),
        back: back.to_owned(),
    })
}

// The undo strip for a deleted to-do, while the server still holds it and
// only on the page that listed it: the page of `appointment`, or the car's
// Open work page for `None`.
fn deleted_banner(
    vid: i32,
    back: &str,
    deleted: &DeletedTodo,
    id: i32,
    appointment: Option<i32>,
) -> Option<Banner> {
    let todo = deleted
        .get(vid, id)
        .filter(|t| t.appointment_id == appointment)?;
    Some(Banner {
        message: format!("Deleted \u{201c}{}\u{201d}.", todo.title),
        action: format!("/vehicles/{vid}/todos/{id}/restore"),
        back: back.to_owned(),
    })
}

// The undo strip for a page whose needs and to-dos are in hand, where
// `appointment` names the appointment whose to-dos the page lists, if any. A
// value that names nothing on the page shows no strip.
fn page_banner<'a>(
    vid: i32,
    back: &str,
    done: Option<&str>,
    needs: impl IntoIterator<Item = &'a NeedView>,
    todos: &[todo::Model],
    appointment: Option<i32>,
    state: &AppState,
) -> Option<Banner> {
    match Done::parse(done)? {
        Done::Need(id) => needs
            .into_iter()
            .find(|n| n.need.id == id)
            .and_then(|n| need_banner(vid, back, &n.need, n.stage)),
        Done::Todo(id) => todos
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| todo_banner(vid, back, t)),
        // A page that lists no to-dos, such as a job page, shows no strip.
        Done::DeletedTodo(id) => {
            appointment.and_then(|a| deleted_banner(vid, back, &state.deleted_todo, id, Some(a)))
        }
    }
}

// The undo strip for a car's Open work page, which shows no needs and no
// ticked to-dos, so the record is looked up. A value that names nothing the
// vehicle has shows no strip.
async fn open_work_banner(
    state: &AppState,
    vid: i32,
    back: &str,
    done: Option<&str>,
) -> Option<Banner> {
    match Done::parse(done)? {
        Done::Need(id) => {
            let found = need::require(&state.db, vid, id).await.ok()?;
            let part = part::get(&state.db, vid, found.part_id?).await.ok()?;
            need_banner(vid, back, &found, need::stage(&found, Some(&part)))
        }
        Done::Todo(id) => {
            let found = todo_svc::require(&state.db, vid, id).await.ok()?;
            todo_banner(vid, back, &found)
        }
        Done::DeletedTodo(id) => deleted_banner(vid, back, &state.deleted_todo, id, None),
    }
}

/// What a page shows besides its record: an undo strip, the need to open and
/// the failure of the write that led here.
#[derive(Clone, Copy, Default)]
pub struct Page<'a> {
    pub done: Option<&'a str>,
    pub open: Option<i32>,
    pub failure: Option<&'a Failure>,
}

impl<'a> Page<'a> {
    fn from_query(query: &'a PageQuery) -> Self {
        Self {
            done: query.done.as_deref(),
            open: open_need(query),
            failure: None,
        }
    }
}

// The failure's message for the top of the page, when `shown` says the page
// has no row for its target.
fn top_error(failure: Option<&Failure>, shown: impl Fn(Target) -> bool) -> Option<String> {
    failure
        .filter(|f| !shown(f.target))
        .map(|f| f.message.clone())
}

/// The path of an appointment's page.
pub fn appointment_path(vid: i32, id: i32) -> String {
    format!("/vehicles/{vid}/appointments/{id}")
}

/// The path of an appointment's work sheet.
pub fn sheet_path(vid: i32, id: i32) -> String {
    format!("/vehicles/{vid}/appointments/{id}/print")
}

/// The path of a vehicle's Open work page, the first of its tabs.
pub fn vehicle_path(vid: i32) -> String {
    format!("/vehicles/{vid}")
}

/// The path of a vehicle's Coming up page.
pub fn coming_up_path(vid: i32) -> String {
    format!("/vehicles/{vid}/coming-up")
}

/// The path of a vehicle's History page.
pub fn history_path(vid: i32) -> String {
    format!("/vehicles/{vid}/history")
}

/// The path of a vehicle's printable service history.
pub fn history_print_path(vid: i32) -> String {
    format!("/vehicles/{vid}/history/print")
}

/// The path of a vehicle's printable disclosures.
pub fn disclosures_print_path(vid: i32) -> String {
    format!("/vehicles/{vid}/disclosures/print")
}

/// The path of a vehicle's Parts page.
pub fn parts_path(vid: i32) -> String {
    format!("/vehicles/{vid}/parts")
}

/// The path of a vehicle's Costs page.
pub fn costs_path(vid: i32) -> String {
    format!("/vehicles/{vid}/costs")
}

/// The path of a shop's page.
pub fn shop_path(id: i32) -> String {
    format!("/shops/{id}")
}

/// The path of a service's page.
pub fn service_path(vid: i32, id: i32) -> String {
    format!("/vehicles/{vid}/services/{id}")
}

/// The path of a vehicle's passed milestone at `mark_miles`.
pub fn milestone_path(vid: i32, mark_miles: i32) -> String {
    format!("/vehicles/{vid}/milestones/{mark_miles}")
}

/// The path of a job's page.
pub fn job_path(vid: i32, id: i32) -> String {
    format!("/vehicles/{vid}/jobs/{id}")
}

#[derive(Template)]
#[template(path = "open_work.html")]
struct OpenWorkPage {
    chrome: Chrome,
    banner: Option<Banner>,
    top_error: Option<String>,
    vid: i32,
    waiting: WaitingRows,
    appointments: Vec<HomeAppointmentRow>,
    /// The lists with no row, which the closing panel names.
    empty: Vec<EmptyList>,
    todos: Vec<TodoCard>,
    todo_form: TodoForm,
}

pub async fn get_open_work(
    State(state): State<AppState>,
    Path(vid): Path<i32>,
    Query(query): Query<PageQuery>,
) -> Response {
    open_work_response(&state, vid, Page::from_query(&query), StatusCode::OK).await
}

/// Renders a car's Open work page with `status`. A failed to-do add is shown
/// in the add form, and any other failure at the top of the page. An archived
/// car has no such page: its address redirects to the car's History page. A
/// failure whose page cannot be built is shown on a page of its own.
pub async fn open_work_response(
    state: &AppState,
    vid: i32,
    view: Page<'_>,
    status: StatusCode,
) -> Response {
    let page = open_work_page(state, vid, view).await;
    respond(state, status, page, view.failure).await
}

async fn open_work_page(state: &AppState, vid: i32, view: Page<'_>) -> Built<OpenWorkPage> {
    let (_, chrome) = car_chrome(state, vid, Some(Tab::OpenWork)).await?;
    let open = checklist::open_work(&state.db, vid, (state.today)()).await?;
    let back = vehicle_path(vid);
    let waiting = WaitingRows::from(&open.waiting);
    let appointments: Vec<HomeAppointmentRow> = open.appointments.iter().map(Into::into).collect();
    let todos = open
        .todos
        .iter()
        .map(|t| TodoCard::of(vid, &back, t))
        .collect();
    Ok(OpenWorkPage {
        chrome,
        banner: open_work_banner(state, vid, &back, view.done).await,
        top_error: top_error(view.failure, |target| target == Target::TodoAdd),
        vid,
        empty: empty_lists(&waiting, &appointments),
        waiting,
        appointments,
        todos,
        todo_form: TodoForm::after(vid, None, &back, view.failure),
    })
}

#[derive(Template)]
#[template(path = "coming_up.html")]
struct ComingUpPage {
    chrome: Chrome,
    milestone: Option<MilestoneView>,
    /// Empty when the vehicle's wear outlook has no series.
    wear: Vec<WearRow>,
    /// None when there is nothing to forecast.
    budget: Option<BudgetLine>,
}

async fn coming_up_page(state: &AppState, vid: i32) -> Built<ComingUpPage> {
    let (_, chrome) = car_chrome(state, vid, Some(Tab::ComingUp)).await?;
    let today = (state.today)();
    let coming = checklist::coming_up(&state.db, vid, today).await?;
    Ok(ComingUpPage {
        chrome,
        milestone: coming.milestone.as_ref().map(|m| MilestoneView::of(vid, m)),
        wear: coming.wear.iter().map(|o| WearRow::of(o, today)).collect(),
        budget: BudgetLine::of(&coming.budget),
    })
}

/// Renders a car's Coming up page. An archived car has no such page: its
/// address redirects to the car's History page.
pub async fn get_coming_up(State(state): State<AppState>, Path(vid): Path<i32>) -> Response {
    let page = coming_up_page(&state, vid).await;
    respond(&state, StatusCode::OK, page, None).await
}

pub async fn get_appointment(
    State(state): State<AppState>,
    Path((vid, id)): Path<(i32, i32)>,
    Query(query): Query<PageQuery>,
) -> Response {
    appointment_response(&state, vid, id, Page::from_query(&query), StatusCode::OK).await
}

/// Renders an appointment's page with `status`. `failure` is shown in the row
/// it names, or at the top of the page when that row is not on it, or on a
/// page of its own when the appointment's page cannot be built.
pub async fn appointment_response(
    state: &AppState,
    vid: i32,
    id: i32,
    view: Page<'_>,
    status: StatusCode,
) -> Response {
    let page = appointment_page(state, vid, id, view).await;
    respond(state, status, page, view.failure).await
}

async fn appointment_page(
    state: &AppState,
    vid: i32,
    id: i32,
    view: Page<'_>,
) -> Built<AppointmentPage> {
    let Page {
        done,
        open,
        failure,
    } = view;
    let today = (state.today)();
    let list = checklist::for_appointment(&state.db, vid, id, today).await?;
    let (head, chrome) = car_chrome(state, vid, None).await?;
    let summary = list
        .appointment
        .as_ref()
        .ok_or_else(|| DomainError::NotFound(format!("Appointment {id} not found")))?;
    let back = appointment_path(vid, id);
    let today = glovebox_shared::services::date_label(today);
    let ctx = CardContext {
        vid,
        back: &back,
        today: &today,
        failure,
        open,
    };
    let jobs: Vec<JobCard> = list.jobs.iter().map(|j| job_card(j, &ctx)).collect();
    let grouped = steps(&list, &jobs, &ctx);
    let takes_todos = summary.accepts_work();

    let top_error = top_error(failure, |target| match target {
        Target::Need(need_id) => jobs.iter().any(|j| j.needs.iter().any(|n| n.id == need_id)),
        Target::TodoAdd => takes_todos,
        Target::Todo => false,
    });

    Ok(AppointmentPage {
        chrome,
        banner: page_banner(
            vid,
            &back,
            done,
            list.jobs.iter().flat_map(|j| &j.needs),
            &list.todos,
            Some(id),
            state,
        ),
        top_error,
        vehicle: VehicleLink::new(vid, &head.vehicle.name),
        purpose: summary.appointment.purpose.clone(),
        shop: ShopLink::of(summary.shop.as_ref()),
        date: summary
            .appointment
            .planned_date
            .map(glovebox_shared::services::date_label),
        status: Tag::of_phase(summary.phase),
        needs_open: Count::new(summary.needs_open, "need open", "needs open"),
        todos_open: Count::new(summary.todos_open, "to-do open", "to-dos open"),
        job_count: Count::new(summary.jobs, "job", "jobs"),
        steps: grouped,
        takes_todos,
        todo_form: TodoForm::after(vid, Some(id), &back, failure),
        jobs,
        sheet_href: sheet_path(vid, id),
        back,
    })
}

pub async fn get_job(
    State(state): State<AppState>,
    Path((vid, id)): Path<(i32, i32)>,
    Query(query): Query<PageQuery>,
) -> Response {
    job_response(&state, vid, id, Page::from_query(&query), StatusCode::OK).await
}

/// Renders a job's page with `status`. `failure` is shown in the row it
/// names, or at the top of the page when that row is not on it, or on a page
/// of its own when the job's page cannot be built.
pub async fn job_response(
    state: &AppState,
    vid: i32,
    id: i32,
    view: Page<'_>,
    status: StatusCode,
) -> Response {
    let page = job_page(state, vid, id, view).await;
    respond(state, status, page, view.failure).await
}

async fn job_page(state: &AppState, vid: i32, id: i32, view: Page<'_>) -> Built<JobPage> {
    let Page {
        done,
        open,
        failure,
    } = view;
    let view = checklist::for_job(&state.db, vid, id).await?;
    let (head, chrome) = car_chrome(state, vid, None).await?;
    let linked = match view.job.appointment_id {
        Some(appointment_id) => {
            let found = appointment::require(&state.db, vid, appointment_id).await?;
            Some(LinkedAppointment {
                id: found.id,
                purpose: found.purpose,
            })
        }
        None => None,
    };
    let back = job_path(vid, id);
    let today = today_label(state);
    let ctx = CardContext {
        vid,
        back: &back,
        today: &today,
        failure,
        open,
    };
    let card = job_card(&view, &ctx);
    let top_error = top_error(failure, |target| match target {
        Target::Need(need_id) => card.needs.iter().any(|n| n.id == need_id),
        Target::TodoAdd | Target::Todo => false,
    });
    Ok(JobPage {
        chrome,
        banner: page_banner(vid, &back, done, &view.needs, &[], None, state),
        top_error,
        vid,
        vehicle: VehicleLink::new(vid, &head.vehicle.name),
        appointment: linked,
        j: card,
    })
}

#[derive(Template)]
#[template(path = "sheet.html")]
struct SheetPage {
    chrome: Chrome,
    top_error: Option<String>,
    vid: i32,
    /// The path the forms on this page return to.
    back: String,
    appointment_href: String,
    shop: Option<ShopLink>,
    heading: String,
    car: SheetCar,
    jobs: Vec<SheetJobCard>,
    unsettled: Vec<UnsettledRow>,
}

pub async fn get_sheet(
    State(state): State<AppState>,
    Path((vid, id)): Path<(i32, i32)>,
) -> Response {
    sheet_response(&state, vid, id, Page::default(), StatusCode::OK).await
}

/// Renders an appointment's work sheet with `status`. `failure` is shown in
/// the row it names, or at the top of the page when that row is not on it, or
/// on a page of its own when the sheet cannot be built.
pub async fn sheet_response(
    state: &AppState,
    vid: i32,
    id: i32,
    view: Page<'_>,
    status: StatusCode,
) -> Response {
    let page = sheet_page(state, vid, id, view.failure).await;
    respond(state, status, page, view.failure).await
}

async fn sheet_page(
    state: &AppState,
    vid: i32,
    id: i32,
    failure: Option<&Failure>,
) -> Built<SheetPage> {
    let sheet = work_sheet::for_appointment(&state.db, vid, id, (state.today)()).await?;
    let (_, chrome) = car_chrome(state, vid, None).await?;
    let unsettled = unsettled_rows(&sheet, vid, failure);
    let top_error = top_error(failure, |target| match target {
        Target::Need(need_id) => unsettled.iter().any(|u| u.need_id == need_id),
        Target::TodoAdd | Target::Todo => false,
    });
    Ok(SheetPage {
        chrome,
        top_error,
        vid,
        back: sheet_path(vid, id),
        appointment_href: appointment_path(vid, id),
        shop: ShopLink::of(sheet.shop.as_ref()),
        heading: sheet_heading(&sheet),
        car: sheet_car(&sheet),
        jobs: sheet_jobs(&sheet),
        unsettled,
    })
}

#[derive(Template)]
#[template(path = "shops.html")]
struct ShopsPage {
    chrome: Chrome,
    shops: Vec<ShopRow>,
}

async fn shops_page(state: &AppState) -> DomainResult<ShopsPage> {
    let listings = shop::list(&state.db).await?;
    Ok(ShopsPage {
        chrome: Chrome::of(state).await?,
        shops: listings.iter().map(Into::into).collect(),
    })
}

pub async fn get_shops(State(state): State<AppState>) -> Response {
    let page = shops_page(&state).await;
    respond(&state, StatusCode::OK, page, None).await
}

#[derive(Template)]
#[template(path = "shop.html")]
struct ShopPage {
    chrome: Chrome,
    v: ShopPageView,
}

async fn shop_page(state: &AppState, id: i32) -> DomainResult<ShopPage> {
    let history = shop::history(&state.db, id, (state.today)()).await?;
    Ok(ShopPage {
        chrome: Chrome::of(state).await?,
        v: ShopPageView::from(&history),
    })
}

pub async fn get_shop(State(state): State<AppState>, Path(id): Path<i32>) -> Response {
    let page = shop_page(&state, id).await;
    respond(&state, StatusCode::OK, page, None).await
}

#[derive(Template)]
#[template(path = "service.html")]
struct ServicePage {
    chrome: Chrome,
    v: ServicePageView,
}

async fn service_page(state: &AppState, vid: i32, id: i32) -> Built<ServicePage> {
    let detail = service_detail::get(&state.db, vid, id).await?;
    let (_, chrome) = car_chrome(state, vid, None).await?;
    Ok(ServicePage {
        chrome,
        v: ServicePageView::from(&detail),
    })
}

pub async fn get_service(
    State(state): State<AppState>,
    Path((vid, id)): Path<(i32, i32)>,
) -> Response {
    let page = service_page(&state, vid, id).await;
    respond(&state, StatusCode::OK, page, None).await
}

#[derive(Template)]
#[template(path = "car_history.html")]
struct CarHistoryPage {
    chrome: Chrome,
    v: CarHistoryView,
}

async fn car_history_page(state: &AppState, vid: i32) -> Built<CarHistoryPage> {
    let (head, chrome) = car_chrome(state, vid, Some(Tab::History)).await?;
    let records = vehicle_detail::history(&state.db, vid, (state.today)()).await?;
    Ok(CarHistoryPage {
        chrome,
        v: CarHistoryView::new(&head, &records),
    })
}

pub async fn get_history(State(state): State<AppState>, Path(vid): Path<i32>) -> Response {
    let page = car_history_page(&state, vid).await;
    respond(&state, StatusCode::OK, page, None).await
}

#[derive(Template)]
#[template(path = "history.html")]
struct HistoryPage {
    chrome: Chrome,
    v: HistoryPageView,
}

async fn history_print_page(state: &AppState, vid: i32) -> Built<HistoryPage> {
    let found = history::for_vehicle(&state.db, vid).await?;
    let (_, chrome) = car_chrome(state, vid, None).await?;
    Ok(HistoryPage {
        chrome,
        v: HistoryPageView::new(&found, &today_label(state)),
    })
}

pub async fn get_history_print(State(state): State<AppState>, Path(vid): Path<i32>) -> Response {
    let page = history_print_page(&state, vid).await;
    respond(&state, StatusCode::OK, page, None).await
}

#[derive(Template)]
#[template(path = "disclosures.html")]
struct DisclosuresPage {
    chrome: Chrome,
    v: DisclosuresPageView,
}

async fn disclosures_print_page(state: &AppState, vid: i32) -> Built<DisclosuresPage> {
    let found = disclosures::for_vehicle(&state.db, vid, (state.today)()).await?;
    let (_, chrome) = car_chrome(state, vid, None).await?;
    Ok(DisclosuresPage {
        chrome,
        v: DisclosuresPageView::from(&found),
    })
}

pub async fn get_disclosures_print(
    State(state): State<AppState>,
    Path(vid): Path<i32>,
) -> Response {
    let page = disclosures_print_page(&state, vid).await;
    respond(&state, StatusCode::OK, page, None).await
}

#[derive(Template)]
#[template(path = "parts.html")]
struct PartsPage {
    chrome: Chrome,
    v: PartsPageView,
}

async fn parts_page(state: &AppState, vid: i32) -> Built<PartsPage> {
    let (_, chrome) = car_chrome(state, vid, Some(Tab::Parts)).await?;
    let found = parts_history::for_vehicle(&state.db, vid, (state.today)()).await?;
    Ok(PartsPage {
        chrome,
        v: PartsPageView::from(&found),
    })
}

pub async fn get_parts(State(state): State<AppState>, Path(vid): Path<i32>) -> Response {
    let page = parts_page(&state, vid).await;
    respond(&state, StatusCode::OK, page, None).await
}

#[derive(Template)]
#[template(path = "costs.html")]
struct CostsPage {
    chrome: Chrome,
    /// Empty for a vehicle with no service and no part.
    costs: Vec<CostRow>,
    /// Says that the figures are a floor, when a service has no total.
    without_total: Option<String>,
}

async fn costs_page(state: &AppState, vid: i32) -> Built<CostsPage> {
    let (_, chrome) = car_chrome(state, vid, Some(Tab::Costs)).await?;
    let summary = costs::summary(&state.db, vid).await?;
    Ok(CostsPage {
        chrome,
        costs: cost_rows(&summary),
        without_total: summary.without_total_note(),
    })
}

pub async fn get_costs(State(state): State<AppState>, Path(vid): Path<i32>) -> Response {
    let page = costs_page(&state, vid).await;
    respond(&state, StatusCode::OK, page, None).await
}

#[derive(Template)]
#[template(path = "milestone.html")]
struct MilestonePage {
    chrome: Chrome,
    v: RetrospectPageView,
}

async fn milestone_page(state: &AppState, vid: i32, mark: i32) -> Built<MilestonePage> {
    let found = milestone::retrospect(&state.db, vid, mark, (state.today)()).await?;
    let (_, chrome) = car_chrome(state, vid, None).await?;
    Ok(MilestonePage {
        chrome,
        v: RetrospectPageView::from(&found),
    })
}

pub async fn get_milestone(
    State(state): State<AppState>,
    Path((vid, mark)): Path<(i32, i32)>,
) -> Response {
    match milestone_page(&state, vid, mark).await {
        // A mark off the grid or not reached yet has no page.
        Err(Unbuilt::Failed(DomainError::Invalid { .. })) => not_found_page(&state).await,
        page => respond(&state, StatusCode::OK, page, None).await,
    }
}
