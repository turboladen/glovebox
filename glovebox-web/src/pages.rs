//! The pages the server renders.

use askama::Template;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
};
use glovebox_shared::{
    entities::{job_need, todo},
    error::{DomainError, DomainResult},
    services::{
        appointment,
        checklist::{self, NeedView, VehicleHome},
        history, milestone,
        need::{self, Stage},
        part, parts_history, service_detail, shop, todo as todo_svc, vehicle, vehicle_detail,
        work_sheet,
    },
};
use serde::Deserialize;

use crate::{
    AppState, DeletedTodo,
    view::{
        Banner, CardContext, Count, Failure, HistoryPageView, HomeAppointmentRow, HomeOutlook,
        JobCard, MilestoneView, PartsPageView, RetrospectPageView, ServicePageView, SheetCar,
        SheetJobCard, ShopLink, ShopPageView, ShopRow, Steps, Tag, Target, TodoCard, TodoForm,
        UnsettledRow, VehicleLink, VehiclePageView, WaitingRows, WearRow, job_card, sheet_car,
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
}

impl Chrome {
    fn of(state: &AppState) -> Self {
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
        }
    }
}

fn today_label(state: &AppState) -> String {
    glovebox_shared::services::date_label((state.today)())
}

/// One vehicle on the home page, with its to-dos as rows the owner can tick.
struct HomeVehicle {
    home: VehicleHome,
    waiting: WaitingRows,
    milestone: Option<MilestoneView>,
    /// Empty when the vehicle's wear outlook has no series.
    wear: Vec<WearRow>,
    outlook: Option<HomeOutlook>,
    appointments: Vec<HomeAppointmentRow>,
    todos: Vec<TodoCard>,
    todo_form: TodoForm,
}

