//! Connect the printer: every fault is named on its own line, and nobody but the printer hears the code.

use spool_core::api::{Entrance, FirstStart, Wifi};
use spool_core::first::{Line, Login, lines};
use spool_core::history::What;
use spool_core::view::{Stick, View};
use spool_server::store::Printer;

use crate::house::{House, OWNER, Plan, right_printer};
use crate::phone::{Answer, Phone};

const DEVELOPER: usize = 1;
const LIVEVIEW: usize = 3;
const STICK: usize = 4;

fn line(view: &View, which: usize) -> Line {
    lines(view)[which]
}

async fn enter(phone: &Phone, code: &str, serial: &str) -> Answer {
    enter_at(phone, code, serial, "").await
}

async fn enter_at(phone: &Phone, code: &str, serial: &str, address: &str) -> Answer {
    let entrance = Entrance {
        code: code.into(),
        serial: serial.into(),
        address: address.into(),
    };
    phone.tell("POST", "/app/first-start", &entrance).await
}

/// From the box to the first green page, with every mistake that can be made on the way.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_line_names_what_is_wrong_with_it() {
    let house = House::with(Plan {
        known: None,
        owner: None,
        factor: Some(10),
        speed: 10,
        ..Plan::default()
    })
    .await;
    house.printer.habits(|habits| {
        habits.developer_mode = false;
        habits.liveview = false;
        habits.stick = Stick::None;
        habits.stores_files = false;
    });
    let phone = house.phone();
    let Printer { code, serial, .. } = right_printer();

    // Nothing can be changed before the page is open. Whoever opens it first is the owner.
    let answer = enter(&phone, &code, &serial).await;
    assert_eq!(answer.status, 403);
    let first: FirstStart = phone.get("/app/first-start").await.read();
    let expected = FirstStart {
        wifi: Some(Wifi {
            name: "printer-only".into(),
            password: Some("a long password".into()),
        }),
        ..FirstStart::default()
    };
    assert_eq!(first, expected);
    house
        .until("the owner", |house| {
            house
                .store
                .owner()
                .is_ok_and(|owner| owner.as_deref() == Some(OWNER))
        })
        .await;
    let mut page = phone.open().await;
    let view = page
        .until("the first line", |view| line(view, 0).done)
        .await;
    assert!(!view.reach.set_up);
    assert_eq!(house.printer.passwords(), 0, "nobody has typed one yet");

    // Two typing mistakes. A wrong serial number is seen before the code is sent.
    assert_eq!(enter(&phone, &code, "20P9AA000000002").await.status, 202);
    let view = page
        .until("the wrong number", |view| {
            view.reach.login == Some(Login::WrongSerial)
        })
        .await;
    assert_eq!(line(&view, DEVELOPER).says, "The serial number doesn’t fit");
    assert_eq!(house.printer.passwords(), 0);
    assert_eq!(enter(&phone, "87654321", &serial).await.status, 202);
    let view = page
        .until("the wrong code", |view| {
            view.reach.login == Some(Login::WrongCode)
        })
        .await;
    assert_eq!(line(&view, DEVELOPER).says, "The access code is wrong");
    assert_eq!(house.printer.passwords(), 1);
    for (code, serial) in [("", ""), ("12 34", &*serial), (&*code, "20P9/../1")] {
        assert_eq!(
            enter(&phone, code, serial).await.status,
            422,
            "{code} {serial}"
        );
    }
    assert_eq!(
        phone.change("POST", "/app/first-start", b"{").await.status,
        400
    );

    // Now both are right, but the switches on the printer's own screen are not.
    assert_eq!(
        enter(&phone, &format!(" {code} "), &serial.to_lowercase())
            .await
            .status,
        202
    );
    let view = page
        .until("the switches", |view| view.reach.developer.is_some())
        .await;
    assert_eq!(view.reach.login, Some(Login::Works));
    assert_eq!(
        line(&view, DEVELOPER).says,
        "Developer Mode is still off. Settings, LAN Only"
    );
    assert_eq!(
        line(&view, LIVEVIEW).says,
        "No picture yet. Settings, LAN Only"
    );
    assert_eq!(line(&view, STICK).says, "No stick found");
    let finish = phone.change("POST", "/app/first-start/finish", b"").await;
    assert_eq!(finish.status, 409);

    house.printer.habits(|habits| habits.developer_mode = true);
    page.until("the second line", |view| line(view, DEVELOPER).done)
        .await;
    house.printer.habits(|habits| habits.stick = Stick::Good);
    let says = "Switch on Store Sent Files on External Storage";
    page.until("the stick", |view| line(view, STICK).says == says)
        .await;
    house.printer.habits(|habits| habits.stores_files = true);
    page.until("the fifth line", |view| line(view, STICK).done)
        .await;
    assert_eq!(
        house.printer.stick(),
        [],
        "the test takes its file away again"
    );
    house.printer.habits(|habits| habits.liveview = true);
    page.until("the fourth line", |view| line(view, LIVEVIEW).done)
        .await;

    let finish = phone.change("POST", "/app/first-start/finish", b"").await;
    assert_eq!(finish.status, 200);
    let view = page.until("the end", |view| view.reach.set_up).await;
    assert!(!view.reach.needs_setup());
    assert!(house.has_asked_for("pin"), "no other device gets in now");
    house
        .until("the line in the log", |house| {
            house
                .events()
                .iter()
                .any(|event| event.what == What::Connected)
        })
        .await;
    let known = house.store.printer().expect("read").expect("a printer");
    assert!(known.finished && known.certificate.is_some());
    let first: FirstStart = phone.get("/app/first-start").await.read();
    assert_eq!((first.serial, first.has_code), (Some(serial), true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_printer_with_another_certificate_hears_nothing() {
    // A minute between the tries is a tenth of a second.
    let mut house = House::with(Plan {
        factor: Some(600),
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut page = phone.open().await;
    page.until("the login", |view| view.reach.login == Some(Login::Works))
        .await;
    let certificate = |house: &House| {
        let printer = house.store.printer().expect("read").expect("a printer");
        printer.certificate
    };
    house
        .until("the first certificate", |house| {
            certificate(house).is_some()
        })
        .await;
    let first = certificate(&house);

    // After a restart the service knows it from its card.
    house.stop().await;
    house.printer.new_certificate();
    let before = house.printer.passwords();
    house.printer.forget();
    house.start().await;
    let phone = house.phone();
    let mut page = phone.open().await;
    let view = page
        .until("the other certificate", |view| {
            view.reach.login == Some(Login::OtherCertificate)
        })
        .await;
    assert_eq!(
        line(&view, DEVELOPER).says,
        "The printer shows another certificate"
    );
    assert!(view.reach.needs_setup());
    page.stay(std::time::Duration::from_millis(500)).await;
    assert_eq!(house.printer.passwords(), before, "it was never sent");
    assert_eq!(house.printer.received(), [] as [serde_json::Value; 0]);
    assert_eq!(certificate(&house), first);

    // The owner knows why, for example because of a new part, and types the code again.
    let Printer { code, serial, .. } = right_printer();
    assert_eq!(enter(&phone, &code, &serial).await.status, 202);
    page.until("the login", |view| view.reach.login == Some(Login::Works))
        .await;
    house
        .until("the new certificate", |house| {
            let now = certificate(house);
            now.is_some() && now != first
        })
        .await;
}

/// On a computer without the guard: whoever sits there connects the printer, and later lets the phone in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_printer_in_some_other_network_is_found_by_its_address() {
    let mut house = House::with(Plan {
        known: None,
        owner: None,
        only_here: true,
        alone: true,
        factor: Some(10),
        ..Plan::default()
    })
    .await;
    let desk = Phone::here(house.at());
    let first: FirstStart = desk.get("/app/first-start").await.read();
    let expected = FirstStart {
        wants_address: true,
        ..FirstStart::default()
    };
    assert_eq!(first, expected);
    let mut page = desk.open().await;
    let view = page.until("a page", |view| view.guard.absent).await;
    assert!(lines(&view).iter().all(|line| !line.done));

    // The code never goes to a machine outside.
    let Printer { code, serial, .. } = right_printer();
    for address in ["", "8.8.8.8", "printer.example", "192.168.1"] {
        let answer = enter_at(&desk, &code, &serial, address).await;
        assert_eq!(answer.status, 422, "{address}");
    }
    let answer = enter_at(&desk, &code, &serial, " 127.0.0.1 ").await;
    assert_eq!(answer.status, 202);
    let view = page
        .until("all five lines", |view| {
            lines(view).iter().all(|line| line.done)
        })
        .await;
    assert_eq!(view.reach.login, Some(Login::Works));
    let finish = desk.change("POST", "/app/first-start/finish", b"").await;
    assert_eq!(finish.status, 200);
    assert!(!house.has_asked_for("pin"), "there is nobody to ask");
    house
        .until("the printer on the card", |house| {
            let known = house.store.printer().expect("read");
            known
                .is_some_and(|known| known.finished && known.address == Some([127, 0, 0, 1].into()))
        })
        .await;
    let first: FirstStart = desk.get("/app/first-start").await.read();
    assert_eq!(first.address.as_deref(), Some("127.0.0.1"));

    // A request that somebody passes on is not from this computer.
    let passed_on = desk.with("X-Forwarded-For", "192.168.1.7");
    assert_eq!(passed_on.get("/").await.status, 403);
    assert_eq!(house.phone().get("/").await.status, 403);

    // After a restart that lets others in, the first one who opens the app is the owner.
    house.stop().await;
    house.let_others_in();
    house.start().await;
    assert_eq!(Phone::here(house.at()).get("/").await.status, 421);
    let mut page = house.phone().open().await;
    page.until("the printer", |view| view.reach.login == Some(Login::Works))
        .await;
    let other = Phone::new(house.at(), Some("eve@example.com"));
    assert_eq!(other.get("/").await.status, 403);
    house
        .until("the owner", |house| {
            let owner = house.store.owner().expect("read");
            owner.as_deref() == Some(OWNER)
        })
        .await;
}
