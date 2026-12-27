//! The state machine, played through with the printer's reports.

use std::cell::RefCell;
use std::sync::Arc;

use serde_json::{Value, json};
use spool_core::console::{Alert, Console, Kind, Order, Weight};
use spool_core::guard::{Off, Reading};
use spool_core::history::{Event, Memory, What, Who};
use spool_core::locks::{Lock, Why};
use spool_core::messages::Messages;
use spool_core::patch::{Received, Sent};
use spool_core::route::Route;
use spool_core::settings::Settings;
use spool_core::texts;
use spool_core::time::Now;
use spool_core::tint::Rgb;
use spool_core::view::{
    Do, Failure, Heater, Hitch, LoadStep, Press, Screen, Side, Sliced, Source, Step, View, Wish,
};

use crate::evening::{at, cable_clips, globe_trophy, hinge_bracket};

const SPAGHETTI: u32 = 0x0300_8003;

/// A console with somebody who plays the printer, the service and the owner.
struct Play {
    console: Console,
    now: Now,
    /// Everything the console has ordered so far.
    orders: Vec<Order>,
    /// To a phone, which looks at the page whenever a test does.
    line: RefCell<(Sent, Received)>,
}

impl Play {
    /// The printer was switched on, and has sent its first complete report.
    fn at(hour: i64, minute: i64) -> Self {
        let mut play = Self::silent(Memory::default(), at(hour, minute));
        play.connect();
        play.says(at_rest());
        play
    }

    /// The service has just started, and the printer has not said anything.
    fn silent(memory: Memory, now: Now) -> Self {
        let texts = json!({
            "device_error": {"03008003": {"Spaghetti defects were detected.": []}},
            "device_hms": {},
        });
        let messages = Messages::read(&texts.to_string()).expect("a list");
        let mut console = Console::new(
            memory,
            Settings::default(),
            Vec::new(),
            Arc::new(messages),
            now,
        );
        console.set_files(
            [hinge_bracket(), globe_trophy(), cable_clips()]
                .map(Arc::new)
                .to_vec(),
        );
        Self {
            console,
            now,
            orders: Vec::new(),
            line: RefCell::default(),
        }
    }

    fn collect(&mut self) {
        self.orders.extend(self.console.orders());
    }

    fn connect(&mut self) {
        self.console.connected(self.now);
        self.collect();
    }

    /// One report. The values are those inside of `print`.
    fn says(&mut self, report: Value) {
        self.console
            .report(self.now, &json!({ "print": report }).to_string())
            .expect("a report");
        self.collect();
    }

    /// Time passes, and the printer sends a sign of life every 5 seconds.
    fn wait(&mut self, seconds: u64) {
        for second in 1..=seconds {
            self.now = self.now.later(1000);
            if second % 5 == 0 {
                self.says(json!({"command": "push_status"}));
            }
            self.console.tick(self.now);
        }
        self.collect();
    }

    /// Time passes, and nothing arrives.
    fn silence(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.now = self.now.later(1000);
            self.console.tick(self.now);
        }
        self.collect();
    }

    /// Goes to a time of that evening at once, with a report on arrival.
    fn go_to(&mut self, hour: i64, minute: i64) {
        self.now = at(hour, minute);
        self.says(json!({"command": "push_status"}));
        self.console.tick(self.now);
        self.collect();
    }

    /// What the phone shows. It has received that as changes, and it has to be the whole truth.
    fn view(&self) -> View {
        let view = Arc::new(self.console.view());
        let (sent, received) = &mut *self.line.borrow_mut();
        if let Some(message) = sent.next(&view).expect("a message") {
            assert_eq!(received.take(&message).as_ref(), Ok(&*view));
        }
        Arc::unwrap_or_clone(view)
    }

    fn screen(&self) -> Screen {
        self.view().screen
    }

    /// A press from the page that is shown now.
    fn press(&mut self, what: Do) -> Result<u64, Lock> {
        let press = self.view().press(what);
        self.press_from(press)
    }

    fn press_from(&mut self, press: Press) -> Result<u64, Lock> {
        let result = self.console.press(self.now, press);
        self.collect();
        result
    }

    /// The messages for the printer since the last call, without the two that only ask.
    fn sent(&mut self) -> Vec<Value> {
        self.take(|order| match order {
            Order::Say(line) => {
                let message: Value = serde_json::from_str(&line.text).expect("JSON");
                let (_, content) = message.as_object()?.iter().next()?;
                let command = content.get("command")?.as_str()?;
                (!matches!(command, "pushall" | "get_version")).then(|| content.clone())
            }
            _ => None,
        })
    }

    /// The printer answers the last message with success.
    fn answers(&mut self) {
        let told = self.sent().pop().expect("a message to answer");
        self.says(
            json!({"command": told["command"], "sequence_id": told["sequence_id"],
            "result": "success"}),
        );
    }

    /// Whether the service asked for a complete report, or for a sign of life, since the last call.
    fn asked(&mut self, command: &str) -> bool {
        let wanted = format!("\"{command}\"");
        !self
            .take(|order| match order {
                Order::Say(line) if line.text.contains(&wanted) => Some(()),
                _ => None,
            })
            .is_empty()
    }

    fn alerts(&mut self) -> Vec<Alert> {
        self.take(|order| match order {
            Order::Alert { alert, .. } => Some(alert.clone()),
            _ => None,
        })
    }

    /// Titles of the alerts since the last call.
    fn told(&mut self) -> Vec<String> {
        self.alerts().into_iter().map(|alert| alert.title).collect()
    }

    /// The lines of the log since the last call, as the app writes them.
    fn logged(&mut self) -> Vec<String> {
        let lines = self.events();
        let texts = lines.iter().filter_map(texts::event);
        texts.map(|text| text.title).collect()
    }

    fn events(&mut self) -> Vec<Event> {
        self.take(|order| match order {
            Order::Log(event) => Some(event.clone()),
            _ => None,
        })
    }

    fn take<T>(&mut self, pick: impl Fn(&Order) -> Option<T>) -> Vec<T> {
        let mut taken = Vec::new();
        self.orders.retain(|order| match pick(order) {
            Some(one) => {
                taken.push(one);
                false
            }
            None => true,
        });
        taken
    }

    /// The tick for the bed and the press on Start. The file is on its way to the stick now.
    fn begin(&mut self, file: &Sliced, spools: &[Source]) -> u64 {
        self.press(Do::BedIsClear { yes: true })
            .expect("nothing prints");
        self.press(start(file, spools)).expect("nothing in the way");
        self.view().job.expect("a print").number
    }

    fn copied(&mut self, number: u64) {
        self.console.copied(self.now, number);
        self.collect();
    }

    /// Everything until the printer says that it begins.
    fn start(&mut self, file: &Sliced, spools: &[Source]) {
        let number = self.begin(file, spools);
        self.copied(number);
        self.says(
            json!({"gcode_state": "PREPARE", "subtask_name": file.name, "stg_cur": 2,
            "layer_num": 0, "total_layer_num": 0, "mc_percent": 0, "mc_remaining_time": 0}),
        );
    }

    /// `globe-trophy`, as at 21:07.
    fn printing() -> Self {
        let mut play = Self::at(18, 7);
        play.start(&globe_trophy(), &[Source::Slot(2)]);
        play.go_to(18, 18);
        play.says(layer(2, 500, 1, 204));
        play.go_to(21, 7);
        play.says(layer(431, 500, 87, 27));
        play.orders.clear();
        play
    }
}

fn start(file: &Sliced, spools: &[Source]) -> Do {
    Do::Start {
        file: file.id.clone(),
        spools: spools.to_vec(),
        level_bed: true,
        flow_test: false,
        timelapse: false,
    }
}

/// Target and present warmth in one number, as the printer writes it.
fn packed(now: u32, target: u32) -> u32 {
    target << 16 | now
}

fn heat(left: [u32; 2], bed: [u32; 2]) -> Value {
    json!({"device": {
        "extruder": {"info": [{"id": 1, "temp": packed(left[0], left[1])}]},
        "bed": {"info": {"temp": packed(bed[0], bed[1])}},
    }})
}

fn layer(layer: u32, of: u32, percent: u32, left: u32) -> Value {
    json!({"gcode_state": "RUNNING", "stg_cur": 0, "layer_num": layer, "total_layer_num": of,
        "mc_percent": percent, "mc_remaining_time": left})
}

fn tray(id: u32, kind: &str, colour: &str, uuid: &str, remain: i32) -> Value {
    json!({"id": id.to_string(), "tray_type": kind, "tray_color": colour, "tray_uuid": uuid,
        "remain": remain, "tray_weight": "1000"})
}

const NO_CHIP: &str = "00000000000000000000000000000000";

/// A complete report of a printer that does nothing.
fn at_rest() -> Value {
    json!({
        "command": "push_status", "gcode_state": "IDLE", "stg_cur": -1, "print_error": 0, "hms": [],
        "spd_lvl": 2, "s_obj": [], "subtask_name": "", "ams_status": 0,
        "stat": "0", "aux": "1000", "cfg": "80000", "fun": "C100000000",
        "home_flag": 7,
        "lights_report": [{"node": "chamber_light", "mode": "off"}],
        "ipcam": {"rtsp_url": "rtsps://<printer>:322/streaming/live/1"},
        "ams": {"tray_exist_bits": "7", "ams": [{"id": "0", "info": "2103", "humidity_raw": "24",
            "temp": "29.0", "dry_time": 0, "tray": [
                tray(0, "PLA", "161616FF", "A1", 82),
                tray(1, "PLA", "F5F4F0FF", "A2", 52),
                tray(2, "PETG", "3468B2FF", NO_CHIP, -1),
                {"id": "3"},
            ]}]},
        "vir_slot": [{"id": "254", "tray_type": ""},
            {"id": "255", "tray_type": "PLA-S", "tray_color": "FFFFFFFF", "tray_uuid": NO_CHIP}],
        "device": {
            "extruder": {"state": 0x12, "info": [
                {"id": 0, "temp": 26, "snow": 0xFFFF, "info": 0},
                {"id": 1, "temp": 27, "snow": 1, "info": 2}]},
            "nozzle": {"info": [{"id": 0, "diameter": 0.4}, {"id": 1, "diameter": 0.4}]},
            "bed": {"info": {"temp": 25}}, "ctc": {"info": {"temp": 25}},
            "airduct": {"modeCur": 0, "parts": [{"id": 16, "state": 0}, {"id": 32, "state": 0}]},
        },
    })
}

fn failure(view: &View) -> Option<&Failure> {
    view.failed().map(|(_, failure)| failure)
}

