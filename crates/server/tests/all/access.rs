//! Who gets in, and what a file that comes from outside can do.

use futures_util::StreamExt;
use serde_json::Value;
use spool_core::api::{EVENTS, Facts, Upload};
use spool_core::history::{Event, What};
use spool_core::settings::Settings;
use spool_core::view::{Do, Origin, Part, Press, Refused, Screen, Sliced};
use spool_core::wire;

use crate::house::{ADDRESS, EVENING, HOST, House, OWNER, Plan, sample};
use crate::phone::Phone;

const PAGES: [&str; 12] = [
    "/",
    "/files",
    "/log",
    "/app/files",
    "/app/files/0123456789abcdef-1/plate.png",
    "/app/timelapses",
    "/app/log",
    "/app/guard",
    "/app/settings",
    "/app/first-start",
    "/app/key",
    "/app/still",
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_but_the_owner_gets_in() {
    let house = House::with(Plan {
        files: vec!["cable-clip"],
        ..Plan::default()
    })
    .await;
    let owner = house.phone();
    let nobody = Phone::new(house.at(), None);
    let other = Phone::new(house.at(), Some("eve@example.com"));
    for path in PAGES {
        for stranger in [&nobody, &other] {
            let answer = stranger.get(path).await;
            assert_eq!(answer.status, 403, "{path}");
            assert_eq!(answer.text(), "This app belongs to somebody else");
        }
    }
    for path in ["/app/live", "/app/camera"] {
        for stranger in [&nobody, &other] {
            assert!(stranger.talk(path).await.is_err(), "{path}");
        }
        assert!(
            owner.talk_as_it_is(path).await.is_err(),
            "no page has asked for {path}"
        );
        let elsewhere = owner.with("Origin", "https://evil.example");
        assert!(elsewhere.talk_as_it_is(path).await.is_err(), "{path}");
    }
    // Only that it works is no secret.
    assert_eq!(nobody.get("/health").await.status, 200);

    // The owner, but another page has sent it.
    let home = Press {
        job: 0,
        what: Do::Home,
    };
    let press = &wire::write(&home).expect("a press");
    let answer = owner.ask("POST", "/app/do", press).await;
    assert_eq!(
        (answer.status, answer.text().as_str()),
        (403, "This did not come from the app")
    );
    let elsewhere = owner.with("Origin", "https://evil.example");
    assert_eq!(elsewhere.change("POST", "/app/do", press).await.status, 403);
    assert_eq!(other.change("POST", "/app/do", press).await.status, 403);
    let file = owner.files().await.remove(0);
    let path = format!("/app/files/{}", file.id.0);
    assert_eq!(owner.ask("DELETE", &path, b"").await.status, 403);
    assert_eq!(owner.ask("PUT", "/app/settings", b"{}").await.status, 403);

    // Even the owner cannot move the head before the printer has answered.
    let mut live = owner.open().await;
    live.until("the idle printer", |view| view.screen == Screen::Nothing)
        .await;
    let answer = owner
        .with("Origin", ADDRESS)
        .change("POST", "/app/do", press)
        .await;
    assert_eq!(answer.status, 202);
    let page = owner.get("/files").await;
    assert_eq!(
        (page.status, page.text().as_str()),
        (200, "<title>Printer</title>")
    );
    let policy = page.header("content-security-policy").expect("a policy");
    assert!(policy.contains("default-src 'self'") && policy.contains("frame-ancestors 'none'"));
    assert_eq!(page.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(owner.get("/../state/printer.json").await.status, 404);
    house
        .until("the press", |house| !house.told().is_empty())
        .await;
    assert_eq!(house.commands().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_slicers_key_adds_files_and_opens_nothing_else() {
    let house = House::with(Plan {
        files: vec!["cable-clip"],
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut page = phone.open().await;
    page.until("nothing", |view| {
        view.screen == Screen::Nothing && view.heard.is_some()
    })
    .await;
    let Upload { address, key } = phone.get("/app/key").await.read();
    assert_eq!(address, ADDRESS);

    let version = phone.with("X-Api-Key", &key).get("/api/version").await;
    let version: Value = serde_json::from_slice(&version.body).expect("JSON");
    assert!(version["api"].is_string());
    let text = version["text"].as_str().expect("a text");
    assert!(text.starts_with("OctoPrint"), "{text}");

    let knob = sample("knurled-knob");
    let status = phone.slice(&key, knob.name, &knob.content).await.status;
    assert_eq!(status, 201);
    let view = page
        .until("the new file", |view| {
            view.newest
                .as_ref()
                .is_some_and(|file| file.name == "knurled-knob")
        })
        .await;
    let file = view.newest.expect("a file");
    assert!(file.fresh && file.from == Origin::Laptop);
    assert_eq!(view.screen, Screen::Nothing, "print=true starts nothing");
    let names: Vec<String> = phone
        .files()
        .await
        .into_iter()
        .map(|file| file.name)
        .collect();
    assert_eq!(names, ["knurled-knob", "cable-clip"]);

    // What is wrong with a file stands in the slicer's own window.
    let answer = phone.slice(&key, "plain.3mf", b"PK").await;
    assert_eq!(answer.status, 422);
    assert!(answer.text().contains("plain.3mf"), "{}", answer.text());

    let with_key = phone.with("X-Api-Key", &key);
    for (method, path) in [
        ("POST", "/app/do"),
        ("POST", "/app/files?name=x.3mf"),
        ("PUT", "/app/settings"),
        ("POST", "/app/key"),
        ("DELETE", "/app/timelapses/x.mp4"),
    ] {
        assert_eq!(with_key.ask(method, path, b"").await.status, 403, "{path}");
    }
    let nobody = Phone::new(house.at(), None).with("X-Api-Key", &key);
    assert_eq!(nobody.get("/api/version").await.status, 403);
    for wrong in ["", "wrong"] {
        let answer = phone.with("X-Api-Key", wrong).get("/api/version").await;
        assert_eq!(answer.status, 403);
        assert!(answer.text().starts_with("The key is wrong"));
    }
    let new: Upload = phone.change("POST", "/app/key", b"").await.read();
    assert_ne!(new.key, key);
    let status = phone.slice(&key, knob.name, &knob.content).await.status;
    assert_eq!(status, 403, "the old key is worthless");
    assert_eq!(house.commands(), [] as [&str; 0]);
    assert_eq!(house.printer.stick(), []);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_is_only_a_text() {
    const NAME: &str = "<img src=x onerror=alert(1)>";
    let house = House::new().await;
    let phone = house.phone();
    let clip = sample("cable-clip");
    let answer = phone
        .send_file(&format!("{NAME}.gcode.3mf"), &clip.content)
        .await;
    assert_eq!(answer.status, 201);
    let added: Vec<Sliced> = answer.read();
    assert_eq!(added[0].name, NAME);
    assert_eq!(added[0].from, Origin::Phone);
    assert_eq!(added[0].on_stick, "img-src-x-onerror-alert-1.gcode.3mf");

    // The first request after the upload must already see its entry.
    let events: Vec<Event> = phone.get("/app/log").await.read();
    let arrived = What::Arrived {
        name: NAME.into(),
        from: Origin::Phone,
    };
    assert_eq!(events.first().map(|event| &event.what), Some(&arrived));
    let answer = phone.get("/app/files").await;
    assert_eq!(answer.header("cache-control"), Some("no-store"));
    assert_eq!(answer.read::<Vec<Sliced>>(), added);

    let path = format!("/app/files/{}", added[0].id.0);
    let picture = phone.get(&format!("{path}/plate.png")).await;
    assert_eq!(picture.header("content-type"), Some("image/png"));
    assert!(
        picture
            .header("cache-control")
            .is_some_and(|keep| keep.contains("immutable"))
    );
    assert!(picture.body.starts_with(b"\x89PNG"));
    let above = phone.get(&format!("{path}/above.png")).await;
    assert!(above.body.starts_with(b"\x89PNG") && above.body != picture.body);
    let answer = phone.get(&format!("{path}/parts")).await;
    let parts: Vec<Part> = answer.read();
    assert_eq!(parts.len(), 6);
    // It may be kept for ever only under an address that says in which form it is.
    assert_eq!(answer.header("cache-control"), Some("no-store"));
    let form = format!("{path}/parts?form={}", wire::VERSION);
    let answer = phone.get(&form).await;
    assert_eq!(answer.read::<Vec<Part>>(), parts);
    assert_eq!(
        answer.header("cache-control"),
        picture.header("cache-control")
    );

    // The same content once more is the same file, under its new name.
    let again: Vec<Sliced> = phone
        .send_file("clips.gcode.3mf", &clip.content)
        .await
        .read();
    assert_eq!(again[0].id, added[0].id);
    let names: Vec<String> = phone
        .files()
        .await
        .into_iter()
        .map(|file| file.name)
        .collect();
    assert_eq!(names, ["clips"]);
    assert_eq!(phone.change("DELETE", &path, b"").await.status, 200);
    let events: Vec<Event> = phone.get("/app/log").await.read();
    assert_eq!(
        events.first().map(|event| &event.what),
        Some(&What::Deleted {
            name: "clips".into()
        })
    );
}

/// The answer has to arrive, although the service has not read everything by then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_that_is_not_taken_leaves_nothing_behind() {
    let house = House::new().await;
    let phone = house.phone();
    let knob = &sample("knurled-knob").content;
    let model = vec![b' '; 6_000_000];
    for (name, content, why) in [
        ("model.stl", &model[..], Refused::NotSliced),
        (
            "half.gcode.3mf",
            &knob[..knob.len() / 2],
            Refused::Unreadable,
        ),
    ] {
        let answer = phone.send_file(name, content).await;
        assert_eq!(answer.status, 422, "{name}");
        assert_eq!(answer.read::<Refused>(), why, "{name}");
    }
    let promises = |size: u64| {
        format!(
            "POST /app/files?name=x.gcode.3mf HTTP/1.1\r\nHost: {HOST}\r\nX-Printer: 1\r\n\
             Tailscale-User-Login: {OWNER}\r\nConnection: close\r\nContent-Length: {size}\r\n\r\n"
        )
    };
    // More than 1 GB is known to be too much before any of it has arrived.
    let answer = phone.say(promises(1_200_000_000).as_bytes(), knob).await;
    assert_eq!(answer.status, 422);
    assert_eq!(answer.read::<Refused>(), Refused::TooBig);

    // Somebody goes away in the middle of it.
    let mut stream = tokio::net::TcpStream::connect(house.at())
        .await
        .expect("a connection");
    tokio::io::AsyncWriteExt::write_all(&mut stream, promises(2_000_000).as_bytes())
        .await
        .expect("sent");
    tokio::io::AsyncWriteExt::write_all(&mut stream, &knob[..500_000])
        .await
        .expect("sent");
    drop(stream);
    house
        .until("a clean folder", |house| {
            let files = std::fs::read_dir(house.state().join("files")).expect("the files");
            files.count() == 0
        })
        .await;
    assert_eq!(phone.files().await, []);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_and_the_log_outlive_a_restart() {
    let mut house = House::with(Plan {
        factor: Some(1),
        more: |store| {
            for number in 0..EVENTS as i64 + 50 {
                let event = Event {
                    at: EVENING.plus_minutes(number - 1000),
                    by: spool_core::history::Who::You,
                    what: What::Deleted {
                        name: number.to_string(),
                    },
                };
                store.add_event(&event).expect("written");
            }
        },
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut page = phone.open().await;
    let before = page.until("a page", |view| view.heard.is_some()).await;
    let expected = Settings {
        finished: false,
        picture: false,
        heat_minutes: 40,
        ..Settings::default()
    };
    let new = Settings {
        heat_minutes: 44,
        ..expected
    };
    let answer = phone.tell("PUT", "/app/settings", &new).await;
    assert_eq!(answer.read::<Settings>(), expected);
    page.until("the change", |view| {
        view.revisions.settings > before.revisions.settings
    })
    .await;

    let first: Vec<Event> = phone.get("/app/log").await.read();
    assert_eq!(first.len(), EVENTS);
    let last = first.last().expect("an event").at;
    let rest: Vec<Event> = phone
        .get(&format!("/app/log?before={}", last.0))
        .await
        .read();
    assert_eq!(rest.len(), 50);
    assert!(rest.iter().all(|event| event.at < last));

    house.restart().await;
    let phone = house.phone();
    let facts: Facts = phone.get("/app/settings").await.read();
    assert_eq!(facts.settings, expected);
    assert_eq!(
        phone.get("/app/log").await.read::<Vec<Event>>().len(),
        EVENTS
    );
    let mut page = phone.open().await;
    page.until("the printer", |view| view.heard.is_some()).await;
    let facts: Facts = phone.get("/app/settings").await.read();
    assert_eq!(facts.printer.as_deref(), Some("X2D"));
    assert_eq!(facts.ams.as_deref(), Some("AMS 2 Pro"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_page_answers_at_once_and_says_that_it_lives() {
    let house = House::new().await;
    let phone = house.phone();
    let mut page = phone.open().await;
    page.until("the printer", |view| view.heard.is_some()).await;
    page.stay(std::time::Duration::from_millis(600)).await;
    let asked = std::time::Instant::now();
    page.say(".").await;
    while !page.next().await.is_empty() {}
    assert!(asked.elapsed() < std::time::Duration::from_millis(300));

    // Two pages show the same.
    let mut other = phone.open().await;
    let there = other
        .until("the printer", |view| view.heard.is_some())
        .await;
    assert_eq!(there.ams, page.last().ams);
    let light = Do::Light { on: false };
    let pressed = std::time::Instant::now();
    phone.press(0, light).await.expect("it is allowed");
    page.until("a dark chamber", |view| {
        view.light == Some(false) && view.doing.is_empty()
    })
    .await;
    other
        .until("a dark chamber", |view| view.light == Some(false))
        .await;
    assert!(pressed.elapsed() < std::time::Duration::from_secs(2));

    // A phone that leaves is forgotten, and one that talks nonsense does no harm.
    let mut socket = phone.talk("/app/live").await.expect("open");
    let first = socket.next().await.expect("a message").expect("whole");
    assert_eq!(first.into_text().expect("text"), wire::VERSION);
    drop(socket);
    let light = Press {
        job: 0,
        what: Do::Light { on: true },
    };
    let press = wire::write(&light).expect("a press");
    let longer = [&press[..], &[0]].concat();
    for wrong in [&b""[..], &press[..press.len() - 1], &longer, &[0xFF; 100]] {
        assert_eq!(phone.change("POST", "/app/do", wrong).await.status, 400);
    }
    let large = vec![b' '; 70_000];
    assert_eq!(phone.change("POST", "/app/do", &large).await.status, 413);
    // A page from before an update learns that it is too old, and nothing is misread.
    let old = phone
        .with("X-Printer", "1")
        .with("Content-Type", "application/x-printer; version=0");
    assert_eq!(old.ask("POST", "/app/do", &press).await.status, 415);
}
