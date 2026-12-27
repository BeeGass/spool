//! What has happened, the latest first and day by day. The list goes on further back for as long as
//! somebody scrolls.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use spool_core::api;
use spool_core::history::Event;
use spool_core::texts;
use spool_core::time::Timestamp;

use crate::fetch;
use crate::parts::lines;
use crate::signals::{Kept, Node, RwSignal, Signal, effect, memo};
use crate::state::App;
use crate::when::{self, Day};

/// So many events are on the page at first, and so many more when its end comes near.
const FIRST: usize = 30;
const MORE: usize = 50;

/// The log, as far back as it was read.
#[derive(Clone, Debug, Default, PartialEq)]
struct Past {
    /// The latest first.
    events: Vec<Event>,
    /// There is nothing before these.
    whole: bool,
}

impl Past {
    /// Takes in a page of the log: the latest one, or the one that comes before what is known.
    fn read(&mut self, page: &[Event]) {
        let begins = page.len() < api::EVENTS;
        let (Some(latest), Some(oldest)) = (page.first(), page.last()) else {
            self.whole = true;
            return;
        };
        let known = std::mem::take(&mut self.events);
        // After a long time away nobody has read what lies between this page and the known events.
        let gap = known.first().is_some_and(|event| event.at < oldest.at);
        let is_before =
            |event: &Event| !begins && !gap && event.at <= oldest.at && !page.contains(event);
        let after = known.iter().filter(|event| event.at > latest.at);
        let before: Vec<Event> = known
            .iter()
            .filter(|event| is_before(event))
            .cloned()
            .collect();
        self.whole = begins || (!before.is_empty() && self.whole);
        self.events = after.chain(page).cloned().chain(before).collect();
    }
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Serialize)]
enum Row {
    /// Today nothing has happened so far.
    Quiet,
    Day(String),
    Event(Event),
    /// The very first event stands above this.
    Begin,
}

/// What comes below the word Today: its events, and then each day before it with its name.
fn rows(
    past: &Past,
    shown: usize,
    today: Day,
    day: impl Fn(Timestamp) -> Day,
    name: impl Fn(Day) -> String,
) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut last = today;
    let events = past.events.iter().take(shown);
    for event in events.filter(|event| texts::event(event).is_some()) {
        let day = day(event.at);
        if day < last {
            if rows.is_empty() {
                rows.push(Row::Quiet);
            }
            rows.push(Row::Day(name(day)));
            last = day;
        }
        rows.push(Row::Event(event.clone()));
    }
    if rows.is_empty() {
        rows.push(Row::Quiet);
    } else if past.whole && shown >= past.events.len() {
        rows.push(Row::Begin);
    }
    rows
}

#[derive(Clone, Copy)]
pub struct Diary {
    past: RwSignal<Past>,
    shown: RwSignal<usize>,
    /// The service was asked for what comes before.
    asked: Kept<bool>,
    rows: Signal<Vec<Row>>,
}

impl Diary {
    pub fn new(app: App) -> Self {
        let past = RwSignal::new(Past::default());
        let shown = RwSignal::new(FIRST);
        effect(move || {
            if let Some(latest) = app.log.get() {
                past.update(|past| past.read(&latest));
            }
        });
        let today = memo(move || when::day(app.now.get()));
        let rows = memo(move || {
            // Before the first answer nobody knows whether anything has happened.
            if app.log.with(Option::is_none) {
                return Vec::new();
            }
            let today = today.get();
            let name = |day| when::day_name(day, today);
            past.with(|past| rows(past, shown.get(), today, when::day, name))
        });
        Self {
            past,
            shown,
            asked: Kept::new(false),
            rows,
        }
    }

    /// Called while somebody scrolls: before the end of the page is reached, more is there.
    pub fn scrolled(self, pane: Node) {
        let Some(pane) = pane.get_untracked() else {
            return;
        };
        let below = pane.scroll_height() - pane.scroll_top() - pane.client_height();
        if below < pane.client_height() {
            self.go_on();
        }
    }

    fn go_on(self) {
        let (known, whole, oldest) = self.past.with_untracked(|past| {
            let oldest = past.events.last().map(|event| event.at);
            (past.events.len(), past.whole, oldest)
        });
        if self.shown.get_untracked() < known {
            self.shown.update(|shown| *shown += MORE);
            return;
        }
        let Some(oldest) = oldest.filter(|_| !whole) else {
            return;
        };
        if self.asked.replace(true) {
            return;
        }
        spawn_local(async move {
            let page = fetch::get::<Vec<Event>>(&format!("/app/log?before={}", oldest.0)).await;
            self.asked.set(false);
            // Without an answer the next scroll asks again.
            if let Ok(page) = page {
                self.past.update(|past| past.read(&page));
                self.shown.update(|shown| *shown += MORE);
            }
        });
    }

    pub fn view(self) -> AnyView {
        view! { <div class="diary">{lines(self.rows, |row, _| line(row))}</div> }.into_any()
    }
}

