//! The port for commands, asked by an ordinary MQTT client.

use std::net::Ipv4Addr;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pretend::{Options, Pretend, Refusal, Scene};
use rumqttc::ConnectReturnCode;
use serde_json::{Value, json};
use spool_core::command::Counter;
use spool_core::facts::{Facts, Phase};
use spool_core::tint::Rgb;
use spool_core::view::{AirPath, Axis, Do, Fan, Heater, LoadStep, Side, Source, Speed};
use tokio::net::TcpStream;

use crate::clients::{Mqtt, Tls, printer};

/// A printer in this scene, and somebody who has heard its complete report.
async fn begin(scene: Scene, speed: u32) -> (Pretend, Mqtt) {
    let printer = printer(|options| {
        options.scene = scene;
        options.speed = speed;
    })
    .await;
    let mut line = Mqtt::new(&printer).await;
    line.everything().await;
    (printer, line)
}

/// The commands that have arrived, in order.
fn names(printer: &Pretend) -> Vec<Value> {
    printer
        .received()
        .iter()
        .flat_map(|message| message.as_object().expect("an object").values())
        .map(|content| content["command"].clone())
        .collect()
}

#[tokio::test]
async fn first_everything_is_said_and_then_only_what_changes() {
    let (printer, mut line) = begin(Scene::Printing, 0).await;
    let everything = line.everything().await;
    assert!(everything.length > 10_000, "{} bytes", everything.length);
    assert_eq!(everything.print("gcode_state"), Some(&"RUNNING".into()));
    assert_eq!(everything.print("layer_num"), Some(&431.into()));
    line.press(Do::Light { on: false }).await;
    let change = line
        .until(|message| message.print("lights_report").is_some())
        .await;
    assert_eq!(change.print("msg"), Some(&1.into()));
    assert_eq!(change.print("layer_num"), None);
    assert!(change.length < 1_000, "{} bytes", change.length);
    let facts = line.report.facts();
    assert_eq!((facts.light, facts.layer), (Some(false), Some(431)));
    assert_eq!(
        names(&printer),
        ["pushall", "pushall", "ledctrl", "ledctrl"]
    );
}

#[tokio::test]
async fn a_wrong_code_and_a_wrong_name_are_refused_and_counted() {
    let printer = printer(|_| {}).await;
    let tls = Tls::new();
    for (user, code) in [("bblp", "87654321"), ("somebody", "12345678")] {
        let refused = Mqtt::with(&printer, user, code, &tls).await.err();
        assert_eq!(refused, Some(ConnectReturnCode::NotAuthorized));
    }
    assert_eq!(printer.passwords(), 2);
    let mut line = Mqtt::new(&printer).await;
    line.everything().await;
    assert_eq!(printer.passwords(), 3);
    assert_eq!(printer.received().len(), 1);
    printer.forget();
    assert!(printer.received().is_empty());
}

#[tokio::test]
async fn everybody_hears_the_same() {
    let (printer, mut first) = begin(Scene::Printing, 0).await;
    let mut second = Mqtt::new(&printer).await;
    second.everything().await;
    let number = first.press(Do::Speed { to: Speed::Sport }).await;
    for line in [&mut first, &mut second] {
        assert_eq!(line.reply(number).await["result"], "success");
        line.shows(|facts| facts.speed == Some(Speed::Sport)).await;
    }
}

#[tokio::test]
async fn under_another_serial_number_nobody_answers() {
    let printer = printer(|options| options.serial = "20P9BB000000002".into()).await;
    let mut line = Mqtt::new(&printer).await;
    line.line(Counter::complete_report).await;
    assert!(line.soon().await.is_empty());
    assert!(printer.received().is_empty());
}

#[tokio::test]
async fn without_developer_mode_it_only_says_how_it_is() {
    let (printer, mut line) = begin(Scene::Printing, 0).await;
    printer.habits(|habits| habits.developer_mode = false);
    line.shows(|facts| facts.developer == Some(false)).await;
    let number = line.press(Do::Pause).await;
    let reply = line.reply(number).await;
    assert_eq!(reply["result"], "failed");
    assert_eq!(reply["reason"], "mqtt message verify failed");
    line.everything().await;
    assert_eq!(line.report.facts().phase, Some(Phase::Running));
}

