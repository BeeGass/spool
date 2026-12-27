//! What the guard next door has seen and counted, and what it is asked for. The two only share files: the
//! guard runs as root, and this service has no rights at all.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use spool_core::api::Stopped;
use spool_core::guard::{Ask, Reading, Tally};
use spool_core::time::{MINUTE, Moment, SECOND, Timestamp};
use tokio::select;
use tokio_util::sync::CancellationToken;

use crate::clock::Clock;
use crate::desk::Desk;
use crate::keeper::Keeper;
use crate::trouble::Trouble;

/// The watcher writes every 10 seconds. Looking a little more often costs nothing, because its file is in
/// memory, and shows a Wi-Fi that was switched on again sooner.
const LOOK_EVERY: u64 = 2 * SECOND;

/// The counts are written with each event anyway, and otherwise so often.
const KEEP_EVERY: u64 = 6 * 60 * MINUTE;

/// A reading from before a restart says nothing about now.
const STALE: i64 = 40 * SECOND as i64;

/// The phone shows five days, and its days begin at another hour than those here.
const DAYS: i64 = 8;

#[derive(Debug)]
pub struct Guard {
    /// Where the watcher writes. `None` when there is no guard on this machine.
    folder: Option<PathBuf>,
    /// Where it can be asked.
    asks: PathBuf,
    seen: Mutex<Seen>,
    desk: Arc<Desk>,
    trouble: Trouble,
}

#[derive(Debug)]
struct Seen {
    tally: Tally,
    /// There are counts that the card does not know.
    changed: bool,
    last: Option<Reading>,
}

impl Guard {
    pub fn new(
        folder: Option<PathBuf>,
        asks: PathBuf,
        tally: Tally,
        desk: Arc<Desk>,
        trouble: Trouble,
    ) -> Self {
        Self {
            folder,
            asks,
            seen: Mutex::new(Seen {
                tally,
                changed: false,
                last: None,
            }),
            desk,
            trouble,
        }
    }

    /// Creates an empty file with the name of the wish. A helper that runs as root takes it away.
    pub fn ask(&self, ask: Ask) {
        if self.folder.is_none() {
            return;
        }
        let asked = fs::create_dir_all(&self.asks)
            .and_then(|()| fs::write(self.asks.join(ask.name()), b""));
        if let Err(error) = asked {
            self.trouble.say("asking the guard", error);
        }
    }

    /// What the Log tab shows about it.
    pub fn stopped(&self, now: Timestamp) -> Stopped {
        let seen = self.seen();
        let last = seen.last.as_ref();
        let mut tries = last.map_or_else(Vec::new, |last| last.tries.clone());
        tries.sort_by_key(|one| std::cmp::Reverse(one.at));
        Stopped {
            since: seen.tally.since(),
            hours: seen.tally.latest(now, DAYS),
            got_past: last.map_or(0, |last| last.got_past),
            tries,
            at: last.map(|last| last.at),
        }
    }

    /// Writes the counts, if there are new ones.
    pub fn keep(&self) {
        let mut seen = self.seen();
        if std::mem::take(&mut seen.changed) {
            let tally = seen.tally.clone();
            self.desk.write("the counts of the guard", move |store| {
                store.keep_tally(&tally)
            });
        }
    }

    pub async fn run(self: Arc<Self>, keeper: Keeper, clock: Clock, stop: CancellationToken) {
        let Some(folder) = &self.folder else {
            return;
        };
        let mut kept = Moment::default();
        loop {
            let now = clock.now();
            if now.up.since(kept) >= KEEP_EVERY {
                kept = now.up;
                self.keep();
            }
            if let Some((reading, counted)) = self.look(folder, now.wall) {
                keeper
                    .tell(move |console, now| {
                        console.guard(now, &reading);
                        if counted {
                            console.guard_counted();
                        }
                    })
                    .await;
            }
            select! {
                () = stop.cancelled() => return,
                () = clock.sleep(LOOK_EVERY) => {}
            }
        }
    }

    /// A reading that is new, and whether it holds new counts.
    fn look(&self, folder: &Path, now: Timestamp) -> Option<(Reading, bool)> {
        let text = match fs::read(folder.join("now.json")) {
            Ok(text) => text,
            // The watcher has not written anything yet.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                self.trouble.say("reading the guard", error);
                return None;
            }
        };
        let reading: Reading = match serde_json::from_slice(&text) {
            Ok(reading) => reading,
            Err(error) => {
                self.trouble.say("reading the guard", error);
                return None;
            }
        };
        let mut seen = self.seen();
        let new = match &seen.last {
            Some(last) => last.at != reading.at,
            None => (now.0 - reading.at.0).abs() < STALE,
        };
        if !new {
            return None;
        }
        self.trouble.over("reading the guard");
        let before = seen.tally.clone();
        let mut counted = seen.tally.read(&reading);
        seen.changed |= seen.tally != before;
        counted |= seen
            .last
            .as_ref()
            .is_none_or(|last| (last.got_past, &last.tries) != (reading.got_past, &reading.tries));
        seen.last = Some(reading.clone());
        Some((reading, counted))
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
