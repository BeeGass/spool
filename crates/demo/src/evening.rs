//! The example evening of the documents, 25 December 2026: what is kept at each time of it.

use std::io;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;

use pretend::samples::{self, Video};
use spool_core::guard::{Counts, Kind, Off, Reading, Tally, Try};
use spool_core::history::{Event, What, Who};
use spool_core::time::Timestamp;
use spool_core::tint::Rgb;
use spool_core::view::{FileId, Origin, Side, Source, Timelapse};
use spool_server::store::{Kept, Printer, Store, fingerprint};

use crate::Trouble;
use crate::house::Evening;

/// Midnight before the evening, in New York.
const MIDNIGHT: Timestamp = Timestamp::from_seconds(1_798_174_800);

/// A time of the evening. After 24 hours the next day begins, and negative days lie before it.
pub const fn at(day: i64, hour: i64, minute: i64) -> Timestamp {
    MIDNIGHT.plus_minutes((day * 24 + hour) * 60 + minute)
}

/// What happened today.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Story {
    /// The white trophy, and later the black bracket.
    #[default]
    Trophy,
    /// The same evening, but instead of the bracket the filament is dried.
    Dry,
    /// Six blue clips in the afternoon.
    Clips,
    /// The app is new. Nothing was ever printed.
    FirstDay,
}

/// A sliced file: its name, when it came, and from where.
const FILES: [(&str, Timestamp, Origin); 5] = [
    ("spiral-vase", at(-16, 19, 20), Origin::Laptop),
    ("knurled-knob", at(-11, 18, 2), Origin::Laptop),
    ("cable-clip", at(-6, 15, 12), Origin::Phone),
    ("globe-trophy", at(0, 17, 58), Origin::Laptop),
    ("hinge-bracket", at(0, 22, 5), Origin::Laptop),
];

/// A finished print: its file, its number, start, minutes, grams, layers, and the video's length and size.
struct Done {
    name: &'static str,
    number: u64,
    started: Timestamp,
    minutes: u32,
    grams: u16,
    layers: u32,
    seconds: u16,
    megabytes: usize,
}

const DONE: [Done; 4] = [
    Done {
        name: "spiral-vase",
        number: 1,
        started: at(-16, 19, 41),
        minutes: 136,
        grams: 74,
        layers: 600,
        seconds: 31,
        megabytes: 21,
    },
    Done {
        name: "knurled-knob",
        number: 2,
        started: at(-11, 18, 9),
        minutes: 37,
        grams: 12,
        layers: 72,
        seconds: 11,
        megabytes: 7,
    },
    Done {
        name: "cable-clip",
        number: 3,
        started: at(-6, 15, 30),
        minutes: 49,
        grams: 19,
        layers: 90,
        seconds: 14,
        megabytes: 9,
    },
    Done {
        name: "globe-trophy",
        number: 4,
        started: at(0, 18, 7),
        minutes: 211,
        grams: 68,
        layers: 500,
        seconds: 38,
        megabytes: 24,
    },
];

/// What takes a while to make, and is the same for every state.
pub struct Things {
    /// None of them without `ffmpeg`.
    videos: Vec<Option<Video>>,
}

