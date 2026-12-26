//! Pressed keys: what reaches the printer, what does not, and when the page believes that it worked.

use std::time::{Duration, Instant};

use pretend::Scene;
use spool_core::history::{What, Who};
use spool_core::locks::Why;
use spool_core::view::{Axis, Do, Failure, Heater, Screen, Source, Speed};

use crate::house::{House, Plan};

fn is_paused(screen: &Screen) -> bool {
    matches!(screen, Screen::Paused { .. })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pause_shows_after_the_report_and_not_after_the_reply() {
    let house = House::with(Plan {
        scene: Scene::Printing,
        ..Plan::default()
    })
    .await;
    // The printer says that it has understood, and goes on printing.
    house.printer.habits(|habits| {
        habits.ignore.insert("pause".into());
    });
    let phone = house.phone();
    let mut page = phone.open().await;
    let view = page
        .until("printing", |view| view.screen == Screen::Printing)
        .await;
    let job = view.job.expect("a print").number;

    phone.press(job, Do::Pause).await.expect("it is sent");
    page.until("a key that waits", |view| {
        view.waits_for(|what| *what == Do::Pause).is_some()
    })
    .await;
    page.stay(Duration::from_secs(2)).await;
    assert_eq!(house.commands(), ["pause"]);
    assert!(page.views.iter().all(|view| !is_paused(&view.screen)));
    assert_eq!(page.last().doing.len(), 1);

    house.printer.go_to(Scene::Paused);
    let view = page.until("a pause", |view| is_paused(&view.screen)).await;
    assert_eq!(view.doing, []);
    let paused = |event: &spool_core::history::Event| {
        event.by == Who::You && matches!(event.what, What::Paused { code: None, .. })
    };
    house
        .until("the pause in the log", |house| {
            house.events().iter().any(paused)
        })
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pause_that_the_printer_ignores_fails_after_20_seconds() {
    let house = House::with(Plan {
        scene: Scene::Printing,
        speed: 10,
        factor: Some(10),
        ..Plan::default()
    })
    .await;
    house.printer.habits(|habits| {
        habits.ignore.insert("pause".into());
    });
    let phone = house.phone();
    let mut page = phone.open().await;
    let view = page
        .until("printing", |view| view.screen == Screen::Printing)
        .await;
    let job = view.job.expect("a print").number;
    house.printer.forget();

    let pressed = Instant::now();
    phone.press(job, Do::Pause).await.expect("it is sent");
    let view = page
        .until("a key that has failed", |view| view.failed().is_some())
        .await;
    assert_eq!(view.failed(), Some((&Do::Pause, &Failure::NoEffect)));
    assert!(pressed.elapsed() >= Duration::from_secs(2));
    assert!(page.views.iter().all(|view| !is_paused(&view.screen)));
    // Before it says so, it asks once more how things are.
    let asked = house.printer.received();
    let pause = asked
        .iter()
        .position(|said| said.pointer("/print/command").is_some());
    let everything = asked
        .iter()
        .rposition(|said| said.pointer("/pushing/command").is_some());
    assert!(pause < everything, "{asked:#?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_not_allowed_never_reaches_the_printer() {
    let house = House::with(Plan {
        scene: Scene::Printing,
        files: vec!["cable-clip"],
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut page = phone.open().await;
    let view = page
        .until("printing", |view| view.screen == Screen::Printing)
        .await;
    let job = view.job.expect("a print");

    let step = Do::Move {
        axis: Axis::X,
        mm: -10,
    };
    let lock = phone.press(job.number, step.clone()).await;
    let lock = lock.expect_err("nothing is moved by hand during a print");
    assert_eq!(lock.why, Why::Printing);
    assert_eq!(lock.until, job.done_at);
    // An alert of yesterday.
    let lock = phone.press(job.number - 1, Do::Pause).await;
    assert_eq!(lock.expect_err("another print").why, Why::OldPage);

    house.printer.go_to(Scene::Ready);
    let view = page
        .until("nothing", |view| view.screen == Screen::Nothing)
        .await;
    let file = view.newest.expect("a file").id;
    let start = Do::Start {
        file,
        spools: vec![Source::Slot(3)],
        level_bed: true,
        flow_test: false,
        timelapse: false,
    };
    let lock = phone.press(0, start).await.expect_err("nobody has looked");
    assert_eq!(lock.why, Why::BedNotClear);
    let hot = |what, to| Do::Heat { what, to: Some(to) };
    for (what, to, why) in [
        (Heater::Left, 301, Why::TooHot { most: 300 }),
        (Heater::Bed, 121, Why::TooHot { most: 120 }),
        (Heater::Chamber, 30, Why::TooCool { least: 40 }),
    ] {
        let lock = phone.press(0, hot(what, to)).await.expect_err("a limit");
        assert_eq!(lock.why, why);
    }
    let lock = phone.press(0, Do::Speed { to: Speed::Sport }).await;
    assert_eq!(lock.expect_err("no print").why, Why::NothingPrints);

    // What is allowed gets there, so the others would have been there by now.
    phone.press(0, step).await.expect("nothing prints");
    house
        .until("the step", |house| !house.told().is_empty())
        .await;
    let told = house.told();
    assert_eq!(told.len(), 1, "{told:#?}");
    assert_eq!(house.commands(), ["xyz_ctrl"]);
    assert_eq!(house.printer.stick(), [], "nothing was copied");
}
