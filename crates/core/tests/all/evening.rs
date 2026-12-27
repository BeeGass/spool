//! The example evening of the documents, for the tests.

use spool_core::guard::Guard;
use spool_core::time::{Moment, Now, Timestamp};
use spool_core::tint::Rgb;
use spool_core::view::{
    Ams, FileId, Heat, Job, Need, Nozzle, Origin, Screen, Side, Sides, Sliced, Source, Spool,
    Stick, View, Warmth,
};

/// 25 December 2026, 17:40 where the owner lives (UTC-8), as far as the tests care.
const EVENING: i64 = 1_798_249_200;

/// Both clocks at an hour and minute of that evening.
pub fn at(hour: i64, minute: i64) -> Now {
    let minutes = (hour - 17) * 60 + minute - 40;
    Now {
        wall: Timestamp::from_seconds(EVENING + minutes * 60),
        up: Moment(1_000_000 + (minutes * 60_000) as u64),
    }
}

pub fn spool(kind: &str, name: &str, colour: &str, grams: Option<u16>) -> Spool {
    let some = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    Spool {
        kind: kind.to_owned(),
        name: some(name),
        colour: Rgb::parse(colour),
        chip: !name.is_empty(),
        grams,
        full: Some(1000),
        nozzle: None,
        dry: None,
    }
}

pub fn warmth(now: u16, target: u16) -> Warmth {
    Warmth {
        now: Some(now),
        target: Some(target),
    }
}

/// Nothing prints, and everything is as it was at 22:05.
pub fn ready() -> View {
    let nozzle = |holds: Option<Source>| Nozzle {
        size: Some(4),
        holds,
        filled: Some(holds.is_some()),
    };
    View {
        at: at(22, 5).wall,
        heard: Some(at(22, 5).wall),
        screen: Screen::Nothing,
        heat: Heat {
            left: warmth(27, 0),
            right: warmth(26, 0),
            bed: warmth(25, 0),
            chamber: warmth(25, 0),
        },
        ams: Some(Ams {
            side: Side::Left,
            slots: [
                Some(spool("PLA", "PLA Basic", "#161616", Some(820))),
                Some(spool("PLA", "PLA Matte", "#F5F4F0", Some(450))),
                Some(spool("PETG", "", "#3468B2", None)),
                None,
            ],
            humidity: Some(24),
            warmth: Some(29),
            drying: None,
        }),
        outside: Sides {
            left: None,
            // Nothing reads a chip out there.
            right: Some(Spool {
                chip: false,
                ..spool("PLA-S", "Support for PLA", "#FFFFFF", None)
            }),
        },
        nozzles: Sides {
            left: nozzle(Some(Source::Slot(2))),
            right: nozzle(None),
        },
        door_open: Some(false),
        cover_open: Some(false),
        stick: Stick::Good,
        bed_clear: Some(at(22, 9).wall),
        guard: Guard {
            absent: false,
            wifi: Some(true),
            joined: Some(true),
            since: Some(at(17, 40).wall),
            got_past: 0,
            off: None,
        },
        ..View::default()
    }
}

/// Printing, as at 21:07.
pub fn printing() -> View {
    View {
        at: at(21, 7).wall,
        screen: Screen::Printing,
        job: Some(Job {
            number: 41,
            name: "globe-trophy".into(),
            layer: Some(431),
            layers: Some(500),
            percent: Some(87),
            left: Some(27),
            done_at: Some(at(21, 34).wall),
            started: Some(at(18, 7).wall),
            feeding: Some(Source::Slot(2)),
            needs: vec![(Source::Slot(2), 68)],
            parts: vec![187],
            level_bed: true,
            ..Job::default()
        }),
        heat: Heat {
            left: warmth(220, 220),
            right: warmth(38, 0),
            bed: warmth(60, 60),
            chamber: warmth(31, 0),
        },
        bed_clear: None,
        ..ready()
    }
}

fn need(number: u8, kind: &str, colour: &str, side: Side, grams: u16) -> Need {
    Need {
        number,
        kind: kind.to_owned(),
        colour: Rgb::parse(colour).expect("a colour"),
        side,
        weight: grams * 10,
    }
}

pub fn hinge_bracket() -> Sliced {
    Sliced {
        id: FileId("9f2c61ab03d4e5f6-1".into()),
        name: "hinge-bracket".into(),
        on_stick: "hinge-bracket.gcode.3mf".into(),
        plate: 1,
        minutes: 112,
        filaments: vec![
            need(1, "PLA", "#161616", Side::Left, 41),
            need(2, "PLA-S", "#FFFFFF", Side::Right, 5),
        ],
        of_filaments: 2,
        nozzles: Sides {
            left: Some(4),
            right: Some(4),
        },
        layer_height: Some(20),
        parts: vec![187],
        size: 9_800_000,
        arrived: at(22, 5).wall,
        from: Origin::Laptop,
        fresh: true,
        timelapse: true,
    }
}

pub fn globe_trophy() -> Sliced {
    Sliced {
        id: FileId("41d08c7be2905512-1".into()),
        name: "globe-trophy".into(),
        on_stick: "globe-trophy.gcode.3mf".into(),
        minutes: 207,
        filaments: vec![need(1, "PLA", "#F5F4F0", Side::Left, 68)],
        of_filaments: 1,
        nozzles: Sides {
            left: Some(4),
            right: None,
        },
        size: 14_200_000,
        arrived: at(17, 58).wall,
        ..hinge_bracket()
    }
}

/// Six cable clips on one plate, from the blue PETG in slot 3.
pub fn cable_clips() -> Sliced {
    Sliced {
        id: FileId("77b0c4a1d2e3f405-1".into()),
        name: "cable-clip".into(),
        on_stick: "cable-clip.gcode.3mf".into(),
        minutes: 48,
        filaments: vec![need(1, "PETG", "#3468B2", Side::Left, 19)],
        of_filaments: 1,
        nozzles: Sides {
            left: Some(4),
            right: None,
        },
        parts: vec![187, 203, 219, 235, 251, 267],
        size: 2_100_000,
        arrived: at(13, 50).wall,
        ..hinge_bracket()
    }
}