// The example evening.

#[test]
fn the_whole_evening_reads_as_in_the_design() {
    let mut play = Play::at(17, 40);
    assert_eq!(play.screen(), Screen::Nothing);

    play.go_to(18, 5);
    play.press(Do::BedIsClear { yes: true })
        .expect("nothing prints");
    play.wait(2 * 60);
    let file = globe_trophy();
    play.press(start(&file, &[Source::Slot(2)]))
        .expect("nothing in the way");
    let Screen::GettingReady {
        step: Step::Copying,
        copied: Some(copied),
        ..
    } = play.screen()
    else {
        panic!("{:?}", play.screen());
    };
    assert_eq!((copied.done, copied.of), (0, 14_200_000));
    assert!(play.sent().is_empty(), "first the file, then the word");

    let number = play.view().job.expect("a print").number;
    play.copied(number);
    let sent = play.sent();
    assert_eq!(sent[0]["command"], "project_file");
    assert_eq!(sent[0]["url"], "ftp:///globe-trophy.gcode.3mf");
    assert_eq!(sent[0]["ams_mapping"], json!([1]));

    play.says(json!({"gcode_state": "PREPARE", "subtask_name": "globe-trophy", "stg_cur": 2, "layer_num": 0}));
    assert_eq!(play.view().doing, [], "the printer shows it");
    assert_eq!(
        play.view().bed_clear,
        None,
        "somebody has to look again before the next one"
    );
    play.go_to(18, 18);
    play.says(layer(2, 500, 1, 204));
    assert_eq!(play.screen(), Screen::Printing);

    play.go_to(21, 7);
    play.says(layer(431, 500, 87, 27));
    let job = play.view().job.expect("a print");
    assert_eq!(
        (job.layer, job.layers, job.percent),
        (Some(431), Some(500), Some(87))
    );
    assert_eq!(job.done_at, Some(at(21, 34).wall));
    assert_eq!(job.still_needs(Source::Slot(2)), Some(9));
    assert_eq!(play.told(), [""; 0]);

    play.go_to(21, 12);
    play.says(json!({"gcode_state": "PAUSE", "print_error": SPAGHETTI, "layer_num": 437}));
    let Screen::NeedsLook { message, since } = play.screen() else {
        panic!("{:?}", play.screen());
    };
    assert_eq!(
        (message.code.as_str(), since),
        ("0300 8003", at(21, 12).wall)
    );
    assert_eq!(
        message.text.as_deref(),
        Some("Spaghetti defects were detected.")
    );
    let alert = play.alerts().remove(0);
    assert_eq!(alert.title, "Paused: loose strands");
    assert_eq!(
        alert.text,
        "globe-trophy, layer 437 of 500. Look at the picture, then choose."
    );
    assert_eq!(
        (alert.kind, alert.priority, alert.picture, alert.opens),
        (Kind::Paused, 4, true, Route::Print)
    );

    play.go_to(21, 16);
    play.press(Do::Resume).expect("it is paused");
    assert_eq!(
        play.sent()[0]["err"],
        "03008003",
        "the printer wants to know which message was meant"
    );
    play.says(json!({"gcode_state": "RUNNING", "print_error": 0}));
    play.wait(2);
    assert_eq!(
        (play.screen(), play.view().doing),
        (Screen::Printing, vec![])
    );

    play.press(Do::TellMe {
        about: Wish::BedCool,
        on: true,
    })
    .expect("always possible");
    play.go_to(21, 38);
    play.says(heat([220, 0], [60, 0]));
    play.says(json!({"gcode_state": "FINISH", "layer_num": 500, "mc_percent": 100, "mc_remaining_time": 0}));
    let job = play.view().job.expect("the page stays");
    assert_eq!(
        (job.took(play.now.wall), job.paused, job.grams()),
        (Some(211), 4, Some(68))
    );
    let Screen::Finished {
        at: done,
        cool: false,
        cool_in: None,
    } = play.screen()
    else {
        panic!("{:?}", play.screen());
    };
    assert_eq!(done, at(21, 38).wall);
    let alert = play.alerts().remove(0);
    assert_eq!(
        (alert.title.as_str(), alert.text.as_str()),
        (
            "globe-trophy is finished",
            "3 h 31 min, 68 g. The bed is still 60°."
        )
    );

    play.go_to(21, 45);
    play.says(heat([60, 0], [41, 0]));
    play.wait(1);
    assert!(
        matches!(
            play.screen(),
            Screen::Finished {
                cool_in: Some(9..=11),
                ..
            }
        ),
        "{:?}",
        play.screen()
    );

    play.go_to(21, 48);
    play.says(heat([40, 0], [29, 0]));
    play.wait(1);
    assert_eq!(play.told(), ["The bed is cool"]);
    let view = play.view();
    assert_eq!(view.screen, Screen::Nothing, "the part comes off");
    assert_eq!(
        view.last.map(|last| (last.name, last.at)),
        Some(("globe-trophy".into(), at(21, 38).wall))
    );
    assert_eq!(view.wishes, []);

    assert_eq!(
        play.logged(),
        [
            "Bed marked as clear",
            "globe-trophy started",
            "Paused: loose strands",
            "Resumed",
            "globe-trophy finished",
        ]
    );
}

#[test]
fn the_cool_bed_and_the_wish_for_it_change_together() {
    let mut play = Play::at(18, 5);
    play.start(&globe_trophy(), &[Source::Slot(2)]);
    play.says(layer(500, 500, 99, 0));
    play.says(heat([220, 0], [60, 0]));
    play.press(Do::TellMe {
        about: Wish::BedCool,
        on: true,
    })
    .expect("always");
    play.says(json!({"gcode_state": "FINISH"}));
    assert_eq!(play.view().wishes, [Wish::BedCool]);
    assert_eq!(play.told(), ["globe-trophy is finished"]);

    // The first report after a reconnect can be just the state of the print.
    play.connect();
    play.says(json!({"gcode_state": "FINISH"}));
    play.wait(1);
    assert_eq!(play.view().wishes, [Wish::BedCool]);
    assert!(matches!(
        play.screen(),
        Screen::Finished { cool: false, .. }
    ));
    play.says(heat([200, 0], [60, 0]));
    assert_eq!(play.view().wishes, [Wish::BedCool]);
    assert!(play.told().is_empty());

    play.says(heat([40, 0], [29, 0]));
    // At once, and not only with the next second.
    let view = play.view();
    assert!(
        matches!(view.screen, Screen::Finished { cool: true, .. }),
        "{:?}",
        view.screen
    );
    assert_eq!(view.wishes, []);
    assert_eq!(play.told(), ["The bed is cool"]);
}

#[test]
fn the_second_print_of_the_evening_says_when_it_will_be_done() {
    let mut play = Play::at(22, 9);
    play.start(
        &hinge_bracket(),
        &[Source::Slot(1), Source::Outside(Side::Right)],
    );
    play.go_to(22, 12);
    let Screen::GettingReady {
        starts_in,
        step: Step::Heating,
        ..
    } = play.screen()
    else {
        panic!("{:?}", play.screen());
    };
    assert_eq!(starts_in, Some(8));
    let job = play.view().job.expect("a print");
    assert_eq!(job.done_at, Some(at(24, 12).wall));
    assert_eq!(
        job.needs,
        [(Source::Slot(1), 41), (Source::Outside(Side::Right), 5)]
    );
}

// Which page Print shows.

fn alarm() -> Reading {
    Reading {
        at: at(21, 9).wall,
        rules: true,
        wifi: false,
        joined: false,
        got_past: 3,
        off: Some(Off {
            at: at(21, 9).wall,
            packets: 3,
            home: 0,
            internet: 3,
        }),
        ..Reading::default()
    }
}

#[test]
fn an_alarm_of_the_guard_comes_before_everything_else() {
    let mut play = Play::printing();
    play.go_to(21, 9);
    play.console.guard(play.now, &alarm());
    play.collect();
    assert_eq!(
        play.screen(),
        Screen::Guard {
            since: at(21, 9).wall
        }
    );
    let alert = play.alerts().remove(0);
    assert_eq!(
        (
            alert.title.as_str(),
            alert.text.as_str(),
            alert.priority,
            alert.opens
        ),
        (
            "The guard needs a look",
            "3 packets got past the first wall. The printer’s Wi-Fi is off.",
            5,
            Route::Log
        )
    );
    play.silence(20 * 60);
    assert_eq!(
        play.screen(),
        Screen::Guard {
            since: at(21, 9).wall
        },
        "also when the printer is silent, which it has to be"
    );
    assert_eq!(play.told(), [""; 0], "one alarm is one message");
    play.console.guard(play.now, &alarm());
    play.collect();
    assert_eq!(play.logged(), ["Wi-Fi switched off"], "written once");
}

#[test]
fn no_answer_comes_before_a_pause() {
    let mut play = Play::printing();
    play.says(json!({"gcode_state": "PAUSE", "print_error": SPAGHETTI}));
    assert!(matches!(play.screen(), Screen::NeedsLook { .. }));
    let since = play.now.wall;
    play.silence(29);
    assert!(matches!(play.screen(), Screen::NeedsLook { .. }));
    play.silence(1);
    assert_eq!(play.screen(), Screen::NoAnswer { since });
}

#[test]
fn each_pause_opens_its_page() {
    let paused = |code: u32| {
        let mut play = Play::printing();
        play.says(json!({"gcode_state": "PAUSE", "print_error": code}));
        play.wait(4);
        play.screen()
    };
    for code in [0x0700_8011, 0x0300_8004] {
        assert!(
            matches!(
                paused(code),
                Screen::RanOut {
                    from: Source::Slot(2),
                    ..
                }
            ),
            "{code:X}"
        );
    }
    assert!(matches!(
        paused(0x07FF_8011),
        Screen::RanOut {
            from: Source::Outside(Side::Right),
            ..
        }
    ));
    assert!(matches!(
        paused(0x07FE_8011),
        Screen::RanOut {
            from: Source::Outside(Side::Left),
            ..
        }
    ));
    assert!(
        matches!(paused(0), Screen::Paused { .. }),
        "a pause without a message is one by hand"
    );
    assert!(
        matches!(paused(0x0300_8001), Screen::Paused { .. }),
        "and so is this message"
    );
    assert!(matches!(paused(0x0300_800F), Screen::NeedsLook { .. }));
    assert!(
        matches!(paused(0x0500_1234), Screen::NeedsLook { .. }),
        "a message that nobody knows"
    );
}

