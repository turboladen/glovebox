mod common;

use std::collections::BTreeMap;

use axum::http::StatusCode;
use common::{app, db, demo_app, get, page, without_site_nav};

// Every page the demo data reaches by following links from the Garage page,
// keyed by its path.
async fn demo_pages() -> BTreeMap<String, String> {
    let app = demo_app().await;
    let mut pages = BTreeMap::new();
    let mut queue = vec!["/".to_owned()];
    while let Some(path) = queue.pop() {
        if pages.contains_key(&path) {
            continue;
        }
        let (status, body) = page(app.clone(), get(&path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        for target in links(&body) {
            let target = target.split(['?', '#']).next().unwrap_or_default();
            if target.starts_with('/') && !target.starts_with("/assets/") {
                queue.push(target.to_owned());
            }
        }
        pages.insert(path, body);
    }
    pages
}

// The address of each link in `html`, as its `href` writes it.
fn links(html: &str) -> impl Iterator<Item = &str> {
    html.split("href=\"")
        .skip(1)
        .map(|link| link.split('"').next().unwrap_or_default())
}

// A link that names a fragment leads to a page that holds an element with
// that id, so a count on a car's card opens at the list it counts. The crawl
// reads each page at its bare path, so the id is looked for on the target
// page as it reads with no query.
#[tokio::test]
async fn every_fragment_a_link_names_is_an_id_on_its_page() {
    let pages = demo_pages().await;
    let (mut checked, mut into_tabs) = (0, 0);
    for (path, body) in &pages {
        for target in links(body) {
            // Askama writes the `&` of a query as a character reference,
            // which holds a `#` of its own.
            let target = target.replace("&#38;", "&");
            let Some((address, fragment)) = target.split_once('#') else {
                continue;
            };
            let address = address.split('?').next().unwrap_or_default();
            let address = if address.is_empty() {
                path.as_str()
            } else {
                address
            };
            let Some(on) = pages.get(address) else {
                assert!(!address.starts_with('/'), "{path} links to {target}");
                continue;
            };
            assert!(
                on.contains(&format!(r#" id="{fragment}""#)),
                "{path} links to {target}, and {address} has no id {fragment}"
            );
            checked += 1;
            into_tabs += usize::from(path == "/");
        }
    }
    // The Garage page links each demo car's five counts, its milestone and
    // its forecast, and each of the six maintenance items the two cars have
    // due.
    assert_eq!(into_tabs, 20, "the Garage page's links into the tabs");
    assert!(checked > into_tabs, "only {checked} fragments were checked");
}

// The text of each opening tag named `tag` in `html`.
fn tags<'a>(html: &'a str, tag: &str) -> Vec<&'a str> {
    html.split(&format!("<{tag}"))
        .skip(1)
        .filter(|rest| rest.starts_with([' ', '>']))
        .map(|rest| rest.split('>').next().unwrap_or_default())
        .collect()
}

#[tokio::test]
async fn the_demo_reaches_every_kind_of_page() {
    let pages = demo_pages().await;
    let kinds: Vec<&str> = [
        "/",
        "/shops",
        "/shops/1",
        "/vehicles/1",
        "/vehicles/1/coming-up",
        "/vehicles/1/history",
        "/vehicles/1/history/print",
        "/vehicles/1/disclosures/print",
        "/vehicles/1/parts",
        "/vehicles/1/costs",
        "/vehicles/2",
        "/vehicles/2/coming-up",
        "/vehicles/2/history",
        "/vehicles/2/history/print",
        "/vehicles/2/disclosures/print",
        "/vehicles/2/parts",
        "/vehicles/2/costs",
    ]
    .into_iter()
    .filter(|path| !pages.contains_key(*path))
    .collect();
    glovebox_shared::test_support::assert_empty(&kinds);
    // The first vehicle's History page links to its open, its closed and its
    // cancelled appointment, and the second vehicle's pages to its open one.
    let appointments: Vec<&str> = pages
        .keys()
        .filter(|path| path.contains("/appointments/") && !path.ends_with("/print"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        appointments,
        [
            "/vehicles/1/appointments/1",
            "/vehicles/1/appointments/2",
            "/vehicles/1/appointments/3",
            "/vehicles/2/appointments/4",
        ]
    );
    for part in [
        "/appointments/",
        "/jobs/",
        "/services/",
        "/print",
        "/milestones/",
    ] {
        assert!(
            pages.keys().any(|path| path.contains(part)),
            "no page under {part}: {:?}",
            pages.keys()
        );
    }
}

// A cell that shows its label only on a narrow window carries the same label
// in a visually hidden span, so a screen reader hears it at every width. A
// cell with no value stays empty, and the narrow layout hides it.
#[tokio::test]
async fn every_cell_with_a_value_carries_a_spoken_label() {
    let pages = demo_pages().await;
    let mut cells = 0;
    for (path, body) in &pages {
        for cell in body.split("data-l=\"").skip(1) {
            let (label, rest) = cell.split_once('"').unwrap();
            let content = rest.split_once('>').unwrap().1;
            if content.starts_with("</span>") {
                continue;
            }
            let spoken = format!(r#"<span class="vh">{label} </span>"#);
            assert!(
                content.starts_with(&spoken),
                "{path}: the {label} cell has no spoken label: {}",
                &content[..content.len().min(120)]
            );
            cells += 1;
        }
    }
    assert!(cells > 100, "only {cells} cells were checked");
}

// The label a narrow window shows is generated content with empty
// alternative text, so the hidden span is the only one read.
#[tokio::test]
async fn the_visible_narrow_label_is_silent() {
    let (_, body) = page(app(db().await, "test"), get("/")).await;
    assert!(
        body.contains(
            r#".row > [data-l]::before { content: attr(data-l); content: attr(data-l) / "";"#
        ),
        "{body}"
    );
}

// A need's row is one disclosure. Its name is the need's name and stage, and
// the whole row is its description, so the values stay available.
#[tokio::test]
async fn a_need_row_is_named_by_its_name_and_stage() {
    let pages = demo_pages().await;
    let mut rows = 0;
    for (path, body) in pages.iter().filter(|(path, _)| path.contains("/jobs/")) {
        for summary in body.split("<summary class=\"row\"").skip(1) {
            let (attributes, content) = summary.split_once('>').unwrap();
            let content = content.split("</summary>").next().unwrap();
            let id = attributes
                .split("id=\"need-")
                .nth(1)
                .and_then(|rest| rest.split("-row\"").next())
                .unwrap_or_else(|| panic!("{path}: a summary with no id: {attributes}"));
            assert_eq!(
                attributes.trim(),
                format!(
                    r#"id="need-{id}-row" aria-labelledby="need-{id}-name need-{id}-stage" aria-describedby="need-{id}-row""#
                ),
                "{path}"
            );
            for part in [
                format!(r#"<span class="key" id="need-{id}-name">"#),
                format!(
                    r#"<span data-l="Stage" id="need-{id}-stage"><span class="vh">Stage </span><span class="pill"#
                ),
            ] {
                assert!(content.contains(&part), "{path}: missing {part}: {content}");
            }
            rows += 1;
        }
    }
    assert!(rows >= 8, "only {rows} need rows were checked");
}

#[tokio::test]
async fn a_need_rows_name_holds_its_name_and_its_stage() {
    let pages = demo_pages().await;
    let (_, body) = pages
        .iter()
        .find(|(path, body)| path.contains("/jobs/") && body.contains(">Rear rotors "))
        .expect("the page of the brakes job");
    let named = body
        .split("-name\">Rear rotors ")
        .nth(1)
        .expect("the rear rotors row");
    let row = named.split("</summary>").next().unwrap();
    assert!(
        row.starts_with(r#"<span class="qty">× 2</span></span>"#),
        "{row}"
    );
    assert!(
        row.contains(
            r#"<span class="vh">Stage </span><span class="pill pill--todo">To order</span>"#
        ),
        "{row}"
    );
}

// Every page has one top heading, and no heading after it skips a level. The
// work sheet's on-screen box of unsettled needs precedes the sheet, so its
// heading comes before the sheet's.
#[tokio::test]
async fn every_page_has_one_h1_and_no_skipped_heading_level() {
    let pages = demo_pages().await;
    for (path, body) in &pages {
        let levels: Vec<u32> = body
            .split("<h")
            .skip(1)
            .filter_map(|rest| rest.chars().next()?.to_digit(10))
            .collect();
        assert_eq!(
            levels.iter().filter(|level| **level == 1).count(),
            1,
            "{path}: {levels:?}"
        );
        if path.ends_with("/print") {
            continue;
        }
        assert_eq!(levels[0], 1, "{path}: {levels:?}");
        for pair in levels.windows(2) {
            assert!(pair[1] <= pair[0] + 1, "{path}: {levels:?}");
        }
    }
}

// A field's name comes from the label that wraps it, and a button with no
// text carries an `aria-label`.
#[tokio::test]
async fn every_form_control_has_a_label() {
    let pages = demo_pages().await;
    let mut fields = 0;
    for (path, body) in &pages {
        for control in ["input", "select", "textarea"] {
            let mut at = 0;
            while let Some(found) = body[at..].find(&format!("<{control} ")) {
                let start = at + found;
                at = start + 1;
                let tag = body[start..].split('>').next().unwrap();
                if tag.contains(r#"type="hidden""#) || tag.contains("aria-label=") {
                    continue;
                }
                let before = &body[..start];
                let opened = before.rfind("<label");
                let closed = before.rfind("</label>");
                assert!(
                    opened.is_some() && opened > closed,
                    "{path}: a field outside a label: {tag}"
                );
                fields += 1;
            }
        }
        for button in body.split("<button").skip(1) {
            let (tag, rest) = button.split_once('>').unwrap();
            let text = rest.split("</button>").next().unwrap();
            assert!(
                !text.trim().is_empty() || tag.contains("aria-label=\""),
                "{path}: a button with no name: {tag}"
            );
        }
    }
    assert!(fields > 20, "only {fields} fields were checked");
}

// The to-do tick is a 24 by 24 pixel target, an underlined control is as
// tall whether or not its drawer is open, and the focus ring uses the token
// that stands out on both themes.
#[tokio::test]
async fn the_tick_is_a_24_pixel_target_and_focus_has_its_own_token() {
    let pages = demo_pages().await;
    let body = &pages["/vehicles/1"];
    for rule in [
        ".tick { display: block; position: relative; width: 1.5rem; height: 1.5rem;",
        ".chrome nav a { display: inline-flex; align-items: center; min-height: 1.5rem; }",
        ".wordmark { display: inline-flex; align-items: center; min-height: 1.5rem;",
        ".card :is(h2, .row, .lone) a { display: inline-flex; align-items: center; min-width: \
         1.5rem; min-height: 1.5rem; }",
        ".tabs a { display: inline-flex; align-items: center; min-height: 2.25rem;",
        ".btn--quiet, .drawer--quiet > summary { min-height: 1.5rem;",
        ".drawer--quiet[open] > summary { min-height: 1.5rem; }",
        ":focus-visible { outline: 3px solid var(--focus); outline-offset: 2px; }",
        "--focus: var(--ink);",
        "--focus: var(--accent);",
    ] {
        assert!(body.contains(rule), "missing {rule}");
    }
    // The rule for any open drawer sets no minimum height, and the two have
    // the same weight, so the quiet drawer's rule has to come second.
    let at = |rule: &str| body.find(rule).unwrap_or_else(|| panic!("missing {rule}"));
    assert!(
        at(".drawer[open] > summary {") < at(".drawer--quiet[open] > summary {"),
        "the open quiet drawer's height is overridden"
    );
    for absent in ["outline: none", "outline: 0"] {
        assert!(!body.contains(absent), "{absent}");
    }
    let ticks: Vec<&str> = tags(body, "button")
        .into_iter()
        .filter(|tag| tag.contains(r#"class="tick""#))
        .collect();
    assert!(!ticks.is_empty(), "the Open work page shows no tick");
    for tick in ticks {
        assert!(tick.contains("aria-label=\"Tick: "), "{tick}");
    }
}

// The vehicle a path under `/vehicles/` belongs to.
fn vehicle_of(path: &str) -> Option<i32> {
    path.strip_prefix("/vehicles/")?
        .split('/')
        .next()?
        .parse()
        .ok()
}

// Every page under a vehicle carries that car's strip once, after the site
// header and before the page, and the strip marks at most one tab current.
// A page of no car carries no strip.
#[tokio::test]
async fn every_page_of_a_car_carries_one_strip_that_marks_at_most_one_tab() {
    const STRIP: &str = r#"<nav class="car""#;
    let pages = demo_pages().await;
    let mut checked = 0;
    for (path, body) in &pages {
        let strips = body.matches(STRIP).count();
        if vehicle_of(path).is_none() {
            assert_eq!(strips, 0, "{path}: {body}");
            continue;
        }
        assert_eq!(strips, 1, "{path}: {body}");
        let at = |text: &str| {
            body.find(text)
                .unwrap_or_else(|| panic!("{path}: no {text}: {body}"))
        };
        assert!(at("</header>") < at(STRIP), "{path}");
        assert!(at(STRIP) < at("<main>"), "{path}");
        let strip = &body[at(STRIP)..];
        let strip = strip.split_once("</nav>").expect("the strip's end").0;
        let current = strip.matches(r#"aria-current="page""#).count();
        assert!(current <= 1, "{path} marks {current} tabs: {strip}");
        checked += 1;
    }
    assert!(checked > 26, "only {checked} pages of a car were checked");
}

// The browser title of every page under a vehicle opens with that car's
// name, so the browser tabs of two cars read differently.
#[tokio::test]
async fn every_page_of_a_car_names_the_car_first_in_its_title() {
    let pages = demo_pages().await;
    let mut checked = 0;
    for (path, body) in &pages {
        let name = match vehicle_of(path) {
            Some(1) => "Demo GTI",
            Some(2) => "Demo Alltrack",
            Some(other) => panic!("{path}: the demo has no vehicle {other}"),
            None => continue,
        };
        let title = body
            .split_once("<title>")
            .and_then(|(_, rest)| rest.split_once("</title>"))
            .unwrap_or_else(|| panic!("{path} has no title: {body}"))
            .0;
        assert!(
            title.starts_with(&format!("{name}: ")) && title.ends_with(" - Glovebox"),
            "{path} is titled {title}"
        );
        checked += 1;
    }
    assert!(checked > 26, "only {checked} pages of a car were checked");
}

// Every link and every form on a page of one car leads to a page of that
// car or to a page of no car. The site header is the one place that links
// the other cars, so the check reads the page without it.
#[tokio::test]
async fn a_page_of_one_car_links_and_posts_to_no_other_car() {
    let pages = demo_pages().await;
    let (mut checked, mut links, mut forms) = ([0, 0], 0, 0);
    for (path, body) in &pages {
        let Some(car) = vehicle_of(path) else {
            continue;
        };
        let body = without_site_nav(body);
        for (attribute, count) in [("href=\"", &mut links), ("action=\"", &mut forms)] {
            for link in body.split(attribute).skip(1) {
                let target = link.split('"').next().unwrap_or_default();
                if let Some(other) = vehicle_of(target) {
                    assert_eq!(other, car, "{path} names {target} in {attribute}");
                    *count += 1;
                }
            }
        }
        checked[usize::from(car == 2)] += 1;
    }
    assert!(
        checked[0] > 20,
        "only {} pages of the first car",
        checked[0]
    );
    assert!(
        checked[1] >= 6,
        "only {} pages of the second car",
        checked[1]
    );
    assert!(links > 100, "only {links} links were checked");
    assert!(forms > 10, "only {forms} forms were checked");
}

// Every record of the demo's second car carries one word, and no record of
// the first car does, so a page of the first car that prints the word shows
// a record of the second. Nothing marks the first car's records, so the
// second car's pages are not checked for them.
#[tokio::test]
async fn no_page_of_the_first_demo_car_shows_a_record_of_the_second() {
    let word = glovebox_shared::seed::SECOND_CAR_WORD;
    let pages = demo_pages().await;
    let (mut checked, mut named) = (0, 0);
    for (path, body) in &pages {
        let names_it = without_site_nav(body).to_lowercase().contains(word);
        match vehicle_of(path) {
            Some(1) => {
                assert!(!names_it, "{path} shows a record of the second car: {body}");
                checked += 1;
            }
            Some(2) => named += usize::from(names_it),
            _ => {}
        }
    }
    assert!(checked > 20, "only {checked} pages of the first car");
    // The word is on the second car's pages, so its absence above is no
    // accident of spelling.
    assert!(
        named >= 4,
        "only {named} pages of the second car carry {word}"
    );
}
