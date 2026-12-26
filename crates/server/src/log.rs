//! What the Log tab shows. The latest events are in memory, and only somebody who scrolls far back needs
//! the card.

use std::sync::{Mutex, PoisonError};

use spool_core::api::EVENTS;
use spool_core::history::Event;
use spool_core::time::Timestamp;

use crate::store::Store;

/// So many events stay in memory.
const LATEST: usize = 5 * EVENTS;

#[derive(Debug)]
pub struct Log {
    store: Store,
    latest: Mutex<Latest>,
}

#[derive(Debug)]
struct Latest {
    /// In the order in which they happened.
    events: Vec<Event>,
    /// There are older ones on the card.
    older: bool,
}

impl Log {
    /// `events` is everything on the card, the oldest first.
    pub fn new(store: Store, mut events: Vec<Event>) -> Self {
        let older = events.len() > LATEST;
        if older {
            events.drain(..events.len() - LATEST);
        }
        events.shrink_to_fit();
        Self {
            store,
            latest: Mutex::new(Latest { events, older }),
        }
    }

    pub fn add(&self, event: Event) {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        // Some are told a little after they happened.
        let at = latest.events.partition_point(|old| old.at <= event.at);
        latest.events.insert(at, event);
        if latest.events.len() > 2 * LATEST {
            latest.events.drain(..LATEST);
            latest.older = true;
        }
    }

    /// The events before a time, the newest first. Blocks if they are not in memory any more.
    pub fn before(&self, before: Option<Timestamp>) -> Vec<Event> {
        let all = {
            let latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
            let page = page(&latest.events, before);
            if page.len() >= EVENTS || !latest.older {
                return page;
            }
            drop(latest);
            self.store.events()
        };
        all.map_or_else(|_| Vec::new(), |events| page(&events, before))
    }
}

fn page(events: &[Event], before: Option<Timestamp>) -> Vec<Event> {
    let end = before.map_or(events.len(), |before| {
        events.partition_point(|event| event.at < before)
    });
    let mut begin = end.saturating_sub(EVENTS);
    // The next page begins before the time of the last event of this one. So all of that time are here.
    while begin > 0 && events[begin - 1].at == events[begin].at {
        begin -= 1;
    }
    events[begin..end].iter().rev().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use spool_core::history::{What, Who};

    fn event(at: i64) -> Event {
        Event {
            at: Timestamp(at),
            by: Who::You,
            what: What::BedClear,
        }
    }

    fn times(events: &[Event]) -> Vec<i64> {
        events.iter().map(|event| event.at.0).collect()
    }

    #[test]
    fn the_whole_log_can_be_read_page_by_page() {
        let folder = tempfile::tempdir().expect("a folder");
        let store = Store::open(folder.path()).expect("a store");
        // Two events in the same moment, right where a page would end.
        let all: Vec<i64> = (0..2500)
            .map(|n| if n == 2300 { 2299 } else { n })
            .collect();
        let events: Vec<Event> = all.iter().map(|&at| event(at)).collect();
        let line = |event| serde_json::to_string(event).expect("a line") + "\n";
        let lines: String = events.iter().map(line).collect();
        std::fs::write(folder.path().join("log/1970-01.jsonl"), lines).expect("written");
        let log = Log::new(store, events);
        let mut read = Vec::new();
        let mut before = None;
        loop {
            let page = log.before(before);
            let Some(last) = page.last() else { break };
            before = Some(last.at);
            read.extend(times(&page));
        }
        read.reverse();
        assert_eq!(read, all);
    }

    #[test]
    fn an_event_that_comes_late_gets_its_place() {
        let folder = tempfile::tempdir().expect("a folder");
        let store = Store::open(folder.path()).expect("a store");
        let log = Log::new(store, vec![event(1), event(5)]);
        log.add(event(3));
        log.add(event(9));
        assert_eq!(times(&log.before(None)), [9, 5, 3, 1]);
        assert_eq!(times(&log.before(Some(Timestamp(5)))), [3, 1]);
    }
}