#[test]
fn a_print_that_was_stopped_says_why_only_if_there_is_a_reason() {
    let mut play = Play::printing();
    play.says(heat([220, 0], [60, 0]));
    play.press(Do::Stop).expect("it prints");
    play.says(json!({"gcode_state": "FAILED", "print_error": 0x0300_400C}));
    assert_eq!(
        play.screen(),
        Screen::Stopped {
            at: play.now.wall,
            message: None
        }
    );
    assert_eq!(play.told(), [""; 0], "the owner knows that already");
    assert_eq!(play.logged(), ["globe-trophy stopped"]);

    let mut play = Play::printing();
    play.says(heat([220, 0], [60, 0]));
    play.says(json!({"gcode_state": "FAILED", "print_error": 0x0300_800F}));
    let Screen::Stopped {
        message: Some(message),
        ..
    } = play.screen()
    else {
        panic!("{:?}", play.screen());
    };
    assert_eq!(message.code, "0300 800F");
    let alert = play.alerts().remove(0);
    assert_eq!(
        (alert.title.as_str(), alert.text.as_str()),
        (
            "globe-trophy stopped",
            "The printer stopped it at layer 431 of 500. The door is open."
        )
    );
}

#[test]
fn getting_ready_walks_down_its_four_lines_and_never_back() {
    let mut play = Play::at(22, 9);
    play.start(
        &hinge_bracket(),
        &[Source::Slot(1), Source::Outside(Side::Right)],
    );
    let mut step = |report: Value| {
        play.wait(1);
        play.says(report);
        match play.screen() {
            Screen::GettingReady { step, .. } => Some(step),
            Screen::Printing => None,
            other => panic!("{other:?}"),
        }
    };
    let stage = |n: i32| json!({"gcode_state": "RUNNING", "stg_cur": n});
    assert_eq!(step(stage(2)), Some(Step::Heating));
    assert_eq!(step(stage(1)), Some(Step::Levelling));
    assert_eq!(
        step(stage(2)),
        Some(Step::Levelling),
        "the bed is heated once more"
    );
    assert_eq!(
        step(stage(999)),
        Some(Step::Levelling),
        "a number that nobody knows changes nothing"
    );
    assert_eq!(step(stage(51)), Some(Step::FirstLayer));
    assert_eq!(step(layer(1, 200, 0, 111)), Some(Step::FirstLayer));
    assert_eq!(
        step(layer(2, 200, 1, 110)),
        None,
        "from layer 2 on it prints"
    );
    assert_eq!(
        step(stage(4)),
        None,
        "a change of filament is part of printing"
    );
}

/// What this printer does before it draws, in the order of the maker's own start sequence for it.
const GETS_READY: [i32; 19] = [
    29, 2, 13, 74, 11, 73, 75, 4, 8, 58, 14, 49, 54, 1, 3, 39, 255, 51, 0,
];

#[test]
fn getting_ready_follows_the_order_of_this_printer() {
    let lines = |level_bed: bool| {
        let mut play = Play::at(22, 9);
        let file = hinge_bracket();
        let spools = [Source::Slot(1), Source::Outside(Side::Right)];
        play.press(Do::BedIsClear { yes: true })
            .expect("nothing prints");
        let Do::Start {
            file: id,
            spools,
            flow_test,
            timelapse,
            ..
        } = start(&file, &spools)
        else {
            unreachable!("it is a start");
        };
        play.press(Do::Start {
            file: id,
            spools,
            level_bed,
            flow_test,
            timelapse,
        })
        .expect("nothing in the way");
        let number = play.view().job.expect("a print").number;
        play.copied(number);
        play.says(json!({"gcode_state": "PREPARE", "subtask_name": file.name, "layer_num": 0}));
        GETS_READY.map(|stage| {
            play.wait(1);
            play.says(json!({"gcode_state": "RUNNING", "stg_cur": stage}));
            match play.screen() {
                Screen::GettingReady { step, .. } => step,
                other => panic!("{stage}: {other:?}"),
            }
        })
    };
    let with = |levelling: Step| {
        let mut all = [Step::Heating; 19];
        all[13..16].fill(levelling);
        all[16..].fill(Step::FirstLayer);
        all
    };
    assert_eq!(lines(true), with(Step::Levelling));
    assert_eq!(
        lines(false),
        with(Step::Heating),
        "the line about levelling is not on the page"
    );
}

#[test]
fn the_numbers_of_the_print_before_do_not_count_for_the_next_one() {
    let mut play = Play::printing();
    play.says(json!({"gcode_state": "FINISH", "layer_num": 500, "mc_percent": 100}));
    play.go_to(22, 9);
    let number = play.begin(
        &hinge_bracket(),
        &[Source::Slot(1), Source::Outside(Side::Right)],
    );
    play.copied(number);
    // The printer still names the old layer for a moment, and has not said yet what it is doing.
    for nothing in [-1, 255, 0] {
        play.says(
            json!({"gcode_state": "RUNNING", "stg_cur": nothing, "subtask_name": "hinge-bracket"}),
        );
        assert!(
            matches!(
                play.screen(),
                Screen::GettingReady {
                    step: Step::Heating,
                    ..
                }
            ),
            "{:?}",
            play.screen()
        );
    }
    let layer = |play: &Play| play.view().job.and_then(|job| job.layer);
    assert_eq!(layer(&play), None);
    play.says(json!({"layer_num": 0, "mc_percent": 0}));
    assert_eq!(layer(&play), Some(0));
}

// Presses.

#[test]
fn a_pause_that_is_not_followed_fails_after_20_seconds_and_never_says_paused() {
    let mut play = Play::printing();
    let id = play.press(Do::Pause).expect("it prints");
    let sent = play.sent();
    assert_eq!(sent[0]["command"], "pause");
    let reply =
        json!({"command": "pause", "sequence_id": sent[0]["sequence_id"], "result": "success"});
    play.says(reply);
    for _ in 0..19 {
        play.wait(1);
        let view = play.view();
        assert_eq!(view.screen, Screen::Printing);
        assert_eq!(view.doing[0].id, id);
        assert_eq!(failure(&view), None);
    }
    play.asked("pushall");
    play.wait(1);
    assert!(play.asked("pushall"), "one complete report decides");
    play.says(layer(431, 500, 87, 27));
    assert_eq!(failure(&play.view()), None, "this was only a part of one");
    let mut complete = layer(431, 500, 87, 27);
    complete["command"] = "push_status".into();
    complete["msg"] = 0.into();
    play.says(complete);
    assert_eq!(failure(&play.view()), Some(&Failure::NoEffect));
    assert_eq!(play.screen(), Screen::Printing);

    play.press(Do::Pause).expect("it can be pressed again");
    assert_eq!(
        failure(&play.view()),
        None,
        "the old failure goes away with the next press"
    );
    play.says(json!({"gcode_state": "PAUSE"}));
    play.wait(1);
    assert_eq!(play.view().doing.len(), 0);
    assert!(matches!(play.screen(), Screen::Paused { .. }));
}

#[test]
fn a_press_fails_as_well_when_the_complete_report_never_comes() {
    let mut play = Play::printing();
    play.press(Do::Pause).expect("it prints");
    play.answers();
    play.wait(24);
    assert_eq!(failure(&play.view()), None);
    play.wait(1);
    assert_eq!(failure(&play.view()), Some(&Failure::NoEffect));
}

#[test]
fn the_way_home_ends_when_the_head_has_arrived() {
    let mut play = Play::at(18, 0);
    play.press(Do::Home).expect("nothing prints");
    play.answers();
    play.wait(1);
    assert_eq!(
        play.view().doing.len(),
        1,
        "it knew before where its head is, and has not set off yet"
    );
    play.says(json!({"home_flag": 0}));
    play.wait(25);
    assert_eq!(play.view().doing.len(), 1, "it is on its way");
    play.says(json!({"home_flag": 7}));
    assert_eq!(play.view().doing.len(), 0);

    let mut play = Play::at(18, 0);
    play.press(Do::Home).expect("nothing prints");
    play.answers();
    play.wait(6);
    assert_eq!(
        play.view().doing.len(),
        0,
        "a printer that says nothing about it is taken at its word"
    );

    let mut play = Play::at(18, 0);
    play.press(Do::Home).expect("nothing prints");
    play.wait(100);
    assert_eq!(
        failure(&play.view()),
        Some(&Failure::NoEffect),
        "neither an answer nor a movement"
    );
}

#[test]
fn a_chip_is_read_again_and_not_only_asked_for() {
    let mut play = Play::at(18, 0);
    play.says(json!({"ams": {"tray_read_done_bits": "7"}}));
    play.press(Do::ReadChip { slot: 1 })
        .expect("nothing prints");
    play.answers();
    play.wait(1);
    assert_eq!(play.view().doing.len(), 1, "it was read once before");
    play.says(json!({"ams": {"tray_read_done_bits": "6"}}));
    play.wait(20);
    assert_eq!(play.view().doing.len(), 1);
    play.says(json!({"ams": {"tray_read_done_bits": "7"}}));
    assert_eq!(play.view().doing.len(), 0);
}

#[test]
fn a_press_belongs_to_the_print_it_was_meant_for() {
    let mut play = Play::printing();
    let old = play.view().press(Do::Pause);
    play.says(json!({"gcode_state": "FINISH"}));
    play.go_to(22, 9);
    play.start(
        &hinge_bracket(),
        &[Source::Slot(1), Source::Outside(Side::Right)],
    );
    play.says(layer(2, 200, 1, 110));
    play.sent();
    let lock = play.press_from(old).expect_err("print 41 is over");
    assert_eq!(lock.why, Why::OldPage);
    assert!(play.sent().is_empty());
}

#[test]
fn pressing_twice_sends_once_except_for_steps() {
    let mut play = Play::printing();
    let first = play.press(Do::Pause);
    assert_eq!(play.press(Do::Pause), first);
    assert_eq!(play.sent().len(), 1);

    let mut play = Play::at(18, 0);
    for _ in 0..2 {
        play.press(Do::Move {
            axis: spool_core::view::Axis::X,
            mm: 10,
        })
        .expect("nothing prints");
    }
    assert_eq!(play.sent().len(), 2, "each step counts");
}

#[test]
fn the_last_position_of_a_scale_is_the_one_that_counts() {
    let mut play = Play::at(18, 0);
    for to in [200, 210, 220] {
        play.press(Do::Heat {
            what: Heater::Left,
            to: Some(to),
        })
        .expect("allowed");
    }
    let doing = play.view().doing;
    assert_eq!(doing.len(), 1);
    play.says(heat([30, 200], [25, 0]));
    play.wait(2);
    assert_eq!(
        play.view().doing.len(),
        1,
        "200 was meant for a moment only"
    );
    play.says(heat([32, 220], [25, 0]));
    assert_eq!(play.view().doing.len(), 0);
}

