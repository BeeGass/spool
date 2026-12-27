//! What the Log tab shows, and what the service remembers through a restart.

use serde::{Deserialize, Serialize};

use crate::time::{MINUTE, Timestamp};
use crate::tint::Rgb;
use crate::view::{FileId, Last, Minutes, Origin, Source};

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub at: Timestamp,
    pub by: Who,
    #[serde(rename = "event")]
    pub what: What,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    /// The owner, with the app.
    You,
    Printer,
    Guard,
    /// The service itself, because of a rule.
    App,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// The printer is in its Wi-Fi.
    Joined,
    Left,
    SpoolPut {
        at: Source,
        kind: String,
        colour: Option<Rgb>,
        chip: bool,
    },
    Arrived {
        name: String,
        from: Origin,
    },
    Deleted {
        name: String,
    },
    BedClear,
    Started {
        number: u64,
        name: String,
        file: Option<FileId>,
        level_bed: bool,
        flow_test: bool,
        /// Whether it is filmed. Nobody knows that when it was started on the printer itself.
        timelapse: Option<bool>,
        spools: Vec<Source>,
    },
    /// A print was running already when the service came back, and nobody knows since when.
    Found {
        number: u64,
        name: String,
    },
    /// The first layers are done.
    Printing {
        number: u64,
        /// From the start until now.
        after: Minutes,
    },
    Paused {
        number: u64,
        /// The printer's message, if it paused itself.
        code: Option<String>,
        layer: Option<u32>,
    },
    RanOut {
        number: u64,
        from: Source,
        layer: Option<u32>,
    },
    Resumed {
        number: u64,
    },
    Skipped {
        number: u64,
        /// Counted from 1, as on the page.
        part: u8,
    },
    Stopped {
        number: u64,
        name: String,
        code: Option<String>,
        layer: Option<u32>,
    },
    Finished {
        number: u64,
        name: String,
        took: Option<Minutes>,
        grams: Option<u16>,
    },
    /// It is over, but nobody saw how it ended.
    Lost {
        number: u64,
        name: String,
    },
    Warned {
        code: String,
        layer: Option<u32>,
    },
    HeatOff {
        minutes: u8,
    },
    Loaded {
        from: Source,
    },
    Unloaded {
        from: Source,
    },
    Drying {
        degrees: Option<u8>,
        hours: Option<u8>,
        /// How humid it was in the AMS before.
        humidity: Option<u8>,
    },
    DryingEnded {
        done: bool,
    },
    WifiOff {
        packets: u64,
    },
    WifiOn,
    Connected,
}

/// What a restart needs to know. Worked out from the log.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    /// The number of the last print.
    pub number: u64,
    /// The last print, whether it is over or not.
    pub print: Option<Past>,
    /// How long the last prints took from the start to layer 2.
    pub prepared: Vec<Prepared>,
    /// The drying that has not ended yet.
    pub drying: Option<Dried>,
    /// When the guard switched the Wi-Fi off, unless it is on again.
    pub wifi_off: Option<Timestamp>,
    /// Whether the printer is in its Wi-Fi, and since when.
    pub joined: Option<(bool, Timestamp)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dried {
    pub started: Timestamp,
    pub degrees: Option<u8>,
    pub hours: Option<u8>,
    pub humidity_before: Option<u8>,
}

/// One print, as far as the log tells it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Past {
    pub number: u64,
    pub name: String,
    pub file: Option<FileId>,
    /// Where each filament of the file comes from.
    pub spools: Vec<Source>,
    pub level_bed: bool,
    pub flow_test: bool,
    /// Whether it is filmed. Nobody knows that when it was started on the printer itself.
    pub timelapse: Option<bool>,
    /// Empty if it was running already when the service saw it first.
    pub started: Option<Timestamp>,
    /// Milliseconds of all pauses that are over.
    pub paused: u64,
    pub paused_since: Option<Timestamp>,
    pub ended: Option<Ended>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ended {
    pub at: Timestamp,
    pub finished: bool,
    /// The printer's message, if it stopped by itself.
    pub code: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub level_bed: bool,
    pub flow_test: bool,
    pub minutes: Minutes,
}

