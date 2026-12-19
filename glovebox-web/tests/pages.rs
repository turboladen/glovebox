mod common;

use axum::{body::Body, http::StatusCode};
use common::{app, app_with_file, db, demo_app, get, page, request, send, send_bytes, site_nav};
use glovebox_shared::{
    db::DatabaseConnection,
    entities::{incident::IncidentCategory, service_record_line_item::WorkKind},
    inputs::{
        appointment::NewAppointment,
        incident::{NewIncident, When},
        mileage::NewMileageEntry,
        need::NewNeed,
        service_record::NewLineItem,
        todo::NewTodo,
        work_item::NewWorkItem,
    },
    services::{appointment, incident, mileage, model_template, need, todo, waiting, work_item},
    test_support::{VehicleFixture, arrived, date},
};

// A line of a service with the amount the invoice shows and no payer of its
// own.
fn priced_line(description: &str, work_kind: WorkKind, cost: i32) -> NewLineItem {
    NewLineItem {
        description: description.into(),
        work_kind,
        paid_by: None,
        quantity: None,
        unit_cost_cents: None,
        cost_cents: Some(cost),
    }
}

const CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; font-src 'self'; img-src \
                   'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one page's fixture, then a check per row"
)]
async fn open_work_lists_open_appointments_and_jobs_not_scheduled() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf GTI").insert_id(&db).await;
    let a = appointment::create(
        &db,
        v,
        NewAppointment {
            purpose: "60k service".into(),
            planned_date: Some(date("2026-12-01")),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    appointment::create(
        &db,
        v,
        NewAppointment {
            purpose: "Winter tires".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let booked_job = work_item::create(
        &db,
        v,
        NewWorkItem {
            title: "Brake job".into(),
            appointment_id: Some(a),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    for name in ["Front pads", "Front rotors"] {
        need::add(
            &db,
            v,
            booked_job,
            NewNeed {
                name: name.into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    let loose_job = work_item::create(
        &db,
        v,
        NewWorkItem {
            title: "Replace wiper blades".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    need::add(
        &db,
        v,
        loose_job,
        NewNeed {
            name: "Blades".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    for (title, appointment_id) in [("Bring wheel locks", Some(a)), ("Wash the car", None)] {
        todo::add(
            &db,
            v,
            NewTodo {
                title: title.into(),
                appointment_id,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }

    let (status, body) = page(app(db, "live"), get(&open_work_path(v))).await;

    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<h1>Golf GTI: Open work</h1>"), "{body}");
    assert!(
        body.contains("<title>Golf GTI: Open work - Glovebox</title>"),
        "{body}"
    );
    assert!(body.contains("60k service"), "{body}");
    assert!(body.contains("2026-12-01"), "{body}");
    assert!(
        body.contains(
            "<span>Appointment</span><span>Status</span><span>Date</span><span>Shop</span><span \
             class=\"num\">Jobs</span><span class=\"num\">Needs open</span><span \
             class=\"num\">To-dos open</span>"
        ),
        "{body}"
    );
    assert!(
        body.contains(
            r#"<span data-l="Status"><span class="vh">Status </span><span class="pill pill--wait">Booked</span></span>"#
        ),
        "the dated appointment reads booked: {body}"
    );
    assert!(
        body.contains(
            r#"<span data-l="Status"><span class="vh">Status </span><span class="pill pill--plain">Planning</span></span>"#
        ),
        "the undated one reads planning: {body}"
    );
    assert!(
        body.contains(r#"<span class="num" data-l="Jobs"><span class="vh">Jobs </span>1</span>"#),
        "{body}"
    );
    assert!(
        body.contains(
            r#"<span class="num" data-l="Needs open"><span class="vh">Needs open </span><span class="n n--todo">2</span></span>"#
        ),
        "{body}"
    );
    assert!(
        body.contains(
            r#"<span class="num" data-l="To-dos open"><span class="vh">To-dos open </span><span class="n n--todo">1</span></span>"#
        ),
        "{body}"
    );
    // An appointment with nothing open shows plain zeros.
    assert!(
        body.contains(r#"<span class="num" data-l="Needs open"><span class="vh">Needs open </span><span class="n">0</span></span>"#),
        "{body}"
    );
    assert!(body.contains("Winter tires"), "{body}");
    assert!(
        body.contains(r#"<span data-l="Date"><span class="vh">Date </span><span class="empty cap">not booked</span></span>"#),
        "{body}"
    );
    assert!(body.contains("Jobs not scheduled"), "{body}");
    assert!(body.contains("Replace wiper blades"), "{body}");
    assert!(body.contains("<span>Job</span>"), "{body}");
    assert!(
        body.contains(
            r#"<span class="at-job num" data-l="Needs open"><span class="vh">Needs open </span><span class="n n--todo">1</span></span>"#
        ),
        "{body}"
    );
    assert!(body.contains("Wash the car"), "{body}");
    assert!(
        body.contains(r#"<span data-l="Date"><span class="vh">Date </span>2026-12-01</span>"#),
        "{body}"
    );
    assert_eq!(body.matches(">Add a to-do<").count(), 2, "{body}");
    assert!(!body.contains(">Add to-do<"), "{body}");
    assert!(
        !body.contains("Brake job"),
        "a job on an appointment is not unscheduled: {body}"
    );
}

fn open_work_path(v: i32) -> String {
    format!("/vehicles/{v}")
}

fn coming_up_path(v: i32) -> String {
    format!("/vehicles/{v}/coming-up")
}

fn costs_path(v: i32) -> String {
    format!("/vehicles/{v}/costs")
}

// A GTI on the seeded schedule at 64,000 miles, where the 60k spark plugs are
// overdue.
async fn gti_at_64k(db: &DatabaseConnection) -> i32 {
    gti(db, "2017-03-05", 64_000).await
}

// A GTI on the seeded schedule, bought on `purchased` with 40 miles and read
// at `mileage` on the test clock's day.
async fn gti(db: &DatabaseConnection, purchased: &str, mileage: i32) -> i32 {
    let template = model_template::list(db)
        .await
        .unwrap()
        .into_iter()
        .find(|t| t.model.as_deref() == Some("Golf GTI"))
        .expect("seeded GTI template");
    let v = VehicleFixture::new()
        .name("Golf GTI")
        .model_template_id(template.id)
        .purchase_date(purchased)
        .purchase_mileage(40)
        .insert_id(db)
        .await;
    mileage::create(
        db,
        v,
        NewMileageEntry {
            mileage,
            recorded_at: Some(common::today().into()),
            source: None,
            notes: None,
        },
    )
    .await
    .unwrap();
    v
}

// The waiting lists judge by the page's clock, not the machine's: a GTI
// bought 2024-11-23 has its 24-month air filter due 2026-11-23, ten days
// after the test clock's 2026-11-13.
#[tokio::test]
async fn open_work_judges_what_is_due_by_the_page_clock() {
    let db = db().await;
    let v = gti(&db, "2024-11-23", 1_000).await;

    let (_, body) = page(app(db, "live"), get(&open_work_path(v))).await;

    let block = waiting_block(&body);
    assert!(block.contains("Air Filter"), "{block}");
    assert!(block.contains("in 10 days"), "{block}");
}

// The lists of an Open work page other than the to-dos: the panels before
// the to-do panel, and the closing panel that names the lists with no row.
fn waiting_block(body: &str) -> String {
    let main = body.split_once("<main>").expect("the page's content").1;
    let (lists, rest) = main
        .split_once(r#"<section class="section page" id="todos""#)
        .expect("the to-do panel");
    let closing = rest
        .split_once(r#"<section class="section page" aria-labelledby="nothing-title">"#)
        .map_or("", |(_, panel)| panel);
    format!("{lists}{closing}")
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one page's fixture, then a check per row"
)]
async fn open_work_shows_what_is_waiting_before_the_appointments() {
    let db = db().await;
    let v = gti_at_64k(&db).await;
    let plugs = waiting::waiting(&db, v, common::today())
        .await
        .unwrap()
        .maintenance
        .into_iter()
        .find(|m| m.name == "Spark Plugs")
        .unwrap()
        .schedule_item_id;
    let plug_job = work_item::create(
        &db,
        v,
        NewWorkItem {
            title: "Do the plugs".into(),
            schedule_item_id: Some(plugs),
            est_cost_cents: Some(18000),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let wiper = work_item::create(
        &db,
        v,
        NewWorkItem {
            title: "Rear wiper".into(),
            revisit_by_miles: Some(63000),
            est_cost_cents: Some(2500),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    glovebox_shared::test_support::seed_recall(&db, v, "24V123", "Fuel pump").await;
    incident::create(
        &db,
        v,
        NewIncident {
            category: IncidentCategory::ShopObservation,
            title: "Seeping valve cover".into(),
            occurred_at: When::At(date("2026-10-02 09:30:00")),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    appointment::create(
        &db,
        v,
        NewAppointment {
            purpose: "Winter tires".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let (status, body) = page(app(db, "live"), get(&open_work_path(v))).await;

    assert_eq!(status, StatusCode::OK);
    let block = waiting_block(&body);
    let at = |id: &str| {
        let marker = format!(r#"<section class="section page" id="{id}""#);
        body.find(&marker)
            .unwrap_or_else(|| panic!("no panel with the id {id}: {body}"))
    };
    let order = [
        "maintenance",
        "jobs",
        "recalls",
        "incidents",
        "appointments",
    ]
    .map(at);
    assert!(order.is_sorted(), "{order:?}");
    assert!(at("appointments") < at("todos"), "{body}");
    // Every list has a row, so no closing panel names an empty one.
    assert!(!body.contains("Nothing waiting"), "{body}");
    assert!(!block.contains("<form"), "the waiting sheets only show");
    assert!(block.contains("Judged at 64,000 mi"), "{block}");
    assert!(block.contains("Spark Plugs"), "{block}");
    assert!(
        block.contains(r#"<span class="pill pill--bad">Overdue</span>"#),
        "{block}"
    );
    assert!(block.contains("60,040 mi"), "{block}");
    assert!(block.contains("3,960 mi over"), "{block}");
    assert!(
        block.contains(&format!(
            r#"<a href="/vehicles/{v}/jobs/{plug_job}">Job planned</a>"#
        )),
        "{block}"
    );
    let sheet = |from: &str, to: &str| {
        let start = block.find(from).unwrap();
        &block[start..start + block[start..].find(to).unwrap()]
    };
    let due = sheet("Maintenance due", "Jobs not scheduled");
    assert!(
        due.contains("Not planned"),
        "another due item has no job: {due}"
    );
    assert!(!due.contains("on an appointment"), "{due}");
    // A job with no needs is listed, with its estimate and its revisit status.
    let jobs = sheet("Jobs not scheduled", "Open recalls");
    assert!(
        jobs.contains("$25.00") && jobs.contains("$180.00"),
        "{jobs}"
    );
    assert!(
        jobs.contains(r#"<span class="pill pill--bad">Overdue</span>"#),
        "{jobs}"
    );
    assert!(
        block.contains(&format!(
            r#"<a href="/vehicles/{v}/jobs/{wiper}">Rear wiper</a>"#
        )),
        "{block}"
    );
    assert!(
        block.contains("Fuel pump") && block.contains("24V123"),
        "{block}"
    );
    assert!(block.contains("Seeping valve cover"), "{block}");
    assert!(block.contains("Shop observation"), "{block}");
    assert!(block.contains("2026-10-02"), "{block}");
    assert!(
        !block.contains("09:30"),
        "a page date is YYYY-MM-DD: {block}"
    );
}

#[tokio::test]
async fn open_work_says_so_when_nothing_is_waiting() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf GTI").insert_id(&db).await;

    let (_, body) = page(app(db, "live"), get(&open_work_path(v))).await;

    let block = waiting_block(&body);
    // An empty list is a sentence in the one closing panel, under the id a
    // link to the list names, and it is no panel of its own.
    for entry in [
        r#"<li class="row row--figures" id="maintenance"><span class="key">Maintenance due</span><span class="span2">No maintenance is due. <span class="l">Judged at about 0 mi (estimated)</span></span></li>"#,
        r#"<li class="row row--figures" id="jobs"><span class="key">Jobs not scheduled</span><span class="span2">No jobs waiting for an appointment.</span></li>"#,
        r#"<li class="row row--figures" id="recalls"><span class="key">Open recalls</span><span class="span2">No open recalls.</span></li>"#,
        r#"<li class="row row--figures" id="incidents"><span class="key">Open incidents</span><span class="span2">No open incidents.</span></li>"#,
        r#"<li class="row row--figures" id="appointments"><span class="key">Appointments</span><span class="span2">No open appointments.</span></li>"#,
    ] {
        assert!(block.contains(entry), "{entry}: {block}");
    }
    assert_eq!(
        body.matches("<section class=\"section page\"").count(),
        2,
        "{body}"
    );
    // The to-do panel shows with no to-do, because it holds the add form.
    assert!(
        body.contains(r#"<section class="section page" id="todos""#)
            && body.contains("No open to-dos."),
        "{body}"
    );
    for id in [
        "maintenance",
        "jobs",
        "recalls",
        "incidents",
        "appointments",
        "todos",
    ] {
        assert_eq!(body.matches(&format!(r#" id="{id}""#)).count(), 1, "{id}");
    }
}

// An archived car has no card. The Garage page lists it by name under
// "Archived", linked to its History page, so its pages stay reachable.
#[tokio::test]
async fn the_garage_lists_an_archived_car_by_name_and_gives_it_no_card() {
    let db = db().await;
    let kept = VehicleFixture::new().name("Golf GTI").insert_id(&db).await;
    let sold = VehicleFixture::new().name("Old Jetta").insert_id(&db).await;
    plain_service(&db, sold, 30, "Jetta oil change").await;
    let (_, before) = page(app(db.clone(), "live"), get("/")).await;
    assert!(!before.contains("Archived"), "{before}");
    glovebox_shared::services::vehicle::archive(
        &db,
        sold,
        glovebox_shared::inputs::vehicle::VehicleSale::default(),
    )
    .await
    .unwrap();

    let (status, body) = page(app(db.clone(), "live"), get("/")).await;

    assert_eq!(status, StatusCode::OK);
    assert!(card(&body, kept).contains("Golf GTI"), "{body}");
    assert_eq!(body.matches(r#" id="car-"#).count(), 1);
    let archived = between(
        &body,
        r#"<h2 id="archived-title">Archived</h2>"#,
        "</section>",
    )
    .expect("the archived cars");
    assert!(
        archived.contains(&format!(
            r#"<li><a href="/vehicles/{sold}/history">Old Jetta</a></li>"#
        )),
        "{archived}"
    );
    assert_eq!(body.matches("Old Jetta").count(), 1, "{body}");
    for absent in ["Jetta oil change", "$45.00", "No vehicles yet.", "<form"] {
        assert!(!body.contains(absent), "{absent} is shown: {body}");
    }

    // A garage that holds only archived cars lists them and shows no card.
    glovebox_shared::services::vehicle::archive(
        &db,
        kept,
        glovebox_shared::inputs::vehicle::VehicleSale::default(),
    )
    .await
    .unwrap();
    let (_, body) = page(app(db, "live"), get("/")).await;
    assert_eq!(body.matches(r#" id="car-"#).count(), 0);
    assert!(
        body.contains(&format!(
            r#"<li><a href="/vehicles/{kept}/history">Golf GTI</a></li>"#
        )),
        "{body}"
    );
    assert!(!body.contains("No vehicles yet."), "{body}");
}

#[tokio::test]
async fn open_work_says_how_many_due_items_are_already_on_an_appointment() {
    let db = db().await;
    let v = gti_at_64k(&db).await;
    let due = waiting::waiting(&db, v, common::today())
        .await
        .unwrap()
        .maintenance;
    let appt = appointment::create(
        &db,
        v,
        NewAppointment {
            purpose: "Everything due".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    for item in &due {
        work_item::create(
            &db,
            v,
            NewWorkItem {
                title: item.name.clone(),
                schedule_item_id: Some(item.schedule_item_id),
                appointment_id: Some(appt),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }

    let (_, body) = page(app(db, "live"), get(&open_work_path(v))).await;

    let block = waiting_block(&body);
    assert!(
        block.contains(&format!(
            r#"<li class="row row--figures" id="maintenance"><span class="key">Maintenance due</span><span class="span2">None waiting for an appointment. <span class="l">plus {} on an appointment</span> <span class="l">Judged at 64,000 mi</span></span></li>"#,
            due.len()
        )),
        "{block}"
    );
    assert!(!block.contains("No maintenance is due."), "{block}");
}

// The page edits no research facts, so every page says where they are changed.
#[tokio::test]
async fn every_page_says_research_facts_are_changed_through_claude() {
    const HINT: &str = "To add or change options, prices, part numbers or fitment, ask Claude.";
    let (_, home) = page(app(db().await, "live"), get("/")).await;
    let (_, missing) = page(app(db().await, "live"), get("/vehicles/99/jobs/99")).await;

    assert!(home.contains(HINT), "{home}");
    assert!(missing.contains(HINT), "{missing}");
}

#[tokio::test]
async fn every_page_names_its_environment_and_an_overriding_file() {
    let (_, test_body) = page(app(db().await, "test"), get("/")).await;
    let (_, live_body) = page(app(db().await, "live"), get("/")).await;
    let (_, file_body) = page(app_with_file(db().await, "test", "glovebox.db"), get("/")).await;

    assert!(
        test_body.contains(r#"<span class="pill pill--env""#),
        "{test_body}"
    );
    assert!(test_body.contains(">test</span>"), "{test_body}");
    assert!(live_body.contains(">live</span>"), "{live_body}");
    assert!(
        file_body.contains(">test \u{b7} glovebox.db</span>"),
        "{file_body}"
    );
}

#[tokio::test]
async fn foreign_host_is_403() {
    let on_host = |host: &str| {
        axum::http::Request::get("/")
            .header("host", host)
            .body(Body::empty())
            .unwrap()
    };

    for host in [
        "evil.example",
        "evil.example:4828",
        "127.0.0.1.evil.example:4828",
    ] {
        let (status, _) = page(app(db().await, "live"), on_host(host)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{host}");
    }
    for host in ["127.0.0.1:4828", "localhost:4828"] {
        let (status, _) = page(app(db().await, "live"), on_host(host)).await;
        assert_eq!(status, StatusCode::OK, "{host}");
    }
}

#[tokio::test]
async fn cross_origin_post_is_403() {
    let post = |origin: Option<&str>| {
        let mut req = request("POST", "/");
        if let Some(origin) = origin {
            req = req.header("origin", origin);
        }
        req.body(Body::empty()).unwrap()
    };

    let (status, _) = page(app(db().await, "live"), post(Some("http://evil.example"))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = page(app(db().await, "live"), post(Some("null"))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // An origin on the same host passes the guard and reaches the router,
    // which has no POST route for `/`.
    let (status, _) = page(app(db().await, "live"), post(Some("http://127.0.0.1:4828"))).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    let (status, _) = page(app(db().await, "live"), post(None)).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn every_response_carries_the_csp() {
    let foreign = axum::http::Request::get("/")
        .header("host", "evil.example")
        .body(Body::empty())
        .unwrap();
    let wrong_method = request("POST", "/").body(Body::empty()).unwrap();
    for req in [get("/"), get("/nowhere"), foreign, wrong_method] {
        let (res, _) = send(app(db().await, "live"), req).await;
        let status = res.status();
        assert_eq!(
            res.headers()
                .get("content-security-policy")
                .map(|v| v.to_str().unwrap()),
            Some(CSP),
            "status {status}"
        );
    }
}

#[tokio::test]
async fn unknown_path_is_404_page() {
    let (status, body) = page(app(db().await, "live"), get("/nowhere")).await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("<html"), "{body}");
    assert!(body.contains("Page not found"), "{body}");
    assert!(body.contains(r#"href="/""#), "{body}");
}

#[tokio::test]
async fn cross_site_fetch_metadata_post_is_403() {
    for site in ["cross-site", "same-site"] {
        let req = request("POST", "/")
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap();
        let (status, _) = page(app(db().await, "live"), req).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{site}");
    }
    for site in ["same-origin", "none"] {
        let req = request("POST", "/")
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap();
        let (status, _) = page(app(db().await, "live"), req).await;
        assert_ne!(status, StatusCode::FORBIDDEN, "{site}");
    }
}

#[tokio::test]
async fn font_files_are_served_as_woff2() {
    for path in [
        "/assets/barlow-400.woff2",
        "/assets/barlow-600.woff2",
        "/assets/jetbrains-mono-400.woff2",
        "/assets/jetbrains-mono-600.woff2",
    ] {
        let (res, body) = send_bytes(app(db().await, "live"), get(path)).await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        assert_eq!(res.headers()["content-type"], "font/woff2", "{path}");
        assert_eq!(
            res.headers()["cache-control"],
            "public, max-age=604800",
            "{path}"
        );
        assert!(body.starts_with(b"wOF2"), "{path}");
    }
}

#[tokio::test]
async fn the_sites_icon_is_served_as_svg_and_every_page_names_it() {
    let (res, body) = send_bytes(app(db().await, "live"), get("/assets/favicon.svg")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "image/svg+xml");
    assert!(body.starts_with(b"<svg "), "{body:?}");
    let (res, _) = send_bytes(app(db().await, "live"), get("/assets/nothing.svg")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let (_, home) = page(app(db().await, "live"), get("/")).await;
    assert!(
        home.contains(r#"<link rel="icon" type="image/svg+xml" href="/assets/favicon.svg">"#),
        "{home}"
    );
}

// A request that names a font's tag gets 304 and no body, and a tag a cache
// marked weak still matches.
#[tokio::test]
async fn a_font_request_that_names_its_tag_gets_304() {
    for path in [
        "/assets/barlow-400.woff2",
        "/assets/jetbrains-mono-600.woff2",
    ] {
        let (res, _) = send_bytes(app(db().await, "live"), get(path)).await;

        // A request that names the font's tag gets 304 and no body.
        let etag = res.headers()["etag"].to_str().unwrap().to_owned();
        assert!(etag.starts_with('"') && etag.len() == 18, "{etag}");
        let again = request("GET", path)
            .header("if-none-match", &etag)
            .body(Body::empty())
            .unwrap();
        let (res, body) = send_bytes(app(db().await, "live"), again).await;
        assert_eq!(res.status(), StatusCode::NOT_MODIFIED, "{path}");
        assert!(body.is_empty(), "{path}");
        // A tag a cache marked weak still matches.
        let weak = request("GET", path)
            .header("if-none-match", format!("W/{etag}"))
            .body(Body::empty())
            .unwrap();
        let (res, _) = send_bytes(app(db().await, "live"), weak).await;
        assert_eq!(res.status(), StatusCode::NOT_MODIFIED, "{path}");
    }
}

#[tokio::test]
async fn every_page_loads_the_bundled_typeface_and_labels_the_database() {
    let (_, body) = page(app(db().await, "live"), get("/")).await;
    for file in [
        "barlow-400",
        "barlow-600",
        "jetbrains-mono-400",
        "jetbrains-mono-600",
    ] {
        let rule = format!(r#"url("/assets/{file}.woff2")"#);
        assert!(body.contains(&rule), "missing {rule}");
    }
    assert!(
        body.contains(r#"<span class="l">Database </span><span class="pill pill--env""#),
        "{body}"
    );
    assert!(body.contains(r#"<span class="l">Today </span>"#), "{body}");
}

// A vehicle with one appointment holding: "Front brakes" with an owner part
// bought (rotors × 2, ATE 13.0460) and a shop need (brake fluid); "Cabin
// filter" whose only need is installed; and a done job "Old job". Returns
// (vehicle, appointment, brakes job).
async fn sheet_fixture(db: &DatabaseConnection) -> (i32, i32, i32) {
    use glovebox_shared::{
        entities::{part::Supplier, work_item::JobStatus},
        inputs::{need::UpdateNeed, part::NewPart},
        services::part,
        test_support::{add_job, set_job_status},
    };
    let v = VehicleFixture::new().name("Golf GTI").insert_id(db).await;
    let a = appointment::create(
        db,
        v,
        NewAppointment {
            purpose: "Brakes".into(),
            shop: Some(glovebox_shared::inputs::shop::ShopChoice::Id(
                glovebox_shared::test_support::add_shop(db, "Smith Auto").await,
            )),
            planned_date: Some(date("2026-11-20")),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let brakes = add_job(db, v, "Front brakes", Some(a)).await;
    let cabin = add_job(db, v, "Cabin filter", Some(a)).await;
    let old = add_job(db, v, "Old job", Some(a)).await;
    let add = |job_id: i32, name: &'static str, quantity: i32| {
        need::add(
            db,
            v,
            job_id,
            NewNeed {
                name: name.into(),
                quantity: Some(quantity),
                ..Default::default()
            },
        )
    };
    let rotors = add(brakes, "Rotors", 2).await.unwrap().id;
    let fluid = add(brakes, "Brake fluid", 1).await.unwrap().id;
    let filter = add(cabin, "Cabin filter", 1).await.unwrap().id;
    let bought = part::create(
        db,
        v,
        NewPart {
            name: "Rotors".into(),
            manufacturer: Some("ATE".into()),
            part_number: Some("13.0460".into()),
            supplied_by: Some(Supplier::Owner),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    need::link_part(db, v, rotors, bought.id, Some(arrived("2026-11-12")))
        .await
        .unwrap();
    need::update(
        db,
        v,
        fluid,
        UpdateNeed {
            supplied_by: Some(Some(Supplier::Shop)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let fitted = part::create(
        db,
        v,
        NewPart {
            name: "Cabin filter".into(),
            fitting: glovebox_shared::inputs::part::NewFitting::Installed(
                glovebox_shared::inputs::part::Install {
                    date: Some(date("2026-11-01")),
                    ..Default::default()
                },
            ),
            supplied_by: Some(Supplier::Owner),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    need::link_part(db, v, filter, fitted.id, None)
        .await
        .unwrap();
    set_job_status(db, v, old, JobStatus::Done).await;
    (v, a, brakes)
}

fn sheet_path(v: i32, a: i32) -> String {
    format!("/vehicles/{v}/appointments/{a}/print")
}

#[tokio::test]
async fn print_sheet_lists_jobs_and_both_part_lists() {
    let db = db().await;
    let (v, a, _) = sheet_fixture(&db).await;

    let (status, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body.contains("Golf GTI — Smith Auto — 2026-11-20"),
        "{body}"
    );
    assert!(body.contains("Front brakes"), "{body}");
    assert!(body.contains(r#"class="ws-box""#), "{body}");
    assert!(body.contains("I'm supplying"), "{body}");
    assert!(body.contains("Rotors × 2"), "{body}");
    assert!(
        body.contains(r#"<span class="pn">ATE 13.0460</span>"#),
        "{body}"
    );
    assert!(body.contains("Please supply"), "{body}");
    assert!(body.contains("Brake fluid"), "{body}");
    assert!(!body.contains("Old job"), "{body}");
}

#[tokio::test]
async fn print_sheet_prints_job_and_part_notes_only_when_present() {
    use glovebox_shared::{
        inputs::{
            part::{PartFilter, UpdatePart},
            work_item::UpdateWorkItem,
        },
        services::{part, work_item},
    };
    let db = db().await;
    let (v, a, brakes) = sheet_fixture(&db).await;

    let (_, plain) = page(app(db.clone(), "test"), get(&sheet_path(v, a))).await;
    assert!(!plain.contains(r#"class="ws-note""#), "{plain}");

    work_item::update(
        &db,
        v,
        brakes,
        UpdateWorkItem {
            notes: Some(Some("Don't re-use the <old> bolts.".into())),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let rotors = part::list(&db, v, PartFilter::default())
        .await
        .unwrap()
        .into_iter()
        .find(|p| p.part.name == "Rotors")
        .unwrap()
        .part
        .id;
    part::update(
        &db,
        v,
        rotors,
        UpdatePart {
            notes: Some(Some("Torque to 20 Nm.".into())),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let (status, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body.contains(r#"<p class="ws-note">Don&#39;t re-use the &#60;old&#62; bolts.</p>"#),
        "{body}"
    );
    assert!(
        body.contains(r#"<span class="ws-note">Torque to 20 Nm.</span>"#),
        "{body}"
    );
}

#[tokio::test]
async fn print_sheet_prints_a_linked_shop_parts_notes_under_please_supply() {
    use glovebox_shared::{
        entities::part::Supplier,
        inputs::{need::NewNeed, part::NewPart},
        services::{need, part},
    };
    let db = db().await;
    let (v, a, brakes) = sheet_fixture(&db).await;
    let seal = need::add(
        &db,
        v,
        brakes,
        NewNeed {
            name: "Caliper seal".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let bought = part::create(
        &db,
        v,
        NewPart {
            name: "Caliper seal".into(),
            notes: Some("Use the red grease.".into()),
            supplied_by: Some(Supplier::Shop),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    need::link_part(&db, v, seal, bought.id, None)
        .await
        .unwrap();

    let (status, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let please = body.split("Please supply").nth(1).expect("a shop list");
    assert!(
        please.contains(r#"Caliper seal<span class="ws-note">Use the red grease.</span></li>"#),
        "{body}"
    );
}

#[tokio::test]
async fn print_sheet_boxes_each_owner_part_and_lists_a_kits_contents() {
    use glovebox_shared::{
        inputs::part::{NewPartContent, PartFilter, UpdatePart},
        services::part,
    };
    let db = db().await;
    let (v, a, _) = sheet_fixture(&db).await;
    let rotors = part::list(&db, v, PartFilter::default())
        .await
        .unwrap()
        .into_iter()
        .find(|p| p.part.name == "Rotors")
        .unwrap()
        .part
        .id;
    part::update(
        &db,
        v,
        rotors,
        UpdatePart {
            add_contents: vec![
                NewPartContent {
                    name: "Rotor bolts".into(),
                    manufacturer: Some("Febi".into()),
                    part_number: Some("N 911 568 01".into()),
                    quantity: Some(4),
                },
                NewPartContent {
                    name: "Anti-squeal paste".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let (status, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("Rotor bolts × 4"), "{body}");
    assert!(
        body.contains(r#"<span class="pn">Febi N 911 568 01</span>"#),
        "{body}"
    );
    assert!(body.contains("Anti-squeal paste"), "{body}");
    // The sheet has a box for each of the two jobs, one for the rotors and one
    // for each of the two items in their kit, which makes five.
    assert_eq!(body.matches(r#"class="ws-box""#).count(), 5, "{body}");
}

#[tokio::test]
async fn print_sheet_omits_empty_groups() {
    let db = db().await;
    let (v, a, brakes) = sheet_fixture(&db).await;
    work_item::delete(&db, v, brakes).await.unwrap();

    let (_, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert!(body.contains("Cabin filter"), "{body}");
    assert!(!body.contains("Please supply"), "{body}");
    assert!(!body.contains("I'm supplying"), "{body}");
}

#[tokio::test]
async fn print_sheet_warns_about_unsettled_needs() {
    let db = db().await;
    let (v, a, brakes) = sheet_fixture(&db).await;
    let pads = need::add(
        &db,
        v,
        brakes,
        NewNeed {
            name: "Brake pads".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;

    let (_, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert!(body.contains("Before you print"), "{body}");
    assert!(body.contains("Brake pads (Front brakes)"), "{body}");
    assert!(
        body.contains(&format!(r#"action="/vehicles/{v}/needs/{pads}/supplier""#)),
        "{body}"
    );
    assert!(
        body.contains(r#"name="supplied_by" value="shop""#),
        "{body}"
    );
    assert!(
        body.contains(&format!(r#"name="back" value="{}""#, sheet_path(v, a))),
        "{body}"
    );
    assert!(
        body.contains(&format!(
            r#"href="/vehicles/{v}/jobs/{brakes}?open=need-{pads}#need-{pads}""#
        )),
        "{body}"
    );
    assert!(!body.contains("Everything is settled."), "{body}");
}

#[tokio::test]
async fn print_sheet_says_everything_is_settled() {
    let db = db().await;
    let (v, a, _) = sheet_fixture(&db).await;

    let (_, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert!(body.contains("Everything is settled."), "{body}");
    assert!(!body.contains("Before you print"), "{body}");
}

#[tokio::test]
async fn print_sheet_with_no_planned_jobs_says_so() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf GTI").insert_id(&db).await;
    let a = appointment::create(
        &db,
        v,
        NewAppointment {
            purpose: "Brakes".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;

    let (_, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert!(
        body.contains("No planned jobs on this appointment."),
        "{body}"
    );
    assert!(!body.contains("Everything is settled."), "{body}");
}

// An appointment with no jobs for a vehicle recorded with `details`.
async fn sheet_for_car(
    db: &DatabaseConnection,
    details: glovebox_shared::inputs::vehicle::NewVehicle,
) -> (i32, i32) {
    let v = glovebox_shared::services::vehicle::create(db, details)
        .await
        .unwrap()
        .id;
    let a = appointment::create(
        db,
        v,
        NewAppointment {
            purpose: "Brakes".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    (v, a)
}

#[tokio::test]
async fn print_sheet_heading_names_the_car() {
    use glovebox_shared::inputs::vehicle::NewVehicle;
    let db = db().await;
    let (v, a) = sheet_for_car(
        &db,
        NewVehicle {
            name: "Greta".into(),
            year: Some(2017),
            make: Some("Volkswagen".into()),
            model: Some("Golf GTI".into()),
            trim_level: Some("Autobahn".into()),
            vin: Some("3VW447AU9HM012345".into()),
            license_plate: Some("ABC 1234".into()),
            purchase_date: Some(date("2017-03-05")),
            purchase_mileage: Some(40),
            ..Default::default()
        },
    )
    .await;
    let read_on = common::today() - chrono::Days::new(12);
    for (day, miles) in [
        (common::today() - chrono::Days::new(73), 60_000),
        (read_on, 61_000),
    ] {
        mileage::create(
            &db,
            v,
            NewMileageEntry {
                mileage: miles,
                recorded_at: Some(day.into()),
                source: None,
                notes: None,
            },
        )
        .await
        .unwrap();
    }

    let (_, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert!(body.contains("<h1>Greta</h1>"), "{body}");
    assert!(
        body.contains(r#"<p class="ws-car">2017 Volkswagen Golf GTI Autobahn</p>"#),
        "{body}"
    );
    assert!(
        body.contains(r#"<span class="l">VIN</span> 3VW447AU9HM012345</span>"#),
        "{body}"
    );
    assert!(
        body.contains(r#"<span class="l">Plate</span> ABC 1234</span>"#),
        "{body}"
    );
    // The page's day is twelve days after the reading, and the sheet prints
    // the reading, not a projection from it.
    let odometer = format!(r#"<span class="l">Odometer</span> 61,000 mi on {read_on}</span>"#);
    assert!(body.contains(&odometer), "{body}");
}

#[tokio::test]
async fn print_sheet_heading_omits_what_the_car_lacks() {
    use glovebox_shared::inputs::vehicle::NewVehicle;
    let db = db().await;
    let (bare, bare_sheet) = sheet_for_car(
        &db,
        NewVehicle {
            name: "Greta".into(),
            purchase_mileage: Some(40),
            ..Default::default()
        },
    )
    .await;
    let (plated, plated_sheet) = sheet_for_car(
        &db,
        NewVehicle {
            name: "Otto".into(),
            make: Some("Audi".into()),
            license_plate: Some("ABC 1234".into()),
            ..Default::default()
        },
    )
    .await;

    let (_, body) = page(app(db.clone(), "test"), get(&sheet_path(bare, bare_sheet))).await;
    assert!(body.contains("<h1>Greta</h1>"), "{body}");
    for absent in [r#"class="ws-car""#, r#"class="ws-facts""#] {
        assert!(!body.contains(absent), "{absent}: {body}");
    }

    let (_, body) = page(app(db, "test"), get(&sheet_path(plated, plated_sheet))).await;
    assert!(body.contains(r#"<p class="ws-car">Audi</p>"#), "{body}");
    assert!(
        body.contains(r#"<span class="l">Plate</span> ABC 1234</span>"#),
        "{body}"
    );
    for absent in [">VIN<", ">Odometer<"] {
        assert!(!body.contains(absent), "{absent}: {body}");
    }
}

#[tokio::test]
async fn print_sheet_prints_the_symptom_of_a_job_filed_from_an_incident() {
    let db = db().await;
    let (v, a, _) = sheet_fixture(&db).await;
    let rattle = incident::create(
        &db,
        v,
        NewIncident {
            title: "Rattle from the driver's side".into(),
            description: Some("Over bumps below 20 mph.".into()),
            occurred_at: (common::today() - chrono::Days::new(11)).into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .incident
    .id;
    // One diagnostic visit addresses a second complaint as well.
    let pull = incident::create(
        &db,
        v,
        NewIncident {
            title: "Pulls to the left".into(),
            occurred_at: (common::today() - chrono::Days::new(3)).into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .incident
    .id;
    work_item::create(
        &db,
        v,
        NewWorkItem {
            title: "Diagnose the rattle".into(),
            incident_ids: vec![rattle, pull],
            appointment_id: Some(a),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let (_, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert!(
        body.contains(
            "<p class=\"ws-note\"><b>Reported symptom:</b> Rattle from the driver&#39;s side<span \
             class=\"ws-note\">Over bumps below 20 mph.</span></p><p \
             class=\"ws-note\"><b>Reported symptom:</b> Pulls to the left</p>"
        ),
        "{body}"
    );
    assert_eq!(body.matches("Reported symptom").count(), 2, "{body}");
}

#[tokio::test]
async fn print_sheet_prints_no_symptom_for_a_job_filed_from_no_incident() {
    let db = db().await;
    let (v, a, _) = sheet_fixture(&db).await;

    let (_, body) = page(app(db, "test"), get(&sheet_path(v, a))).await;

    assert!(body.contains("Front brakes"), "{body}");
    assert!(!body.contains("Reported symptom"), "{body}");
}

#[tokio::test]
async fn print_sheet_of_another_vehicles_appointment_is_not_found() {
    let db = db().await;
    let (_, a, _) = sheet_fixture(&db).await;
    let other = VehicleFixture::new().name("Other").insert_id(&db).await;

    let (status, wrong) = page(app(db.clone(), "test"), get(&sheet_path(other, a))).await;
    let (_, missing) = page(app(db, "test"), get(&sheet_path(other, 9999))).await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(wrong, missing.replace("9999", &a.to_string()));
}

#[tokio::test]
async fn appointment_page_links_to_its_print_sheet() {
    let db = db().await;
    let (v, a, _) = sheet_fixture(&db).await;

    let (_, body) = page(
        app(db, "test"),
        get(&format!("/vehicles/{v}/appointments/{a}")),
    )
    .await;

    assert!(
        body.contains(&format!(r#"href="{}""#, sheet_path(v, a))),
        "{body}"
    );
    assert!(body.contains("Print sheet"), "{body}");
}

// Two shops: "Smith Auto" with two Golf services (one partly paid by
// insurance, one with no total), an Alltrack service, an appointment in
// planning and a cancelled one; and "Acme Tires" with nothing. Returns
// (Smith Auto, Golf, the planning appointment).
async fn shop_fixture(db: &DatabaseConnection) -> (i32, i32, i32) {
    use glovebox_shared::{
        entities::{
            service_record::{Payer, Performer},
            service_record_line_item::WorkKind,
        },
        inputs::{
            service_record::{NewLineItem, NewServiceRecord},
            shop::{NewShop, ShopChoice},
        },
        services::{service_record, shop},
    };
    let smith = shop::create(
        db,
        NewShop {
            name: "Smith Auto".into(),
            address: Some("1 Main St".into()),
            phone: Some("555-0100".into()),
            website: Some("https://smith.example".into()),
            specialty: Some("VW".into()),
            notes: Some("Ask for Pat".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    glovebox_shared::test_support::add_shop(db, "Acme Tires").await;
    let golf = VehicleFixture::new().name("Golf").insert_id(db).await;
    let alltrack = VehicleFixture::new().name("Alltrack").insert_id(db).await;
    let service = |on: &str, description: &str, total: Option<i32>, lines| NewServiceRecord {
        service_date: date(on),
        performed_by: Some(Performer::Shop),
        shop: Some(ShopChoice::Id(smith)),
        description: Some(description.into()),
        total_cost_cents: total,
        line_items: lines,
        ..Default::default()
    };
    let line = |description: &str, paid_by, cents| NewLineItem {
        description: description.into(),
        work_kind: WorkKind::Repair,
        paid_by,
        quantity: None,
        unit_cost_cents: None,
        cost_cents: Some(cents),
    };
    service_record::create(
        db,
        golf,
        service(
            "2026-10-01",
            "Windshield and wipers",
            Some(50_000),
            Some(vec![
                line("Windshield", Some(Payer::Insurance), 20_000),
                line("Wipers", None, 30_000),
            ]),
        ),
    )
    .await
    .unwrap();
    service_record::create(db, golf, service("2026-09-01", "Inspection", None, None))
        .await
        .unwrap();
    service_record::create(
        db,
        alltrack,
        service("2026-11-01", "Oil change", Some(12_000), None),
    )
    .await
    .unwrap();
    let planning = appointment::create(
        db,
        golf,
        NewAppointment {
            purpose: "Rear brakes".into(),
            shop: Some(ShopChoice::Id(smith)),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let dropped = appointment::create(
        db,
        alltrack,
        NewAppointment {
            purpose: "Alignment".into(),
            shop: Some(ShopChoice::Id(smith)),
            planned_date: Some(date("2026-11-20")),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    appointment::cancel(db, alltrack, dropped).await.unwrap();
    (smith, golf, planning)
}

// `html` without its visually hidden label spans.
fn without_hidden_labels(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some((before, after)) = rest.split_once(r#"<span class="vh">"#) {
        out.push_str(before);
        rest = after.split_once("</span>").map_or("", |(_, tail)| tail);
    }
    out.push_str(rest);
    out
}

// The rows of the section headed `heading`, each with its tags stripped and
// its whitespace collapsed.
fn section_rows(body: &str, heading: &str) -> Vec<String> {
    // A heading ends with its words, or with its count after them.
    let section = [
        format!(">{heading}</h2>"),
        format!(r#">{heading} <span class="n tally">"#),
    ]
    .iter()
    .find_map(|head| body.split(head.as_str()).nth(1))
    .unwrap_or_else(|| panic!("no {heading} section: {body}"));
    rows_of(section.split("</section>").next().unwrap_or_default())
}

// The ledger rows in `html`, each with its tags stripped and its whitespace
// collapsed.
fn rows_of(html: &str) -> Vec<String> {
    html.split("<li class=\"row")
        .skip(1)
        .map(|row| {
            let row = row.split("</li>").next().unwrap_or_default();
            let row = row.split_once('>').map_or("", |(_, rest)| rest);
            // The hidden labels have their own test, so a row reads here
            // as it does on a wide window.
            let row = without_hidden_labels(row);
            let mut text = String::new();
            let mut in_tag = false;
            for c in row.chars() {
                match c {
                    '<' => in_tag = true,
                    '>' => {
                        in_tag = false;
                        text.push(' ');
                    }
                    _ if !in_tag => text.push(c),
                    _ => {}
                }
            }
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .collect()
}

#[tokio::test]
async fn shops_page_lists_each_shop_with_its_counts() {
    let db = db().await;
    let (smith, _, _) = shop_fixture(&db).await;
    let (status, body) = page(app(db, "test"), get("/shops")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains(&format!(r#"<a href="/shops/{smith}">Smith Auto</a>"#)),
        "{body}"
    );
    assert_eq!(
        section_rows(&body, "Directory"),
        [
            "Acme Tires 0 0 No services",
            "Smith Auto 1 Main St 3 2 2026-11-01",
        ]
    );
}

#[tokio::test]
async fn an_empty_directory_says_so() {
    let (status, body) = page(app(db().await, "test"), get("/shops")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("No shops yet. Ask Claude to add one."),
        "{body}"
    );
}

#[tokio::test]
async fn a_shop_page_shows_its_work_across_vehicles_and_what_it_cost() {
    let db = db().await;
    let (smith, golf, planning) = shop_fixture(&db).await;
    let (status, body) = page(app(db, "test"), get(&format!("/shops/{smith}"))).await;
    assert_eq!(status, StatusCode::OK);
    for detail in [
        r#"<span class="l">Address</span>1 Main St"#,
        r#"<span class="l">Phone</span>555-0100"#,
        r#"<span class="l">Website</span><a href="https://smith.example" target="_blank" rel="noopener noreferrer">https://smith.example</a>"#,
        r#"<span class="l">Specialty</span>VW"#,
        r#"<span class="l">Invoiced</span><span class="price">$620.00</span>"#,
        r#"<span class="l">You paid</span><span class="price">$420.00</span>"#,
        "Ask for Pat",
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
    assert_eq!(
        section_rows(&body, "Services"),
        [
            "2026-11-01 Alltrack Oil change $120.00 $120.00",
            "2026-10-01 Golf Windshield and wipers $500.00 $300.00",
            "2026-09-01 Golf Inspection No total",
        ]
    );
    assert_eq!(
        section_rows(&body, "Appointments"),
        [
            "Alignment Alltrack 2026-11-20 Cancelled",
            "Rear brakes Golf not booked Planning",
        ]
    );
    assert!(
        body.contains(&format!(
            r#"<a href="/vehicles/{golf}/appointments/{planning}">Rear brakes</a>"#
        )),
        "{body}"
    );
    assert!(body.contains("pill pill--plain\">Cancelled"), "{body}");
}

// A shop's page lists the work of every car, so each car's name on it links
// to that car's Open work tab.
#[tokio::test]
async fn a_shop_page_links_each_cars_name_to_the_cars_page() {
    let db = db().await;
    let (smith, golf, _) = shop_fixture(&db).await;
    let alltrack = glovebox_shared::services::vehicle::list(&db, false)
        .await
        .unwrap()
        .into_iter()
        .find(|v| v.name == "Alltrack")
        .expect("the fixture's Alltrack")
        .id;

    let (_, body) = page(app(db, "test"), get(&format!("/shops/{smith}"))).await;

    // The Golf has two services and one appointment at the shop, and the
    // Alltrack one of each.
    for (id, name, rows) in [(golf, "Golf", 3), (alltrack, "Alltrack", 2)] {
        let cell = format!(
            r#"<span data-l="Vehicle"><span class="vh">Vehicle </span><a href="/vehicles/{id}">{name}</a></span>"#
        );
        assert_eq!(body.matches(&cell).count(), rows, "{name}: {body}");
    }
    assert_eq!(body.matches(r#"<span data-l="Vehicle">"#).count(), 5);
}

// The browser title of a page of a car names the car first, as a tab's title
// does, so the browser tabs of two cars read differently. A job, an
// appointment and a service take the rest of the title from their heading,
// and the work sheet and the printable history name themselves.
#[tokio::test]
async fn the_title_of_a_page_of_a_car_names_the_car_first() {
    let db = db().await;
    let (_, golf, service, brakes, _) = service_fixture(&db).await;
    let planned = appointment::create(
        &db,
        golf,
        NewAppointment {
            purpose: "Winter tires".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let mut titles = Vec::new();
    for (path, heading_id) in [
        (service_path(golf, service), "service-title"),
        (format!("/vehicles/{golf}/jobs/{brakes}"), "job-title"),
        (
            format!("/vehicles/{golf}/appointments/{planned}"),
            "appt-title",
        ),
    ] {
        let (status, body) = page(app(db.clone(), "test"), get(&path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        let heading = between(&body, &format!(r#"<h1 id="{heading_id}">"#), "</h1>")
            .unwrap_or_else(|| panic!("{path} has no heading: {body}"));
        let title = between(&body, "<title>", "</title>").expect("the page's title");
        assert_eq!(title, format!("Golf: {heading} - Glovebox"), "{path}");
        titles.push(title.to_owned());
    }
    assert_eq!(titles[0], "Golf: Brakes &#38; glass - Glovebox");
    assert_eq!(titles[2], "Golf: Winter tires - Glovebox");
    for (path, name) in [
        (
            format!("/vehicles/{golf}/appointments/{planned}/print"),
            "Work sheet",
        ),
        (history_print_path(golf), "Service history"),
    ] {
        let (status, body) = page(app(db.clone(), "test"), get(&path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(
            between(&body, "<title>", "</title>"),
            Some(format!("Golf: {name} - Glovebox").as_str()),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_missing_shop_is_the_not_found_page() {
    let (status, _) = page(app(db().await, "test"), get("/shops/999")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_shop_website_that_is_not_a_web_address_prints_as_text() {
    use glovebox_shared::{inputs::shop::NewShop, services::shop};
    let db = db().await;
    let id = shop::create(
        &db,
        NewShop {
            name: "Odd Shop".into(),
            website: Some("javascript:alert(1)".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let (_, body) = page(app(db, "test"), get(&format!("/shops/{id}"))).await;
    assert!(
        body.contains(r#"<span class="l">Website</span>javascript:alert(1)</div>"#),
        "{body}"
    );
    assert!(!body.contains(r#"href="javascript"#), "{body}");
}

#[tokio::test]
async fn a_shop_name_links_to_its_page_wherever_it_is_printed() {
    let db = db().await;
    let (smith, golf, planning) = shop_fixture(&db).await;
    let link = format!(r#"<a href="/shops/{smith}">Smith Auto</a>"#);
    for path in [
        open_work_path(golf),
        format!("/vehicles/{golf}/appointments/{planning}"),
        format!("/vehicles/{golf}/appointments/{planning}/print"),
    ] {
        let (status, body) = page(app(db.clone(), "test"), get(&path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(body.contains(&link), "{path}: {body}");
        assert!(body.contains(r#"<a href="/shops">Shops</a>"#), "{path}");
    }
}

#[tokio::test]
async fn an_appointment_with_no_shop_links_to_none() {
    let db = db().await;
    let v = VehicleFixture::new().insert_id(&db).await;
    let a = appointment::create(
        &db,
        v,
        NewAppointment {
            purpose: "Detailing".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    for path in [
        format!("/vehicles/{v}/appointments/{a}"),
        format!("/vehicles/{v}/appointments/{a}/print"),
    ] {
        let (_, body) = page(app(db.clone(), "test"), get(&path)).await;
        assert!(!body.contains(r#"href="/shops/"#), "{path}: {body}");
    }
}

// A Golf service at "Smith Auto" that runs three days and carries every kind
// of link: two lines (one paid by insurance) that add up to $50.00 less than
// the total, a completed job, a quote, a kit, a schedule item, a recall, an
// incident it resolved and one noticed during it. Returns (Smith Auto, Golf,
// the service, the completed job, the quoted job).
async fn service_fixture(db: &DatabaseConnection) -> (i32, i32, i32, i32, i32) {
    use glovebox_shared::{
        entities::{service_record::Payer, service_record_line_item::WorkKind},
        inputs::{
            schedule::NewScheduleItem,
            service_record::{NewLineItem, NewServiceRecord},
            shop::ShopChoice,
        },
        services::{schedule, service_record},
        test_support::{add_job, add_shop, seed_recall},
    };
    let smith = add_shop(db, "Smith Auto").await;
    let golf = VehicleFixture::new().name("Golf").insert_id(db).await;
    let fluid = schedule::create(
        db,
        NewScheduleItem {
            vehicle_id: Some(golf),
            name: "Brake fluid".into(),
            interval_months: Some(24),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let brakes = add_job(db, golf, "Rear brakes", None).await;
    let recall = seed_recall(db, golf, "24V123", "Fuel pump").await;
    let squeal = incident_on(db, golf, IncidentCategory::Noise, "Squeal <rear>").await;
    let light = incident_on(db, golf, IncidentCategory::WarningLight, "EPC light").await;
    let line = |description: &str, work_kind, paid_by, cents| NewLineItem {
        description: description.into(),
        work_kind,
        paid_by,
        quantity: None,
        unit_cost_cents: None,
        cost_cents: Some(cents),
    };
    let service = service_record::create(
        db,
        golf,
        NewServiceRecord {
            service_date: date("2026-10-01"),
            end_date: Some(date("2026-10-03")),
            mileage: Some(61_200),
            description: Some("Brakes & glass".into()),
            total_cost_cents: Some(50_000),
            shop: Some(ShopChoice::Id(smith)),
            notes: Some("Left the old pads in the trunk".into()),
            invoice_ref: Some("INV-77".into()),
            schedule_item_ids: Some(vec![fluid]),
            work_item_ids: Some(vec![brakes]),
            recall_finding_ids: Some(vec![recall]),
            resolved_incident_ids: Some(vec![squeal]),
            noticed_incident_ids: Some(vec![light]),
            line_items: Some(vec![
                line(
                    "Windshield",
                    WorkKind::Repair,
                    Some(Payer::Insurance),
                    20_000,
                ),
                line("Rear pads", WorkKind::Maintenance, None, 25_000),
            ]),
            parts: Some(vec![brake_kit()]),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .record
    .id;
    let quote = work_item::create(
        db,
        golf,
        NewWorkItem {
            title: "Front rotors".into(),
            quote_service_id: Some(service),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    (smith, golf, service, brakes, quote)
}

// A kit of four numbered pads and a set of shims with no number.
fn brake_kit() -> glovebox_shared::inputs::part::NewPart {
    use glovebox_shared::inputs::part::{NewPart, NewPartContent};
    let item = |name: &str, part_number: Option<&str>, quantity| NewPartContent {
        name: name.into(),
        manufacturer: part_number.map(|_| "Akebono".into()),
        part_number: part_number.map(Into::into),
        quantity,
    };
    NewPart {
        name: "Rear brake kit".into(),
        manufacturer: Some("ATE".into()),
        part_number: Some("13.0460".into()),
        contents: vec![
            item("Pads", Some("ACT1633A"), Some(4)),
            item("Shims", None, None),
        ],
        ..Default::default()
    }
}

// An incident dated before the service fixture's service.
async fn incident_on(
    db: &DatabaseConnection,
    vehicle: i32,
    category: IncidentCategory,
    title: &str,
) -> i32 {
    let input = NewIncident {
        category,
        title: title.into(),
        occurred_at: When::At(date("2026-09-20")),
        ..Default::default()
    };
    let created = incident::create(db, vehicle, input).await.unwrap();
    created.incident.id
}

fn service_path(v: i32, id: i32) -> String {
    format!("/vehicles/{v}/services/{id}")
}

// Open work and History print an incident's month or year as stored, and
// gray words for a date nobody knows.
#[tokio::test]
async fn an_incident_row_prints_a_coarse_date_as_stored_and_an_unknown_one_in_words() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    for (title, occurred_at) in [
        ("Seat squeak", When::At(date("2025-10"))),
        ("Door rattle", When::At(date("2024"))),
        ("Whistle", When::Unknown),
    ] {
        let input = NewIncident {
            category: IncidentCategory::Noise,
            title: title.into(),
            occurred_at,
            ..Default::default()
        };
        incident::create(&db, v, input).await.unwrap();
    }
    for path in [format!("/vehicles/{v}"), format!("/vehicles/{v}/history")] {
        let (status, body) = page(app(db.clone(), "test"), get(&path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        for cell in [
            r#"<span class="vh">Date </span>2025-10</span>"#,
            r#"<span class="vh">Date </span>2024</span>"#,
            r#"<span class="vh">Date </span><span class="empty">Date unknown</span></span>"#,
        ] {
            assert!(body.contains(cell), "{path} must print {cell}:\n{body}");
        }
        let squeak = body.find("Seat squeak").unwrap();
        let rattle = body.find("Door rattle").unwrap();
        let whistle = body.find("Whistle").unwrap();
        assert!(squeak < rattle && rattle < whistle, "{path}");
    }
}

#[tokio::test]
async fn a_service_page_lists_its_lines_totals_and_linked_work() {
    let db = db().await;
    let (smith, golf, service, brakes, quote) = service_fixture(&db).await;
    let (status, body) = page(app(db, "test"), get(&service_path(golf, service))).await;
    assert_eq!(status, StatusCode::OK);
    let shop_link = format!(r#"<a href="/shops/{smith}">Smith Auto</a>"#);
    for detail in [
        r#"<h1 id="service-title">Brakes &#38; glass</h1>"#.to_owned(),
        r#"<nav class="car" aria-label="Golf">"#.to_owned(),
        format!(r#"<p><span class="l">Shop</span> {shop_link}</p>"#),
        format!(r#"<span class="l">Vehicle</span><a href="/vehicles/{golf}">Golf</a>"#),
        r#"<span class="l">Date</span>2026-10-01 to 2026-10-03"#.to_owned(),
        format!(r#"<span class="l">Shop</span>{shop_link}"#),
        r#"<span class="l">Odometer</span>61,200 mi"#.to_owned(),
        r#"<span class="l">Invoice</span><span class="pn">INV-77</span>"#.to_owned(),
        r#"<span class="l">Total</span><span class="price">$500.00</span>"#.to_owned(),
        r#"<span class="l">Lines</span><span class="price">$450.00</span>"#.to_owned(),
        r#"<span class="l">You paid</span><span class="price">$300.00</span>"#.to_owned(),
        r#"<span class="l">Paid by others</span><span class="price">$200.00</span>"#.to_owned(),
        "<p>The lines add up to $450.00, which is $50.00 less than the total.</p>".to_owned(),
        r#"<span class="l">Notes </span>Left the old pads in the trunk"#.to_owned(),
        format!(r#"<a href="/vehicles/{golf}/jobs/{brakes}">Rear brakes</a>"#),
        format!(r#"<a href="/vehicles/{golf}/jobs/{quote}">Front rotors</a>"#),
        r#"pill pill--ok">Resolved"#.to_owned(),
        r#"pill pill--plain">Open"#.to_owned(),
    ] {
        assert!(body.contains(&detail), "missing {detail}: {body}");
    }
    for (heading, rows) in [
        (
            "Lines",
            vec![
                "Windshield Repair Insurance $200.00",
                "Rear pads Maintenance $250.00",
            ],
        ),
        ("Jobs completed", vec!["Rear brakes"]),
        ("Quotes", vec!["Front rotors"]),
        (
            "Parts installed",
            vec!["Rear brake kit ATE 13.0460 In the kit Pads × 4 Akebono ACT1633A Shims"],
        ),
        ("Maintenance it counts toward", vec!["Brake fluid"]),
        ("Recalls performed", vec!["Fuel pump 24V123"]),
        (
            "Incidents resolved",
            vec!["Squeal &#60;rear&#62; Noise Resolved"],
        ),
        ("Incidents noticed", vec!["EPC light Warning light Open"]),
    ] {
        assert_eq!(section_rows(&body, heading), rows, "{heading}");
    }
    // The page is read-only and runs nothing.
    assert!(!body.contains("<form"), "{body}");
    assert!(!body.contains("<script"), "{body}");
}

// The shop fixture's "Inspection" names a shop and records nothing else.
#[tokio::test]
async fn a_service_page_omits_its_empty_sections() {
    let db = db().await;
    let (_, golf, _) = shop_fixture(&db).await;
    let services = glovebox_shared::services::service_record::list(&db, golf)
        .await
        .unwrap();
    let inspection = services
        .iter()
        .find(|s| s.record.description.as_deref() == Some("Inspection"))
        .unwrap()
        .record
        .id;
    let (status, body) = page(app(db, "test"), get(&service_path(golf, inspection))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains(r#"<span class="l">Total</span><span class="empty">No total</span>"#),
        "{body}"
    );
    for absent in [
        "<h2",
        ">Odometer<",
        ">Invoice<",
        ">Document<",
        ">Estimated total<",
        ">Lines<",
        ">You paid<",
        ">Paid by others<",
        ">Paid by<",
        ">Notes <",
        "The lines add up to",
    ] {
        assert!(!body.contains(absent), "{absent} is shown: {body}");
    }
}

// A work order prints an estimate and no final total: the page shows the
// document kind and the estimate as entries of their own beside "Total".
#[tokio::test]
async fn a_service_page_shows_its_document_kind_and_estimated_total() {
    let db = db().await;
    let (_, golf, _) = shop_fixture(&db).await;
    let services = glovebox_shared::services::service_record::list(&db, golf)
        .await
        .unwrap();
    let inspection = services
        .iter()
        .find(|s| s.record.description.as_deref() == Some("Inspection"))
        .unwrap()
        .record
        .id;
    glovebox_shared::services::service_record::update(
        &db,
        golf,
        inspection,
        glovebox_shared::inputs::service_record::UpdateServiceRecord {
            document_kind: Some(Some(
                glovebox_shared::entities::service_record::DocumentKind::WorkOrder,
            )),
            estimated_total_cents: Some(Some(45_050)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (status, body) = page(app(db, "test"), get(&service_path(golf, inspection))).await;
    assert_eq!(status, StatusCode::OK);
    for detail in [
        r#"<span class="l">Document</span>Work order"#,
        r#"<span class="l">Total</span><span class="empty">No total</span>"#,
        r#"<span class="l">Estimated total</span><span class="price">$450.50</span>"#,
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
}

#[tokio::test]
async fn a_missing_service_and_another_vehicles_service_are_the_same_not_found_page() {
    let db = db().await;
    let (_, golf, service, _, _) = service_fixture(&db).await;
    let other = VehicleFixture::new().name("Alltrack").insert_id(&db).await;
    let (missing_status, missing) =
        page(app(db.clone(), "test"), get(&service_path(golf, 999))).await;
    let (wrong_status, wrong) = page(app(db, "test"), get(&service_path(other, service))).await;
    assert_eq!(missing_status, StatusCode::NOT_FOUND);
    assert_eq!(wrong_status, StatusCode::NOT_FOUND);
    assert!(missing.contains("Page not found"), "{missing}");
    assert_eq!(wrong, missing);
}

#[tokio::test]
async fn a_shop_page_links_each_service_to_its_page() {
    let db = db().await;
    let (smith, golf, service, _, _) = service_fixture(&db).await;
    let (_, body) = page(app(db, "test"), get(&format!("/shops/{smith}"))).await;
    assert!(
        body.contains(&format!(
            r#"<span class="key"><a href="/vehicles/{golf}/services/{service}">2026-10-01</a></span>"#
        )),
        "{body}"
    );
}

#[tokio::test]
async fn a_self_performed_service_names_no_shop() {
    use glovebox_shared::{
        entities::service_record::Performer, inputs::service_record::NewServiceRecord,
        services::service_record,
    };
    let db = db().await;
    let v = VehicleFixture::new().insert_id(&db).await;
    let service = service_record::create(
        &db,
        v,
        NewServiceRecord {
            service_date: date("2026-11-01"),
            performed_by: Some(Performer::Owner),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .record
    .id;
    let (status, body) = page(app(db, "test"), get(&service_path(v, service))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains(r#"<span class="l">Shop</span>Self-performed"#),
        "{body}"
    );
    assert!(
        body.contains(r#"<h1 id="service-title">Service</h1>"#),
        "{body}"
    );
    assert!(!body.contains(r#"href="/shops/"#), "{body}");
}

// Records `input` on a new vehicle and returns the vehicle, the service and
// the service's page.
async fn service_page_of(
    db: DatabaseConnection,
    input: glovebox_shared::inputs::service_record::NewServiceRecord,
) -> (i32, i32, String) {
    let v = VehicleFixture::new().insert_id(&db).await;
    let created = glovebox_shared::services::service_record::create(&db, v, input)
        .await
        .unwrap();
    let service = created.record.id;
    let (status, body) = page(app(db, "test"), get(&service_path(v, service))).await;
    assert_eq!(status, StatusCode::OK);
    (v, service, body)
}

#[tokio::test]
async fn a_service_line_shows_its_quantity_and_unit_cost_and_the_head_its_parts_and_labor() {
    use glovebox_shared::{
        entities::service_record_line_item::WorkKind,
        inputs::service_record::{NewLineItem, NewServiceRecord},
    };
    let line = |description: &str, quantity, unit_cost_cents| NewLineItem {
        description: description.into(),
        work_kind: WorkKind::Fee,
        paid_by: None,
        quantity,
        unit_cost_cents,
        cost_cents: None,
    };
    let input = NewServiceRecord {
        service_date: date("2026-10-01"),
        parts_cost_cents: Some(4_500),
        labor_cost_cents: Some(12_000),
        line_items: Some(vec![
            line("Shop rags", Some(5.0), Some(900)),
            line("Oil", Some(5.5), None),
            line("Disposal", None, Some(300)),
        ]),
        ..Default::default()
    };
    let (_, _, body) = service_page_of(db().await, input).await;
    assert_eq!(
        section_rows(&body, "Lines"),
        [
            "Shop rags Fee 5 × $9.00",
            "Oil Fee × 5.5",
            "Disposal Fee $3.00 each",
        ]
    );
    for detail in [
        r#"<span class="l">Parts</span><span class="price">$45.00</span>"#,
        r#"<span class="l">Labor</span><span class="price">$120.00</span>"#,
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
}

#[tokio::test]
async fn a_service_with_a_blank_description_is_headed_service() {
    let input = glovebox_shared::inputs::service_record::NewServiceRecord {
        service_date: date("2026-10-01"),
        description: Some("  ".into()),
        ..Default::default()
    };
    let (_, _, body) = service_page_of(db().await, input).await;
    assert!(
        body.contains(r#"<h1 id="service-title">Service</h1>"#),
        "{body}"
    );
}

#[tokio::test]
async fn a_service_that_ends_the_day_it_starts_shows_one_date() {
    let input = glovebox_shared::inputs::service_record::NewServiceRecord {
        service_date: date("2026-10-01"),
        end_date: Some(date("2026-10-01")),
        ..Default::default()
    };
    let (_, _, body) = service_page_of(db().await, input).await;
    assert!(
        body.contains(r#"<span class="l">Date</span>2026-10-01</div>"#),
        "{body}"
    );
}

// A service can both notice and resolve one incident, and neither row links
// back to the page it is on.
#[tokio::test]
async fn an_incident_a_service_noticed_and_resolved_links_to_no_service() {
    let db = db().await;
    let v = VehicleFixture::new().insert_id(&db).await;
    let rattle = incident_on(&db, v, IncidentCategory::Noise, "Rattle").await;
    let created = glovebox_shared::services::service_record::create(
        &db,
        v,
        glovebox_shared::inputs::service_record::NewServiceRecord {
            service_date: date("2026-10-01"),
            resolved_incident_ids: Some(vec![rattle]),
            noticed_incident_ids: Some(vec![rattle]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let path = service_path(v, created.record.id);
    let (_, body) = page(app(db, "test"), get(&path)).await;
    assert_eq!(
        section_rows(&body, "Incidents resolved"),
        ["Rattle Noise Resolved"]
    );
    assert_eq!(
        section_rows(&body, "Incidents noticed"),
        ["Rattle Noise Resolved"]
    );
    assert!(!body.contains(&format!(r#"href="{path}""#)), "{body}");
}

#[tokio::test]
async fn a_completed_jobs_page_links_to_the_service_that_completed_it() {
    let db = db().await;
    let (_, golf, service, brakes, quote) = service_fixture(&db).await;
    let job = |id: i32| format!("/vehicles/{golf}/jobs/{id}");
    let (_, body) = page(app(db.clone(), "test"), get(&job(brakes))).await;
    assert!(
        body.contains(&format!(
            r#"<span class="l">Completed by</span><a href="/vehicles/{golf}/services/{service}">Service of 2026-10-01</a>"#
        )),
        "{body}"
    );
    let (_, body) = page(app(db, "test"), get(&job(quote))).await;
    assert!(!body.contains("Completed by"), "{body}");
}

// The day `days` before the page's clock.
fn days_before_today(days: u64) -> chrono::NaiveDate {
    common::today() - chrono::Days::new(days)
}

// The day `days` before the page's clock, as a page prints it.
fn day_label(days: u64) -> String {
    days_before_today(days).format("%Y-%m-%d").to_string()
}

async fn log_reading(db: &DatabaseConnection, vehicle: i32, miles: i32, days_ago: u64) {
    let entry = NewMileageEntry {
        mileage: miles,
        recorded_at: Some(days_before_today(days_ago).into()),
        source: None,
        notes: None,
    };
    mileage::create(db, vehicle, entry).await.unwrap();
}

// A 2017 Golf with every fact its page prints, bought 800 days ago. It has a
// reading 100 days ago and one 10 days ago, a $500.00 service at "Smith Auto"
// 50 days ago with a $200.00 line insurance paid, an incident 20 days ago, its
// own warranty that ended 900 days ago and a water pump's coverage in force
// to 61,500 mi. Returns (Smith Auto, the Golf, the service).
async fn vehicle_fixture(db: &DatabaseConnection) -> (i32, i32, i32) {
    use glovebox_shared::{
        entities::{service_record::Payer, service_record_line_item::WorkKind},
        inputs::{
            service_record::{NewLineItem, NewServiceRecord},
            shop::ShopChoice,
            vehicle::NewVehicle,
            warranty::NewWarranty,
        },
        services::{service_record, vehicle, warranty},
        test_support::add_shop,
    };
    let smith = add_shop(db, "Smith Auto").await;
    let golf = vehicle::create(
        db,
        NewVehicle {
            name: "Steve's Golf".into(),
            year: Some(2017),
            make: Some("Volkswagen".into()),
            model: Some("Golf GTI".into()),
            trim_level: Some("SE".into()),
            vin: Some("3VW447AU9HM012345".into()),
            license_plate: Some("ABC 123".into()),
            color: Some("White".into()),
            purchase_date: Some(days_before_today(800)),
            purchase_mileage: Some(40_000),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let car = NewWarranty {
        covers: "Vehicle".into(),
        granted_by: Some("Volkswagen".into()),
        expires_on: Some(days_before_today(900)),
        expires_miles: Some(72_000),
        ..Default::default()
    };
    warranty::create(db, golf, car).await.unwrap();
    let pump = NewWarranty {
        covers: "Water pump".into(),
        expires_miles: Some(61_500),
        conditions: Some("Repair at a dealer".into()),
        ..Default::default()
    };
    warranty::create(db, golf, pump).await.unwrap();
    log_reading(db, golf, 60_000, 100).await;
    log_reading(db, golf, 61_000, 10).await;
    let service = service_record::create(
        db,
        golf,
        NewServiceRecord {
            service_date: days_before_today(50),
            mileage: Some(60_500),
            description: Some("Brakes & glass".into()),
            total_cost_cents: Some(50_000),
            shop: Some(ShopChoice::Id(smith)),
            line_items: Some(vec![NewLineItem {
                description: "Windshield".into(),
                work_kind: WorkKind::Repair,
                paid_by: Some(Payer::Insurance),
                quantity: None,
                unit_cost_cents: None,
                cost_cents: Some(20_000),
            }]),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .record
    .id;
    let squeal = NewIncident {
        category: IncidentCategory::Noise,
        title: "Squeal".into(),
        occurred_at: days_before_today(20).into(),
        ..Default::default()
    };
    incident::create(db, golf, squeal).await.unwrap();
    (smith, golf, service)
}

#[tokio::test]
async fn a_cars_history_and_costs_show_its_facts_costs_and_recent_activity() {
    let db = db().await;
    let (_, golf, service) = vehicle_fixture(&db).await;
    let app = app(db, "test");
    let (status, body) = page(app.clone(), get(&car_history_path(golf))).await;
    let (costs_status, costs) = page(app, get(&costs_path(golf))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(costs_status, StatusCode::OK);
    for detail in [
        "<h1>Steve&#39;s Golf: History</h1>".to_owned(),
        "<title>Steve&#39;s Golf: History - Glovebox</title>".to_owned(),
        // The strip under the site header carries the facts a shop asks for.
        r#"<nav class="car" aria-label="Steve&#39;s Golf">"#.to_owned(),
        "<b>Steve&#39;s Golf</b> <span>2017 Volkswagen Golf GTI SE</span>".to_owned(),
        r#"<span class="l">VIN </span><span class="pn">3VW447AU9HM012345</span>"#.to_owned(),
        r#"<span class="l">Plate </span><span class="pn">ABC 123</span>"#.to_owned(),
        r#"<span class="l">Color</span>White"#.to_owned(),
        format!(r#"<span class="l">Purchased</span>{}"#, day_label(800)),
        r#"<span class="l">Purchased at</span>40,000 mi"#.to_owned(),
        format!(
            r#"<span class="l">Odometer </span>61,000 mi on {}"#,
            day_label(10)
        ),
        // The readings climb 1,000 miles in 90 days, and the last is ten
        // days old.
        r#"<span class="l">Estimated today </span>about 61,111 mi"#.to_owned(),
        format!(r#"<a href="/vehicles/{golf}/services/{service}">Brakes &#38; glass</a>"#),
    ] {
        assert!(body.contains(&detail), "missing {detail}: {body}");
    }
    // The coverage in force comes first, and the one that ended names the
    // bound it passed.
    assert_eq!(
        section_rows(&body, "Warranties"),
        [
            "Water pump 61,500 mi In force until 61,500 mi Repair at a dealer".to_owned(),
            format!(
                "Vehicle 72,000 mi or {} Ended at {} Volkswagen",
                day_label(900),
                day_label(900)
            ),
        ]
    );
    assert!(
        costs.contains("<h1>Steve&#39;s Golf: Costs</h1>"),
        "{costs}"
    );
    assert_eq!(
        section_rows(&costs, "Cost summary"),
        [
            "Total spent $500.00".to_owned(),
            "Service invoices 1 service $500.00".to_owned(),
            "Parts bought outside an invoice $0.00".to_owned(),
            "You paid $300.00".to_owned(),
            "Paid by others $200.00".to_owned(),
            format!("Per 1,000 miles 1,000 mi since {} $500.00", day_label(100)),
        ]
    );
    assert_eq!(
        section_rows(&body, "Recent activity"),
        [
            format!("No note Odometer reading 61,000 mi {}", day_label(10)),
            format!("Squeal Incident {}", day_label(20)),
            format!(
                "Brakes &#38; glass Service 60,500 mi {} $500.00",
                day_label(50)
            ),
            format!("No note Odometer reading 60,000 mi {}", day_label(100)),
        ]
    );
    for absent in ["<form", "<script", ">Garage</span>Archived", ">Sold<"] {
        assert!(!body.contains(absent), "{absent} is shown: {body}");
        assert!(!costs.contains(absent), "{absent} is shown: {costs}");
    }
}

// A service with a blank description still has text to click, and a reading
// with notes shows them where one without shows "No note".
#[tokio::test]
async fn a_cars_history_names_a_blank_service_and_shows_a_readings_notes() {
    use glovebox_shared::{inputs::service_record::NewServiceRecord, services::service_record};
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let blank = NewServiceRecord {
        service_date: days_before_today(30),
        description: Some("  ".into()),
        ..Default::default()
    };
    let service = service_record::create(&db, v, blank).await.unwrap();
    let entry = NewMileageEntry {
        mileage: 61_000,
        recorded_at: Some(days_before_today(10).into()),
        source: None,
        notes: Some("After the trip".into()),
    };
    mileage::create(&db, v, entry).await.unwrap();
    log_reading(&db, v, 60_000, 60).await;
    let (_, body) = page(app(db, "test"), get(&car_history_path(v))).await;
    assert!(
        body.contains(&format!(
            r#"<a href="/vehicles/{v}/services/{}">Service on {}</a>"#,
            service.record.id,
            day_label(30)
        )),
        "{body}"
    );
    assert!(
        body.contains(r#"<span class="key at-key"><span class="empty">No note</span></span>"#),
        "{body}"
    );
    assert_eq!(
        section_rows(&body, "Recent activity"),
        [
            format!(
                "After the trip Odometer reading 61,000 mi {}",
                day_label(10)
            ),
            format!("Service on {} Service {}", day_label(30), day_label(30)),
            format!("No note Odometer reading 60,000 mi {}", day_label(60)),
        ]
    );
}

#[tokio::test]
async fn a_car_with_no_records_has_a_bare_strip_and_no_panel_on_three_tabs() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let app = app(db, "test");
    for (path, heading, sentence) in [
        (
            car_history_path(v),
            "<h1>Golf: History</h1>",
            "Printable service history",
        ),
        (
            coming_up_path(v),
            "<h1>Golf: Coming up</h1>",
            r#"<p class="empty">No milestone, wear outlook or forecast for this vehicle yet.</p>"#,
        ),
        (
            costs_path(v),
            "<h1>Golf: Costs</h1>",
            r#"<p class="empty">No services or parts are recorded for this vehicle.</p>"#,
        ),
    ] {
        let (status, body) = page(app.clone(), get(&path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(body.contains(heading), "{path}: {body}");
        assert!(body.contains(sentence), "{path}: {body}");
        // The strip names the car and prints no fact the car does not have.
        assert!(
            body.contains(r#"<p class="car-name"><b>Golf</b></p>"#),
            "{path}: {body}"
        );
        for absent in [
            "<h2",
            r#"class="car-facts""#,
            ">VIN <",
            ">Plate <",
            ">Odometer <",
            ">Estimated today <",
            ">Color<",
            ">Purchased<",
            ">Purchased at<",
            "Warranties",
            ">Sold<",
        ] {
            assert!(!body.contains(absent), "{path}: {absent} is shown: {body}");
        }
    }
}

#[tokio::test]
async fn an_archived_cars_history_says_so_with_its_sale() {
    use glovebox_shared::{inputs::vehicle::VehicleSale, services::vehicle};
    let db = db().await;
    let (_, golf, _) = vehicle_fixture(&db).await;
    let sale = VehicleSale {
        sold_date: Some(days_before_today(5)),
        sold_mileage: Some(61_050),
        ..Default::default()
    };
    vehicle::archive(&db, golf, sale).await.unwrap();
    let app = app(db, "test");
    let (status, body) = page(app.clone(), get(&car_history_path(golf))).await;
    assert_eq!(status, StatusCode::OK);
    for detail in [
        r#"<span class="l">Garage</span>Archived"#.to_owned(),
        format!(r#"<span class="l">Sold</span>{}"#, day_label(5)),
        r#"<span class="l">Sold at</span>61,050 mi"#.to_owned(),
        format!(
            r#"<span class="l">Odometer </span>61,000 mi on {}"#,
            day_label(10)
        ),
    ] {
        assert!(body.contains(&detail), "missing {detail}: {body}");
    }
    // A sold car's mileage is not projected.
    assert!(!body.contains("Estimated today"), "{body}");
    assert_eq!(section_rows(&body, "Recent activity").len(), 4);
    // A sold car's warranties are judged at its sale reading.
    assert_eq!(
        section_rows(&body, "Warranties")[0],
        "Water pump 61,500 mi In force until 61,500 mi Repair at a dealer"
    );
    assert_eq!(section_rows(&body, "Warranties").len(), 2);
    // Nothing is judged for a sold car, so its strip links only the tabs
    // that read its records back, and the site header leaves it out.
    assert_eq!(
        strip_tabs(&body),
        [
            (
                format!("/vehicles/{golf}/history"),
                "History".to_owned(),
                true
            ),
            (format!("/vehicles/{golf}/parts"), "Parts".to_owned(), false),
            (format!("/vehicles/{golf}/costs"), "Costs".to_owned(), false),
        ]
    );
    assert!(!site_nav(&body).contains("Steve&#39;s Golf"), "{body}");
    for path in [open_work_path(golf), coming_up_path(golf)] {
        let (res, _) = send(app.clone(), get(&path)).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER, "{path}");
        assert_eq!(
            res.headers()["location"],
            car_history_path(golf).as_str(),
            "{path}"
        );
    }
    for path in [format!("/vehicles/{golf}/parts"), costs_path(golf)] {
        let (status, body) = page(app.clone(), get(&path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(strip_tabs(&body).len(), 3, "{path}: {body}");
    }
}

// The tabs a page's car strip links, each as its path, its label and whether
// it is marked as the current page.
fn strip_tabs(body: &str) -> Vec<(String, String, bool)> {
    let tabs = body
        .split_once(r#"<ul class="tabs">"#)
        .unwrap_or_else(|| panic!("no car strip: {body}"))
        .1;
    let tabs = tabs.split_once("</ul>").expect("the end of the tabs").0;
    tabs.split("<li><a href=\"")
        .skip(1)
        .map(|link| {
            let (href, rest) = link.split_once('"').expect("the link's path");
            let (attributes, rest) = rest.split_once('>').expect("the link's text");
            let label = rest.split_once("</a>").expect("the link's end").0;
            (
                href.to_owned(),
                label.to_owned(),
                attributes.contains(r#"aria-current="page""#),
            )
        })
        .collect()
}

// The five tabs of vehicle `v`, with `current` marked.
fn five_tabs(v: i32, current: Option<&str>) -> Vec<(String, String, bool)> {
    [
        (open_work_path(v), "Open work"),
        (coming_up_path(v), "Coming up"),
        (car_history_path(v), "History"),
        (format!("/vehicles/{v}/parts"), "Parts"),
        (costs_path(v), "Costs"),
    ]
    .into_iter()
    .map(|(path, label)| (path, label.to_owned(), current == Some(label)))
    .collect()
}

// The demo seed's owner-performed oil change has no invoice, so its Costs tab
// does not call the figures a floor.
#[tokio::test]
async fn the_demo_costs_tabs_print_no_missing_total_note() {
    let app = demo_app().await;
    for vehicle in [1, 2] {
        let (status, body) = page(app.clone(), get(&costs_path(vehicle))).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!body.contains("no total"), "{body}");
    }
}

// A shop service that records no total makes the Costs tab call its figures
// a floor, in a sentence that takes the panel's inset.
#[tokio::test]
async fn the_costs_tab_says_when_a_shop_service_has_no_total() {
    let db = db().await;
    let (_, golf, _) = shop_fixture(&db).await;
    let (status, body) = page(app(db, "test"), get(&costs_path(golf))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains(
            r#"<p class="empty lone">1 service has no total, so these figures are a floor</p>"#
        ),
        "{body}"
    );
}

// Each tab prints its own sections and none of another tab's. The demo's
// first car has a row for every section.
#[tokio::test]
async fn each_tab_prints_its_sections_and_not_the_others() {
    let app = demo_app().await;
    let tabs = [
        (
            open_work_path(1),
            vec![
                "maintenance-title",
                "jobs-title",
                "recalls-title",
                "incidents-title",
                "appointments-title",
                "todos-title",
            ],
        ),
        (
            coming_up_path(1),
            vec!["coming-milestone", "coming-wear", "coming-forecast"],
        ),
        (
            car_history_path(1),
            vec![
                "history-activity",
                "history-appointments",
                "history-milestones",
                "history-wear",
                "history-schedule-changes",
            ],
        ),
        ("/vehicles/1/parts".to_owned(), vec!["parts-title"]),
        (costs_path(1), vec!["costs-summary"]),
    ];
    for (path, own) in &tabs {
        let (status, body) = page(app.clone(), get(path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        let headings: Vec<&str> = body
            .split("<h2 id=\"")
            .skip(1)
            .chain(body.split("<h1 id=\"").skip(1))
            .map(|rest| rest.split(&['"']).next().unwrap_or_default())
            .collect();
        for id in own {
            assert!(headings.contains(id), "{path} has no {id}: {headings:?}");
        }
        for (other, theirs) in &tabs {
            for id in theirs.iter().filter(|_| other != path) {
                assert!(!headings.contains(id), "{path} shows {id} of {other}");
            }
        }
    }
}

#[tokio::test]
async fn every_page_of_a_missing_vehicle_is_the_not_found_page() {
    let db = db().await;
    let app = app(db, "test");
    for path in [
        "/vehicles/999",
        "/vehicles/999/coming-up",
        "/vehicles/999/history",
        "/vehicles/999/history/print",
        "/vehicles/999/disclosures/print",
        "/vehicles/999/parts",
        "/vehicles/999/costs",
    ] {
        let (status, body) = page(app.clone(), get(path)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(body.contains("Page not found"), "{path}: {body}");
        assert!(!body.contains(r#"<nav class="car""#), "{path}: {body}");
    }
}

// A tab's own page marks that tab current and is headed by the car and the
// tab, and a page of the car that is no tab marks none.
#[tokio::test]
async fn a_tabs_page_marks_itself_current_and_no_other_page_marks_a_tab() {
    let db = db().await;
    let (_, golf, service, brakes, _) = service_fixture(&db).await;
    let planned = appointment::create(
        &db,
        golf,
        NewAppointment {
            purpose: "Winter tires".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    log_reading(&db, golf, 62_000, 0).await;
    let app = app(db, "test");
    for (path, current) in [
        (open_work_path(golf), Some("Open work")),
        (coming_up_path(golf), Some("Coming up")),
        (car_history_path(golf), Some("History")),
        (format!("/vehicles/{golf}/parts"), Some("Parts")),
        (costs_path(golf), Some("Costs")),
        (history_print_path(golf), None),
        (disclosures_print_path(golf), None),
        (service_path(golf, service), None),
        (format!("/vehicles/{golf}/jobs/{brakes}"), None),
        (format!("/vehicles/{golf}/appointments/{planned}"), None),
        (
            format!("/vehicles/{golf}/appointments/{planned}/print"),
            None,
        ),
        (format!("/vehicles/{golf}/milestones/60000"), None),
    ] {
        let (status, body) = page(app.clone(), get(&path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(strip_tabs(&body), five_tabs(golf, current), "{path}");
        assert!(
            body.contains(r#"<nav class="car" aria-label="Golf">"#),
            "{path}: {body}"
        );
        if let Some(tab) = current {
            assert!(
                body.contains(&format!("<title>Golf: {tab} - Glovebox</title>")),
                "{path}: {body}"
            );
            assert!(
                body.contains(&format!(">Golf: {tab}</h1>")),
                "{path}: {body}"
            );
        }
    }
    // A page that prints leaves the strip off the paper with the header.
    let (_, sheet) = page(app, get(&history_print_path(golf))).await;
    assert!(
        sheet.contains("body:has(.ws) :is(.chrome, .hint, .car), .noprint { display: none; }"),
        "{sheet}"
    );
}

// The site header names every car that is not archived, in the order the
// vehicle list gives, on a page of either car and on the pages of none.
#[tokio::test]
async fn the_site_header_links_every_car_that_is_not_archived() {
    let db = db().await;
    let golf = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let wagon = VehicleFixture::new().name("Alltrack").insert_id(&db).await;
    let sold = VehicleFixture::new().name("Old Jetta").insert_id(&db).await;
    glovebox_shared::services::vehicle::archive(
        &db,
        sold,
        glovebox_shared::inputs::vehicle::VehicleSale::default(),
    )
    .await
    .unwrap();
    let names: Vec<String> = glovebox_shared::services::vehicle::list(&db, false)
        .await
        .unwrap()
        .into_iter()
        .map(|v| format!(r#"<a href="/vehicles/{}">{}</a>"#, v.id, v.name))
        .collect();
    let app = app(db, "test");
    let expected = format!(
        r#"<a href="/">Garage</a> {} <a href="/shops">Shops</a>"#,
        names.join(" ")
    );
    for path in [
        "/".to_owned(),
        "/shops".to_owned(),
        "/nowhere".to_owned(),
        open_work_path(golf),
        costs_path(wagon),
        car_history_path(sold),
    ] {
        let (_, body) = page(app.clone(), get(&path)).await;
        assert_eq!(site_nav(&body), expected, "{path}");
    }
    assert!(expected.contains("Golf") && expected.contains("Alltrack"));
    assert!(!expected.contains("Old Jetta"), "{expected}");
}

// The rows of the kind `kind` (`cars`, `card`, `due` or `counts`) that the
// Garage page prints for vehicle `v`, joined.
fn garage_rows(body: &str, v: i32, kind: &str) -> String {
    let open = format!(r#"<li class="row row--{kind}""#);
    let car = format!(r#" data-car="{v}">"#);
    body.split(&open)
        .skip(1)
        .filter_map(|rest| {
            let (head, row) = rest.split_once('>')?;
            format!("{head}>").ends_with(&car).then(|| {
                let row = row.split("</li>").next().unwrap_or_default();
                format!("{open}{head}>{row}</li>")
            })
        })
        .collect()
}

// Everything the Garage page prints for vehicle `v`: its row of each table.
fn card(body: &str, v: i32) -> String {
    let rows: String = ["cars", "card", "due", "counts"]
        .into_iter()
        .map(|kind| garage_rows(body, v, kind))
        .collect();
    assert!(!rows.is_empty(), "no rows for vehicle {v}: {body}");
    rows
}

// The car cell an appointment's or a due item's row carries on the Garage
// page, which the same row on the car's own tab has no need of.
fn without_car(rows: &str, name: &str) -> String {
    rows.replace(
        &format!(r#"<span data-l="Car"><span class="vh">Car </span>{name}</span>"#),
        "",
    )
}

// The counts of a car's row in the last table, one per line as the template
// writes them.
fn card_counts(card: &str) -> Vec<&str> {
    card.lines()
        .map(str::trim)
        .filter(|line| {
            line.starts_with(r#"<span class="num" data-l=""#) && line.contains("<a href=")
        })
        .collect()
}

// One count as the table writes it: a cell under `label` holding a link to
// `href` around the number, boxed when it is above zero, and the list's note
// after the link.
fn count_link(href: &str, label: &str, n: usize, note: Option<&str>) -> String {
    let boxed = if n > 0 { " n--todo" } else { "" };
    let note = note.map_or_default(|note| format!(r#" <span class="l note">{note}</span>"#));
    format!(
        r#"<span class="num" data-l="{label}"><span class="vh">{label} </span><a href="{href}"><span class="n{boxed}">{n}</span></a>{note}</span>"#
    )
}

// The panel with the id `id` on a tab's page, or none when the page leaves
// the panel out.
fn panel<'a>(body: &'a str, id: &str) -> Option<&'a str> {
    let start = format!(r#"<section class="section page" id="{id}""#);
    between(body, &start, "</section>")
}

// The list with the id `id` on an Open work page: its panel when it has
// rows, else its sentence in the closing panel.
fn list_html<'a>(body: &'a str, id: &str) -> &'a str {
    panel(body, id)
        .or_else(|| {
            let start = format!(r#"<li class="row row--figures" id="{id}">"#);
            between(body, &start, "</li>")
        })
        .unwrap_or_else(|| panic!("no {id} list: {body}"))
}

// The words of the `<h2>` with the id `id`, without its icon and its count.
fn h2_text<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    let inner = between(html, &format!(r#"<h2 id="{id}">"#), "</h2>")?;
    let words = inner.rsplit("</svg>").next().unwrap_or(inner);
    Some(words.split("<span").next().unwrap_or(words).trim())
}

// The text between `before` and the next `after` in `html`.
fn between<'a>(html: &'a str, before: &str, after: &str) -> Option<&'a str> {
    Some(html.split_once(before)?.1.split_once(after)?.0)
}

// The note a list prints for the items it leaves out, when it prints one.
fn booked_note(list: &str) -> Option<String> {
    between(list, r#"<span class="l">plus "#, "</span>").map(|rest| format!("plus {rest}"))
}

const OVERDUE_PILL: &str = r#"<span class="pill pill--bad">Overdue</span>"#;
const DUE_SOON_PILL: &str = r#"<span class="pill pill--todo">Due soon</span>"#;

// How many rows of `list` carry the overdue pill and how many the due-soon
// one.
fn due_pills(list: &str) -> (usize, usize) {
    (
        list.matches(OVERDUE_PILL).count(),
        list.matches(DUE_SOON_PILL).count(),
    )
}

// The Garage page, and each demo car's Open work and Coming up pages.
async fn demo_garage() -> (String, [(i32, String, String); 2]) {
    let app = demo_app().await;
    let (status, garage) = page(app.clone(), get("/")).await;
    assert_eq!(status, StatusCode::OK);
    let mut cars = Vec::new();
    for v in [1, 2] {
        let (_, open) = page(app.clone(), get(&open_work_path(v))).await;
        let (_, coming) = page(app.clone(), get(&coming_up_path(v))).await;
        cars.push((v, open, coming));
    }
    (garage, cars.try_into().expect("two demo cars"))
}

// A count on the Garage page is read here from the car's own tabs: the rows
// of the list it links to, or for the wear count the rows of that list with
// their status. The maintenance table holds the rows of the car's own list.
// A list that leaves items out prints its note on the Garage page too.
#[tokio::test]
async fn each_card_counts_what_the_cars_tabs_list() {
    let (garage, tabs) = demo_garage().await;
    let (mut numbers, mut notes) = (Vec::new(), 0);
    for (v, open, coming) in &tabs {
        let rows = |id: &str| list_html(open, id).matches(r#"<li class="row"#).count();
        let maintenance = list_html(open, "maintenance");
        let (overdue, due_soon) = due_pills(maintenance);
        assert_eq!(overdue + due_soon, rows("maintenance"), "{maintenance}");
        // Each to-do has a tick, and the add form that ends the list has none.
        let todos = list_html(open, "todos")
            .matches(r#"<button class="tick""#)
            .count();
        let wear = panel(coming, "wear").expect("each demo car has wear readings");
        let (wear_overdue, wear_due_soon) = due_pills(wear);
        let note = |id: &str| booked_note(list_html(open, id));
        let at = |list: &str| format!("{}#{list}", open_work_path(*v));
        let expected = [
            count_link(&at("jobs"), "Jobs", rows("jobs"), None),
            count_link(
                &at("recalls"),
                "Recalls",
                rows("recalls"),
                note("recalls").as_deref(),
            ),
            count_link(
                &at("incidents"),
                "Incidents",
                rows("incidents"),
                note("incidents").as_deref(),
            ),
            count_link(&at("todos"), "To-dos", todos, None),
            count_link(
                &format!("{}#wear", coming_up_path(*v)),
                "Wear due",
                wear_overdue + wear_due_soon,
                None,
            ),
        ];
        let card = card(&garage, *v);
        assert_eq!(card_counts(&card), expected, "vehicle {v}");
        // The maintenance table lists the rows of the car's own list, each
        // linked to it, and the list's note.
        let due = garage_rows(&garage, *v, "due");
        assert_eq!(due_pills(&due), (overdue, due_soon), "{due}");
        assert_eq!(
            due.matches(&format!(r#"<a href="{}">"#, at("maintenance")))
                .count(),
            overdue + due_soon,
            "{due}"
        );
        assert_eq!(booked_note(&due), note("maintenance"), "{due}");
        numbers.extend([overdue, due_soon, rows("jobs"), rows("recalls")]);
        numbers.extend([rows("incidents"), todos, wear_overdue + wear_due_soon]);
        notes += ["maintenance", "recalls", "incidents"]
            .into_iter()
            .filter(|id| note(id).is_some())
            .count();
    }
    // The demo shows a zero, a boxed count and a note, so each form is read.
    assert!(numbers.contains(&0), "{numbers:?}");
    assert!(numbers.iter().any(|n| *n > 1), "{numbers:?}");
    assert_ne!(notes, 0, "no demo list leaves an item out");
}

// A card heads with the car and the mileage its lists are judged at, then
// lists the car's open appointments, its milestone and its forecast as
// the car's tabs print them. The page holds no form.
#[tokio::test]
async fn each_card_lists_the_cars_appointments_milestone_and_forecast() {
    let (garage, tabs) = demo_garage().await;
    assert!(
        garage.contains("<title>Garage - Glovebox</title>"),
        "{garage}"
    );
    assert_eq!(garage.matches("<h1>Garage</h1>").count(), 1, "{garage}");
    assert_eq!(garage.matches("<h1").count(), 1, "{garage}");
    assert_eq!(garage.matches(r#" id="car-"#).count(), 2);
    for absent in [
        "<form",
        "No vehicles yet.",
        "Archived",
        r#"<nav class="car""#,
    ] {
        assert!(!garage.contains(absent), "{absent} is shown: {garage}");
    }
    let heads = [
        ("Demo GTI", "2017 Volkswagen Golf GTI SE"),
        ("Demo Alltrack", "2017 Volkswagen Golf Alltrack SEL"),
    ];
    for ((v, open, coming), (name, description)) in tabs.iter().zip(heads) {
        let card = card(&garage, *v);
        let card = card.as_str();
        let judged = between(list_html(open, "maintenance"), "Judged at ", "</span>")
            .expect("the mileage the maintenance is judged at");
        for part in [
            format!(
                r#"<span class="key"><a href="{}">{name}</a> <span class="l">{description}</span></span>"#,
                open_work_path(*v)
            ),
            format!(r#"<span class="vh">Judged at </span>{judged}</span>"#),
        ] {
            assert!(card.contains(&part), "missing {part}: {card}");
        }

        // An appointment's line is its Open work row without the job and
        // to-do counts, which end that row.
        let listed: Vec<String> = rows_of(list_html(open, "appointments"))
            .iter()
            .map(|row| {
                let mut cells: Vec<&str> = row.split(' ').collect();
                let needs = cells.remove(cells.len() - 2);
                cells.truncate(cells.len() - 2);
                format!("{} {needs}", cells.join(" "))
            })
            .collect();
        assert_ne!(listed.len(), 0, "vehicle {v} has an open appointment");
        let appointments = without_car(&garage_rows(&garage, *v, "card"), name);
        assert_eq!(rows_of(&appointments), listed, "vehicle {v}");
        let links = |html: &str| -> Vec<String> {
            html.split(&format!(r#"<a href="/vehicles/{v}/appointments/"#))
                .skip(1)
                .map(|rest| rest.split('<').next().unwrap_or_default().to_owned())
                .collect()
        };
        assert_eq!(links(card), links(list_html(open, "appointments")));
        assert!(
            card.contains(r#"<span class="vh">Shop </span><a href="/shops/1">Demo Auto Works</a>"#),
            "{card}"
        );
        assert!(
            card.contains(
                r#"<span class="vh">Status </span><span class="pill pill--wait">Booked</span>"#
            ),
            "{card}"
        );

        let name = h2_text(coming, "coming-milestone").unwrap();
        let when = between(coming, r#"<span class="l">Milestone "#, "</span>").unwrap();
        assert!(
            card.contains(&format!(
                r#"<span class="vh">Next service </span><a href="{}#milestone">{name} {when}</a>"#,
                coming_up_path(*v)
            )),
            "{card}"
        );
        let total = between(
            coming,
            r#"<span class="key">Next 12 months</span><span data-l="Covers"></span><span class="num price" data-l="Amount"><span class="vh">Amount </span>"#,
            "</span>",
        )
        .unwrap();
        assert!(total.starts_with("At least $"), "{total}");
        assert!(
            card.contains(&format!(
                r#"<span class="l">Next 12 months </span><a class="price" href="{}#forecast">{total}</a>"#,
                coming_up_path(*v)
            )),
            "{card}"
        );
        // Each link into Coming up names a panel that page shows.
        for id in ["milestone", "wear", "forecast"] {
            assert!(panel(coming, id).is_some(), "vehicle {v}: no {id} panel");
        }
    }
}

// A car with nothing recorded gets plain zeros: no wear count, one sentence
// for its appointments and one for its maintenance, and no milestone or
// forecast, which its Coming up page leaves out as well.
#[tokio::test]
async fn a_card_of_a_car_with_no_records_prints_zeros_and_one_sentence() {
    let (status, empty) = page(app(db().await, "test"), get("/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(empty.contains("<h1>Garage</h1>"), "{empty}");
    assert!(empty.contains("<p>No vehicles yet.</p>"), "{empty}");
    assert!(!empty.contains("<h2"), "{empty}");

    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let app = app(db, "test");
    let (_, garage) = page(app.clone(), get("/")).await;
    let (_, coming) = page(app, get(&coming_up_path(v))).await;

    let card = card(&garage, v);
    let card = card.as_str();
    let at = |list: &str| format!("{}#{list}", open_work_path(v));
    assert_eq!(
        card_counts(card),
        [
            count_link(&at("jobs"), "Jobs", 0, None),
            count_link(&at("recalls"), "Recalls", 0, None),
            count_link(&at("incidents"), "Incidents", 0, None),
            count_link(&at("todos"), "To-dos", 0, None),
        ]
    );
    for part in [
        format!(
            r#"<span class="key"><a href="{}">Golf</a></span>"#,
            open_work_path(v)
        ),
        r#"<span class="vh">Judged at </span>about 0 mi (estimated)</span>"#.to_owned(),
        r#"<span class="empty">No open appointments.</span>"#.to_owned(),
        r#"<span class="empty">No maintenance is due.</span>"#.to_owned(),
    ] {
        assert!(card.contains(&part), "missing {part}: {card}");
    }
    for absent in [
        "n--todo",
        "Wear due",
        "Milestone",
        "Next 12 months",
        "coming-up",
        "/appointments/",
        "pill",
    ] {
        assert!(!card.contains(absent), "{absent} is shown: {card}");
    }
    assert!(!garage.contains("No vehicles yet."), "{garage}");
    for id in ["milestone", "wear", "forecast"] {
        assert!(panel(&coming, id).is_none(), "{id}: {coming}");
    }
}

// A list whose every item is on an appointment has no row and keeps its
// note, and the appointment that holds them is in the appointments table. A forecast with
// every item priced prints no "At least".
#[tokio::test]
async fn a_card_keeps_the_note_of_a_list_that_leaves_every_item_out() {
    let db = db().await;
    let v = gti_at_64k(&db).await;
    let due = waiting::waiting(&db, v, common::today())
        .await
        .unwrap()
        .maintenance;
    let appt = appointment::create(
        &db,
        v,
        NewAppointment {
            purpose: "Everything due".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    for item in &due {
        work_item::create(
            &db,
            v,
            NewWorkItem {
                title: item.name.clone(),
                schedule_item_id: Some(item.schedule_item_id),
                appointment_id: Some(appt),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    let exact = VehicleFixture::new().name("Golf").insert_id(&db).await;
    planned_job(&db, exact, "Brakes", Some(123_456)).await;

    let (_, garage) = page(app(db, "test"), get("/")).await;

    let card_of_gti = card(&garage, v);
    let card_of_gti = card_of_gti.as_str();
    let note = format!("plus {} on an appointment", due.len());
    let listed = garage_rows(&garage, v, "due");
    assert_eq!(due_pills(&listed), (0, 0), "{listed}");
    assert!(
        listed.contains(r#"<span class="empty">No maintenance is due.</span>"#),
        "{listed}"
    );
    assert_eq!(booked_note(&listed), Some(note), "{listed}");
    let name = between(card_of_gti, r#"<span class="vh">Car </span>"#, "</span>").unwrap();
    assert_eq!(
        rows_of(&without_car(&garage_rows(&garage, v, "card"), name)),
        ["Everything due Planning not booked 0"]
    );
    assert!(
        card_of_gti.contains(&format!(
            r#"<span class="key"><a href="/vehicles/{v}/appointments/{appt}">Everything due</a></span>"#
        )),
        "{card_of_gti}"
    );
    assert!(
        card_of_gti.contains(r#"<span class="empty cap">not booked</span>"#),
        "{card_of_gti}"
    );

    let card_of_golf = card(&garage, exact);
    let card_of_golf = card_of_golf.as_str();
    assert_eq!(
        card_counts(card_of_golf)[0],
        count_link(&format!("{}#jobs", open_work_path(exact)), "Jobs", 1, None)
    );
    assert!(
        card_of_golf.contains(&format!(
            r#"<a class="price" href="{}#forecast">$1,234.56</a>"#,
            coming_up_path(exact)
        )),
        "{card_of_golf}"
    );
    assert!(!card_of_golf.contains("At least"), "{card_of_golf}");
}

#[tokio::test]
async fn the_service_job_and_appointment_pages_link_to_the_cars_open_work() {
    let db = db().await;
    let (_, golf, service, brakes, _) = service_fixture(&db).await;
    let planned = appointment::create(
        &db,
        golf,
        NewAppointment {
            purpose: "Winter tires".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let labeled = format!(r#"<span class="l">Vehicle</span><a href="/vehicles/{golf}">Golf</a>"#);
    for path in [
        service_path(golf, service),
        format!("/vehicles/{golf}/jobs/{brakes}"),
        format!("/vehicles/{golf}/appointments/{planned}"),
    ] {
        let (status, body) = page(app(db.clone(), "test"), get(&path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(body.contains(&labeled), "{path}: {body}");
    }
}

// The vehicle fixture with a self-performed cabin filter change 300 days ago
// that records no total, a battery on the car and a wiper set that came off
// it. Returns (Smith Auto, the Golf, the shop's service, the owner's service).
async fn history_fixture(db: &DatabaseConnection) -> (i32, i32, i32, i32) {
    use glovebox_shared::{
        entities::service_record::Performer,
        inputs::{
            part::{Install, NewFitting, NewPart},
            service_record::NewServiceRecord,
        },
        services::{part, service_record},
    };
    let (smith, golf, brakes) = vehicle_fixture(db).await;
    let filter = service_record::create(
        db,
        golf,
        NewServiceRecord {
            service_date: days_before_today(300),
            performed_by: Some(Performer::Owner),
            mileage: Some(55_000),
            description: Some("Cabin filter".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .record
    .id;
    let fitted = |days_ago, odometer| Install {
        date: Some(days_before_today(days_ago)),
        odometer: Some(odometer),
        ..Install::default()
    };
    for (name, number, fitting) in [
        (
            "Battery",
            "S5 A11",
            NewFitting::Installed(fitted(200, 58_000)),
        ),
        (
            "Wiper set",
            "A297S",
            NewFitting::Replaced(fitted(400, 50_000)),
        ),
    ] {
        let input = NewPart {
            name: name.into(),
            manufacturer: Some("Bosch".into()),
            part_number: Some(number.into()),
            fitting,
            ..Default::default()
        };
        part::create(db, golf, input).await.unwrap();
    }
    (smith, golf, brakes, filter)
}

fn car_history_path(v: i32) -> String {
    format!("/vehicles/{v}/history")
}

fn disclosures_print_path(v: i32) -> String {
    format!("/vehicles/{v}/disclosures/print")
}

fn history_print_path(v: i32) -> String {
    format!("/vehicles/{v}/history/print")
}

#[tokio::test]
async fn a_printable_history_lists_every_service_oldest_first_and_the_parts_on_the_car() {
    let db = db().await;
    let (smith, golf, brakes, filter) = history_fixture(&db).await;
    let (status, body) = page(app(db, "test"), get(&history_print_path(golf))).await;
    assert_eq!(status, StatusCode::OK);
    for detail in [
        "<h1>Service history</h1>".to_owned(),
        r#"<p class="ws-car">2017 Volkswagen Golf GTI SE</p>"#.to_owned(),
        r#"<span class="l">VIN</span> 3VW447AU9HM012345"#.to_owned(),
        r#"<span class="l">Printed</span> 2026-11-13"#.to_owned(),
        r#"<span class="l">Services</span> 2"#.to_owned(),
        format!(
            r#"<span class="l">Dates</span> {} to {}"#,
            day_label(300),
            day_label(50)
        ),
        r#"<span class="l">Odometer</span> 55,000 mi to 60,500 mi"#.to_owned(),
        format!(
            r#"<a href="/vehicles/{golf}/services/{filter}">{}</a><span>Cabin filter</span>"#,
            day_label(300)
        ),
        r#"<span class="l">Odometer</span> 55,000 mi</span>"#.to_owned(),
        "<span>Self-performed</span>".to_owned(),
        format!(
            r#"<a href="/vehicles/{golf}/services/{brakes}">{}</a><span>Brakes &#38; glass</span>"#,
            day_label(50)
        ),
        format!(r#"<span class="l">Shop</span> <a href="/shops/{smith}">Smith Auto</a>"#),
        r#"<span class="l">Total</span> <span class="price">$500.00</span>"#.to_owned(),
        r#"<li>Windshield <span class="l">Repair</span></li>"#.to_owned(),
        format!(
            r#"<li>Battery<span class="pn">Bosch S5 A11</span> <span class="l">Installed</span> 58,000 mi on {}</li>"#,
            day_label(200)
        ),
    ] {
        assert!(body.contains(&detail), "missing {detail}: {body}");
    }
    let at = |text: &str| {
        body.find(text)
            .unwrap_or_else(|| panic!("no {text}: {body}"))
    };
    assert!(at("Cabin filter") < at("Brakes &#38; glass"), "{body}");
    assert!(at("Brakes &#38; glass") < at("Parts on the car"), "{body}");
    // One service records a total, and only the battery is on the car.
    assert_eq!(body.matches(r#"<span class="l">Total</span>"#).count(), 1);
    for absent in ["Wiper set", "<form", "<script", r#"class="pill pill--ok"#] {
        assert!(!body.contains(absent), "{absent} is shown: {body}");
    }
}

// The links that leave the printable history sit in the car's strip and the
// site header, which paper leaves out.
#[tokio::test]
async fn a_cars_history_links_to_the_printable_one_which_links_back_on_screen_only() {
    let db = db().await;
    let (_, golf, _, _) = history_fixture(&db).await;
    let (_, tab) = page(app(db.clone(), "test"), get(&car_history_path(golf))).await;
    assert!(
        tab.contains(&format!(
            r#"<p><a href="/vehicles/{golf}/history/print">Printable service history</a></p>"#
        )),
        "{tab}"
    );
    let (_, body) = page(app(db, "test"), get(&history_print_path(golf))).await;
    let (screen, sheet) = body.split_once(r#"<article class="ws page">"#).unwrap();
    assert!(
        site_nav(screen).contains(r#"<a href="/">Garage</a>"#),
        "{screen}"
    );
    assert!(
        strip_tabs(screen).contains(&(open_work_path(golf), "Open work".to_owned(), false)),
        "{screen}"
    );
    let hint = screen
        .split_once(r#"<div class="noprint page">"#)
        .unwrap()
        .1;
    assert!(hint.contains("use the browser's print command"), "{hint}");
    assert!(!sheet.contains("Steve&#39;s Golf"), "{sheet}");
    assert!(
        !sheet.contains(&format!(r#"href="/vehicles/{golf}""#)),
        "{sheet}"
    );
}

#[tokio::test]
async fn a_printable_history_omits_its_empty_sections() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let (status, body) = page(app(db, "test"), get(&history_print_path(v))).await;
    assert_eq!(status, StatusCode::OK);
    for detail in [
        r#"<p class="ws-car">Golf</p>"#,
        r#"<span class="l">Services</span> 0"#,
        "<p>No services recorded.</p>",
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
    for absent in [
        "Parts on the car",
        r#"class="ws-job""#,
        ">VIN<",
        ">Dates<",
        ">Odometer<",
    ] {
        assert!(!body.contains(absent), "{absent} is shown: {body}");
    }
}

// A self-performed service on `vehicle`, `days_ago` days before the page's
// clock, with its description. The result is its id.
async fn plain_service(db: &DatabaseConnection, vehicle: i32, days_ago: u64, text: &str) -> i32 {
    use glovebox_shared::{
        entities::service_record::Performer, inputs::service_record::NewServiceRecord,
        services::service_record,
    };
    service_record::create(
        db,
        vehicle,
        NewServiceRecord {
            service_date: days_before_today(days_ago),
            performed_by: Some(Performer::Owner),
            description: Some(text.into()),
            total_cost_cents: Some(4_500),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .record
    .id
}

async fn planned_job(db: &DatabaseConnection, vehicle: i32, title: &str, cents: Option<i32>) {
    let job = NewWorkItem {
        title: title.into(),
        est_cost_cents: cents,
        ..Default::default()
    };
    work_item::create(db, vehicle, job).await.unwrap();
}

// The page forecasts twelve months, so a job dated beyond them is not in its
// total.
#[tokio::test]
async fn the_forecast_panel_covers_twelve_months_and_leaves_out_later_jobs() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    planned_job(&db, v, "Brakes", Some(65_000)).await;
    let later = NewWorkItem {
        title: "Next decade".into(),
        est_cost_cents: Some(90_000),
        revisit_by_date: Some(common::today() + chrono::Duration::days(400)),
        ..Default::default()
    };
    work_item::create(&db, v, later).await.unwrap();

    let plain = VehicleFixture::new().name("Alltrack").insert_id(&db).await;
    planned_job(&db, plain, "Wipers", Some(7_500)).await;
    let only_later = VehicleFixture::new().name("Passat").insert_id(&db).await;
    let far = NewWorkItem {
        title: "Far off".into(),
        revisit_by_date: Some(common::today() + chrono::Duration::days(500)),
        ..Default::default()
    };
    work_item::create(&db, only_later, far).await.unwrap();
    let app = app(db, "test");

    let (status, body) = page(app.clone(), get(&coming_up_path(v))).await;

    assert_eq!(status, StatusCode::OK);
    for detail in [
        "12-month forecast</h2>",
        r#"<span class="key">Next 12 months</span><span data-l="Covers"></span><span class="num price" data-l="Amount"><span class="vh">Amount </span>$650.00</span>"#,
        r#"<span class="key">Dated later</span><span class="span2" data-l="Covers"><span class="vh">Covers </span>1 planned job is dated after the next 12 months"#,
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
    // The job after the horizon does not make the total a floor.
    assert!(!body.contains("At least"), "{body}");

    let (_, none) = page(app.clone(), get(&coming_up_path(plain))).await;
    assert!(none.contains("Next 12 months"), "{none}");
    assert!(!none.contains("Dated later"), "{none}");

    // A car whose only forecast content is a later job still shows the panel.
    let (_, later_only) = page(app, get(&coming_up_path(only_later))).await;
    for detail in [
        r#"<span class="vh">Amount </span>$0.00</span>"#,
        r#"<span class="key">Dated later</span><span class="span2" data-l="Covers"><span class="vh">Covers </span>1 planned job is dated after the next 12 months"#,
    ] {
        assert!(
            later_only.contains(detail),
            "missing {detail}: {later_only}"
        );
    }
}

// The forecast is on Coming up, and every service is on History, which
// lists the latest 20 records.
#[tokio::test]
async fn coming_up_shows_a_cars_forecast_and_history_its_services() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    planned_job(&db, v, "Brakes", Some(65_000)).await;
    planned_job(&db, v, "Wipers", None).await;
    let oldest = plain_service(&db, v, 300, "Oldest service").await;
    let mut latest = Vec::new();
    for (days_ago, text) in [
        (200, "Tire rotation"),
        (100, "Oil change"),
        (20, "Inspection"),
    ] {
        latest.push((plain_service(&db, v, days_ago, text).await, text));
    }

    let app = app(db, "test");
    let (status, body) = page(app.clone(), get(&coming_up_path(v))).await;
    let (_, history) = page(app.clone(), get(&car_history_path(v))).await;
    let (_, open_work) = page(app, get(&open_work_path(v))).await;

    assert_eq!(status, StatusCode::OK);
    for detail in [
        "12-month forecast</h2>",
        r#"<span class="key">Next 12 months</span><span data-l="Covers"></span><span class="num price" data-l="Amount"><span class="vh">Amount </span>At least $650.00</span>"#,
        r#"<span class="key">Scheduled maintenance</span><span data-l="Covers"></span><span class="num price" data-l="Amount"><span class="vh">Amount </span>$0.00</span>"#,
        r#"<span class="key">Planned work</span><span data-l="Covers"></span><span class="num price" data-l="Amount"><span class="vh">Amount </span>$650.00</span>"#,
        r#"<span class="key">Not in the total</span><span class="span2" data-l="Covers"><span class="vh">Covers </span>1 item has no estimate"#,
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
    assert!(history.contains(&day_label(20)), "{history}");
    latest.push((oldest, "Oldest service"));
    for (id, text) in latest {
        let link = format!(r#"<a href="/vehicles/{v}/services/{id}">{text}</a>"#);
        assert!(history.contains(&link), "missing {link}: {history}");
        // A service is on History alone.
        assert!(!body.contains(text), "{text}: {body}");
        assert!(!open_work.contains(text), "{text}: {open_work}");
    }
    // The forecast is on Coming up alone.
    for other in [&history, &open_work] {
        assert!(!other.contains("Next 12 months"), "{other}");
    }
}

#[tokio::test]
async fn coming_up_prints_an_exact_budget_when_every_item_has_an_estimate() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    planned_job(&db, v, "Brakes", Some(123_456)).await;

    let (_, body) = page(app(db, "test"), get(&coming_up_path(v))).await;

    assert!(
        body.contains(
            r#"<span class="key">Next 12 months</span><span data-l="Covers"></span><span class="num price" data-l="Amount"><span class="vh">Amount </span>$1,234.56</span>"#
        ),
        "{body}"
    );
    for absent in ["At least", "Not in the total"] {
        assert!(!body.contains(absent), "{absent} is shown: {body}");
    }
}

#[tokio::test]
async fn coming_up_shows_no_forecast_for_a_car_with_nothing_to_forecast() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;

    let (status, body) = page(app(db, "test"), get(&coming_up_path(v))).await;

    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<h1>Golf: Coming up</h1>"), "{body}");
    for absent in ["12-month forecast", "Next 12 months"] {
        assert!(!body.contains(absent), "{absent} is shown: {body}");
    }
}

#[tokio::test]
async fn coming_up_names_the_next_milestone_and_what_was_done_recently() {
    use glovebox_shared::{
        entities::service_record::Performer,
        inputs::{schedule::NewScheduleItem, service_record::NewServiceRecord},
        services::{schedule, service_record},
    };
    let db = db().await;
    let v = VehicleFixture::new()
        .name("Golf")
        .purchase_date(&days_before_today(30))
        .purchase_mileage(60_500)
        .insert_id(&db)
        .await;
    let item = |name: &str, miles: i32, factory: bool| NewScheduleItem {
        name: name.into(),
        interval_miles: Some(miles),
        is_factory_recommended: Some(factory),
        ..Default::default()
    };
    let oil = schedule::create_for_vehicle(&db, v, item("Oil change", 10_000, true))
        .await
        .unwrap()
        .id;
    schedule::create_for_vehicle(&db, v, item("Wheel alignment", 5_000, false))
        .await
        .unwrap();
    service_record::create(
        &db,
        v,
        NewServiceRecord {
            service_date: days_before_today(10),
            performed_by: Some(Performer::Owner),
            description: Some("Oil change".into()),
            mileage: Some(60_500),
            schedule_item_ids: Some(vec![oil]),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let app = app(db, "test");
    let (status, body) = page(app.clone(), get(&coming_up_path(v))).await;
    let (_, open_work) = page(app, get(&open_work_path(v))).await;

    assert_eq!(status, StatusCode::OK);
    let done_on = format!("60,500 mi on {}", day_label(10));
    for detail in [
        "</svg>70k service",
        "Milestone at 70,000 mi",
        r#"<span class="key">Wheel alignment</span>"#,
        r#"<span class="pill pill--plain">By the mark</span>"#,
        "<span class=\"vh\">Package </span>Not factory",
        r#"<span class="key">Oil change</span>"#,
        r#"<span class="pill pill--ok">Done recently</span>"#,
        "<span class=\"vh\">Due at </span>70,500 mi",
        done_on.as_str(),
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
    let at = |text: &str| {
        body.find(text)
            .unwrap_or_else(|| panic!("no {text}: {body}"))
    };
    // The item due comes before the one done recently, and the milestone
    // is on Coming up alone.
    assert!(at("Wheel alignment</span>") < at("Done recently"));
    assert!(!open_work.contains("Milestone at"), "{open_work}");
    assert!(!body.contains("What was done at this mark"), "{body}");
}

#[tokio::test]
async fn coming_up_shows_no_milestone_for_a_car_with_no_schedule() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;

    let (_, body) = page(app(db, "test"), get(&coming_up_path(v))).await;

    assert!(!body.contains("Milestone at"), "{body}");
}

#[tokio::test]
async fn a_recall_found_under_a_model_line_says_so_on_the_open_work_and_service_pages() {
    use glovebox_shared::{
        entities::service_record::Performer, inputs::service_record::NewServiceRecord,
        services::service_record, test_support::seed_recall_under,
    };
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    seed_recall_under(&db, v, "24V123", "Fuel pump", Some("Golf")).await;
    let done = seed_recall_under(&db, v, "24V456", "Airbag", Some("Golf")).await;
    let service = service_record::create(
        &db,
        v,
        NewServiceRecord {
            service_date: days_before_today(5),
            performed_by: Some(Performer::Owner),
            description: Some("Airbag recall".into()),
            recall_finding_ids: Some(vec![done]),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .record
    .id;
    let note = r#"<span class="memo"><span class="line">Listed for the Golf line, so it may not apply to this car.</span></span>"#;

    let (_, home) = page(app(db.clone(), "test"), get(&open_work_path(v))).await;
    let (_, sheet) = page(
        app(db, "test"),
        get(&format!("/vehicles/{v}/services/{service}")),
    )
    .await;

    // The open recall on Open work, and the performed one on its service.
    assert_eq!(home.matches(note).count(), 1, "{home}");
    assert!(sheet.contains(note), "{sheet}");
}

// A reading with no day, odometer, limit, service or notes, which a test
// fills in.
fn wear_reading(
    component: glovebox_shared::entities::wear_reading::WearComponent,
    axle: glovebox_shared::entities::wear_reading::Axle,
    reading: glovebox_shared::units::Measure,
) -> glovebox_shared::inputs::wear::NewWearReading {
    glovebox_shared::inputs::wear::NewWearReading {
        component,
        axle,
        reading,
        limit: None,
        measured_on: None,
        odometer: None,
        service_id: None,
        notes: None,
    }
}

#[tokio::test]
async fn coming_up_shows_each_wear_series_with_its_projection_or_its_note() {
    use glovebox_shared::{
        entities::wear_reading::{Axle, WearComponent},
        inputs::wear::NewWearReading,
        services::wear,
        units::{LengthUnit, Measure},
    };
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    log_reading(&db, v, 58_000, 200).await;
    log_reading(&db, v, 60_000, 10).await;
    let mm = |value| Measure::new(value, LengthUnit::Millimeter);
    let front = |component, value, days_ago, odometer| NewWearReading {
        measured_on: Some(days_before_today(days_ago)),
        odometer: Some(odometer),
        ..wear_reading(component, Axle::Front, mm(value))
    };
    // The front pads lose 4 mm over 2,000 miles, so the 2 mm left above the
    // shop's 3 mm last 1,000 miles from the reading at 60,000. The car has
    // driven about 105 miles since, which leaves about 895, inside the
    // warning. The rotors have one reading and no known limit.
    for reading in [
        front(WearComponent::BrakePads, 9.0, 200, 58_000),
        NewWearReading {
            limit: Some(mm(3.0)),
            ..front(WearComponent::BrakePads, 5.0, 10, 60_000)
        },
        front(WearComponent::BrakeRotors, 25.0, 10, 60_000),
    ] {
        wear::create(&db, v, reading).await.unwrap();
    }

    let app = app(db, "test");
    let (status, body) = page(app.clone(), get(&coming_up_path(v))).await;
    let (_, open_work) = page(app, get(&open_work_path(v))).await;

    assert_eq!(status, StatusCode::OK);
    let latest = format!("5 mm on {}", day_label(10));
    for detail in [
        "Brake and tire wear</h2>",
        r#"<span class="key">Front brake pads</span>"#,
        r#"<span class="pill pill--todo">Due soon</span>"#,
        latest.as_str(),
        "<span class=\"vh\">Limit </span>3 mm</span>",
        "<span class=\"vh\">How far </span>in ",
        "<span class=\"vh\">Due on </span>",
        r#"<span class="key">Front brake rotors</span>"#,
        r#"<span class="pill pill--plain">Not judged</span>"#,
        r#"<span class="empty">Not known</span>"#,
        r#"<span class="memo"><span class="line">No limit is known: record the minimum thickness stamped on the rotor with a reading</span></span>"#,
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
    let panel = body
        .split("Brake and tire wear</h2>")
        .nth(1)
        .and_then(|rest| rest.split("</section>").next())
        .unwrap_or_default();
    assert!(!panel.contains("<form"), "{panel}");
    let at = |text: &str| {
        body.find(text)
            .unwrap_or_else(|| panic!("no {text}: {body}"))
    };
    // The series due soon comes first, and the outlook is on Coming up
    // alone.
    assert!(at("Front brake pads") < at("Front brake rotors"));
    assert!(!open_work.contains("Brake and tire wear"), "{open_work}");
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one service's readings, then both pages that list them"
)]
async fn a_cars_history_lists_its_wear_readings_and_a_service_page_its_own() {
    use glovebox_shared::{
        entities::{
            service_record::Performer,
            wear_reading::{Axle, WearComponent},
        },
        inputs::{service_record::NewServiceRecord, wear::NewWearReading},
        services::{service_record, wear},
        units::{LengthUnit, Measure},
    };
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let service = service_record::create(
        &db,
        v,
        NewServiceRecord {
            service_date: days_before_today(10),
            performed_by: Some(Performer::Owner),
            description: Some("Tire check".into()),
            mileage: Some(60_000),
            wear_readings: Some(vec![
                NewWearReading {
                    limit: Some(Measure::new(3.0, LengthUnit::ThirtySecondInch)),
                    ..wear_reading(
                        WearComponent::TireTread,
                        Axle::Front,
                        Measure::new(7.0, LengthUnit::ThirtySecondInch),
                    )
                },
                wear_reading(
                    WearComponent::TireTread,
                    Axle::Rear,
                    Measure::new(8.0, LengthUnit::ThirtySecondInch),
                ),
                // The shop gauged the pads at the drop-off, two days before.
                NewWearReading {
                    measured_on: Some(days_before_today(12)),
                    odometer: Some(59_950),
                    ..wear_reading(
                        WearComponent::BrakePads,
                        Axle::Front,
                        Measure::new(5.0, LengthUnit::Millimeter),
                    )
                },
            ]),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .record
    .id;
    let by_hand = NewWearReading {
        measured_on: Some(days_before_today(40)),
        notes: Some("Gauged in the driveway".into()),
        ..wear_reading(
            WearComponent::BrakePads,
            Axle::Rear,
            Measure::new(6.5, LengthUnit::Millimeter),
        )
    };
    wear::create(&db, v, by_hand).await.unwrap();

    let app = app(db, "test");

    let (status, body) = page(app.clone(), get(&car_history_path(v))).await;
    let (service_status, service_page) =
        page(app, get(&format!("/vehicles/{v}/services/{service}"))).await;

    // A visit's readings keep the order they were recorded in.
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        section_rows(&body, "Wear readings"),
        [
            format!(
                "Front tires 7/32 in 3/32 in Taken at a service 60,000 mi {}",
                day_label(10)
            ),
            format!(
                "Rear tires 8/32 in Taken at a service 60,000 mi {}",
                day_label(10)
            ),
            format!(
                "Front brake pads 5 mm Taken at a service 59,950 mi {}",
                day_label(12)
            ),
            format!(
                "Rear brake pads 6.5 mm {} Gauged in the driveway",
                day_label(40)
            ),
        ]
    );
    assert!(
        body.contains(&format!(
            r#"<a href="/vehicles/{v}/services/{service}">Taken at a service</a>"#
        )),
        "{body}"
    );
    assert_eq!(service_status, StatusCode::OK);
    assert_eq!(
        section_rows(&service_page, "Wear readings"),
        [
            format!("Front tires 7/32 in 3/32 in 60,000 mi {}", day_label(10)),
            format!("Rear tires 8/32 in 60,000 mi {}", day_label(10)),
            format!("Front brake pads 5 mm 59,950 mi {}", day_label(12)),
        ]
    );
}

#[tokio::test]
async fn a_car_with_no_wear_readings_shows_no_wear_on_either_page() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    log_reading(&db, v, 60_000, 10).await;
    let app = app(db, "test");

    let (_, coming_up) = page(app.clone(), get(&coming_up_path(v))).await;
    let (_, history) = page(app, get(&car_history_path(v))).await;

    assert!(!coming_up.contains("Brake and tire wear"), "{coming_up}");
    assert!(!history.contains("Wear readings"), "{history}");
}

// An open, a hand-closed and two cancelled appointments are each linked to
// their page with a phase pill, newest first. Each cancelled one was called
// off before any planned date, so it shows the day it was cancelled.
#[tokio::test]
async fn a_cars_history_lists_every_appointment_whatever_its_status() {
    use glovebox_shared::inputs::appointment::{StatusChange, UpdateAppointment};
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let shop = glovebox_shared::test_support::add_shop(&db, "Demo Auto Works").await;
    let mut ids = Vec::new();
    for (purpose, planned, at_shop) in [
        ("Spring service", "2026-04-01", true),
        ("Window tint", "2026-10-01", false),
        ("Winter tires", "2026-11-20", true),
    ] {
        let input = NewAppointment {
            purpose: purpose.into(),
            planned_date: Some(date(planned)),
            shop: at_shop.then_some(glovebox_shared::inputs::shop::ShopChoice::Id(shop)),
            ..Default::default()
        };
        ids.push(appointment::create(&db, v, input).await.unwrap().id);
    }
    let roof_rack = NewAppointment {
        purpose: "Roof rack".into(),
        shop: Some(glovebox_shared::inputs::shop::ShopChoice::Id(shop)),
        ..Default::default()
    };
    ids.push(appointment::create(&db, v, roof_rack).await.unwrap().id);
    let oil = glovebox_shared::test_support::add_job(&db, v, "Oil change", Some(ids[0])).await;
    glovebox_shared::test_support::set_job_status(
        &db,
        v,
        oil,
        glovebox_shared::entities::work_item::JobStatus::Done,
    )
    .await;
    for (id, change, on) in [
        (ids[0], StatusChange::Close, "2026-04-02"),
        (ids[1], StatusChange::Cancel, "2026-09-20"),
        (ids[3], StatusChange::Cancel, "2026-11-05"),
    ] {
        appointment::update_with_status(
            &db,
            v,
            id,
            UpdateAppointment::default(),
            Some(change),
            date(on),
        )
        .await
        .unwrap();
    }
    let app = app(db, "test");

    let (status, body) = page(app.clone(), get(&car_history_path(v))).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        section_rows(&body, "Appointments"),
        [
            "Winter tires Demo Auto Works 2026-11-20 Booked",
            "Roof rack Demo Auto Works Cancelled 2026-11-05 Cancelled",
            "Window tint Cancelled 2026-09-20 Cancelled",
            "Spring service Demo Auto Works 2026-04-01 Done",
        ]
    );
    for (id, purpose, pill) in [
        (
            ids[2],
            "Winter tires",
            r#"<span class="pill pill--wait">Booked</span>"#,
        ),
        (
            ids[1],
            "Window tint",
            r#"<span class="pill pill--plain">Cancelled</span>"#,
        ),
        (
            ids[0],
            "Spring service",
            r#"<span class="pill pill--ok">Done</span>"#,
        ),
    ] {
        let link = format!(r#"<a href="/vehicles/{v}/appointments/{id}">{purpose}</a>"#);
        assert!(body.contains(&link), "{link}: {body}");
        assert!(body.contains(pill), "{pill}: {body}");
    }
    // The shop page orders by planned date, so an undated row there keeps
    // its words for no date.
    let (_, shop_page) = page(app.clone(), get(&format!("/shops/{shop}"))).await;
    assert!(
        shop_page.contains(r#"<span class="empty cap">not booked</span>"#),
        "{shop_page}"
    );
    assert!(!shop_page.contains("Cancelled 2026-11-05"), "{shop_page}");
    // Open work lists only the open appointment.
    let (_, open_work) = page(app, get(&open_work_path(v))).await;
    assert_eq!(
        section_rows(&open_work, "Appointments"),
        ["Winter tires Booked 2026-11-20 Demo Auto Works 0 0 0"]
    );
    for put_away in ["Spring service", "Window tint", "Roof rack"] {
        assert!(!open_work.contains(put_away), "{put_away}: {open_work}");
    }
}

// The fixture records one part of each status: a purchased part with its
// seller and a warranty, a kit a service installed, a replaced part and a
// part returned from its need.
async fn parts_fixture(db: &DatabaseConnection) -> (i32, i32, i32) {
    use glovebox_shared::{
        entities::part::Supplier,
        inputs::{
            need::{NewOption, OrderDetails, ReturnInput},
            part::{Install, NewFitting, NewPart, NewPartContent},
        },
        services::part,
    };
    let v = VehicleFixture::new().name("Golf").insert_id(db).await;
    let service = glovebox_shared::test_support::seed_service(db, v).await;
    let record = async |input: NewPart| part::create(db, v, input).await.unwrap();
    record(NewPart {
        name: "Battery".into(),
        manufacturer: Some("Varta".into()),
        part_number: Some("570 901 076".into()),
        seller: Some("FCP Euro".into()),
        cost_cents: Some(21_999),
        purchase_date: Some(date("2026-10-01")),
        warranty_expires_on: Some(date("2027-10-01")),
        notes: Some("Keep the receipt in the glovebox.".into()),
        ..Default::default()
    })
    .await;
    record(NewPart {
        name: "Front rotor kit".into(),
        purchase_date: Some(date("2023-12-20")),
        fitting: NewFitting::Installed(Install {
            service_id: Some(service),
            date: Some(date("2024-01-01")),
            odometer: Some(30_000),
            ..Install::default()
        }),
        contents: vec![NewPartContent {
            name: "Front rotor".into(),
            manufacturer: Some("Zimmermann".into()),
            part_number: Some("100.3367.20".into()),
            quantity: Some(2),
        }],
        ..Default::default()
    })
    .await;
    record(NewPart {
        name: "Old battery".into(),
        purchase_date: Some(date("2020-05-01")),
        fitting: NewFitting::Replaced(Install {
            service_id: None,
            date: Some(date("2020-05-01")),
            odometer: Some(10_000),
            ..Install::default()
        }),
        ..Default::default()
    })
    .await;
    let wipers = glovebox_shared::test_support::add_job(db, v, "Wipers", None).await;
    let blades = need::add(
        db,
        v,
        wipers,
        NewNeed {
            name: "Wiper blades".into(),
            supplied_by: Some(Supplier::Owner),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let option = need::add_option(
        db,
        v,
        blades,
        NewOption {
            description: "Wiper blade set".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    need::decide_on(db, v, blades, Some(option), None, date("2026-11-01"))
        .await
        .unwrap();
    let order = OrderDetails {
        purchase_date: Some(date("2026-11-02")),
        cost_cents: Some(3_299),
        ..Default::default()
    };
    need::mark_ordered(db, v, blades, order).await.unwrap();
    let reason = ReturnInput {
        reason: "Two inches too long".into(),
        option_was_wrong: false,
    };
    need::return_part_on(db, v, blades, reason, date("2026-11-05"))
        .await
        .unwrap();
    (v, service, wipers)
}

#[tokio::test]
async fn a_parts_page_groups_every_part_by_status() {
    let db = db().await;
    let (v, service, wipers) = parts_fixture(&db).await;

    let (status, body) = page(app(db, "test"), get(&format!("/vehicles/{v}/parts"))).await;

    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains(r#"<h1 id="parts-title">Golf: Parts</h1>"#),
        "{body}"
    );
    assert!(
        body.contains("<title>Golf: Parts - Glovebox</title>"),
        "{body}"
    );
    assert_eq!(strip_tabs(&body), five_tabs(v, Some("Parts")));
    assert!(body.contains(r#"<span class="l">Parts</span>4"#), "{body}");
    assert!(
        body.contains(
            r#"<span class="l">Parts bought outside an invoice</span><span class="price">$219.99</span>"#
        ),
        "{body}"
    );
    let order: Vec<usize> = ["Purchased", "Installed", "Replaced", "Returned"]
        .iter()
        .map(|h| {
            body.find(&format!(">{h}</h2>"))
                .unwrap_or_else(|| panic!("{h}: {body}"))
        })
        .collect();
    assert!(order.is_sorted(), "{order:?}");
    assert_eq!(
        section_rows(&body, "Purchased"),
        [
            "Battery Varta 570 901 076 FCP Euro Bought 2026-10-01 In force until 2027-10-01 \
             $219.99 Keep the receipt in the glovebox."
        ]
    );
    assert_eq!(
        section_rows(&body, "Installed"),
        [
            "Front rotor kit Bought 2023-12-20 Installed 30,000 mi on 2024-01-01 In the kit Front \
             rotor × 2 Zimmermann 100.3367.20"
        ]
    );
    assert_eq!(
        section_rows(&body, "Replaced"),
        ["Old battery Bought 2020-05-01 Installed 10,000 mi on 2020-05-01"]
    );
    assert_eq!(
        section_rows(&body, "Returned"),
        [
            "Wiper blade set Bought 2026-11-02 Returned 2026-11-05 $32.99 Returned because Two \
             inches too long Bought for Wipers"
        ]
    );
    let service_link =
        format!(r#"<a href="/vehicles/{v}/services/{service}">30,000 mi on 2024-01-01</a>"#);
    assert!(body.contains(&service_link), "{service_link}: {body}");
    // The returned blades left their need, and the job page lists only the
    // parts its needs hold, so the job's title is printed without a link.
    assert!(
        body.contains(r#"<span class="l">Bought for </span>Wipers</span>"#),
        "{body}"
    );
    let job_link = format!(r#"href="/vehicles/{v}/jobs/{wipers}""#);
    assert!(!body.contains(&job_link), "{body}");
}

// A part that names the service that installed it but records no install
// day or reading shows the service's day, linked to that service.
#[tokio::test]
async fn a_part_installed_at_a_service_shows_the_services_day() {
    use glovebox_shared::{
        inputs::part::{Install, NewFitting, NewPart},
        services::part,
    };
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let service = glovebox_shared::test_support::seed_service(&db, v).await;
    let filter = NewPart {
        name: "Cabin filter".into(),
        fitting: NewFitting::Installed(Install {
            service_id: Some(service),
            date: None,
            odometer: None,
            ..Install::default()
        }),
        ..Default::default()
    };
    part::create(&db, v, filter).await.unwrap();

    let (_, body) = page(app(db, "test"), get(&format!("/vehicles/{v}/parts"))).await;

    assert_eq!(
        section_rows(&body, "Installed"),
        ["Cabin filter Installed 2024-01-01"]
    );
    let link = format!(r#"<a href="/vehicles/{v}/services/{service}">2024-01-01</a>"#);
    assert!(body.contains(&link), "{link}: {body}");
}

#[tokio::test]
async fn a_vehicle_with_no_parts_gets_a_sentence_and_no_panel() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let (status, body) = page(app(db, "test"), get(&format!("/vehicles/{v}/parts"))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains(r#"<p class="empty">No parts are recorded for this vehicle.</p>"#),
        "{body}"
    );
    assert!(!body.contains("<h2"), "{body}");
    assert!(!body.contains(r#"class="summary""#), "{body}");
}

#[tokio::test]
async fn a_missing_vehicles_parts_page_is_the_not_found_page() {
    let db = db().await;
    let (status, body) = page(app(db, "test"), get("/vehicles/999/parts")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("Page not found"), "{body}");
}

// The car's records start at 40,000 mi, and it reads 72,000 mi on the page's
// day. It has no purchase mileage, so the purchase is no record point. Its oil change has two services near the 60k mark and its tire rotation
// none. Its 60,000-mile alignment has none either, and the records cover
// neither end of that window. Its wipers count only by time.
async fn milestone_fixture(db: &DatabaseConnection) -> (i32, i32) {
    use glovebox_shared::{
        entities::service_record::Performer,
        inputs::{schedule::NewScheduleItem, service_record::NewServiceRecord},
        services::{schedule, service_record},
    };
    let v = VehicleFixture::new()
        .name("Golf")
        .purchase_date("2023-01-01")
        .insert_id(db)
        .await;
    log_reading(db, v, 40_000, 1_000).await;
    log_reading(db, v, 72_000, 0).await;
    let item = |name: &str, miles: Option<i32>, factory: bool| NewScheduleItem {
        name: name.into(),
        interval_miles: miles,
        interval_months: Some(12),
        is_factory_recommended: Some(factory),
        ..Default::default()
    };
    let mut ids = Vec::new();
    for (name, miles, factory) in [
        ("Oil change", Some(10_000), true),
        ("Tire rotation", Some(5_000), true),
        ("Wheel alignment", Some(60_000), false),
        ("Wipers", None, true),
    ] {
        let created = schedule::create_for_vehicle(db, v, item(name, miles, factory))
            .await
            .unwrap();
        ids.push(created.id);
    }
    let mut near = 0;
    for (days, miles) in [(500, 58_000), (450, 61_500)] {
        let input = NewServiceRecord {
            service_date: days_before_today(days),
            performed_by: Some(Performer::Owner),
            description: Some("Oil change".into()),
            mileage: Some(miles),
            schedule_item_ids: Some(vec![ids[0]]),
            ..Default::default()
        };
        near = service_record::create(db, v, input)
            .await
            .unwrap()
            .record
            .id;
    }
    (v, near)
}

#[tokio::test]
async fn a_passed_milestones_page_reads_each_item_back() {
    let db = db().await;
    let (v, near) = milestone_fixture(&db).await;

    let (status, body) = page(
        app(db, "test"),
        get(&format!("/vehicles/{v}/milestones/60000")),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let service_link = format!(
        r#"<a href="/vehicles/{v}/services/{near}">61,500 mi on {}</a>"#,
        day_label(450)
    );
    let vehicle_link = format!(r#"<a href="/vehicles/{v}">Golf</a>"#);
    for detail in [
        "<title>Golf: 60k service - Glovebox</title>",
        r#"<h1 id="milestone-title">60k service</h1>"#,
        vehicle_link.as_str(),
        "<span class=\"l\">Mark</span>60,000 mi",
        "1 done, 1 not done, 1 with no record",
        r#"<h2 id="milestone-factory">Factory items</h2>"#,
        r#"<h2 id="milestone-other">Other items</h2>"#,
        r#"<span class="key">Oil change</span>"#,
        "<span class=\"vh\">Interval </span>10,000 mi",
        r#"<span class="pill pill--ok">Done</span>"#,
        service_link.as_str(),
        "<span class=\"vh\">From the mark </span>1,500 mi late",
        "<span class=\"vh\">Others </span>and 1 more",
        r#"<span class="pill pill--todo">Not done</span>"#,
        r#"<span class="pill pill--plain">No record</span>"#,
        "1 item is counted only by time and is not shown: Wipers.",
        // The alignment's window runs from 30,000 to 90,000 mi, past both
        // ends of the records.
        "<span class=\"l\">Records</span>The records start at 40,000 mi. The last recorded \
         reading is 72,000 mi.",
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
    let at = |text: &str| {
        body.find(text)
            .unwrap_or_else(|| panic!("no {text}: {body}"))
    };
    assert!(at("Factory items") < at("Tire rotation"));
    assert!(at("Tire rotation") < at("Other items"));
    assert!(at("Other items") < at("Wheel alignment"));
    assert_eq!(body.matches("<h1").count(), 1, "{body}");
}

#[tokio::test]
async fn a_cars_history_links_each_passed_milestone_newest_first() {
    let db = db().await;
    let (v, _) = milestone_fixture(&db).await;

    let (_, body) = page(app(db, "test"), get(&car_history_path(v))).await;

    assert!(
        body.contains(r#"<h2 id="history-milestones">Milestones</h2>"#),
        "{body}"
    );
    let link = |mark: i32| {
        format!(
            r#"<a href="/vehicles/{v}/milestones/{mark}">{}k service</a>"#,
            mark / 1000
        )
    };
    // The records start at 40,000 mi, so the oldest mark listed is 30k.
    for mark in [70_000, 60_000, 30_000] {
        assert!(body.contains(&link(mark)), "missing {mark}: {body}");
    }
    assert!(!body.contains("/milestones/80000"), "{body}");
    assert!(!body.contains("/milestones/20000"), "{body}");
    assert!(
        body.contains(r#"<h2 id="history-milestones">Milestones</h2></div>"#),
        "the head shows no count: {body}"
    );
    assert!(body.find(&link(70_000)) < body.find(&link(60_000)));
}

#[tokio::test]
async fn a_cars_history_lists_no_milestone_below_the_first_mark() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    log_reading(&db, v, 9_000, 0).await;

    let (_, body) = page(app(db, "test"), get(&car_history_path(v))).await;

    assert!(!body.contains("Milestones"), "{body}");
}

// A car bought at 126,000 mi on no recorded day, with no service mileage and
// no logged reading, has no record a passed mark could be read from.
#[tokio::test]
async fn a_cars_history_lists_no_milestone_with_no_recorded_reading() {
    let db = db().await;
    let v = VehicleFixture::new()
        .name("Golf")
        .purchase_mileage(126_000)
        .insert_id(&db)
        .await;

    let (_, body) = page(app(db.clone(), "test"), get(&car_history_path(v))).await;

    assert!(!body.contains("Milestones"), "{body}");
    // An unlisted mark still opens by its address.
    let (status, _) = page(
        app(db, "test"),
        get(&format!("/vehicles/{v}/milestones/120000")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

// A passed milestone on the Coming up panel keeps a plain heading and links
// to its page from the panel's head; a coming one has nothing to read back,
// so `coming_up_names_the_next_milestone_and_what_was_done_recently` checks it
// has no such link.
#[tokio::test]
async fn coming_up_links_a_passed_milestone_to_its_page() {
    let db = db().await;
    let v = gti_at_64k(&db).await;

    let (_, body) = page(app(db, "test"), get(&coming_up_path(v))).await;

    assert_eq!(h2_text(&body, "coming-milestone"), Some("60k service"));
    let link = format!(
        r#"<a class="aside" href="/vehicles/{v}/milestones/60000">What was done at this mark</a></div>"#
    );
    assert!(body.contains(&link), "{body}");
}

#[tokio::test]
async fn a_mark_off_the_grid_not_reached_or_of_a_missing_vehicle_is_not_found() {
    let db = db().await;
    let (v, _) = milestone_fixture(&db).await;
    let app = app(db, "test");

    for path in [
        format!("/vehicles/{v}/milestones/65000"),
        format!("/vehicles/{v}/milestones/0"),
        format!("/vehicles/{v}/milestones/80000"),
        "/vehicles/999/milestones/10000".to_owned(),
    ] {
        let (status, body) = page(app.clone(), get(&path)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(body.contains("Page not found"), "{path}: {body}");
    }
}

#[tokio::test]
async fn a_cars_history_lists_its_schedule_changes_newest_first() {
    use glovebox_shared::{
        inputs::schedule::{NewScheduleItem, UpdateScheduleItem},
        services::schedule,
    };
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let oil = schedule::create_for_vehicle(
        &db,
        v,
        NewScheduleItem {
            name: "Oil change".into(),
            interval_miles: Some(10_000),
            interval_months: Some(12),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let change = |miles: Option<Option<i32>>, months, reason: Option<&str>, on| {
        schedule::update_for_vehicle_on(
            &db,
            v,
            oil,
            UpdateScheduleItem {
                interval_miles: miles,
                interval_months: months,
                reason: reason.map(Into::into),
                ..Default::default()
            },
            on,
        )
    };
    change(
        Some(Some(5000)),
        None,
        Some("Stage 1 tune"),
        days_before_today(30),
    )
    .await
    .unwrap();
    change(None, Some(Some(6)), None, common::today())
        .await
        .unwrap();

    let (status, body) = page(app(db, "test"), get(&car_history_path(v))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        section_rows(&body, "Schedule changes"),
        [
            format!(
                "Oil change every 5,000 mi or 12 months every 5,000 mi or 6 months {}",
                day_label(0)
            ),
            format!(
                "Oil change every 10,000 mi or 12 months every 5,000 mi or 12 months {} Stage 1 \
                 tune",
                day_label(30)
            ),
        ]
    );
}

#[tokio::test]
async fn a_cars_history_with_no_schedule_changes_leaves_the_section_out() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    log_reading(&db, v, 60_000, 10).await;
    let (_, body) = page(app(db, "test"), get(&car_history_path(v))).await;
    assert!(!body.contains("Schedule changes"), "{body}");
}

// An insurer paid a $1,000 invoice less a $250 deductible. The service's page
// and the Costs tab read the stated share as what the owner paid, and the
// page prints no payer on a line, because a line's payer does not split the
// total.
#[tokio::test]
async fn a_stated_owner_share_is_what_the_service_page_and_costs_tab_say_was_paid() {
    use glovebox_shared::{
        entities::service_record::Payer, inputs::service_record::NewServiceRecord,
    };
    let db = db().await;
    let (v, _, body) = service_page_of(
        db.clone(),
        NewServiceRecord {
            service_date: date("2026-11-03"),
            total_cost_cents: Some(100_000),
            owner_paid_cents: Some(25_000),
            paid_by: Some(Payer::Insurance),
            line_items: Some(vec![priced_line("Door skin", WorkKind::Repair, 100_000)]),
            ..Default::default()
        },
    )
    .await;
    for cell in [
        r#"<span class="l">You paid</span><span class="price">$250.00</span>"#,
        r#"<span class="l">Paid by others</span><span class="price">$750.00</span>"#,
    ] {
        assert!(body.contains(cell), "missing {cell}: {body}");
    }
    assert_eq!(section_rows(&body, "Lines"), ["Door skin Repair $1,000.00"]);
    let (status, costs) = page(app(db, "test"), get(&format!("/vehicles/{v}/costs"))).await;
    assert_eq!(status, StatusCode::OK);
    let rows = section_rows(&costs, "Cost summary");
    for row in ["You paid $250.00", "Paid by others $750.00"] {
        assert!(rows.contains(&row.to_owned()), "missing {row}: {rows:?}");
    }
}

// A coupon is one line of kind `discount` with a negative amount, and its
// kind prints as the label the other kinds use.
#[tokio::test]
async fn a_service_page_prints_a_discount_line_with_its_kind_and_negative_amount() {
    use glovebox_shared::inputs::service_record::NewServiceRecord;
    let input = NewServiceRecord {
        service_date: date("2026-11-03"),
        total_cost_cents: Some(47_500),
        line_items: Some(vec![
            priced_line("Oil change", WorkKind::Maintenance, 50_000),
            priced_line("Coupon", WorkKind::Discount, -2_500),
        ]),
        ..Default::default()
    };
    let (_, _, body) = service_page_of(db().await, input).await;
    assert_eq!(
        section_rows(&body, "Lines"),
        ["Oil change Maintenance $500.00", "Coupon Discount -$25.00"]
    );
}

#[tokio::test]
async fn a_part_received_on_an_unknown_day_reads_received_on_every_page_that_shows_it() {
    use glovebox_shared::{
        entities::part::Supplier,
        inputs::part::NewPart,
        services::part::{self, Arrival},
        test_support::add_job,
    };
    let db = db().await;
    let v = VehicleFixture::new().name("Golf GTI").insert_id(&db).await;
    let a = appointment::create(
        &db,
        v,
        NewAppointment {
            purpose: "Brakes".into(),
            planned_date: Some(date("2026-11-20")),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let job = add_job(&db, v, "Front brakes", Some(a)).await;
    let n = need::add(
        &db,
        v,
        job,
        NewNeed {
            name: "Pads".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id;
    let held = part::create(
        &db,
        v,
        NewPart {
            name: "Pads from the garage".into(),
            part_number: Some("P-77".into()),
            supplied_by: Some(Supplier::Owner),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    need::link_part(&db, v, n, held.id, Some(Arrival::UnknownDay))
        .await
        .unwrap();

    // The work sheet lists it among the parts the owner brings.
    let (status, sheet) = page(app(db.clone(), "test"), get(&sheet_path(v, a))).await;
    assert_eq!(status, StatusCode::OK, "{sheet}");
    assert!(sheet.contains("I'm supplying"), "{sheet}");
    assert!(sheet.contains("P-77"), "{sheet}");

    // The job page reads the need as received.
    let (_, job_page) = page(
        app(db.clone(), "test"),
        get(&format!("/vehicles/{v}/jobs/{job}")),
    )
    .await;
    assert!(job_page.contains(">Received<"), "{job_page}");
    assert!(!job_page.contains(">Ordered<"), "{job_page}");

    // The parts page prints the receipt with its day unknown.
    let (_, parts) = page(app(db, "test"), get(&format!("/vehicles/{v}/parts"))).await;
    assert!(parts.contains("Received"), "{parts}");
    assert!(parts.contains("day unknown"), "{parts}");
}

const PRIVATE_WORDS: [&str; 9] = [
    "NOTESMARK",
    "FAULTMARK",
    "OTHERNAMEMARK",
    "OTHERPHONEMARK",
    "OTHERINSMARK",
    "POLICYMARK",
    "ADJUSTERMARK",
    "CLAIM-8675309",
    "OBDMARK",
];

#[tokio::test]
async fn the_disclosures_page_prints_its_three_sections_for_the_demo_car() {
    let app = demo_app().await;
    let (status, body) = page(app, get(&disclosures_print_path(1))).await;
    assert_eq!(status, StatusCode::OK);
    for detail in [
        "<title>Demo GTI: Disclosures - Glovebox</title>",
        "<h1>Disclosures</h1>",
        "This page lists what the owner&#39;s records hold about this car on 2026-11-13.",
        r#"<h2 id="disclosures-accidents">Accidents</h2>"#,
        "<p>No accident is on record.</p>",
        r#"<h2 id="disclosures-incidents">Open incidents</h2>"#,
        "Clunk over bumps, front left",
        "Date unknown",
        r#"<h2 id="disclosures-recalls">Open recalls</h2>"#,
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
    let at = |text: &str| body.find(text).unwrap_or_else(|| panic!("no {text}"));
    assert!(at("Accidents</h2>") < at("Open incidents</h2>"));
    assert!(at("Open incidents</h2>") < at("Open recalls</h2>"));
    for absent in ["<form", "<script", "Winter wheels are in the garage loft"] {
        assert!(!body.contains(absent), "{absent} is shown: {body}");
    }
}

#[tokio::test]
async fn the_disclosures_page_never_prints_an_incidents_private_fields() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let marked = |category, title: &str| NewIncident {
        category,
        title: title.into(),
        description: Some(format!("What happened to the {title}")),
        occurred_at: When::At(date("2026-03-04")),
        obd_codes: Some("OBDMARK".into()),
        notes: Some("NOTESMARK".into()),
        fault: Some("FAULTMARK".into()),
        other_party_name: Some("OTHERNAMEMARK".into()),
        other_party_phone: Some("OTHERPHONEMARK".into()),
        other_party_email: Some("OTHERNAMEMARK@example.com".into()),
        other_party_insurance: Some("OTHERINSMARK".into()),
        other_party_policy_number: Some("POLICYMARK".into()),
        insurance_claim_number: Some("CLAIM-8675309".into()),
        insurance_adjuster: Some("ADJUSTERMARK".into()),
        insurance_adjuster_phone: Some("ADJUSTERMARK".into()),
        ..Default::default()
    };
    let mut ids = Vec::new();
    for (category, title) in [
        (IncidentCategory::Accident, "Fender bender"),
        (IncidentCategory::Leak, "Oil seep"),
    ] {
        ids.push(
            incident::create(&db, v, marked(category, title))
                .await
                .unwrap()
                .incident
                .id,
        );
    }
    incident::update(
        &db,
        v,
        ids[0],
        glovebox_shared::inputs::incident::UpdateIncident {
            total_repair_cost_cents: Some(Some(123_457)),
            deductible_cents: Some(Some(98_765)),
            insurance_payout_cents: Some(Some(76_543)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (_, body) = page(app(db, "test"), get(&disclosures_print_path(v))).await;
    for printed in [
        "Fender bender",
        "What happened to the Fender bender",
        "Oil seep",
        "What happened to the Oil seep",
        "2026-03-04",
    ] {
        assert!(body.contains(printed), "missing {printed}: {body}");
    }
    for word in PRIVATE_WORDS {
        assert!(!body.contains(word), "{word} is shown: {body}");
    }
    for amount in [
        "1234.57", "1,234.57", "987.65", "765.43", "123457", "98765", "76543",
    ] {
        assert!(!body.contains(amount), "{amount} is shown: {body}");
    }
}

#[tokio::test]
async fn a_car_with_nothing_to_disclose_prints_the_three_sentences() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let (status, body) = page(app(db, "test"), get(&disclosures_print_path(v))).await;
    assert_eq!(status, StatusCode::OK);
    for sentence in [
        "<p>No accident is on record.</p>",
        "<p>No open incident is on record.</p>",
        "<p>No open recall is on record.</p>",
        r#"<p class="ws-car">Golf</p>"#,
    ] {
        assert!(body.contains(sentence), "missing {sentence}: {body}");
    }
    assert!(!body.contains(">VIN<"), "{body}");
}

#[tokio::test]
async fn a_resolved_accident_names_its_repair_and_a_recall_its_campaign() {
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let shop = glovebox_shared::test_support::add_shop(&db, "Body Works").await;
    let service = glovebox_shared::services::service_record::create(
        &db,
        v,
        glovebox_shared::inputs::service_record::NewServiceRecord {
            service_date: date("2026-04-01"),
            shop: Some(glovebox_shared::inputs::shop::ShopChoice::Id(shop)),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .record
    .id;
    incident::create(
        &db,
        v,
        NewIncident {
            category: IncidentCategory::Accident,
            title: "Rear-ended".into(),
            occurred_at: When::At(date("2026-03")),
            resolved_by_service_ids: Some(vec![service]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    glovebox_shared::test_support::seed_recall_under(&db, v, "24V123", "Fuel pump", Some("Golf"))
        .await;
    let (_, body) = page(app(db, "test"), get(&disclosures_print_path(v))).await;
    for detail in [
        "<span>2026-03</span><span>Rear-ended</span>",
        r#"<span class="ws-note">Resolved by a service on 2026-04-01 at Body Works.</span>"#,
        "<span>Fuel pump</span>",
        r#"<span class="l">Campaign 24V123</span>"#,
        "Listed for the Golf line, so it may not apply to this car.",
    ] {
        assert!(body.contains(detail), "missing {detail}: {body}");
    }
    assert!(!body.contains("href=\"/shops/"), "{body}");
}

#[tokio::test]
async fn the_history_tab_links_the_disclosures_and_a_sold_cars_page_answers() {
    let db = db().await;
    let v = VehicleFixture::new().name("Old Jetta").insert_id(&db).await;
    glovebox_shared::services::vehicle::archive(
        &db,
        v,
        glovebox_shared::inputs::vehicle::VehicleSale::default(),
    )
    .await
    .unwrap();
    let app = app(db, "test");
    let (_, tab) = page(app.clone(), get(&car_history_path(v))).await;
    assert!(
        tab.contains(&format!(
            r#"<p><a href="/vehicles/{v}/disclosures/print">Printable disclosures</a></p>"#
        )),
        "{tab}"
    );
    let (status, body) = page(app, get(&disclosures_print_path(v))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("<title>Old Jetta: Disclosures - Glovebox</title>"),
        "{body}"
    );
}

#[tokio::test]
async fn a_shop_page_links_the_shop_before_it_and_the_shops_after_it() {
    use glovebox_shared::{inputs::shop::UpdateShop, services::shop, test_support::add_shop};
    let db = db().await;
    let old = add_shop(&db, "Clovis Volkswagen").await;
    let new = add_shop(&db, "Volkswagen of Clovis").await;
    let alone = add_shop(&db, "Corner Garage").await;
    shop::update(
        &db,
        new,
        UpdateShop {
            predecessor_shop_id: Some(Some(old)),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let (_, newer) = page(app(db.clone(), "test"), get(&format!("/shops/{new}"))).await;
    assert!(
        newer.contains(&format!(
            r#"<span class="l">Before it</span><a href="/shops/{old}">Clovis Volkswagen</a>"#
        )),
        "{newer}"
    );
    assert!(!newer.contains("After it"), "{newer}");

    let (_, older) = page(app(db.clone(), "test"), get(&format!("/shops/{old}"))).await;
    assert!(
        older.contains(&format!(
            r#"<span class="l">After it</span><a href="/shops/{new}">Volkswagen of Clovis</a>"#
        )),
        "{older}"
    );
    assert!(!older.contains("Before it"), "{older}");

    let (_, bare) = page(app(db, "test"), get(&format!("/shops/{alone}"))).await;
    assert!(
        !bare.contains("Before it") && !bare.contains("After it"),
        "{bare}"
    );
}

#[tokio::test]
async fn a_fitted_part_prints_how_its_install_is_known_only_when_someone_said() {
    use glovebox_shared::{
        inputs::part::{HowKnown, Install, NewFitting, NewPart},
        services::part,
    };
    let db = db().await;
    let v = VehicleFixture::new().name("Golf").insert_id(&db).await;
    let service = glovebox_shared::test_support::seed_service(&db, v).await;
    let fitted = |name: &str, how_known| NewPart {
        name: name.into(),
        fitting: NewFitting::Installed(Install {
            service_id: Some(service),
            how_known,
            ..Install::default()
        }),
        ..Default::default()
    };
    for (name, how_known) in [
        ("Plain", HowKnown::NotRecorded),
        ("Listed", HowKnown::InvoiceListsPart),
        ("Customer", HowKnown::InvoiceMentionsCustomerParts),
        ("Looked", HowKnown::OwnerVerified(Some(date("2026-11-10")))),
        ("Looked no day", HowKnown::OwnerVerified(None)),
    ] {
        part::create(&db, v, fitted(name, how_known)).await.unwrap();
    }

    let (_, body) = page(app(db, "test"), get(&format!("/vehicles/{v}/parts"))).await;

    let rows = section_rows(&body, "Installed");
    let row = |name: &str| {
        rows.iter()
            .find(|r| r.starts_with(&format!("{name} Installed")))
            .unwrap_or_else(|| panic!("{name}: {rows:?}"))
            .clone()
    };
    assert_eq!(row("Plain"), "Plain Installed 2024-01-01");
    assert!(
        row("Listed").ends_with("The invoice lists this part."),
        "{rows:?}"
    );
    assert!(
        row("Customer")
            .ends_with("The invoice says the shop fitted the customer&#39;s parts and names none."),
        "{rows:?}"
    );
    assert!(
        row("Looked").ends_with("The owner checked it on the car on 2026-11-10."),
        "{rows:?}"
    );
    assert!(
        row("Looked no day").ends_with("The owner checked it on the car."),
        "{rows:?}"
    );
    assert_eq!(body.matches("The invoice lists this part.").count(), 1);
}