#[test]
fn a_refusal_ends_the_wait_at_once_and_gives_its_reason() {
    let mut play = Play::at(18, 0);
    play.press(Do::Heat {
        what: Heater::Chamber,
        to: Some(45),
    })
    .expect("allowed here");
    let sequence = play.sent()[0]["sequence_id"].clone();
    play.says(
        json!({"command": "set_ctt", "sequence_id": sequence, "result": "fail", "errno": -2}),
    );
    assert_eq!(failure(&play.view()), Some(&Failure::ChamberStaysOff));
    play.wait(11 * 60);
    assert_eq!(
        play.view().doing.len(),
        0,
        "after a while nobody needs to read that"
    );
}

#[test]
fn a_missing_second_lamp_is_no_failure() {
    let mut play = Play::at(18, 0);
    play.press(Do::Light { on: true }).expect("always possible");
    let sent = play.sent();
    assert_eq!(sent.len(), 2);
    let system = json!({"system": {"command": "ledctrl", "sequence_id": sent[1]["sequence_id"], "result": "fail"}});
    play.console
        .report(play.now, &system.to_string())
        .expect("a reply");
    assert_eq!(failure(&play.view()), None);
    play.says(json!({"lights_report": [{"node": "chamber_light", "mode": "on"}]}));
    play.wait(2);
    assert_eq!(
        (play.view().light, play.view().doing.len()),
        (Some(true), 0)
    );
}

#[test]
fn a_start_without_the_tick_does_not_even_copy_the_file() {
    let mut play = Play::at(18, 0);
    let lock = play
        .press(start(&globe_trophy(), &[Source::Slot(2)]))
        .expect_err("nobody has looked");
    assert_eq!(lock.why, Why::BedNotClear);
    assert!(
        play.orders
            .iter()
            .all(|order| !matches!(order, Order::Copy { .. }))
    );
}

#[test]
fn a_copy_that_breaks_off_starts_nothing() {
    let mut play = Play::at(18, 5);
    let number = play.begin(&globe_trophy(), &[Source::Slot(2)]);
    play.console.copying(play.now, number, 6_100_000);
    let Screen::GettingReady {
        copied: Some(copied),
        ..
    } = play.screen()
    else {
        panic!("{:?}", play.screen());
    };
    assert_eq!(copied.done, 6_100_000);
    play.console.copy_broke(play.now, number, 6_100_000);
    play.collect();
    let view = play.view();
    assert_eq!(view.screen, Screen::Nothing);
    assert_eq!(
        failure(&view),
        Some(&Failure::CopyingStopped {
            done: 6_100_000,
            of: 14_200_000
        })
    );
    assert!(
        view.bed_clear.is_some(),
        "nothing was printed, so the bed is still clear"
    );
    assert!(play.sent().is_empty());
}

#[test]
fn stop_while_the_file_is_copied_is_all_there_is_to_do() {
    let mut play = Play::at(18, 5);
    play.begin(&globe_trophy(), &[Source::Slot(2)]);
    play.press(Do::Stop).expect("a start can be stopped");
    assert_eq!(
        (play.screen(), play.view().doing.len()),
        (Screen::Nothing, 0)
    );
    assert!(
        play.orders
            .iter()
            .any(|order| matches!(order, Order::StopCopying))
    );
    assert!(play.sent().is_empty());
}

#[test]
fn stop_right_after_the_start_reaches_the_printer_twice() {
    let mut play = Play::at(18, 5);
    let number = play.begin(&globe_trophy(), &[Source::Slot(2)]);
    play.copied(number);
    play.sent();
    play.press(Do::Stop).expect("a start can be stopped");
    assert_eq!(play.sent()[0]["command"], "stop");
    play.wait(2);
    assert_eq!(
        play.view().waits_for(|what| *what == Do::Stop).map(|_| ()),
        Some(()),
        "idle does not mean stopped yet"
    );
    play.says(json!({"gcode_state": "PREPARE", "subtask_name": "globe-trophy"}));
    assert_eq!(
        play.sent()[0]["command"],
        "stop",
        "the printer had not begun when it heard it first"
    );
    play.says(json!({"gcode_state": "FAILED", "print_error": 0x0300_400C}));
    play.wait(1);
    assert!(play.view().waits_for(|what| *what == Do::Stop).is_none());
}

#[test]
fn a_start_that_the_printer_ignores_goes_back_to_what_was_there() {
    let mut play = Play::at(18, 5);
    let number = play.begin(&globe_trophy(), &[Source::Slot(2)]);
    play.wait(120);
    assert!(
        matches!(play.screen(), Screen::GettingReady { .. }),
        "a slow copy is no failure"
    );
    play.copied(number);
    play.wait(36);
    let view = play.view();
    assert_eq!(view.screen, Screen::Nothing);
    assert_eq!(failure(&view), Some(&Failure::NoEffect));
    assert_eq!(
        play.logged(),
        ["Bed marked as clear"],
        "nothing was started"
    );

    // Nothing was printed either, so Start can be pressed again at once.
    assert!(view.bed_clear.is_some());
    play.press(start(&globe_trophy(), &[Source::Slot(2)]))
        .expect("the bed is still clear");
}

#[test]
fn a_print_from_the_printers_own_screen_takes_the_tick_away() {
    let mut play = Play::at(18, 5);
    play.press(Do::BedIsClear { yes: true })
        .expect("nothing prints");
    play.says(begins("cable-clip"));
    assert_eq!(play.view().bed_clear, None, "there is a part on it now");
}

#[test]
fn the_tick_goes_when_nobody_can_see_what_the_printer_does() {
    let tick = Do::BedIsClear { yes: true };
    let life = json!({"command": "push_status"});
    let mut play = Play::at(18, 5);
    play.press(tick.clone()).expect("nothing prints");
    play.silence(29);
    play.says(life.clone());
    assert!(
        play.view().bed_clear.is_some(),
        "nothing is printed in so short a time"
    );
    play.silence(30);
    assert_eq!(play.view().bed_clear, None);
    play.says(life.clone());
    assert_eq!(play.view().bed_clear, None, "nobody knows what happened");

    play.press(tick).expect("nothing prints");
    play.now = play.now.later(30_000);
    play.says(life);
    assert_eq!(
        play.view().bed_clear,
        None,
        "also when the printer is back before anybody has noticed"
    );
    assert_eq!(
        play.logged(),
        ["Bed marked as clear", "Bed marked as clear"]
    );
}

#[test]
fn a_start_looks_at_everything_again_before_the_printer_is_told() {
    let file = globe_trophy();
    let locked = |play: &mut Play, number| {
        play.copied(number);
        assert_eq!(play.sent(), Vec::<Value>::new());
        match failure(&play.view()) {
            Some(Failure::Locked { why }) => why.clone(),
            other => panic!("{other:?}"),
        }
    };
    let mut play = Play::at(18, 5);
    let number = play.begin(&file, &[Source::Slot(2)]);
    play.silence(30);
    play.says(json!({"command": "push_status"}));
    assert_eq!(locked(&mut play, number), Why::BedNotClear);
    assert_eq!(play.screen(), Screen::Nothing);

    let number = play.begin(&file, &[Source::Slot(2)]);
    play.says(json!({"stat": format!("{:X}", 1 << 23)}));
    assert_eq!(locked(&mut play, number), Why::DoorOpen);

    play.says(json!({"stat": "0"}));
    let number = play.begin(&file, &[Source::Slot(2)]);
    play.silence(30);
    assert_eq!(locked(&mut play, number), Why::NoAnswer);

    play.says(json!({"command": "push_status"}));
    let number = play.begin(&file, &[Source::Slot(2)]);
    play.wait(120);
    play.copied(number);
    assert_eq!(play.sent()[0]["command"], "project_file");
}

/// The printer was told to print `globe-trophy` and did nothing for so long that the app has said so.
fn given_up() -> Play {
    let mut play = Play::at(18, 5);
    let number = play.begin(&globe_trophy(), &[Source::Slot(2)]);
    play.copied(number);
    play.wait(36);
    assert_eq!(failure(&play.view()), Some(&Failure::NoEffect));
    play.orders.clear();
    play
}

fn begins(name: &str) -> Value {
    json!({"gcode_state": "PREPARE", "subtask_name": name})
}

#[test]
fn a_start_that_works_late_is_still_ours() {
    let is_ours = |play: &mut Play| {
        let view = play.view();
        assert_eq!((view.failed(), view.bed_clear), (None, None));
        let job = view.job.expect("a print");
        assert_eq!(
            (job.file, job.needs, job.timelapse),
            (
                Some(globe_trophy().id),
                vec![(Source::Slot(2), 68)],
                Some(false)
            )
        );
        let events = play.events();
        let [
            Event {
                at,
                by: Who::You,
                what: What::Started { number, .. },
            },
        ] = &events[..]
        else {
            panic!("{events:?}");
        };
        assert_eq!((Some(*at), *number), (job.started, job.number));
        assert_eq!(play.sent(), Vec::<Value>::new());
    };
    let mut play = given_up();
    play.wait(60);
    play.says(begins("globe-trophy"));
    is_ours(&mut play);

    let mut play = given_up();
    play.says(json!({"gcode_state": "PREPARE"}));
    play.wait(2);
    play.says(json!({"subtask_name": "globe-trophy"}));
    is_ours(&mut play);
}

#[test]
fn the_name_of_the_print_before_is_no_proof_yet() {
    let again = || {
        let mut play = Play::at(18, 5);
        play.start(&globe_trophy(), &[Source::Slot(2)]);
        play.says(json!({"gcode_state": "FINISH"}));
        let number = play.begin(&globe_trophy(), &[Source::Slot(2)]);
        play.copied(number);
        play.press(Do::Stop).expect("a start can be stopped");
        play.wait(37);
        play.orders.clear();
        play.says(json!({"gcode_state": "PREPARE"}));
        play.wait(2);
        assert_eq!(play.sent(), Vec::<Value>::new());
        play
    };
    let mut play = again();
    play.says(json!({"subtask_name": "from-elsewhere"}));
    play.wait(10);
    assert_eq!(play.sent(), Vec::<Value>::new(), "this one is not ours");
    assert_eq!(play.logged(), ["from-elsewhere started"]);

    let mut play = again();
    play.wait(4);
    assert_eq!(play.sent()[0]["command"], "stop");
    assert_eq!(play.logged(), ["globe-trophy started"]);
}