#[tokio::test]
async fn it_can_refuse_a_command_ignore_it_or_say_nothing() {
    let (printer, mut line) = begin(Scene::Printing, 0).await;
    let refusal = Refusal {
        errno: -7,
        reason: "not today".into(),
    };
    printer.habits(|habits| {
        habits.refuse.insert("pause".into(), refusal);
        habits.ignore.insert("print_speed".into());
    });
    let number = line.press(Do::Pause).await;
    let reply = line.reply(number).await;
    assert_eq!(
        (&reply["result"], &reply["errno"]),
        (&json!("fail"), &json!(-7))
    );
    assert_eq!(reply["reason"], "not today");
    // This one it only pretends to have done.
    let faster = Do::Speed {
        to: Speed::Ludicrous,
    };
    assert_eq!(line.try_to(faster).await, Ok(()));
    line.everything().await;
    let facts = line.report.facts();
    assert_eq!(
        (facts.phase, facts.speed),
        (Some(Phase::Running), Some(Speed::Standard))
    );

    // Without a word it still does what it is told.
    printer.habits(|habits| {
        habits.refuse.clear();
        habits.silent = true;
    });
    line.soon().await;
    printer.forget();
    line.press(Do::Pause).await;
    line.line(Counter::complete_report).await;
    assert!(line.soon().await.is_empty());
    assert_eq!(printer.received().len(), 2);
    printer.habits(|habits| habits.silent = false);
    line.shows(|facts| facts.phase == Some(Phase::Paused)).await;
}

#[tokio::test]
async fn it_prints_on_while_nobody_can_reach_it() {
    let (printer, mut line) = begin(Scene::Printing, 200).await;
    let ports = printer.ports();
    printer.switch_off();
    while line.next().await.is_some() {}
    for port in [ports.commands, ports.files, ports.camera] {
        let refused = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await;
        assert!(refused.is_err(), "port {port} is closed");
    }
    // Two minutes for the printer.
    tokio::time::sleep(Duration::from_millis(600)).await;
    printer.switch_on();
    assert_eq!(printer.ports(), ports);
    let mut line = Mqtt::new(&printer).await;
    line.everything().await;
    let left = line.report.facts().left;
    assert!(left.is_some_and(|left| left <= 25), "{left:?}");
}

/// Every program that is started, for example the one that makes the film, holds all ports of this one for a
/// moment. When the printer has given its ports up just then, they are not free yet.
#[tokio::test]
async fn it_gets_its_ports_back_while_other_programs_are_started() {
    let printer = printer(|_| {}).await;
    let port = printer.ports().commands;
    let tls = Tls::without_memory();
    let over = Arc::new(AtomicBool::new(false));
    let starts = {
        let over = Arc::clone(&over);
        std::thread::spawn(move || {
            while !over.load(Ordering::Relaxed) {
                let ended = Command::new("true").status();
                assert!(ended.is_ok_and(|status| status.success()));
            }
        })
    };
    for time in 0..30 {
        drop(
            tls.connect(port)
                .await
                .unwrap_or_else(|error| panic!("the {time}th time: {error}")),
        );
        printer.new_certificate();
    }
    over.store(true, Ordering::Relaxed);
    starts.join().expect("the other programs have ended well");
}

#[tokio::test]
async fn a_new_certificate_is_another_one_with_the_same_name() {
    let printer = printer(|_| {}).await;
    let tls = Tls::without_memory();
    let port = printer.ports().commands;
    for _ in 0..2 {
        tls.connect(port).await.expect("a connection");
    }
    printer.new_certificate();
    tls.connect(port).await.expect("a connection");
    let [first, second, third] = &tls.certificates()[..] else {
        panic!("three connections");
    };
    assert_eq!(first, second);
    assert_ne!(first, third);
    let serial = Options::default().serial;
    for certificate in [first, third] {
        let mut places = certificate.windows(serial.len());
        assert!(places.any(|text| text == serial.as_bytes()));
    }
    assert_eq!(printer.passwords(), 0);
}

#[tokio::test]
async fn it_says_what_it_is() {
    let (printer, mut line) = begin(Scene::Ready, 0).await;
    line.line(Counter::version).await;
    line.until(|message| message.content.get("info").is_some())
        .await;
    let names = line.report.names();
    assert_eq!(names.printer.as_deref(), Some("X2D"));
    let ams = names.ams.as_deref();
    assert!(
        ams.is_some_and(|name| name.starts_with("AMS 2 Pro")),
        "{ams:?}"
    );
    printer.say(json!({"print": {"command": "push_status", "print_error": 0x0300_8003}}));
    line.shows(|facts| facts.error.as_deref() == Some("0300 8003"))
        .await;
}

