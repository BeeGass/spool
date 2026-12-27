//! The words, against the board "Keys and messages".

use spool_core::history::{Event, What, Who};
use spool_core::locks::{Lock, Why};
use spool_core::texts::{self, Text};
use spool_core::time::Timestamp;
use spool_core::tint::Rgb;
use spool_core::view::{
    AirPath, Axis, Copied, Do, Failure, Fan, FileId, Heater, Screen, Side, Source, Speed, Step,
    WarmUp, Wish,
};

use crate::evening::{at, cable_clips, hinge_bracket, printing, ready};

fn clock(time: Timestamp) -> String {
    let minutes = time.minutes_since(at(17, 0).wall) + 17 * 60;
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

fn both(text: &Text) -> (&str, &str) {
    (&text.title, &text.detail)
}

fn every_press() -> Vec<Do> {
    vec![
        Do::Start {
            file: FileId("1-1".into()),
            spools: vec![],
            level_bed: true,
            flow_test: false,
            timelapse: false,
        },
        Do::Pause,
        Do::Resume,
        Do::Stop,
        Do::Skip { part: 1 },
        Do::Light { on: true },
        Do::Speed { to: Speed::Sport },
        Do::Heat {
            what: Heater::Left,
            to: None,
        },
        Do::WarmUp {
            material: WarmUp::Pla,
        },
        Do::Air {
            path: AirPath::Cooling,
        },
        Do::Fan {
            which: Fan::Part,
            percent: 10,
        },
        Do::Home,
        Do::Move {
            axis: Axis::X,
            mm: 1,
        },
        Do::Push {
            nozzle: Side::Left,
            mm: 10,
        },
        Do::Push {
            nozzle: Side::Left,
            mm: -10,
        },
        Do::Load {
            from: Source::Slot(1),
        },
        Do::Unload {
            from: Source::Slot(1),
        },
        Do::CameOut { yes: true },
        Do::ReadChip { slot: 1 },
        Do::SetSpool {
            at: Source::Slot(1),
            kind: "PLA".into(),
            colour: Rgb([0; 3]),
            grams: None,
        },
        Do::TakeOff { side: Side::Left },
        Do::Dry {
            degrees: 45,
            hours: 12,
            ends_are_out: true,
        },
        Do::StopDrying,
        Do::BedIsClear { yes: true },
        Do::TellMe {
            about: Wish::BedCool,
            on: true,
        },
        Do::WifiOn,
        Do::TestAlert,
        Do::TryNow,
    ]
}

#[test]
fn a_lock_says_why_and_until_when() {
    let says = |why: Why, until| {
        let text = texts::lock(&Lock { why, until }, &clock);
        (text.title, text.detail)
    };
    let own = |title: &str, detail: &str| (title.to_owned(), detail.to_owned());
    assert_eq!(
        says(Why::Printing, Some(at(21, 34).wall)),
        own(
            "Locked while it prints",
            "Until about 21:34. Moving parts by hand would ruin the layer."
        )
    );
    assert_eq!(
        says(Why::Feeding, Some(at(21, 34).wall)),
        own(
            "Locked while it prints",
            "Until about 21:34. The print needs its filament where it is."
        )
    );
    assert_eq!(
        says(
            Why::StillPrinting {
                name: "globe-trophy".into()
            },
            Some(at(21, 34).wall)
        ),
        own(
            "globe-trophy is still printing",
            "This one can start when it is done, at about 21:34."
        )
    );
    assert_eq!(
        says(Why::ColdNozzle { side: Side::Left }, None),
        own(
            "The left nozzle is cold",
            "Heat it to 180° first, or the filament is ground down."
        )
    );
    assert_eq!(
        says(
            Why::NoSpoolFits {
                side: Side::Left,
                kind: "PLA".into()
            },
            None
        )
        .0,
        "No spool fits the left nozzle"
    );
    assert_eq!(
        says(
            Why::OtherNozzle {
                side: Side::Left,
                needs: 6,
                has: 4
            },
            None
        ),
        own(
            "This file needs another nozzle",
            "It was sliced for 0.6 mm. The left nozzle is 0.4 mm."
        )
    );
}

#[test]
fn a_failure_names_its_key() {
    let says = |what: &Do, why: &Failure| {
        let text = texts::failure(what, why);
        (text.title, text.detail)
    };
    let (title, detail) = says(&Do::Pause, &Failure::NoEffect);
    assert_eq!(
        (title.as_str(), detail.as_str()),
        (
            "Pause didn’t work",
            "The printer is still printing. Press it again."
        )
    );
    let (title, detail) = says(
        &every_press()[0],
        &Failure::CopyingStopped {
            done: 6_100_000,
            of: 9_800_000,
        },
    );
    assert_eq!(
        (title.as_str(), detail.as_str()),
        (
            "The file didn’t reach the printer",
            "Copying stopped at 6.1 of 9.8 MB. Press Start again."
        )
    );
    let (title, detail) = says(
        &every_press()[0],
        &Failure::Locked {
            why: Why::BedNotClear,
        },
    );
    assert_eq!(
        (title.as_str(), detail.as_str()),
        (
            "Start didn’t work",
            "The bed is not marked as clear. Look at it first, then tick the box."
        )
    );
}

/// At 411 pixels a title has room for about 42 letters in one line, and what stands below it for two lines
/// of 52. Only the sentences that belong on a page of their own may be longer.
#[test]
fn nothing_is_too_long_for_its_place() {
    let failures = [
        Failure::NoEffect,
        Failure::Refused { reason: None },
        Failure::CopyingStopped {
            done: 1,
            of: 1_000_000,
        },
        Failure::ChamberTooWarm,
        Failure::AmsTooWarm,
        Failure::ChamberStaysOff,
        Failure::FilamentAtOutlet,
        Failure::RulesMissing,
        Failure::AlertNotSent,
        Failure::OtherPrint,
    ];
    // Everything that can come in the way of a start while its file is copied.
    let locked = [
        Why::NoAnswer,
        Why::Drying,
        Why::Loading {
            from: Source::Outside(Side::Right),
        },
        Why::OtherNozzle {
            side: Side::Right,
            needs: 6,
            has: 4,
        },
        Why::NoSpoolFits {
            side: Side::Right,
            kind: "PLA-S".into(),
        },
        Why::NoStick,
        Why::StickFaulty,
        Why::StickReadOnly,
        Why::DoorOpen,
        Why::BedNotClear,
    ];
    let failures: Vec<Failure> = failures
        .into_iter()
        .chain(locked.map(|why| Failure::Locked { why }))
        .collect();
    for what in every_press() {
        assert!(texts::doing(&what).len() <= 12, "{what:?}");
        for failure in &failures {
            let text = texts::failure(&what, failure);
            assert!(text.title.chars().count() <= 42, "{}", text.title);
            assert!(text.detail.chars().count() <= 104, "{}", text.detail);
        }
    }
}

#[test]
fn a_message_that_matters_has_words_of_its_own() {
    let look = texts::look("0300 8003", Some(437), 1);
    assert_eq!(look.title, "The print may have come loose");
    assert_eq!(
        look.sentence,
        "The printer saw loose strands at layer 437 and paused itself. Look at the picture, then choose."
    );
    assert_eq!(
        texts::look("0300 8003", Some(38), 6).title,
        "A part may have come loose"
    );
    for code in ["0C00 0300 0003 0008", "0C00 0300 0003 001B", "0C00 8042"] {
        assert_eq!(texts::look(code, None, 1).short, "loose strands", "{code}");
    }
    assert!(texts::is_known("0700 8003") && texts::is_stuck("07FF 8010"));
    assert!(!texts::is_stuck("07FF 8007"), "this one is a question");
    assert!(
        !texts::is_stuck("0700 8011"),
        "and this one means that the spool is empty"
    );
    let unknown = texts::look("0500 1234", None, 1);
    assert_eq!(
        (unknown.title, unknown.sentence.as_str()),
        ("The printer paused itself", "Its message below says why.")
    );
}

#[test]
fn alerts_read_as_on_the_board() {
    assert_eq!(
        both(&texts::alert_ran_out(
            Source::Slot(3),
            "cable-clip",
            Some(61),
            Some(90)
        )),
        ("Slot 3 ran out", "cable-clip waits at layer 61 of 90.")
    );
    assert_eq!(
        both(&texts::alert_bed_cool("globe-trophy")),
        ("The bed is cool", "globe-trophy comes off now.")
    );
    assert_eq!(
        both(&texts::alert_guard(0)).1,
        "The rules were missing. The printer’s Wi-Fi is off."
    );
    assert_eq!(
        both(&texts::alert_guard(1)).1,
        "1 packet got past the first wall. The printer’s Wi-Fi is off."
    );
    assert_eq!(
        both(&texts::alert_finished("x", None, None, Some(25))).1,
        "The bed is cool already."
    );
    assert_eq!(
        both(&texts::alert_paused("0500 1234", "x", None, None)),
        (
            "Paused: see its message",
            "x. Look at the picture, then choose."
        )
    );
    let not_started = |why: &Failure| {
        let text = texts::alert_not_started("hinge-bracket", &every_press()[0], why);
        assert_eq!(text.title, "hinge-bracket hasn’t started");
        text.detail
    };
    assert_eq!(
        not_started(&Failure::NoEffect),
        "The printer was told to print it, and does nothing."
    );
    assert_eq!(
        not_started(&Failure::CopyingStopped {
            done: 6_100_000,
            of: 9_800_000
        }),
        "The file didn’t reach the printer. Copying stopped at 6.1 of 9.8 MB."
    );
    assert_eq!(
        not_started(&Failure::Refused {
            reason: Some("The file is damaged.".into())
        }),
        "The printer says: The file is damaged."
    );
    assert_eq!(
        not_started(&Failure::Locked {
            why: Why::BedNotClear
        }),
        "The bed is not marked as clear. Look at it first, then tick the box."
    );
    assert_eq!(
        both(&texts::alert_look("0300 800A", None)),
        (
            "Have a look: the waste chute is full",
            "Nothing is printing."
        )
    );
    assert_eq!(
        both(&texts::alert_test()),
        (
            "This is a test",
            "Alerts from the printer reach this phone."
        )
    );
}

#[test]
fn spools_and_files_are_called_what_people_call_them() {
    let view = ready();
    let name = |source| view.spool(source).map(texts::spool_name);
    assert_eq!(name(Source::Slot(1)).as_deref(), Some("PLA Basic black"));
    assert_eq!(name(Source::Slot(2)).as_deref(), Some("PLA Matte white"));
    assert_eq!(name(Source::Slot(3)).as_deref(), Some("Blue PETG"));
    assert_eq!(
        name(Source::Outside(Side::Right)).as_deref(),
        Some("Support for PLA")
    );
    assert_eq!(texts::filaments(&hinge_bracket()), "Both nozzles");
    assert_eq!(texts::filaments(&cable_clips()), "Blue PETG");
}

#[test]
fn the_log_says_who_or_how() {
    let says = |by, what| {
        let text = texts::event(&Event {
            at: at(18, 0).wall,
            by,
            what,
        })
        .expect("a line");
        (text.title, text.detail)
    };
    let put = What::SpoolPut {
        at: Source::Slot(2),
        kind: "PLA".into(),
        colour: Some(Rgb([255; 3])),
        chip: true,
    };
    assert_eq!(
        says(Who::You, put),
        (
            "White PLA put in slot 2".into(),
            "read from the spool".into()
        )
    );
    let finished = What::Finished {
        number: 41,
        name: "globe-trophy".into(),
        took: Some(211),
        grams: Some(68),
    };
    assert_eq!(
        says(Who::Printer, finished),
        ("globe-trophy finished".into(), "3 h 31 min, 68 g".into())
    );
    let drying = What::Drying {
        degrees: Some(45),
        hours: Some(12),
        humidity: Some(24),
    };
    assert_eq!(
        says(Who::You, drying),
        ("Drying started".into(), "12 hours at 45°".into())
    );
    let quiet = Event {
        at: at(18, 18).wall,
        by: Who::Printer,
        what: What::Printing {
            number: 41,
            after: 11,
        },
    };
    assert_eq!(texts::event(&quiet), None, "only a restart needs this");
}

#[test]
fn getting_ready_shows_what_it_waits_for() {
    let mut view = printing();
    view.heat.left.now = Some(182);
    view.heat.bed.now = Some(41);
    assert_eq!(
        texts::step_detail(Step::Heating, &view, None).as_deref(),
        Some("Left nozzle 182 of 220, bed 41 of 60")
    );
    let copied = Some(Copied {
        done: 8_100_000,
        of: 9_800_000,
    });
    assert_eq!(
        texts::step_detail(Step::Copying, &view, copied).as_deref(),
        Some("8.1 of 9.8 MB")
    );
    let all = Some(Copied {
        done: 9_800_000,
        of: 9_800_000,
    });
    assert_eq!(
        texts::step_detail(Step::Copying, &view, all).as_deref(),
        Some("All 9.8 MB arrived")
    );
}

#[test]
fn a_print_carries_on_without_the_app() {
    let view = printing();
    let job = view.job.as_ref();
    assert_eq!(
        texts::carries_on(job, Some("20:12"), &clock),
        "A print carries on without the app. At 20:12 it was at layer 431 of 500, due at 21:34."
    );
    assert_eq!(
        texts::carries_on(None, None, &clock),
        "Nothing was printing when it was last heard."
    );
    assert_eq!(texts::state(&Screen::Nothing), "Ready");
}