#[test]
fn a_start_that_was_called_off_and_works_late_is_stopped() {
    let mut play = Play::at(18, 5);
    let number = play.begin(&globe_trophy(), &[Source::Slot(2)]);
    play.copied(number);
    play.press(Do::Stop).expect("a start can be stopped");
    play.wait(37);
    let view = play.view();
    assert_eq!(
        (view.screen, view.doing),
        (Screen::Nothing, vec![]),
        "that it did not work is no news"
    );
    assert_eq!(play.told(), [""; 0]);
    play.orders.clear();

    play.wait(60);
    play.says(begins("globe-trophy"));
    assert_eq!(play.sent()[0]["command"], "stop");
    assert!(play.view().waits_for(|what| *what == Do::Stop).is_some());
    play.says(json!({"gcode_state": "FAILED", "print_error": 0x0300_400C}));
    play.wait(1);
    assert_eq!(play.view().doing, []);
    let by: Vec<Who> = play.events().into_iter().map(|event| event.by).collect();
    assert_eq!(by, [Who::You, Who::You], "started and stopped");
}

#[test]
fn a_print_from_the_printers_own_screen_is_no_start_from_long_ago() {
    let mut play = Play::at(18, 5);
    let number = play.begin(&globe_trophy(), &[Source::Slot(2)]);
    play.copied(number);
    play.press(Do::Stop).expect("a start can be stopped");
    play.wait(37 + 2 * 60);
    play.orders.clear();
    play.says(begins("globe-trophy"));
    play.wait(6);
    assert_eq!(play.sent(), Vec::<Value>::new());
    assert_eq!(play.events()[0].by, Who::Printer);
}

#[test]
fn a_start_that_did_not_work_is_over_once_another_one_does() {
    let mut play = given_up();
    play.start(
        &hinge_bracket(),
        &[Source::Slot(1), Source::Outside(Side::Right)],
    );
    play.says(json!({"gcode_state": "FAILED", "print_error": 0x0300_400C}));
    play.wait(10);
    play.orders.clear();
    // The printer does what it hears in turn, so it would have begun with this one before.
    play.says(begins("globe-trophy"));
    play.wait(6);
    assert_eq!(play.events()[0].by, Who::Printer);
}

#[test]
fn nobody_has_to_read_about_a_failed_start_while_something_prints() {
    let mut play = given_up();
    play.says(begins("from-elsewhere"));
    assert_eq!(play.view().doing, []);
    assert_eq!(play.view().job.expect("a print").name, "from-elsewhere");
}

#[test]
fn a_copy_ends_when_the_printer_begins_with_something_else() {
    let hinge = hinge_bracket();
    let spools = [Source::Slot(1), Source::Outside(Side::Right)];
    let mut play = given_up();
    let number = play.begin(&hinge, &spools);
    play.says(begins("globe-trophy"));
    assert!(play.orders.contains(&Order::StopCopying));
    play.copied(number);
    assert_eq!(play.sent(), Vec::<Value>::new());
    let view = play.view();
    assert_eq!(
        view.failed(),
        Some((&start(&hinge, &spools), &Failure::OtherPrint))
    );
    assert_eq!(view.job.expect("a print").name, "globe-trophy");
    let started = play.events().pop().map(|event| event.by);
    assert_eq!(started, Some(Who::You), "it is the start from before");

    // With the same file, what was asked for happens.
    let mut play = given_up();
    play.begin(&globe_trophy(), &[Source::Slot(2)]);
    play.says(begins("globe-trophy"));
    assert_eq!(play.view().doing, []);
    assert_eq!(play.told(), [""; 0]);

    // Unless somebody has chosen it at the printer. Nobody knows with which spools.
    let mut play = Play::at(18, 5);
    play.begin(&globe_trophy(), &[Source::Slot(2)]);
    play.says(begins("globe-trophy"));
    assert_eq!(failure(&play.view()), Some(&Failure::OtherPrint));
    assert_eq!(play.told(), ["globe-trophy hasn’t started"]);
}

#[test]
fn a_start_that_works_late_answers_the_second_press_too() {
    let trophy = globe_trophy();
    // The first name in the report is still that of the print before.
    let mut play = Play::at(18, 5);
    play.start(&cable_clips(), &[Source::Slot(3)]);
    play.says(json!({"gcode_state": "FINISH"}));
    let number = play.begin(&trophy, &[Source::Slot(2)]);
    play.copied(number);
    play.wait(36);
    play.begin(&trophy, &[Source::Slot(2)]);
    play.says(json!({"gcode_state": "PREPARE"}));
    play.wait(2);
    play.says(json!({"subtask_name": "globe-trophy"}));
    let view = play.view();
    assert_eq!(
        (view.doing, view.job.expect("a print").file),
        (vec![], Some(trophy.id.clone()))
    );

    // Nobody is told that it has not started, also when the last alert of that kind was long ago.
    let mut play = Play::at(18, 5);
    let number = play.begin(&trophy, &[Source::Slot(2)]);
    play.console.copy_broke(play.now, number, 0);
    play.wait(9 * 60);
    let number = play.begin(&trophy, &[Source::Slot(2)]);
    play.copied(number);
    play.wait(36);
    assert_eq!(
        play.told().len(),
        1,
        "the second one came too soon after the first"
    );
    play.wait(60);
    play.begin(&trophy, &[Source::Slot(2)]);
    play.says(begins("globe-trophy"));
    assert_eq!((play.view().doing, play.told()), (vec![], vec![]));
}

#[test]
fn a_start_that_fails_tells_the_phone() {
    let mut play = Play::at(18, 5);
    let number = play.begin(&globe_trophy(), &[Source::Slot(2)]);
    play.console.copy_broke(play.now, number, 6_100_000);
    play.collect();
    let alerts = play.alerts();
    let [alert] = &alerts[..] else {
        panic!("{alerts:?}");
    };
    assert_eq!(
        (alert.kind, alert.title.as_str(), alert.text.as_str()),
        (
            Kind::NotStarted,
            "globe-trophy hasn’t started",
            "The file didn’t reach the printer. Copying stopped at 6.1 of 14.2 MB."
        )
    );
}

#[test]
fn a_start_that_fails_does_not_bring_back_the_page_of_the_last_print() {
    let mut play = Play::at(18, 5);
    play.start(&globe_trophy(), &[Source::Slot(2)]);
    play.says(layer(500, 500, 99, 0));
    play.says(heat([220, 0], [60, 0]));
    play.says(json!({"gcode_state": "FINISH"}));
    play.press(Do::TellMe {
        about: Wish::BedCool,
        on: true,
    })
    .expect("always");
    assert!(matches!(play.screen(), Screen::Finished { .. }));
    play.begin(
        &hinge_bracket(),
        &[Source::Slot(1), Source::Outside(Side::Right)],
    );
    play.press(Do::Stop).expect("a start can be stopped");
    let view = play.view();
    assert_eq!(
        (view.screen, view.wishes),
        (Screen::Nothing, vec![]),
        "its part is off the bed"
    );
    assert_eq!(view.last.map(|last| last.name), Some("globe-trophy".into()));
}

#[test]
fn a_part_that_is_left_out_has_its_number_on_the_page_in_the_log() {
    let mut play = Play::at(18, 5);
    play.start(&cable_clips(), &[Source::Slot(3)]);
    play.says(layer(38, 90, 46, 26));
    play.orders.clear();
    play.press(Do::Skip { part: 219 }).expect("one of six");
    assert_eq!(play.sent()[0]["obj_list"], json!([219]));
    play.wait(1);
    play.says(json!({"s_obj": [219]}));
    let job = play.view().job.expect("a print");
    assert_eq!((job.parts.len(), job.skipped), (6, vec![219]));
    assert_eq!(play.logged(), ["Part 3 left out"]);
}

#[test]
fn the_wifi_comes_back_only_with_its_rules() {
    let mut play = Play::printing();
    play.now = at(21, 9);
    play.console.guard(play.now, &alarm());
    play.press(Do::WifiOn).expect("it is off");
    assert!(
        play.orders
            .iter()
            .any(|order| matches!(order, Order::WifiOn))
    );
    play.silence(10);
    let mut reading = Reading {
        at: play.now.wall,
        rules: false,
        ..alarm()
    };
    play.console.guard(play.now, &reading);
    assert_eq!(failure(&play.view()), Some(&Failure::RulesMissing));

    play.press(Do::WifiOn).expect("once more");
    play.silence(10);
    reading = Reading {
        at: play.now.wall,
        rules: true,
        wifi: true,
        off: None,
        ..alarm()
    };
    play.console.guard(play.now, &reading);
    play.collect();
    assert_eq!(play.view().doing.len(), 0);
    assert_eq!(
        play.logged(),
        ["Wi-Fi switched off", "Wi-Fi switched on again"]
    );
}

#[test]
fn a_test_alert_says_whether_it_could_be_sent() {
    let mut play = Play::at(18, 0);
    let id = play.press(Do::TestAlert).expect("always possible");
    assert!(
        play.orders
            .iter()
            .any(|order| matches!(order, Order::Alert { press: Some(press), .. } if *press == id))
    );
    play.console.alert_was_sent(play.now, id, false);
    assert_eq!(failure(&play.view()), Some(&Failure::AlertNotSent));
    let id = play.press(Do::TestAlert).expect("always possible");
    play.console.alert_was_sent(play.now, id, true);
    assert_eq!(play.view().doing.len(), 0);
}

// The connection.

#[test]
fn a_silent_printer_is_asked_then_left_then_missed() {
    let mut play = Play::printing();
    play.asked("get_version");
    play.silence(9);
    assert!(!play.asked("get_version"));
    play.silence(1);
    assert!(
        play.asked("get_version"),
        "a small question after 10 seconds"
    );
    play.silence(19);
    assert!(!play.orders.contains(&Order::Reconnect));
    play.silence(1);
    assert!(
        play.orders.contains(&Order::Reconnect),
        "a new connection after 30"
    );
    play.console.lost(play.now);
    play.silence(4 * 60);
    assert_eq!(play.told(), [""; 0]);
    play.silence(60);
    let alert = play.alerts().remove(0);
    assert_eq!(
        (alert.title.as_str(), alert.text.as_str()),
        (
            "The printer isn’t answering",
            "For 5 minutes. It was at layer 431 of 500."
        )
    );
    play.silence(60 * 60);
    assert_eq!(play.told(), [""; 0], "once for each silence");

    play.connect();
    play.says(json!({"gcode_state": "RUNNING", "subtask_name": "globe-trophy", "layer_num": 470, "total_layer_num": 500}));
    let job = play.view().job.expect("still the same print");
    assert_eq!(
        (play.screen(), job.started),
        (Screen::Printing, Some(at(18, 7).wall))
    );
}

