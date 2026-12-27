//! The printer goes away and comes back, and so does the service. Nobody should notice more than that.

use std::time::Duration;

use pretend::Scene;
use spool_core::history::What;
use spool_core::settings::Settings;
use spool_core::time::{MINUTE, Timestamp};
use spool_core::view::{Do, Heater, Screen, View};

use crate::house::{House, Plan};
use crate::phone::Page;

/// Goes on until a print is under way that the service saw begin, and gives its number and its beginning.
async fn see_it_begin(house: &House, page: &mut Page) -> (u64, Timestamp) {
    page.until("nothing", |view| {
        view.screen == Screen::Nothing && view.heard.is_some()
    })
    .await;
    house.printer.go_to(Scene::Preparing);
    let view = page
        .until("a print", |view| {
            view.screen == Screen::Printing
                && view
                    .job
                    .as_ref()
                    .is_some_and(|job| job.name == "hinge-bracket")
        })
        .await;
    let job = view.job.expect("a print");
    (job.number, job.started.expect("somebody saw it begin"))
}

fn is_same_print(view: &View, number: u64, started: Timestamp) -> bool {
    let job = view.job.as_ref();
    job.is_some_and(|job| (job.number, job.started) == (number, Some(started)))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_printer_that_goes_away_in_the_middle_of_a_print_comes_back_to_it() {
    let house = House::with(Plan {
        factor: Some(20),
        speed: 200,
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut page = phone.open().await;
    let (number, started) = see_it_begin(&house, &mut page).await;

    house.printer.switch_off();
    let view = page
        .until("no answer", |view| {
            matches!(view.screen, Screen::NoAnswer { .. })
        })
        .await;
    assert!(
        is_same_print(&view, number, started),
        "the page still shows it"
    );
    let lock = phone.press(number, Do::Pause).await;
    assert_eq!(
        lock.expect_err("nobody hears it").why,
        spool_core::locks::Why::NoAnswer
    );

    house.printer.switch_on();
    let view = page
        .until("the print again", |view| view.screen == Screen::Printing)
        .await;
    assert!(is_same_print(&view, number, started));
    let told_twice = |event: &&spool_core::history::Event| {
        matches!(
            event.what,
            What::Started { .. } | What::Found { .. } | What::Lost { .. }
        )
    };
    assert_eq!(house.events().iter().filter(told_twice).count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_forgets_the_tick_and_nothing_about_the_print() {
    let mut house = House::with(Plan {
        factor: Some(60),
        speed: 200,
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut page = phone.open().await;
    page.until("nothing", |view| {
        view.screen == Screen::Nothing && view.heard.is_some()
    })
    .await;
    let tick = Do::BedIsClear { yes: true };
    phone.press(0, tick).await.expect("nothing prints");
    page.until("the tick", |view| view.bed_clear.is_some())
        .await;
    house.restart().await;
    let phone = house.phone();
    let mut page = phone.open().await;
    let view = page
        .until("nothing", |view| {
            view.screen == Screen::Nothing && view.heard.is_some()
        })
        .await;
    assert_eq!(view.bed_clear, None);
    assert!(page.views.iter().all(|view| view.bed_clear.is_none()));

    // It is paused when the service goes, and still paused when it is back.
    let (number, started) = see_it_begin(&house, &mut page).await;
    phone.press(number, Do::Pause).await.expect("it prints");
    let view = page
        .until("a pause", |view| {
            matches!(view.screen, Screen::Paused { .. })
        })
        .await;
    let paused = view.screen;
    house
        .until("the pause in the log", |house| {
            house
                .events()
                .iter()
                .any(|event| matches!(event.what, What::Paused { .. }))
        })
        .await;
    house.stop().await;
    // Two minutes of its own time pass meanwhile.
    tokio::time::sleep(Duration::from_secs(2)).await;
    house.start().await;
    let phone = house.phone();
    let mut page = phone.open().await;
    let view = page
        .until("the same pause", |view| {
            matches!(view.screen, Screen::Paused { .. })
        })
        .await;
    assert_eq!(view.screen, paused);
    assert!(is_same_print(&view, number, started));
    phone.press(number, Do::Resume).await.expect("it is paused");
    let view = page
        .until("the print again", |view| view.screen == Screen::Printing)
        .await;
    assert!(is_same_print(&view, number, started));
    let minutes = view.job.expect("a print").paused;
    assert!(minutes >= 2, "{minutes}");
    house
        .until("the end of the pause in the log", |house| {
            house
                .events()
                .iter()
                .any(|event| matches!(event.what, What::Resumed { .. }))
        })
        .await;

    house.restart().await;
    let mut page = house.phone().open().await;
    let view = page
        .until("the print again", |view| view.screen == Screen::Printing)
        .await;
    assert!(is_same_print(&view, number, started));
    assert_eq!(view.job.expect("a print").paused, minutes);
}

/// Switches a nozzle on and says how much later it was off again, in minutes of the service.
async fn minutes_of_heat(restarts: bool) -> f64 {
    let mut house = House::with(Plan {
        factor: Some(100),
        settings: Settings {
            heat_minutes: 10,
            ..Settings::default()
        },
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut page = phone.open().await;
    page.until("nothing", |view| {
        view.screen == Screen::Nothing && view.heard.is_some()
    })
    .await;
    let heat = Do::Heat {
        what: Heater::Left,
        to: Some(200),
    };
    phone.press(0, heat).await.expect("it can be heated");
    let is_on = |view: &View| view.heat.left.target == Some(200);
    page.until("heat", |view| is_on(view) && view.heat_ends.is_some())
        .await;
    if restarts {
        house.restart().await;
        page = house.phone().open().await;
        page.until("heat", |view| is_on(view) && view.heat_ends.is_some())
            .await;
    }
    let began = house.clock.now();
    page.until("the end of the heat", |view| {
        view.heat.left.target == Some(0) && view.heat_ends.is_none()
    })
    .await;
    let minutes = house.clock.now().up.since(began.up) as f64 / MINUTE as f64;
    house
        .until("the line in the log", |house| {
            let off = What::HeatOff { minutes: 10 };
            house.events().iter().any(|event| event.what == off)
        })
        .await;
    minutes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn heat_by_hand_goes_off_by_itself() {
    let minutes = minutes_of_heat(false).await;
    assert!((9.0..13.0).contains(&minutes), "{minutes}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn heat_goes_off_also_when_the_service_starts_again() {
    let minutes = minutes_of_heat(true).await;
    assert!((9.0..13.0).contains(&minutes), "{minutes}");
}