#[tokio::test]
async fn heat_fans_and_air_are_set_by_hand() {
    // Warming up takes four seconds then. That is enough to see it on the way, also when the computer has a
    // lot to do.
    let (printer, mut line) = begin(Scene::Ready, 20).await;
    let heat = |what, to| Do::Heat { what, to: Some(to) };
    let presses = [
        heat(Heater::Right, 200),
        heat(Heater::Bed, 60),
        Do::Fan {
            which: Fan::Right,
            percent: 40,
        },
        Do::Air {
            path: AirPath::KeepWarm,
        },
    ];
    for press in presses {
        assert_eq!(line.try_to(press).await, Ok(()));
    }
    let facts = line
        .shows(|facts| facts.air.path == Some(AirPath::KeepWarm))
        .await;
    assert_eq!(facts.heat.right.target, Some(200));
    assert_eq!(facts.heat.bed.target, Some(60));
    assert_eq!(facts.air.right, Some(40));
    // The chamber would make the filament in the nozzle soft.
    assert!(line.try_to(heat(Heater::Chamber, 50)).await.is_err());

    // It gets warm slowly, and never warmer than it should.
    let mut degrees = Vec::new();
    line.shows(|facts| {
        degrees.extend(facts.heat.right.now);
        facts.heat.right.now == Some(200)
    })
    .await;
    degrees.dedup();
    assert!(degrees.len() > 3 && degrees.is_sorted(), "{degrees:?}");
    line.press(Do::Heat {
        what: Heater::Right,
        to: None,
    })
    .await;
    line.shows(|facts| facts.heat.right.now.is_some_and(|now| now < 190))
        .await;
    let expected = [
        "pushall",
        "set_nozzle_temp",
        "set_bed_temp",
        "set_fan",
        "set_airduct",
        "set_ctt",
        "set_nozzle_temp",
    ];
    assert_eq!(names(&printer), expected);
}

#[tokio::test]
async fn it_moves_only_when_nothing_prints() {
    let (printer, mut line) = begin(Scene::Ready, 1000).await;
    line.press(Do::Home).await;
    line.shows(|facts| facts.homed == Some(false)).await;
    line.shows(|facts| facts.homed == Some(true)).await;
    let step = || Do::Move {
        axis: Axis::X,
        mm: 10,
    };
    let push = || Do::Push {
        nozzle: Side::Left,
        mm: 10,
    };
    assert_eq!(line.try_to(step()).await, Ok(()));
    let cold = line.try_to(push()).await;
    assert_eq!(cold, Err("the nozzle is too cold".into()));
    line.press(Do::Heat {
        what: Heater::Left,
        to: Some(220),
    })
    .await;
    line.shows(|facts| facts.heat.left.now == Some(220)).await;
    assert_eq!(line.try_to(push()).await, Ok(()));
    printer.go_to(Scene::Printing);
    for press in [Do::Home, step(), push()] {
        assert!(line.try_to(press).await.is_err());
    }
}

/// The numbers of the steps that filament goes through, until it is where it belongs.
async fn steps(line: &mut Mqtt) -> Vec<i64> {
    let mut steps = Vec::new();
    line.until(|message| {
        let status = message.print("ams_status").and_then(Value::as_i64);
        steps.extend(status.filter(|status| status >> 8 == 1).map(|s| s & 0xFF));
        status.is_some_and(|status| status >> 8 != 1)
    })
    .await;
    steps
}

#[tokio::test]
async fn filament_from_a_slot_goes_in_and_out_step_by_step() {
    let (printer, mut line) = begin(Scene::Ready, 200).await;
    let slot = Source::Slot(1);
    line.press(Do::Load { from: slot }).await;
    assert_eq!(steps(&mut line).await, [2, 3, 4, 5, 6, 7]);
    let facts = line.report.facts();
    assert_eq!(facts.nozzles.left.holds, Some(slot));
    assert_eq!(facts.nozzles.left.filled, Some(true));
    assert_eq!(facts.heat.left.target, Some(0));
    line.press(Do::Unload { from: slot }).await;
    assert_eq!(steps(&mut line).await, [2, 3, 4]);
    let facts = line.report.facts();
    assert_eq!(facts.nozzles.left.holds, None);
    assert_eq!(facts.nozzles.left.filled, Some(false));
    // There is nothing in slot 4, and while it prints nothing is changed.
    let empty = Source::Slot(4);
    assert!(line.try_to(Do::Load { from: empty }).await.is_err());
    printer.go_to(Scene::Printing);
    assert!(line.try_to(Do::Load { from: slot }).await.is_err());
}