#[test]
fn a_silent_printer_that_does_nothing_is_nobodys_worry() {
    let mut play = Play::at(18, 0);
    play.silence(10 * 60);
    assert!(matches!(play.screen(), Screen::NoAnswer { .. }));
    assert_eq!(play.told(), [""; 0]);
}

/// A laptop that was closed for half an hour.
#[test]
fn a_computer_that_was_asleep_does_not_blame_the_printer() {
    let mut play = Play::printing();
    play.now = play.now.later(30 * 60_000);
    play.silence(1);
    assert!(
        matches!(play.screen(), Screen::NoAnswer { .. }),
        "what it knows is old, so nobody presses anything on it"
    );
    play.silence(5 * 60 - 1);
    assert_eq!(play.told(), [""; 0]);
    play.silence(1);
    assert_eq!(play.told(), ["The printer isn’t answering"]);
}

#[test]
fn a_restart_during_a_print_keeps_its_number_its_start_and_its_pauses() {
    let mut play = Play::at(18, 7);
    play.start(&globe_trophy(), &[Source::Slot(2)]);
    play.go_to(18, 18);
    play.says(layer(2, 500, 1, 204));
    play.go_to(21, 12);
    play.says(json!({"gcode_state": "PAUSE", "print_error": SPAGHETTI, "layer_num": 437}));
    let events = play.events();

    let mut again = Play::silent(Memory::read(&events), at(21, 14));
    assert!(
        !again.console.is_settled(),
        "the phone knows more for a moment"
    );
    again.connect();
    again.says(at_rest_but(json!({"gcode_state": "PAUSE", "print_error": SPAGHETTI,
        "subtask_name": "globe-trophy", "layer_num": 437, "total_layer_num": 500, "mc_percent": 88})));
    assert!(again.console.is_settled());
    let view = again.view();
    let Screen::NeedsLook { since, .. } = view.screen else {
        panic!("{:?}", view.screen);
    };
    assert_eq!(since, at(21, 12).wall);
    let job = view.job.expect("the print");
    assert_eq!(
        (job.number, job.started, job.paused),
        (1, Some(at(18, 7).wall), 2)
    );
    assert_eq!(
        job.needs,
        [(Source::Slot(2), 68)],
        "the log knows the spools too"
    );
    assert_eq!(
        (again.told(), again.logged()),
        (vec![], vec![]),
        "nothing is told twice"
    );
    assert_eq!(view.bed_clear, None);

    again.go_to(21, 16);
    again.press(Do::Resume).expect("it is paused");
    again.says(json!({"gcode_state": "RUNNING", "print_error": 0}));
    assert_eq!(again.view().job.map(|job| job.paused), Some(4));
}

fn at_rest_but(changes: Value) -> Value {
    let mut report = at_rest();
    let (Value::Object(report_map), Value::Object(changes)) = (&mut report, changes) else {
        panic!("two objects");
    };
    report_map.extend(changes);
    report
}

#[test]
fn a_print_that_ended_while_nobody_looked_is_over() {
    let mut play = Play::at(18, 7);
    play.start(&globe_trophy(), &[Source::Slot(2)]);
    let events = play.events();
    let mut again = Play::silent(Memory::read(&events), at(23, 0));
    again.connect();
    again.says(at_rest());
    assert_eq!(again.screen(), Screen::Nothing);
    assert_eq!(again.logged(), ["globe-trophy is over"]);
    assert_eq!(again.view().last.map(|last| last.finished), Some(false));
}

#[test]
fn a_print_from_the_printers_own_screen_finds_its_file() {
    let mut play = Play::at(18, 0);
    play.says(json!({"gcode_state": "PREPARE"}));
    play.wait(2);
    play.says(json!({"subtask_name": "cable-clip"}));
    play.says(layer(2, 90, 3, 46));
    play.wait(6);
    let job = play.view().job.expect("a print");
    assert_eq!(
        (job.name.as_str(), job.file, job.parts.len()),
        ("cable-clip", Some(cable_clips().id), 6)
    );
    assert_eq!(play.logged(), ["cable-clip started"]);

    let mut play = Play::at(18, 0);
    play.says(json!({"gcode_state": "PREPARE", "subtask_name": "from-elsewhere"}));
    play.wait(6);
    let job = play.view().job.expect("a print");
    assert_eq!((job.file, job.needs.len(), job.parts.len()), (None, 0, 0));
}

// Heat.

#[test]
fn heat_by_hand_goes_off_after_its_time() {
    let mut play = Play::at(18, 0);
    play.press(Do::Heat {
        what: Heater::Bed,
        to: Some(60),
    })
    .expect("allowed");
    play.says(heat([27, 0], [30, 60]));
    assert_eq!(play.view().heat_ends, Some(at(18, 30).wall));
    play.wait(20 * 60);
    play.press(Do::Heat {
        what: Heater::Left,
        to: Some(220),
    })
    .expect("allowed");
    play.says(heat([27, 220], [60, 60]));
    play.sent();
    play.wait(29 * 60);
    assert!(play.sent().is_empty(), "each press starts the time anew");
    play.wait(61);
    let sent = play.sent();
    assert_eq!(
        sent.len(),
        2,
        "the nozzle and the bed, and nothing that is off already"
    );
    assert!(
        sent.iter()
            .any(|line| line["command"] == "set_nozzle_temp" && line["target_temp"] == 0)
    );
    assert!(
        sent.iter()
            .any(|line| line["command"] == "set_bed_temp" && line["temp"] == 0)
    );
    assert_eq!(play.logged(), ["Heat switched off"]);
    play.wait(58);
    assert!(play.sent().is_empty());
    play.wait(2);
    assert_eq!(
        play.sent().len(),
        2,
        "again after a minute, if it is still on"
    );
    assert_eq!(play.logged(), [""; 0]);
}

#[test]
fn heat_that_was_on_before_a_restart_goes_off_too() {
    let mut play = Play::silent(Memory::default(), at(18, 0));
    play.connect();
    let mut hot = at_rest();
    hot["device"]["bed"]["info"]["temp"] = json!(packed(60, 60));
    play.says(hot);
    play.wait(30 * 60 + 1);
    assert_eq!(play.sent().len(), 1);
}

#[test]
fn heat_of_a_print_is_the_printers_business() {
    let mut play = Play::printing();
    play.says(heat([220, 220], [60, 60]));
    play.wait(60 * 60);
    assert!(play.sent().is_empty());
    assert_eq!(play.view().heat_ends, None);
}

#[test]
fn heat_waits_for_a_filament_that_moves_and_not_for_one_that_is_stuck() {
    let loading = || {
        let mut play = Play::at(18, 0);
        play.says(heat([220, 220], [25, 0]));
        play.wait(28 * 60);
        play.press(Do::Load {
            from: Source::Slot(1),
        })
        .expect("allowed");
        play.says(json!({"ams_status": 0x105}));
        play.wait(60);
        play.sent();
        play
    };
    let goes_off = |play: &mut Play| {
        let sent = play.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(
            (&sent[0]["command"], &sent[0]["target_temp"]),
            (&json!("set_nozzle_temp"), &json!(0))
        );
    };

    // Nothing moves any more.
    let mut play = loading();
    play.wait(3 * 60 + 55);
    assert!(play.sent().is_empty(), "it is over, but the filament moves");
    play.wait(10);
    goes_off(&mut play);

    // The printer says that it is stuck, or asks something, and nobody is there.
    for code in [0x0700_8006, 0x07FF_8007] {
        let mut play = loading();
        play.wait(2 * 60);
        assert!(play.sent().is_empty());
        play.says(json!({"print_error": code}));
        play.wait(1);
        goes_off(&mut play);
    }
}

// Spools.

#[test]
fn a_spool_without_a_chip_loses_what_is_printed() {
    let mut play = Play::at(18, 0);
    let blue = Rgb([0x34, 0x68, 0xB2]);
    play.press(Do::SetSpool {
        at: Source::Slot(3),
        kind: "PETG".into(),
        colour: blue,
        grams: Some(300),
    })
    .expect("allowed");
    assert!(
        play.sent().is_empty(),
        "the printer knows its colour already, and the weight is not its business"
    );
    let grams = |play: &Play| {
        play.view()
            .spool(Source::Slot(3))
            .and_then(|spool| spool.grams)
    };
    assert_eq!(grams(&play), Some(300));

    play.start(&cable_clips(), &[Source::Slot(3)]);
    play.says(layer(45, 90, 50, 24));
    play.says(json!({"gcode_state": "FINISH"}));
    assert_eq!(grams(&play), Some(281), "19 g for the whole print");
    let kept: Vec<Vec<Weight>> = play.take(|order| match order {
        Order::Keep(weights) => Some(weights.clone()),
        _ => None,
    });
    assert_eq!(kept.last().map(|weights| weights[0].grams), Some(281));

    play.go_to(22, 0);
    play.start(&cable_clips(), &[Source::Slot(3)]);
    play.says(layer(45, 90, 50, 24));
    play.press(Do::Stop).expect("it prints");
    play.says(json!({"gcode_state": "FAILED", "print_error": 0x0300_400C}));
    assert_eq!(grams(&play), Some(271), "half of it for half a print");
}

#[test]
fn a_spool_that_was_taken_off_is_forgotten_with_its_weight() {
    let mut play = Play::at(18, 0);
    let at = Source::Outside(Side::Left);
    let hangs = json!({"vir_slot": [{"id": "254", "tray_type": "PLA", "tray_color": "2E8B57FF"}]});
    play.press(Do::SetSpool {
        at,
        kind: "PLA".into(),
        colour: Rgb([0x2E, 0x8B, 0x57]),
        grams: Some(640),
    })
    .expect("allowed");
    play.wait(1);
    play.says(hangs.clone());
    let grams = |play: &Play| play.view().spool(at).and_then(|spool| spool.grams);
    assert_eq!(grams(&play), Some(640));

    play.sent();
    play.press(Do::TakeOff { side: Side::Left })
        .expect("allowed");
    assert_eq!(play.sent()[0]["tray_type"], "");
    play.wait(1);
    assert_eq!(play.view().doing.len(), 1, "the printer still shows it");
    play.says(json!({"vir_slot": [{"id": "254", "tray_type": ""}]}));
    assert!(play.view().doing.is_empty());
    assert_eq!(play.view().spool(at), None);
    play.says(hangs);
    assert_eq!(grams(&play), None, "that may be another one");
}

