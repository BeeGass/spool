//! What reaches the phone when nobody has the app open: each thing once, with its picture if there is one.

use std::sync::atomic::Ordering;
use std::time::Duration;

use pretend::Scene;
use serde_json::{Value, json};
use spool_core::api::Stopped;
use spool_core::guard::{Counts, Kind, Off, Reading, Try};
use spool_core::history::{What, Who};
use spool_core::locks::Why;
use spool_core::view::{Do, Failure, Screen};

use crate::house::{ADDRESS, House, Plan};
use crate::messages::Messages;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_pause_is_one_message() {
    let mut messages = Messages::start().await;
    let house = House::with(Plan {
        scene: Scene::Printing,
        ntfy: Some(messages.topic.clone()),
        ..Plan::default()
    })
    .await;
    let mut page = house.phone().open().await;
    page.until("printing", |view| view.screen == Screen::Printing)
        .await;
    house.printer.go_to(Scene::Look);
    let view = page
        .until("the message", |view| {
            matches!(view.screen, Screen::NeedsLook { .. })
        })
        .await;
    assert!(
        matches!(&view.screen, Screen::NeedsLook { message, .. } if message.code == "0300 8003")
    );

    let sent = messages.next().await;
    assert_eq!(sent.line, "POST /printer HTTP/1.1");
    assert_eq!(sent.header("title"), "Paused: loose strands");
    assert_eq!(sent.header("priority"), "4");
    assert_eq!(sent.header("click"), format!("{ADDRESS}/"));
    assert_eq!(
        sent.header("message"),
        "globe-trophy, layer 437 of 500. Look at the picture, then choose."
    );
    assert!(sent.raw("filename").is_some() && sent.body.starts_with(b"\xFF\xD8"));
    assert!(sent.body.len() <= 200_000, "{}", sent.body.len());
    assert_eq!(sent.raw("actions"), None, "it is paused already");

    // It goes on, and pauses again a moment later.
    house.printer.go_to(Scene::Printing);
    page.until("printing", |view| view.screen == Screen::Printing)
        .await;
    house.printer.go_to(Scene::Look);
    page.until("the message again", |view| {
        matches!(view.screen, Screen::NeedsLook { .. })
    })
    .await;
    messages.is_quiet_for(Duration::from_millis(700)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warning_brings_a_key_that_pauses_this_print() {
    let mut messages = Messages::start().await;
    // This server takes no pictures.
    messages.with_picture.store(400, Ordering::Relaxed);
    let house = House::with(Plan {
        scene: Scene::Printing,
        factor: Some(10),
        ntfy: Some(messages.topic.clone()),
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut page = phone.open().await;
    let view = page
        .until("printing", |view| view.screen == Screen::Printing)
        .await;
    let number = view.job.expect("a print").number;
    let strands = json!([{"attr": 0x0C00_0300, "code": 0x0003_0008}]);
    house
        .printer
        .say(json!({"print": {"command": "push_status", "hms": strands}}));

    let sent = messages.next().await;
    assert_eq!(sent.header("title"), "Have a look: loose strands");
    assert_eq!(sent.header("priority"), "3");
    assert_eq!(sent.raw("filename"), None);
    let text = String::from_utf8(sent.body.clone()).expect("text");
    assert!(
        text.starts_with("globe-trophy is still printing, layer 43"),
        "{text}"
    );

    // The app of the message server does what the key says.
    let actions: Value = serde_json::from_str(&sent.header("actions")).expect("JSON");
    let [key] = actions.as_array().expect("a list").as_slice() else {
        panic!("{actions}");
    };
    assert_eq!(
        (&key["action"], &key["label"]),
        (&json!("http"), &json!("Pause"))
    );
    let url = key["url"].as_str().expect("an address");
    let path = url.strip_prefix(ADDRESS).expect("an address of the app");
    assert_eq!(
        (&key["headers"], &key["body"]),
        (&json!({"x-printer": "1"}), &Value::Null)
    );
    let method = key["method"].as_str().expect("a method");
    let press = phone.with("X-Printer", "1");
    let answer = press.ask(method, path, b"").await;
    assert_eq!(answer.status, 202);
    let view = page
        .until("a pause", |view| {
            matches!(view.screen, Screen::Paused { .. })
        })
        .await;
    assert_eq!(view.job.map(|job| job.number), Some(number));
    assert_eq!(house.commands(), ["pause"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_test_alert_says_whether_it_works() {
    let mut messages = Messages::start().await;
    messages.with_picture.store(500, Ordering::Relaxed);
    messages.without.store(500, Ordering::Relaxed);
    let house = House::with(Plan {
        factor: Some(20),
        ntfy: Some(messages.topic.clone()),
        ..Plan::default()
    })
    .await;
    // The camera has nothing to do with it.
    house.printer.habits(|habits| habits.liveview = false);
    let phone = house.phone();
    let mut page = phone.open().await;
    phone
        .press(0, Do::TestAlert)
        .await
        .expect("it is always possible");
    let view = page
        .until("a failure", |view| view.failed().is_some())
        .await;
    assert_eq!(
        view.failed(),
        Some((&Do::TestAlert, &Failure::AlertNotSent))
    );

    messages.with_picture.store(200, Ordering::Relaxed);
    messages.without.store(200, Ordering::Relaxed);
    phone
        .press(0, Do::TestAlert)
        .await
        .expect("it is always possible");
    let sent = messages.next().await;
    assert_eq!(sent.header("title"), "This is a test");
    assert_eq!(sent.header("click"), format!("{ADDRESS}/log/settings"));
    page.until("no failure", |view| view.doing.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_alarm_of_the_guard_comes_before_everything_else() {
    let mut messages = Messages::start().await;
    let house = House::with(Plan {
        scene: Scene::Paused,
        factor: Some(20),
        ntfy: Some(messages.topic.clone()),
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut page = phone.open().await;
    page.until("a pause", |view| {
        matches!(view.screen, Screen::Paused { .. })
    })
    .await;
    let calm = Reading {
        at: house.clock.now().wall,
        rules: true,
        wifi: true,
        joined: true,
        counters: Counts {
            nearby: 198,
            time: 14,
            ..Counts::default()
        },
        ..Reading::default()
    };
    house.guard_says(&calm);
    let view = page
        .until("the guard", |view| view.guard.wifi == Some(true))
        .await;
    assert_eq!((view.guard.joined, view.guard.got_past), (Some(true), 0));
    let stopped: Stopped = phone.get("/app/guard").await.read();
    assert_eq!((stopped.got_past, stopped.at), (0, Some(calm.at)));
    let total: u64 = stopped.hours.iter().map(|hour| hour.counts.total()).sum();
    assert_eq!(total, 212);

    // The first wall is gone.
    let at = house.clock.now().wall;
    let off = Off {
        at,
        packets: 3,
        home: 2,
        internet: 1,
    };
    let alarm = Reading {
        at,
        wifi: false,
        joined: false,
        got_past: 3,
        off: Some(off),
        tries: vec![Try {
            at,
            to: "192.0.2.1".into(),
            port: 22,
            kind: Kind::Home,
        }],
        ..calm.clone()
    };
    house.guard_says(&alarm);
    let view = page
        .until("the alarm", |view| {
            matches!(view.screen, Screen::Guard { .. })
        })
        .await;
    assert_eq!(
        (view.screen, view.guard.off),
        (Screen::Guard { since: at }, Some(off))
    );
    let sent = messages.next().await;
    assert_eq!(sent.header("title"), "The guard needs a look");
    assert_eq!(sent.header("priority"), "5");
    assert_eq!(sent.header("click"), format!("{ADDRESS}/log"));
    assert_eq!(sent.raw("filename"), None);
    assert_eq!(
        String::from_utf8_lossy(&sent.body),
        "3 packets got past the first wall. The printer’s Wi-Fi is off."
    );
    let stopped: Stopped = phone.get("/app/guard").await.read();
    assert_eq!((stopped.got_past, stopped.tries), (3, alarm.tries));

    // Nothing but the Wi-Fi can be pressed now.
    let number = view.job.expect("a print").number;
    let lock = phone.press(number, Do::Resume).await;
    assert_eq!(lock.expect_err("it cannot hear it").why, Why::NoAnswer);
    phone.press(number, Do::WifiOn).await.expect("the only key");
    house
        .until("the question", |house| house.has_asked_for("on"))
        .await;
    house.guard_says(&Reading {
        at: house.clock.now().wall,
        ..calm
    });
    let view = page
        .until("the pause again", |view| {
            matches!(view.screen, Screen::Paused { .. })
        })
        .await;
    assert_eq!((view.doing, view.guard.off), (Vec::new(), None));
    house
        .until("two lines in the log", |house| {
            let events = house.events();
            let has = |by, what| {
                events
                    .iter()
                    .any(|event| (event.by, &event.what) == (by, &what))
            };
            has(Who::Guard, What::WifiOff { packets: 3 }) && has(Who::You, What::WifiOn)
        })
        .await;

    // A guard that says nothing any more is not shown as one that sees nothing.
    page.until("no word from the guard", |view| view.guard.wifi.is_none())
        .await;
    messages.is_quiet_for(Duration::from_millis(100)).await;
}