fn line(row: Row) -> AnyView {
    match row {
        Row::Quiet => view! { <p class="p">"Nothing has happened yet."</p> }.into_any(),
        Row::Day(name) => view! { <h2 class="t2 day">{name}</h2> }.into_any(),
        Row::Event(event) => {
            let said = texts::event(&event).map(|text| {
                view! {
                    <span class="grow stack">
                        <span class="title">{text.title}</span>
                        <span class="s">{text.detail}</span>
                    </span>
                }
                .into_any()
            });
            view! { <div class="event"><span class="n">{when::clock(event.at)}</span>{said}</div> }
                .into_any()
        }
        Row::Begin => view! { <p class="s begin">"The log begins here."</p> }.into_any(),
    }
}

#[cfg(test)]
mod tests {
    use spool_core::history::{What, Who};

    use super::*;

    /// One event in every minute.
    fn events(minutes: impl DoubleEndedIterator<Item = i64>) -> Vec<Event> {
        minutes
            .rev()
            .map(|minute| Event {
                at: Timestamp::from_seconds(minute * 60),
                by: Who::You,
                what: What::BedClear,
            })
            .collect()
    }

    fn minutes(past: &Past) -> Vec<i64> {
        past.events
            .iter()
            .map(|event| event.at.seconds() / 60)
            .collect()
    }

    const PAGE: i64 = api::EVENTS as i64;

    #[test]
    fn older_pages_are_put_behind_the_latest_one() {
        let mut past = Past::default();
        past.read(&events(300..300 + PAGE));
        assert_eq!((past.events.len(), past.whole), (200, false));
        past.read(&events(100..300));
        past.read(&events(40..100));
        assert_eq!(minutes(&past), (40..500).rev().collect::<Vec<_>>());
        assert!(past.whole, "the last page was not full");
    }

    #[test]
    fn what_was_read_stays_when_the_latest_page_moves_on() {
        let mut past = Past::default();
        past.read(&events(300..500));
        past.read(&events(250..300));
        past.read(&events(303..503));
        assert_eq!(minutes(&past), (250..503).rev().collect::<Vec<_>>());
        assert!(past.whole, "that it begins at 250 is still true");
    }

    #[test]
    fn after_a_long_time_away_nothing_is_left_out_silently() {
        let mut past = Past::default();
        past.read(&events(0..150));
        assert!(past.whole);
        past.read(&events(400..600));
        assert_eq!(minutes(&past), (400..600).rev().collect::<Vec<_>>());
        assert!(!past.whole, "what lies between can still be asked for");
    }

    #[test]
    fn an_empty_answer_means_that_there_is_nothing_before() {
        let mut past = Past::default();
        past.read(&events(0..PAGE));
        assert!(!past.whole);
        past.read(&[]);
        assert_eq!((past.events.len(), past.whole), (200, true));
    }

    /// Days of a hundred minutes.
    fn told(past: &Past, shown: usize, today: i64) -> Vec<String> {
        let day = |at: Timestamp| Day(at.seconds() / 6000);
        rows(past, shown, Day(today), day, |day| format!("day {}", day.0))
            .into_iter()
            .map(|row| match row {
                Row::Quiet => "quiet".to_owned(),
                Row::Day(name) => name,
                Row::Event(event) => (event.at.seconds() / 60).to_string(),
                Row::Begin => "begin".to_owned(),
            })
            .collect()
    }

    fn past(minutes: &[i64], whole: bool) -> Past {
        let mut minutes = minutes.to_vec();
        minutes.sort_unstable();
        Past {
            events: events(minutes.into_iter()),
            whole,
        }
    }

    #[test]
    fn every_day_but_today_has_its_name_above_it() {
        let past = past(&[210, 205, 150, 20], true);
        assert_eq!(
            told(&past, 30, 2),
            ["210", "205", "day 1", "150", "day 0", "20", "begin"]
        );
        assert_eq!(told(&past, 3, 2), ["210", "205", "day 1", "150"]);
    }

    #[test]
    fn a_day_on_which_nothing_happened_yet_says_so() {
        assert_eq!(told(&past(&[150], false), 30, 3), ["quiet", "day 1", "150"]);
        assert_eq!(told(&past(&[], true), 30, 3), ["quiet"]);
    }

    #[test]
    fn an_event_from_just_after_midnight_does_not_need_the_clock_of_the_phone() {
        // The app hears of the time every few seconds, and of events at once.
        assert_eq!(told(&past(&[300, 299], false), 30, 2), ["300", "299"]);
    }

    #[test]
    fn what_only_the_service_wants_to_know_is_no_line() {
        let mut past = past(&[210], false);
        past.events.insert(
            0,
            Event {
                at: Timestamp::from_seconds(211 * 60),
                by: Who::Printer,
                what: What::Printing {
                    number: 1,
                    after: 11,
                },
            },
        );
        assert_eq!(told(&past, 30, 2), ["210"]);
    }
}