#[test]
fn another_spool_does_not_inherit_the_weight() {
    let mut play = Play::at(18, 0);
    let blue = Rgb([0x34, 0x68, 0xB2]);
    play.press(Do::SetSpool {
        at: Source::Slot(3),
        kind: "PETG".into(),
        colour: blue,
        grams: Some(300),
    })
    .expect("allowed");
    play.says(
        json!({"ams": {"ams": [{"id": "0", "tray": [tray(2, "PLA", "D02024FF", NO_CHIP, -1)]}]}}),
    );
    assert_eq!(
        play.view()
            .spool(Source::Slot(3))
            .and_then(|spool| spool.grams),
        None
    );
}

#[test]
fn a_spool_that_runs_out_is_empty() {
    let mut play = Play::at(18, 0);
    let blue = Rgb([0x34, 0x68, 0xB2]);
    play.press(Do::SetSpool {
        at: Source::Slot(3),
        kind: "PETG".into(),
        colour: blue,
        grams: Some(12),
    })
    .expect("allowed");
    play.start(&cable_clips(), &[Source::Slot(3)]);
    let mut feeding = layer(61, 90, 65, 15);
    feeding["device"] = json!({"extruder": {"info": [{"id": 1, "snow": 2}]}});
    play.says(feeding);
    play.logged();
    play.says(json!({"gcode_state": "PAUSE", "print_error": 0x0700_8011, "ams": {"tray_exist_bits": "3"}}));
    assert!(matches!(
        play.screen(),
        Screen::RanOut {
            from: Source::Slot(3),
            ..
        }
    ));
    let alert = play.alerts().remove(0);
    assert_eq!(
        (alert.title.as_str(), alert.text.as_str()),
        ("Slot 3 ran out", "cable-clip waits at layer 61 of 90.")
    );
    assert_eq!(play.logged(), ["Slot 3 ran out"]);
    assert_eq!(
        play.press(Do::Resume).expect_err("the slot is empty").why,
        Why::SlotEmpty { slot: 3 }
    );
    play.says(json!({"ams": {"tray_exist_bits": "7"}}));
    assert_eq!(
        play.view()
            .spool(Source::Slot(3))
            .and_then(|spool| spool.grams),
        None,
        "nobody has weighed the new one"
    );
    play.press(Do::Resume).expect("filament is in again");
}

#[test]
fn a_spool_that_ran_out_is_missed_as_what_it_was() {
    let wants = |play: &Play| match play.screen() {
        Screen::RanOut { wants, .. } => wants.map(|filament| {
            let colour = filament.colour.map(|colour| colour.name());
            (filament.kind, colour.unwrap_or_default().to_owned())
        }),
        other => panic!("{other:?}"),
    };
    let named = |kind: &str, colour: &str| Some((kind.to_owned(), colour.to_owned()));
    let feeds = |slot: u32| {
        let mut feeds = layer(61, 500, 12, 180);
        feeds["device"] = json!({"extruder": {"info": [{"id": 1, "snow": slot - 1}]}});
        feeds
    };
    let ran_out = |left: &str| json!({"gcode_state": "PAUSE", "print_error": 0x0700_8011, "ams": {"tray_exist_bits": left}});

    // The file is for white PLA, and the owner chose the black one for it.
    let mut play = Play::at(18, 0);
    play.start(&globe_trophy(), &[Source::Slot(1)]);
    play.says(feeds(1));
    play.says(ran_out("6"));
    assert_eq!(wants(&play), named("PLA", "black"));
    play.says(json!({"ams": {"tray_exist_bits": "7",
        "ams": [{"id": "0", "tray": [tray(0, "PLA", "FF0000FF", "A9", 100)]}]}}));
    assert_eq!(wants(&play), named("PLA", "black"), "and red is not it");

    // After a restart only the file is left to say it.
    let mut play = Play::at(18, 0);
    play.start(&cable_clips(), &[Source::Slot(3)]);
    let events = play.events();
    let mut again = Play::silent(Memory::read(&events), at(19, 0));
    again.connect();
    let mut report = at_rest();
    for (key, value) in ran_out("3").as_object().expect("an object") {
        report[key] = value.clone();
    }
    report["subtask_name"] = json!("cable-clip");
    report["device"]["extruder"]["info"][1]["snow"] = json!(2);
    report["ams"]["ams"] = at_rest()["ams"]["ams"].clone();
    again.says(report);
    again.wait(4);
    assert_eq!(wants(&again), named("PETG", "blue"));

    // Started on the printer itself, with a file that the server does not have.
    let mut play = Play::at(18, 0);
    play.says(json!({"gcode_state": "RUNNING", "subtask_name": "a-stranger", "layer_num": 1}));
    play.says(json!({"device": {"extruder": {"info": [{"id": 1, "snow": 3}]}}, "layer_num": 9}));
    play.says(ran_out("7"));
    assert_eq!(wants(&play), None);
}

#[test]
fn a_print_is_known_to_be_filmed_or_not() {
    let films = |play: &mut Play| {
        play.take(|order| match order {
            Order::Timelapse(film) => Some(film.title.clone()),
            _ => None,
        })
    };
    let filmed = |play: &Play| play.view().job.expect("a print").timelapse;
    let ends = |play: &mut Play| {
        play.says(layer(2, 500, 1, 200));
        play.says(json!({"gcode_state": "FINISH"}));
    };
    let with = |timelapse: bool| {
        let mut play = Play::at(18, 0);
        play.press(Do::BedIsClear { yes: true })
            .expect("nothing prints");
        play.press(Do::Start {
            file: globe_trophy().id,
            spools: vec![Source::Slot(2)],
            level_bed: true,
            flow_test: false,
            timelapse,
        })
        .expect("nothing in the way");
        let number = play.view().job.expect("a print").number;
        play.copied(number);
        play.says(json!({"gcode_state": "PREPARE", "subtask_name": "globe-trophy"}));
        play
    };
    let mut play = with(true);
    assert_eq!(filmed(&play), Some(true));
    let events = play.events();
    ends(&mut play);
    assert_eq!(films(&mut play), ["globe-trophy"]);

    let mut play = with(false);
    assert_eq!(filmed(&play), Some(false));
    ends(&mut play);
    assert_eq!(films(&mut play), [""; 0]);

    let mut again = Play::silent(Memory::read(&events), at(19, 0));
    again.connect();
    let mut report = at_rest();
    report["gcode_state"] = json!("RUNNING");
    report["subtask_name"] = json!("globe-trophy");
    again.says(report);
    assert_eq!(filmed(&again), Some(true), "a restart remembers it");
    ends(&mut again);
    assert_eq!(films(&mut again), ["globe-trophy"]);

    let mut play = Play::at(18, 0);
    play.says(json!({"gcode_state": "RUNNING", "subtask_name": "globe-trophy", "layer_num": 1}));
    assert_eq!(filmed(&play), None, "somebody chose it on the printer");
    ends(&mut play);
    assert_eq!(films(&mut play), ["globe-trophy"], "so it is worth a look");
}

#[test]
fn a_new_spool_is_written_down_once_it_is_known() {
    let mut play = Play::at(17, 40);
    play.says(
        json!({"ams": {"tray_exist_bits": "f", "ams": [{"id": "0", "tray": [{"id": "3"}]}]}}),
    );
    play.wait(20);
    assert_eq!(play.logged(), [""; 0], "the chip is still being read");
    play.says(
        json!({"ams": {"ams": [{"id": "0", "tray": [tray(3, "PLA", "FFFFFFFF", "A9", 100)]}]}}),
    );
    assert_eq!(play.logged(), ["White PLA put in slot 4"]);

    let mut play = Play::at(17, 40);
    play.says(
        json!({"ams": {"tray_exist_bits": "f", "ams": [{"id": "0", "tray": [{"id": "3"}]}]}}),
    );
    play.wait(61);
    assert_eq!(play.logged(), ["A spool without a chip put in slot 4"]);
}

// Loading.

#[test]
fn a_filament_on_its_way_is_followed_until_it_is_in_the_nozzle() {
    let mut play = Play::at(18, 0);
    play.press(Do::Load {
        from: Source::Slot(1),
    })
    .expect("allowed");
    let sent = play.sent();
    assert_eq!(
        (&sent[0]["curr_temp"], &sent[0]["tar_temp"]),
        (&json!(220), &json!(220))
    );
    play.wait(2);
    let mut step = |status: u32| {
        play.says(json!({"ams_status": status}));
        play.wait(1);
        play.view().loading.map(|loading| loading.step)
    };
    assert_eq!(step(0x102), Some(LoadStep::Heating));
    assert_eq!(step(0x104), Some(LoadStep::PullingBack));
    assert_eq!(step(0x105), Some(LoadStep::GoingIn));
    assert_eq!(step(0x102), Some(LoadStep::GoingIn), "never back");
    assert_eq!(step(0x107), Some(LoadStep::Rinsing));
    let loading = play.view().loading.expect("still on its way");
    assert_eq!(
        (loading.to, loading.from, loading.side),
        (Some(Source::Slot(1)), Some(Source::Slot(2)), Side::Left)
    );
    assert_eq!(play.view().doing.len(), 0, "the page follows it now");

    play.says(json!({"ams_status": 0, "device": {"extruder": {"info": [{"id": 1, "snow": 0}]}}}));
    assert_eq!(play.view().loading, None);
    assert_eq!(play.logged(), ["Slot 1 loaded"]);
}

#[test]
fn a_filament_that_somebody_loads_at_the_printer_is_named_as_well() {
    let mut play = Play::at(18, 0);
    play.says(json!({"ams_status": 0x103, "ams": {"tray_tar": "0"}}));
    let loading = play.view().loading.expect("on its way");
    assert_eq!(
        (loading.to, loading.side),
        (Some(Source::Slot(1)), Side::Left)
    );

    // The older way of naming a source has no number for the spool outside on the right.
    let mut play = Play::at(18, 0);
    play.says(json!({"ams_status": 0x103, "ams": {"tray_tar": "255"},
        "device": {"extruder": {"info": [{"id": 0, "star": 0xFF00}, {"id": 1, "star": 1}]}}}));
    let loading = play.view().loading.expect("on its way");
    assert_eq!(
        (loading.to, loading.side),
        (Some(Source::Outside(Side::Right)), Side::Right)
    );
}