impl Things {
    pub async fn make(ffmpeg: &Path) -> Result<Arc<Self>, Trouble> {
        // The files are drawn once as well, and later only read.
        let files = tokio::task::spawn_blocking(samples::all);
        let made = DONE.each_ref().map(|print| {
            let (name, seconds, ffmpeg) = (print.name, print.seconds, ffmpeg.to_owned());
            tokio::spawn(async move { samples::video(&ffmpeg, name, seconds.into()).await })
        });
        let mut videos = Vec::new();
        for (video, print) in made.into_iter().zip(&DONE) {
            videos.push(match video.await.map_err(|_| Trouble::Ended)? {
                Ok(mut video) => {
                    fill(&mut video.film, print.megabytes * 1_000_000);
                    Some(video)
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            });
        }
        files.await.map_err(|_| Trouble::Ended)?;
        Ok(Arc::new(Self { videos }))
    }

    /// Whether `ffmpeg` is there, which draws the pictures and the videos.
    pub fn has_pictures(&self) -> bool {
        self.videos.iter().all(Option::is_some)
    }
}

/// Makes a film as large as the story says. A player skips a box named `free`.
fn fill(film: &mut Vec<u8>, size: usize) {
    if let Ok(more) = u32::try_from(size.saturating_sub(film.len()))
        && more >= 8
    {
        film.extend(more.to_be_bytes());
        film.extend(b"free");
        film.resize(size, 0);
    }
}

fn event(at: Timestamp, by: Who, what: What) -> Event {
    Event { at, by, what }
}

/// Writes into an empty folder what the server knows at a time of the evening.
pub fn lay_out(store: &Store, evening: &Evening, things: &Things) -> Result<(), Trouble> {
    let Evening { story, now, .. } = *evening;
    let printer = pretend::Options::default();
    store.keep_printer(&Printer {
        serial: printer.serial,
        code: printer.code,
        address: Some(Ipv4Addr::LOCALHOST.into()),
        certificate: None,
        finished: true,
    })?;
    store.keep_tally(&tally(now))?;
    let mut events = Vec::new();
    if story == Story::FirstDay {
        events.push(event(at(0, 17, 40), Who::Printer, What::Joined));
        return keep(store, events, evening);
    }
    let mut ids: Vec<(&str, FileId)> = Vec::new();
    for sample in samples::all() {
        let Some((name, arrived, from)) = FILES
            .into_iter()
            .find(|(name, ..)| sample.name.strip_suffix(".gcode.3mf") == Some(name))
        else {
            continue;
        };
        if arrived > now {
            continue;
        }
        let mut plates = store.add_file(sample.name, &sample.content[..], from, arrived)?;
        let is_new = arrived >= at(0, 22, 0);
        for Kept { sliced, .. } in &mut plates {
            sliced.fresh = is_new;
        }
        if let Some(first) = plates.first() {
            let id = first.sliced.id.clone();
            store.keep_plates(fingerprint(&id), &plates)?;
            ids.push((name, id));
        }
        let what = What::Arrived {
            name: name.to_owned(),
            from,
        };
        events.push(event(arrived, Who::You, what));
    }
    let id = |name: &str| {
        ids.iter()
            .find(|(known, _)| *known == name)
            .map(|(_, id)| id.clone())
    };

    let started = |at: Timestamp, number, name: &str, spools: &[Source]| {
        let what = What::Started {
            number,
            name: name.to_owned(),
            file: id(name),
            level_bed: true,
            flow_test: false,
            timelapse: Some(true),
            spools: spools.to_vec(),
        };
        [
            event(at.plus_minutes(-2), Who::You, What::BedClear),
            event(at, Who::You, what),
            event(
                at.plus_minutes(11),
                Who::Printer,
                What::Printing { number, after: 11 },
            ),
        ]
    };
    for (print, video) in DONE.iter().zip(&things.videos) {
        let ended = print.started.plus_minutes(print.minutes.into());
        let is_today = print.started > at(0, 0, 0);
        if ended > now || (is_today && story == Story::Clips) {
            continue;
        }
        let slot = if print.name == "cable-clip" { 3 } else { 2 };
        events.extend(started(
            print.started,
            print.number,
            print.name,
            &[Source::Slot(slot)],
        ));
        let what = What::Finished {
            number: print.number,
            name: print.name.to_owned(),
            took: Some(print.minutes),
            grams: Some(print.grams),
        };
        events.push(event(ended, Who::Printer, what));
        let Some(video) = video else {
            continue;
        };
        let about = Timelapse {
            name: format!("video-{}.mp4", print.number),
            title: print.name.to_owned(),
            seconds: Some(print.seconds),
            size: 0,
            started: Some(print.started),
            ended,
            layers: Some(print.layers),
            file: id(print.name),
        };
        store.add_timelapse(about, &video.film, Some(&video.picture))?;
    }

    let white = What::SpoolPut {
        at: Source::Slot(2),
        kind: "PLA".into(),
        colour: Some(Rgb([0xF5, 0xF4, 0xF0])),
        chip: true,
    };
    let loose = |number, layer| What::Paused {
        number,
        code: Some("0300 8003".into()),
        layer: Some(layer),
    };
    match story {
        Story::FirstDay => {}
        Story::Trophy | Story::Dry => {
            events.push(event(at(0, 17, 40), Who::Printer, What::Joined));
            events.push(event(at(0, 17, 52), Who::Printer, white));
            if now < at(0, 21, 38) {
                events.extend(started(at(0, 18, 7), 4, "globe-trophy", &[Source::Slot(2)]));
            }
            events.push(event(at(0, 21, 12), Who::Printer, loose(4, 437)));
            events.push(event(at(0, 21, 16), Who::You, What::Resumed { number: 4 }));
            let spools = [Source::Slot(1), Source::Outside(Side::Right)];
            if story == Story::Trophy {
                events.extend(started(at(0, 22, 9), 5, "hinge-bracket", &spools));
            } else if now > at(0, 22, 20) {
                let what = What::Drying {
                    degrees: Some(45),
                    hours: Some(12),
                    humidity: Some(24),
                };
                events.push(event(at(0, 22, 20), Who::You, what));
            }
        }
        Story::Clips => {
            events.push(event(at(0, 13, 40), Who::Printer, What::Joined));
            events.extend(started(at(0, 14, 5), 4, "cable-clip", &[Source::Slot(3)]));
        }
    }
    keep(store, events, evening)
}

/// Writes down what has happened so far. Without a guard nobody sees who joins the Wi-Fi.
fn keep(store: &Store, mut events: Vec<Event>, evening: &Evening) -> Result<(), Trouble> {
    events.retain(|event| {
        event.at <= evening.now && (evening.guarded || !matches!(event.what, What::Joined))
    });
    events.sort_by_key(|event| event.at);
    for event in &events {
        store.add_event(event)?;
    }
    Ok(())
}

/// The rules were loaded once, before all of this.
const LOADING: &str = "the sample";

/// What was stopped on the days before, and today until now.
fn tally(now: Timestamp) -> Tally {
    /// Day, first and last hour, and what was stopped in all of them together.
    const DAYS: [(i64, i64, i64, Counts); 3] = [
        (-4, 18, 22, counts(190, 15)),
        (-1, 17, 21, counts(174, 13)),
        (0, 17, 20, counts(198, 14)),
    ];
    let mut tally = Tally::default();
    let mut before = Counts::default();
    for (day, first, last, all) in DAYS {
        let hours = last - first + 1;
        for hour in first..=last {
            let begins = at(day, hour, 30);
            if begins > now {
                break;
            }
            let share = |of: u64| {
                let (n, hours) = ((hour - first) as u64, hours as u64);
                of * (n + 1) / hours - of * n / hours
            };
            before = before.plus(counts(share(all.nearby), share(all.time)));
            tally.read(&Reading {
                at: begins,
                joined: true,
                loading: LOADING.into(),
                counters: before,
                ..Reading::default()
            });
        }
    }
    tally
}

const fn counts(nearby: u64, time: u64) -> Counts {
    Counts {
        nearby,
        time,
        home: 0,
        internet: 0,
    }
}

/// What the guard writes now. With `off` the printer got past the first wall, and its Wi-Fi is off.
pub fn reading(now: Timestamp, off: Option<Off>) -> Reading {
    let nearby = |ago: i64, port| Try {
        at: now.plus_minutes(-ago),
        to: "255.255.255.255".into(),
        port,
        kind: Kind::Nearby,
    };
    let mut tries = vec![
        nearby(1, 2021),
        nearby(4, 1900),
        Try {
            at: now.plus_minutes(-9),
            to: "255.255.255.255".into(),
            port: 123,
            kind: Kind::Time,
        },
        nearby(14, 2021),
        nearby(19, 1900),
    ];
    if let Some(off) = off {
        tries.insert(
            0,
            Try {
                at: off.at,
                to: "192.168.1.1".into(),
                port: 443,
                kind: Kind::Home,
            },
        );
    }
    // The counters stand where the tally has left them, so that nothing is added.
    let mut counters = Counts::default();
    for hour in &tally(now).hours {
        counters = counters.plus(hour.counts);
    }
    if let Some(off) = off {
        // The second wall has stopped them, and what it stops counts too.
        counters = counters.plus(Counts {
            home: off.home,
            internet: off.internet,
            ..Counts::default()
        });
    }
    Reading {
        at: now,
        rules: true,
        wifi: off.is_none(),
        joined: off.is_none(),
        loading: LOADING.into(),
        counters,
        got_past: off.map_or(0, |off| off.packets),
        off,
        tries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_adds_up_to_what_the_design_says() {
        let tally = tally(at(0, 22, 9));
        let of = |day: i64| {
            let hours = tally.hours.iter();
            let hours =
                hours.filter(|hour| hour.at >= at(day, 0, 0) && hour.at < at(day + 1, 0, 0));
            hours.map(|hour| hour.counts.total()).sum::<u64>()
        };
        assert_eq!([-4, -3, -2, -1, 0].map(of), [205, 0, 0, 187, 212]);
    }

    #[test]
    fn a_film_grows_to_the_size_of_the_story() {
        let mut film = vec![1, 2, 3];
        fill(&mut film, 40);
        assert_eq!((film.len(), &film[3..11]), (40, &b"\0\0\0\x25free"[..]));
    }
}