#[derive(Template)]
#[template(path = "home.html")]
struct HomePage {
    chrome: Chrome,
    banner: Option<Banner>,
    top_error: Option<String>,
    vehicles: Vec<HomeVehicle>,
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

// Answers a failed page load: a missing record is the 404 page and anything
// else is a bare 500.
fn load_failed(state: &AppState, error: &DomainError) -> Response {
    match error {
        DomainError::NotFound(_) => not_found_page(state),
        other => internal(other),
    }
}

fn not_found_page(state: &AppState) -> Response {
    let page = NotFoundPage {
        chrome: Chrome::of(state),
    };
    html(StatusCode::NOT_FOUND, page.render())
}

pub async fn get_home(State(state): State<AppState>, Query(query): Query<PageQuery>) -> Response {
    home_response(&state, Page::from_query(&query), StatusCode::OK).await
}

/// Renders the home page with `status`. A failed to-do add is shown in its
/// vehicle's form, and any other failure at the top of the page.
pub async fn home_response(state: &AppState, view: Page<'_>, status: StatusCode) -> Response {
    let today = (state.today)();
    let homes = match checklist::home(&state.db, today).await {
        Ok(homes) => homes,
        Err(e) => return internal(&e),
    };
    let failure = view.failure;
    let mut banner_found = None;
    let mut vehicles = Vec::with_capacity(homes.len());
    for home in homes {
        let vid = home.vehicle.id;
        if banner_found.is_none() {
            banner_found = home_banner(state, vid, view.done).await;
        }
        let todos = home
            .todos
            .iter()
            .map(|t| TodoCard {
                vid,
                id: t.id,
                title: t.title.clone(),
                back: "/".to_owned(),
                done: false,
            })
            .collect();
        vehicles.push(HomeVehicle {
            waiting: WaitingRows::from(&home.waiting),
            milestone: home.milestone.as_ref().map(|m| MilestoneView::of(vid, m)),
            wear: home.wear.iter().map(|o| WearRow::of(o, today)).collect(),
            outlook: HomeOutlook::of(&home),
            appointments: home.appointments.iter().map(Into::into).collect(),
            todo_form: TodoForm::after(vid, None, "/", failure.filter(|f| f.vid == vid)),
            todos,
            home,
        });
    }
    // A to-do add is shown in its vehicle's form, unless the page lists no
    // such vehicle (one archived or deleted since the form was loaded).
    let has_form = |vid: i32| vehicles.iter().any(|v| v.home.vehicle.id == vid);
    let top_error = failure
        .filter(|f| f.target != Target::TodoAdd || !has_form(f.vid))
        .map(|f| f.message.clone());
    let page = HomePage {
        chrome: Chrome::of(state),
        banner: banner_found,
        top_error,
        vehicles,
    };
    html(status, page.render())
}

pub async fn not_found(State(state): State<AppState>) -> Response {
    not_found_page(&state)
}

/// Renders a page saying `message` with `status`, for a failed write whose
/// own page cannot be shown.
pub fn failure_page(state: &AppState, status: StatusCode, message: String) -> Response {
    let page = FailurePage {
        chrome: Chrome::of(state),
        message,
    };
    html(status, page.render())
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
// only on the page that listed it: the page of `appointment`, or the home
// page for `None`.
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

// The undo strip for the home page, which shows no needs and no ticked
// to-dos, so the record is looked up on each vehicle in turn. A value that
// names nothing the vehicle has shows no strip.
async fn home_banner(state: &AppState, vid: i32, done: Option<&str>) -> Option<Banner> {
    match Done::parse(done)? {
        Done::Need(id) => {
            let found = need::require(&state.db, vid, id).await.ok()?;
            let part = part::get(&state.db, vid, found.part_id?).await.ok()?;
            need_banner(vid, "/", &found, need::stage(&found, Some(&part)))
        }
        Done::Todo(id) => {
            let found = todo_svc::require(&state.db, vid, id).await.ok()?;
            todo_banner(vid, "/", &found)
        }
        Done::DeletedTodo(id) => deleted_banner(vid, "/", &state.deleted_todo, id, None),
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

/// The path of a vehicle's page.
pub fn vehicle_path(vid: i32) -> String {
    format!("/vehicles/{vid}")
}

/// The path of a vehicle's printable service history.
pub fn history_path(vid: i32) -> String {
    format!("/vehicles/{vid}/history")
}

/// The path of a vehicle's parts page.
pub fn parts_path(vid: i32) -> String {
    format!("/vehicles/{vid}/parts")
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

pub async fn get_appointment(
    State(state): State<AppState>,
    Path((vid, id)): Path<(i32, i32)>,
    Query(query): Query<PageQuery>,
) -> Response {
    appointment_response(&state, vid, id, Page::from_query(&query), StatusCode::OK).await
}

/// Renders an appointment's page with `status`. `failure` is shown in the row
/// it names, or at the top of the page when that row is not on it.
pub async fn appointment_response(
    state: &AppState,
    vid: i32,
    id: i32,
    view: Page<'_>,
    status: StatusCode,
) -> Response {
    match appointment_page(state, vid, id, view).await {
        Ok(page) => html(status, page.render()),
        Err(e) => load_failed(state, &e),
    }
}

async fn appointment_page(
    state: &AppState,
    vid: i32,
    id: i32,
    view: Page<'_>,
) -> DomainResult<AppointmentPage> {
    let Page {
        done,
        open,
        failure,
    } = view;
    let today = (state.today)();
    let list = checklist::for_appointment(&state.db, vid, id, today).await?;
    let car = vehicle::require(&state.db, vid).await?;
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
        chrome: Chrome::of(state),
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
        vehicle: VehicleLink::new(vid, &car.name),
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
/// names, or at the top of the page when that row is not on it.
pub async fn job_response(
    state: &AppState,
    vid: i32,
    id: i32,
    view: Page<'_>,
    status: StatusCode,
) -> Response {
    match job_page(state, vid, id, view).await {
        Ok(page) => html(status, page.render()),
        Err(e) => load_failed(state, &e),
    }
}

async fn job_page(state: &AppState, vid: i32, id: i32, view: Page<'_>) -> DomainResult<JobPage> {
    let Page {
        done,
        open,
        failure,
    } = view;
    let view = checklist::for_job(&state.db, vid, id).await?;
    let car = vehicle::require(&state.db, vid).await?;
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
        chrome: Chrome::of(state),
        banner: page_banner(vid, &back, done, &view.needs, &[], None, state),
        top_error,
        vid,
        vehicle: VehicleLink::new(vid, &car.name),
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
/// the row it names, or at the top of the page when that row is not on it.
pub async fn sheet_response(
    state: &AppState,
    vid: i32,
    id: i32,
    view: Page<'_>,
    status: StatusCode,
) -> Response {
    match sheet_page(state, vid, id, view.failure).await {
        Ok(page) => html(status, page.render()),
        Err(e) => load_failed(state, &e),
    }
}

async fn sheet_page(
    state: &AppState,
    vid: i32,
    id: i32,
    failure: Option<&Failure>,
) -> DomainResult<SheetPage> {
    let sheet = work_sheet::for_appointment(&state.db, vid, id, (state.today)()).await?;
    let unsettled = unsettled_rows(&sheet, vid, failure);
    let top_error = top_error(failure, |target| match target {
        Target::Need(need_id) => unsettled.iter().any(|u| u.need_id == need_id),
        Target::TodoAdd | Target::Todo => false,
    });
    Ok(SheetPage {
        chrome: Chrome::of(state),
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

pub async fn get_shops(State(state): State<AppState>) -> Response {
    match shop::list(&state.db).await {
        Ok(listings) => {
            let page = ShopsPage {
                chrome: Chrome::of(&state),
                shops: listings.iter().map(Into::into).collect(),
            };
            html(StatusCode::OK, page.render())
        }
        Err(e) => internal(&e),
    }
}

#[derive(Template)]
#[template(path = "shop.html")]
struct ShopPage {
    chrome: Chrome,
    v: ShopPageView,
}

pub async fn get_shop(State(state): State<AppState>, Path(id): Path<i32>) -> Response {
    match shop::history(&state.db, id, (state.today)()).await {
        Ok(history) => {
            let page = ShopPage {
                chrome: Chrome::of(&state),
                v: ShopPageView::from(&history),
            };
            html(StatusCode::OK, page.render())
        }
        Err(e) => load_failed(&state, &e),
    }
}

#[derive(Template)]
#[template(path = "service.html")]
struct ServicePage {
    chrome: Chrome,
    v: ServicePageView,
}

pub async fn get_service(
    State(state): State<AppState>,
    Path((vid, id)): Path<(i32, i32)>,
) -> Response {
    match service_detail::get(&state.db, vid, id).await {
        Ok(detail) => {
            let page = ServicePage {
                chrome: Chrome::of(&state),
                v: ServicePageView::from(&detail),
            };
            html(StatusCode::OK, page.render())
        }
        Err(e) => load_failed(&state, &e),
    }
}

#[derive(Template)]
#[template(path = "vehicle.html")]
struct VehiclePage {
    chrome: Chrome,
    v: VehiclePageView,
}

pub async fn get_vehicle(State(state): State<AppState>, Path(vid): Path<i32>) -> Response {
    match vehicle_detail::get(&state.db, vid, (state.today)()).await {
        Ok(detail) => {
            let page = VehiclePage {
                chrome: Chrome::of(&state),
                v: VehiclePageView::from(&detail),
            };
            html(StatusCode::OK, page.render())
        }
        Err(e) => load_failed(&state, &e),
    }
}

#[derive(Template)]
#[template(path = "history.html")]
struct HistoryPage {
    chrome: Chrome,
    v: HistoryPageView,
}

pub async fn get_history(State(state): State<AppState>, Path(vid): Path<i32>) -> Response {
    match history::for_vehicle(&state.db, vid).await {
        Ok(found) => {
            let page = HistoryPage {
                chrome: Chrome::of(&state),
                v: HistoryPageView::new(&found, &today_label(&state)),
            };
            html(StatusCode::OK, page.render())
        }
        Err(e) => load_failed(&state, &e),
    }
}

#[derive(Template)]
#[template(path = "parts.html")]
struct PartsPage {
    chrome: Chrome,
    v: PartsPageView,
}

pub async fn get_parts(State(state): State<AppState>, Path(vid): Path<i32>) -> Response {
    match parts_history::for_vehicle(&state.db, vid, (state.today)()).await {
        Ok(found) => {
            let page = PartsPage {
                chrome: Chrome::of(&state),
                v: PartsPageView::from(&found),
            };
            html(StatusCode::OK, page.render())
        }
        Err(e) => load_failed(&state, &e),
    }
}

#[derive(Template)]
#[template(path = "milestone.html")]
struct MilestonePage {
    chrome: Chrome,
    v: RetrospectPageView,
}

pub async fn get_milestone(
    State(state): State<AppState>,
    Path((vid, mark)): Path<(i32, i32)>,
) -> Response {
    match milestone::retrospect(&state.db, vid, mark, (state.today)()).await {
        Ok(found) => {
            let page = MilestonePage {
                chrome: Chrome::of(&state),
                v: RetrospectPageView::from(&found),
            };
            html(StatusCode::OK, page.render())
        }
        // A mark off the grid or not reached yet has no page.
        Err(DomainError::Invalid { .. }) => not_found_page(&state),
        Err(e) => load_failed(&state, &e),
    }
}