#[tokio::test]
async fn it_asks_whether_the_filament_from_outside_comes_out() {
    let (printer, mut line) = begin(Scene::Ready, 200).await;
    let from = Source::Outside(Side::Right);
    let asks = |facts: &Facts| facts.error.as_deref() == Some("07FF 8007");
    line.press(Do::Load { from }).await;
    let facts = line.shows(asks).await;
    assert_eq!(facts.changing, Some(LoadStep::GoingIn));
    assert_eq!(facts.active, Some(Side::Right));
    line.press(Do::CameOut { yes: false }).await;
    line.shows(|facts| !asks(facts)).await;
    line.shows(asks).await;
    line.press(Do::CameOut { yes: true }).await;
    line.shows(|facts| facts.changing == Some(LoadStep::Rinsing))
        .await;
    let facts = line.shows(|facts| facts.changing.is_none()).await;
    assert_eq!(facts.nozzles.right.holds, Some(from));
    // Nobody has asked anything now.
    assert!(line.try_to(Do::CameOut { yes: true }).await.is_err());
    let answers = ["ams_control"; 3];
    assert_eq!(names(&printer)[2..], answers);
}

#[tokio::test]
async fn a_chip_is_read_and_a_spool_without_one_is_described_by_hand() {
    let (printer, mut line) = begin(Scene::Ready, 200).await;
    let first = |facts: &Facts| facts.chips_read & 1 == 1;
    line.press(Do::ReadChip { slot: 1 }).await;
    line.shows(|facts| !first(facts)).await;
    line.shows(first).await;
    assert!(line.try_to(Do::ReadChip { slot: 4 }).await.is_err());

    let green = Rgb::parse("#2E8B57").expect("a colour");
    let describe = |at| Do::SetSpool {
        at,
        kind: "PLA".into(),
        colour: green,
        grams: None,
    };
    line.press(describe(Source::Slot(3))).await;
    let facts = line
        .shows(|facts| {
            let ams = facts.ams.as_ref().expect("a filament box");
            let spool = ams.slots[2].as_ref().expect("a spool");
            (spool.kind.as_str(), spool.colour) == ("PLA", Some(green))
        })
        .await;
    let ams = facts.ams.expect("a filament box");
    assert_eq!(ams.slots[2].as_ref().and_then(|spool| spool.grams), None);
    line.press(describe(Source::Outside(Side::Left))).await;
    line.shows(|facts| facts.outside.left.is_some()).await;
    line.press(Do::TakeOff { side: Side::Left }).await;
    line.shows(|facts| facts.outside.left.is_none()).await;

    // The chip knows better.
    printer.forget();
    line.press(describe(Source::Slot(1))).await;
    line.everything().await;
    let expected = ["ams_filament_setting", "extrusion_cali_sel", "pushall"];
    assert_eq!(names(&printer), expected);
    let ams = line.report.facts().ams.expect("a filament box");
    let black = ams.slots[0].as_ref().expect("a spool");
    assert_eq!(black.colour, Rgb::parse("#161616"));
}

#[tokio::test]
async fn the_filament_box_dries_when_nothing_sticks_out_of_it() {
    let (printer, mut line) = begin(Scene::Ready, 1000).await;
    let dry = || Do::Dry {
        degrees: 45,
        hours: 12,
        ends_are_out: true,
    };
    assert!(line.report.facts().filament_at_outlet);
    assert!(line.try_to(dry()).await.is_err());
    let from = Source::Slot(2);
    line.press(Do::Unload { from }).await;
    line.shows(|facts| facts.nozzles.left.holds.is_none() && facts.changing.is_none())
        .await;
    assert_eq!(line.try_to(dry()).await, Ok(()));
    let is_so_dry = |facts: &Facts, percent: u8| {
        let ams = facts.ams.as_ref().expect("a filament box");
        ams.humidity.is_some_and(|humidity| humidity <= percent)
    };
    let facts = line.shows(|facts| is_so_dry(facts, 20)).await;
    let ams = facts.ams.expect("a filament box");
    let drying = ams.drying.expect("it dries");
    assert!((600..720).contains(&drying.left), "{} minutes", drying.left);
    assert_eq!(ams.warmth, Some(45));
    // The spools are needed there now.
    assert!(line.try_to(Do::Load { from }).await.is_err());
    assert_eq!(line.try_to(Do::StopDrying).await, Ok(()));
    line.shows(|facts| facts.ams.as_ref().is_some_and(|ams| ams.drying.is_none()))
        .await;
    assert_eq!(printer.passwords(), 1);
}