impl Past {
    /// Ends a pause, if there is one.
    pub fn go_on(&mut self, at: Timestamp) {
        if let Some(since) = self.paused_since.take() {
            self.paused += u64::try_from(at.0 - since.0).unwrap_or(0);
        }
    }

    pub fn paused_minutes(&self) -> Minutes {
        ((self.paused + MINUTE / 2) / MINUTE) as Minutes
    }

    pub fn last(&self) -> Option<Last> {
        let ended = self.ended.as_ref()?;
        Some(Last {
            name: self.name.clone(),
            at: ended.at,
            finished: ended.finished,
        })
    }
}

impl Memory {
    pub fn read<'a>(events: impl IntoIterator<Item = &'a Event>) -> Self {
        let mut memory = Self::default();
        for event in events {
            memory.add(event);
        }
        memory
    }

    /// The print that an event is about, if it is the last one.
    fn of(&mut self, number: u64) -> Option<&mut Past> {
        self.print.as_mut().filter(|print| print.number == number)
    }

    fn begin(&mut self, print: Past) {
        self.number = self.number.max(print.number);
        self.print = Some(print);
    }

    fn end(&mut self, number: u64, at: Timestamp, finished: bool, code: Option<String>) {
        if let Some(print) = self.of(number) {
            print.go_on(at);
            print.ended = Some(Ended { at, finished, code });
        }
    }

    pub fn add(&mut self, event: &Event) {
        let at = event.at;
        match &event.what {
            What::Started {
                number,
                name,
                file,
                level_bed,
                flow_test,
                timelapse,
                spools,
            } => self.begin(Past {
                number: *number,
                name: name.clone(),
                file: file.clone(),
                spools: spools.clone(),
                level_bed: *level_bed,
                flow_test: *flow_test,
                timelapse: *timelapse,
                started: Some(at),
                ..Past::default()
            }),
            What::Found { number, name } => self.begin(Past {
                number: *number,
                name: name.clone(),
                ..Past::default()
            }),
            What::Printing { number, after } => {
                if let Some(print) = self.of(*number) {
                    let prepared = Prepared {
                        level_bed: print.level_bed,
                        flow_test: print.flow_test,
                        minutes: *after,
                    };
                    self.prepared.push(prepared);
                }
            }
            What::Paused { number, .. } | What::RanOut { number, .. } => {
                if let Some(print) = self.of(*number) {
                    print.paused_since.get_or_insert(at);
                }
            }
            What::Resumed { number } => {
                if let Some(print) = self.of(*number) {
                    print.go_on(at);
                }
            }
            What::Finished { number, .. } => self.end(*number, at, true, None),
            What::Stopped { number, code, .. } => self.end(*number, at, false, code.clone()),
            What::Lost { number, .. } => self.end(*number, at, false, None),
            What::Drying {
                degrees,
                hours,
                humidity,
            } => {
                self.drying = Some(Dried {
                    started: at,
                    degrees: *degrees,
                    hours: *hours,
                    humidity_before: *humidity,
                });
            }
            What::DryingEnded { .. } => self.drying = None,
            What::WifiOff { .. } => self.wifi_off = Some(at),
            What::WifiOn => self.wifi_off = None,
            What::Joined => self.joined = Some((true, at)),
            What::Left => self.joined = Some((false, at)),
            What::SpoolPut { .. }
            | What::Arrived { .. }
            | What::Deleted { .. }
            | What::BedClear
            | What::Skipped { .. }
            | What::Warned { .. }
            | What::HeatOff { .. }
            | What::Loaded { .. }
            | What::Unloaded { .. }
            | What::Connected => {}
        }
    }
}