#[test]
fn a_question_of_the_printer_waits_for_its_answer() {
    let mut play = Play::at(18, 0);
    play.press(Do::Load {
        from: Source::Outside(Side::Right),
    })
    .expect("allowed");
    play.says(json!({"ams_status": 0x107, "print_error": 0x07FF_8007}));
    play.wait(1);
    let loading = play.view().loading.expect("on its way");
    assert_eq!(
        (loading.hitch, loading.message.map(|m| m.code)),
        (Some(Hitch::Asks), Some("07FF 8007".into()))
    );
    play.sent();
    play.press(Do::CameOut { yes: true }).expect("it asks");
    assert_eq!(play.sent()[0]["param"], "done");
}

#[test]
fn filament_without_a_step_for_five_minutes_is_stuck() {
    let mut play = Play::at(18, 0);
    play.press(Do::Load {
        from: Source::Slot(1),
    })
    .expect("allowed");
    play.says(json!({"ams_status": 0x105}));
    play.wait(5 * 60 - 1);
    assert_eq!(play.view().loading.and_then(|loading| loading.hitch), None);
    play.wait(1);
    assert_eq!(
        play.view().loading.and_then(|loading| loading.hitch),
        Some(Hitch::Stuck)
    );

    let mut play = Play::at(18, 0);
    play.press(Do::Load {
        from: Source::Slot(1),
    })
    .expect("allowed");
    play.says(json!({"ams_status": 0x105, "print_error": 0x0700_8006}));
    assert_eq!(
        play.view().loading.and_then(|loading| loading.hitch),
        Some(Hitch::Stuck),
        "or when the printer says so"
    );
}

#[test]
fn filament_that_never_arrives_is_a_failure() {
    let mut play = Play::at(18, 0);
    play.press(Do::Load {
        from: Source::Slot(1),
    })
    .expect("allowed");
    play.says(json!({"ams_status": 0x102}));
    play.wait(5);
    play.says(json!({"ams_status": 0}));
    play.wait(10);
    assert!(
        play.view().loading.is_some(),
        "the nozzle may report it a little later"
    );
    play.wait(10);
    let view = play.view();
    assert_eq!(
        (view.loading.is_none(), view.failed()),
        (
            true,
            Some((
                &Do::Load {
                    from: Source::Slot(1)
                },
                &Failure::NoEffect
            ))
        )
    );
}

// Drying.

fn dries(left: u32) -> Value {
    json!({"ams": {"ams": [{"id": "0", "dry_time": left,
        "dry_setting": {"dry_filament": "PLA", "dry_temperature": 45, "dry_duration": 12}}]}})
}

/// Slot 2 was pulled back, so nothing is in a nozzle.
fn unloaded() -> Value {
    json!({"device": {"extruder": {"info": [{"id": 1, "snow": 0xFFFF, "info": 0}]}}})
}

#[test]
fn drying_is_followed_and_ends_with_a_message_if_somebody_wants_one() {
    let mut play = Play::at(22, 20);
    play.says(unloaded());
    play.press(Do::Dry {
        degrees: 45,
        hours: 12,
        ends_are_out: true,
    })
    .expect("allowed");
    assert_eq!(
        play.sent()[0]["filament"],
        "PLA",
        "the spool that bears the least heat decides"
    );
    play.wait(2);
    play.says(dries(720));
    let view = play.view();
    let drying = view.drying().expect("it dries");
    assert_eq!(
        (drying.started, drying.humidity_before, drying.of),
        (Some(play.now.wall), Some(24), Some(720))
    );
    assert_eq!(
        play.press(start(&globe_trophy(), &[Source::Slot(2)]))
            .expect_err("it dries")
            .why,
        Why::Drying
    );
    play.press(Do::TellMe {
        about: Wish::DryingDone,
        on: true,
    })
    .expect("always possible");
    play.now = play.now.later(12 * 60 * 60 * 1000);
    play.says(dries(1));
    play.says(dries(0));
    let alert = play.alerts().remove(0);
    assert_eq!(
        (alert.title.as_str(), alert.text.as_str()),
        (
            "Drying is done",
            "12 hours at 45°. Push each filament end back into its slot."
        )
    );
    assert_eq!(play.logged(), ["Drying started", "Drying is done"]);
}

#[test]
fn drying_that_was_stopped_is_not_done() {
    let mut play = Play::at(22, 20);
    play.says(unloaded());
    play.says(dries(700));
    play.press(Do::TellMe {
        about: Wish::DryingDone,
        on: true,
    })
    .expect("always possible");
    play.press(Do::StopDrying).expect("it dries");
    play.wait(2);
    play.says(dries(0));
    assert_eq!(
        (play.told(), play.logged()),
        (
            vec![],
            vec!["Drying started".to_owned(), "Drying stopped".to_owned()]
        )
    );
    assert_eq!(play.view().doing.len(), 0);
}

#[test]
fn drying_goes_on_through_a_restart() {
    let mut play = Play::at(22, 20);
    play.says(unloaded());
    play.says(dries(720));
    let events = play.events();
    let memory = Memory::read(&events);
    let mut hours_later = Play::silent(memory.clone(), at(26, 0));
    hours_later.connect();
    hours_later.says(at_rest_but(json!({"ams": dries(500)["ams"]})));
    assert_eq!(
        hours_later
            .view()
            .drying()
            .and_then(|drying| drying.started),
        Some(at(22, 20).wall)
    );
    assert_eq!(hours_later.logged(), [""; 0]);

    let mut next_day = Play::silent(memory, at(36, 0));
    next_day.connect();
    next_day.says(at_rest());
    assert_eq!(
        next_day.logged(),
        ["Drying is done"],
        "twelve hours have passed"
    );
}

// Warnings.

fn loose_strands() -> Value {
    json!({"hms": [{"attr": 0x0C00_0300, "code": 0x0003_0008}]})
}

#[test]
fn a_warning_without_a_pause_asks_for_a_look() {
    let mut play = Play::printing();
    play.says(loose_strands());
    play.wait(9);
    assert_eq!(
        play.told(),
        [""; 0],
        "the printer may pause itself in a moment"
    );
    play.wait(2);
    let alert = play.alerts().remove(0);
    assert_eq!(
        (alert.title.as_str(), alert.text.as_str(), alert.priority),
        (
            "Have a look: loose strands",
            "globe-trophy is still printing, layer 431 of 500.",
            3
        )
    );
    assert_eq!(
        alert.pause,
        play.view().job.map(|job| job.number),
        "with a key to pause this print"
    );
    play.wait(30 * 60);
    assert_eq!(play.told(), [""; 0], "the same warning is told once");
    assert_eq!(play.logged(), ["Have a look: loose strands"]);
}

#[test]
fn a_pause_that_follows_a_warning_is_told_once() {
    let mut play = Play::printing();
    play.says(loose_strands());
    play.wait(5);
    play.says(json!({"gcode_state": "PAUSE"}));
    play.wait(20);
    assert!(
        matches!(play.screen(), Screen::NeedsLook { .. }),
        "{:?}",
        play.screen()
    );
    assert_eq!(play.told(), ["Paused: loose strands"]);
    assert_eq!(play.logged(), ["Paused: loose strands"]);
}

#[test]
fn small_warnings_and_old_ones_are_not_worth_a_message() {
    let mut play = Play::printing();
    play.says(json!({"hms": [{"attr": 0x0500_0100, "code": 0x0003_0005}]}));
    play.wait(20);
    assert_eq!(play.told(), [""; 0]);

    let mut play = Play::silent(Memory::default(), at(18, 0));
    play.connect();
    let mut report = at_rest();
    report["hms"] = json!([{"attr": 0x0500_0100, "code": 0x0001_0005}]);
    play.says(report);
    play.wait(20);
    assert_eq!(play.told(), [""; 0], "it was there before the service");
}

#[test]
fn the_same_kind_of_alert_comes_at_most_every_ten_minutes() {
    let mut play = Play::printing();
    let mut told = 0;
    for _ in 0..12 {
        play.says(json!({"gcode_state": "PAUSE", "print_error": SPAGHETTI}));
        play.wait(30);
        play.says(json!({"gcode_state": "RUNNING", "print_error": 0}));
        play.wait(30);
        told += play.told().len();
    }
    assert_eq!(told, 2, "in twelve minutes");
}

#[test]
fn a_switch_in_the_settings_keeps_its_alert_away() {
    let mut play = Play::printing();
    play.console.set_settings(Settings {
        finished: false,
        bed_cool: true,
        picture: false,
        ..Settings::default()
    });
    play.says(heat([220, 0], [60, 0]));
    play.says(json!({"gcode_state": "FINISH"}));
    play.says(heat([40, 0], [28, 0]));
    play.wait(1);
    assert_eq!(play.told(), ["The bed is cool"]);
}

// The guard.

#[test]
fn the_printer_joins_and_leaves_its_wifi() {
    let mut play = Play::silent(Memory::default(), at(17, 40));
    let reading = |play: &Play, joined| Reading {
        at: play.now.wall,
        rules: true,
        wifi: true,
        joined,
        ..Reading::default()
    };
    let mut now = reading(&play, false);
    play.console.guard(play.now, &now);
    play.silence(5);
    assert_eq!(
        play.logged(),
        [""; 0],
        "it was never there, so it has not left"
    );
    now = reading(&play, true);
    play.console.guard(play.now, &now);
    play.silence(1);
    let joined = play.now.wall;
    assert_eq!(play.logged(), ["Printer switched on"]);
    assert_eq!(play.view().guard.joined, Some(true));
    assert!(play.view().guard.since.is_some_and(|since| since < joined));

    play.silence(30);
    now = reading(&play, false);
    play.console.guard(play.now, &now);
    play.silence(30);
    now = reading(&play, true);
    play.console.guard(play.now, &now);
    play.silence(1);
    assert_eq!(
        play.logged(),
        [""; 0],
        "a moment without Wi-Fi is not worth a line"
    );

    now = reading(&play, false);
    for _ in 0..13 {
        now.at = play.now.wall;
        play.console.guard(play.now, &now);
        play.silence(10);
    }
    assert_eq!(play.logged(), ["Printer left the Wi-Fi"]);
    play.silence(60);
    assert_eq!(
        play.view().guard.wifi,
        None,
        "a watcher that is silent knows nothing"
    );
}

#[test]
fn an_alarm_that_the_log_knows_is_not_told_again() {
    let event = spool_core::history::Event {
        at: at(21, 9).wall,
        by: Who::Guard,
        what: What::WifiOff { packets: 3 },
    };
    let mut play = Play::silent(Memory::read([&event]), at(21, 30));
    play.console.guard(play.now, &alarm());
    play.collect();
    assert_eq!((play.told(), play.logged()), (vec![], vec![]));
    assert_eq!(
        play.screen(),
        Screen::Guard {
            since: at(21, 9).wall
        }
    );
}