/// How long the next print needs until layer 2: the middle one of the last five with the same choices.
pub fn usual_preparation(prepared: &[Prepared], level_bed: bool, flow_test: bool) -> Minutes {
    const FIRST_GUESS: Minutes = 11;
    let mut last: Vec<Minutes> = prepared
        .iter()
        .rev()
        .filter(|past| (past.level_bed, past.flow_test) == (level_bed, flow_test))
        .take(5)
        .map(|past| past.minutes)
        .collect();
    last.sort_unstable();
    last.get(last.len() / 2).copied().unwrap_or(FIRST_GUESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: i64, what: What) -> Event {
        Event {
            at: Timestamp::from_seconds(minute * 60),
            by: Who::You,
            what,
        }
    }

    fn started(number: u64) -> What {
        What::Started {
            number,
            name: "globe-trophy".into(),
            file: None,
            level_bed: true,
            flow_test: false,
            timelapse: Some(true),
            spools: vec![Source::Slot(2)],
        }
    }

    fn paused(number: u64) -> What {
        What::Paused {
            number,
            code: Some("0300 8003".into()),
            layer: Some(437),
        }
    }

    #[test]
    fn a_restart_knows_when_the_print_began_and_how_long_it_was_paused() {
        let log = [
            at(0, started(41)),
            at(
                11,
                What::Printing {
                    number: 41,
                    after: 11,
                },
            ),
            at(185, paused(41)),
            at(189, What::Resumed { number: 41 }),
        ];
        let memory = Memory::read(&log);
        let print = memory.print.expect("a print");
        assert_eq!(
            (print.number, print.paused_minutes(), print.paused_since),
            (41, 4, None)
        );
        assert_eq!(print.started, Some(Timestamp::from_seconds(0)));
        assert_eq!(print.ended, None);
        assert_eq!(
            memory.prepared,
            [Prepared {
                level_bed: true,
                flow_test: false,
                minutes: 11
            }]
        );
    }

    #[test]
    fn a_print_that_ended_keeps_its_number_and_its_numbers() {
        let took = What::Finished {
            number: 41,
            name: "globe-trophy".into(),
            took: Some(211),
            grams: Some(68),
        };
        let log = [at(0, started(41)), at(180, paused(41)), at(211, took)];
        let memory = Memory::read(&log);
        assert_eq!(memory.number, 41);
        let print = memory.print.expect("a print");
        assert_eq!(print.paused_minutes(), 31, "a pause ends with the print");
        let last = print.last().expect("an end");
        assert!(last.finished && last.name == "globe-trophy");
        assert_eq!(last.at, Timestamp::from_seconds(211 * 60));
    }

    #[test]
    fn an_event_about_an_older_print_changes_nothing() {
        let log = [
            at(0, started(41)),
            at(1, started(42)),
            at(
                2,
                What::Lost {
                    number: 41,
                    name: "x".into(),
                },
            ),
        ];
        assert_eq!(Memory::read(&log).print.and_then(|print| print.ended), None);
    }

    #[test]
    fn preparing_takes_as_long_as_it_usually_does() {
        assert_eq!(usual_preparation(&[], true, false), 11);
        let past = [
            (true, 30),
            (true, 9),
            (true, 12),
            (false, 3),
            (true, 10),
            (true, 10),
            (true, 14),
        ]
        .map(|(level_bed, minutes)| Prepared {
            level_bed,
            flow_test: false,
            minutes,
        });
        assert_eq!(usual_preparation(&past, true, false), 10);
        assert_eq!(usual_preparation(&past, false, false), 3);
    }

    #[test]
    fn an_event_is_one_short_line() {
        let line = serde_json::to_string(&at(0, What::BedClear)).expect("a line");
        assert_eq!(line, r#"{"at":0,"by":"you","event":"bed_clear"}"#);
        assert_eq!(
            serde_json::from_str::<Event>(&line).expect("an event"),
            at(0, What::BedClear)
        );
    }
}
