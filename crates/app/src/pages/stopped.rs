//! What the guard has stopped: today by kind, each day, and the latest tries.

use leptos::prelude::*;
use serde::Serialize;
use spool_core::api::Stopped;
use spool_core::guard::{Counts, Hour, Kind, Try};
use spool_core::route::Route;
use spool_core::time::Timestamp;

use crate::parts::{back_bar, icon, lines, when};
use crate::signals::{Signal, memo};
use crate::state::App;
use crate::when::{Day, around, day, day_name};

/// So many days are on the page, with today.
const DAYS: i64 = 5;
/// And so many of the latest tries.
const TRIES: usize = 5;

/// What was stopped today, where the phone is.
pub fn today(app: App) -> Signal<Counts> {
    let today = memo(move || day(app.now.get()));
    memo(move || {
        let today = today.get();
        app.guard.with(|stopped| {
            let hours = stopped.iter().flat_map(|stopped| &stopped.hours);
            hours
                .filter(|hour| day(hour.at) == today)
                .fold(Counts::default(), |sum, hour| sum.plus(hour.counts))
        })
    })
}

/// `212 tries were stopped today`.
pub fn said(tries: u64) -> String {
    match tries {
        0 => "Nothing was stopped today".to_owned(),
        1 => "1 try was stopped today".to_owned(),
        _ => format!("{tries} tries were stopped today"),
    }
}

/// What the tries were: `looking for other devices, asking for the time`.
pub fn kinds(counts: &Counts) -> String {
    let kinds = [
        (counts.nearby, "looking for other devices"),
        (counts.time, "asking for the time"),
        (counts.home, "reaching your home network"),
        (counts.internet, "reaching the internet"),
    ];
    let kinds: Vec<&str> = kinds
        .into_iter()
        .filter_map(|(count, kind)| (count > 0).then_some(kind))
        .collect();
    if kinds.is_empty() {
        "Each day, and the latest tries".to_owned()
    } else {
        kinds.join(", ")
    }
}

/// The four kinds with their numbers. The last two are the ones that matter.
pub fn by_kind(counts: Signal<Counts>) -> AnyView {
    let line = |name, count: fn(&Counts) -> u64, matters| {
        count_line(name, memo(move || counts.with(count)), matters)
    };
    [
        line("Looking for devices nearby", |counts| counts.nearby, false),
        line("Asking for the time", |counts| counts.time, false),
        line("Your home network", |counts| counts.home, true),
        line("The internet", |counts| counts.internet, true),
    ]
    .into_any()
}

/// A number behind what it counts. Zero is good, and anything else is bad where it `matters`.
pub fn count_line(name: &'static str, count: Signal<u64>, matters: bool) -> AnyView {
    let zero = memo(move || count.get() == 0);
    let bad = memo(move || matters && count.get() > 0);
    let count = memo(move || count.get().to_string());
    view! {
        <div class="count-line">
            <span>{name}</span>
            <span class="n" data-zero=zero data-bad=bad>{count}</span>
        </div>
    }
    .into_any()
}

/// One day. `None` when the printer was not in its Wi-Fi at all.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Daily {
    name: String,
    tries: Option<u64>,
}

/// The last days, today first. None of them is from before the counting began.
fn days(
    stopped: &Stopped,
    today: Day,
    day: impl Fn(Timestamp) -> Day,
    name: impl Fn(Day) -> String,
) -> Vec<Daily> {
    let began = stopped.since.map_or(today, &day);
    let first = began.0.clamp(today.0 - DAYS + 1, today.0);
    let hours = stopped.hours.iter();
    let hours: Vec<(Day, &Hour)> = hours.map(|hour| (day(hour.at), hour)).collect();
    (first..=today.0)
        .rev()
        .map(|which| {
            let of = || hours.iter().filter(|(day, _)| day.0 == which);
            let tries: u64 = of().map(|(_, hour)| hour.counts.total()).sum();
            let was_there = tries > 0 || of().any(|(_, hour)| hour.on);
            Daily {
                name: name(Day(which)),
                tries: was_there.then_some(tries),
            }
        })
        .collect()
}

fn each_day(app: App) -> AnyView {
    let today = memo(move || day(app.now.get()));
    let days = memo(move || {
        let today = today.get();
        app.guard.with(|stopped| {
            let nothing = Stopped::default();
            let stopped = stopped.as_deref().unwrap_or(&nothing);
            days(stopped, today, day, |which| day_name(which, today))
        })
    });
    let line = |day: Daily, _| {
        let zero = day.tries == Some(0);
        let tries = match day.tries {
            Some(tries) => {
                view! { <span class="n" data-zero=zero>{tries.to_string()}</span> }.into_any()
            }
            None => view! { <span class="s">"printer off"</span> }.into_any(),
        };
        view! { <div class="count-line"><span>{day.name}</span>{tries}</div> }.into_any()
    };
    view! {
        <section class="each-day">
            <h2 class="t2">"Each day"</h2>
            <div>{lines(days, line)}</div>
        </section>
    }
    .into_any()
}

/// One try, in words.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Tried {
    at: String,
    what: &'static str,
    to: String,
}

fn tried(one: &Try, at: String) -> Tried {
    Tried {
        at,
        what: match one.kind {
            Kind::Nearby => "Looking for devices",
            Kind::Time => "Asking for the time",
            Kind::Home => "Your home network",
            Kind::Internet => "The internet",
        },
        to: whereto(&one.to, one.port),
    }
}

fn whereto(to: &str, port: u16) -> String {
    let first = to.split('.').next().and_then(|first| first.parse().ok());
    // An address of a group, or the last one of a network, which all devices listen to.
    let is_group = matches!(first, Some(224..=239_u8)) || to.starts_with("ff");
    if is_group || to.ends_with(".255") {
        "to everything nearby".to_owned()
    } else {
        format!("to {to}, port {port}")
    }
}

fn latest_tries(app: App) -> AnyView {
    let tries = memo(move || {
        let now = app.now.get();
        app.guard.with(|stopped| {
            let tries = stopped.iter().flat_map(|stopped| &stopped.tries);
            tries
                .take(TRIES)
                .map(|one| tried(one, around(one.at, now)))
                .collect::<Vec<Tried>>()
        })
    });
    let none = memo(move || tries.with(Vec::is_empty));
    let line = |one: Tried, _| {
        view! {
            <div class="event">
                <span class="n">{one.at}</span>
                <span class="grow stack">
                    <span class="title">{one.what}</span>
                    <span class="s">{one.to}</span>
                </span>
            </div>
        }
        .into_any()
    };
    view! {
        <section hidden=none>
            <h2 class="t2">"The latest tries"</h2>
            <div>{lines(tries, line)}</div>
        </section>
    }
    .into_any()
}

/// The way to this page from the others.
pub fn more() -> AnyView {
    let path = Route::Stopped.path();
    view! {
        <a class="count-line line b" href=path>"Each day, and the latest tries"{icon("next")}</a>
    }
    .into_any()
}

pub fn page(app: App) -> AnyView {
    let counts = today(app);
    // After an alarm, where the packets were going is what matters most. Otherwise the folded phone has no
    // room for the tries, and does not miss them.
    let alarm = app.see(|view| view.guard.off.is_some());
    let above = when(alarm, move || latest_tries(app));
    let wide = memo(move || app.wide.get() && !alarm.get());
    let below = when(wide, move || latest_tries(app));
    let close = view! {
        <a class="touch end unfolded" href=Route::Log.path() aria-label="Back to today">
            {icon("close")}
        </a>
    }
    .into_any();
    view! {
        {back_bar(app, "What was stopped", close)}
        <div class="body stops">
            <p class="p">
                "Your server drops everything the printer sends, except its answers to this app. It counts what it drops."
            </p>
            {above}
            <section class="folded">
                <h2 class="t2">"Today, by kind"</h2>
                {by_kind(counts)}
            </section>
            {each_day(app)}
            {below}
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 60 * 60 * 1000;

    /// The counts of an hour, and whether the printer was there.
    fn hour(day: i64, at: i64, nearby: u64, on: bool) -> Hour {
        Hour {
            at: Timestamp((day * 24 + at) * HOUR),
            counts: Counts {
                nearby,
                ..Counts::default()
            },
            on,
        }
    }

    fn told(hours: &[Hour], today: i64) -> Vec<(String, Option<u64>)> {
        let day = |at: Timestamp| Day(at.0 / (24 * HOUR));
        let stopped = Stopped {
            since: hours.first().map(|hour| hour.at),
            hours: hours.to_vec(),
            ..Stopped::default()
        };
        days(&stopped, Day(today), day, |which| {
            format!("day {}", which.0)
        })
        .into_iter()
        .map(|day| (day.name, day.tries))
        .collect()
    }

    fn line(day: i64, tries: impl Into<Option<u64>>) -> (String, Option<u64>) {
        (format!("day {day}"), tries.into())
    }

    #[test]
    fn a_day_adds_up_its_hours() {
        let hours = [
            hour(9, 18, 100, true),
            hour(10, 7, 4, true),
            hour(10, 8, 5, true),
        ];
        assert_eq!(told(&hours, 10), [line(10, 9), line(9, 100)]);
    }

    #[test]
    fn a_day_without_the_printer_is_not_a_day_without_tries() {
        let hours = [hour(7, 18, 3, true), hour(9, 18, 0, true)];
        assert_eq!(
            told(&hours, 10),
            [line(10, None), line(9, 0), line(8, None), line(7, 3)]
        );
    }

    #[test]
    fn only_the_last_five_days_are_shown() {
        let hours: Vec<Hour> = (0..30).map(|day| hour(day, 3, 1, true)).collect();
        let days = told(&hours, 29);
        assert_eq!((days.len(), &days[4].0), (5, &"day 25".to_owned()));
    }

    #[test]
    fn before_anything_was_counted_there_is_only_today() {
        assert_eq!(told(&[], 10), [line(10, None)]);
    }

    #[test]
    fn the_words_fit_the_number() {
        assert_eq!(said(0), "Nothing was stopped today");
        assert_eq!(said(1), "1 try was stopped today");
        assert_eq!(said(212), "212 tries were stopped today");
        let counts = Counts {
            nearby: 198,
            time: 14,
            ..Counts::default()
        };
        assert_eq!(
            kinds(&counts),
            "looking for other devices, asking for the time"
        );
        let counts = Counts {
            home: 1,
            ..Counts::default()
        };
        assert_eq!(kinds(&counts), "reaching your home network");
        assert_eq!(kinds(&Counts::default()), "Each day, and the latest tries");
    }

    #[test]
    fn an_address_that_means_everybody_is_said_in_words() {
        for everybody in [
            "255.255.255.255",
            "239.255.255.250",
            "192.168.7.255",
            "ff02::fb",
        ] {
            assert_eq!(
                whereto(everybody, 1900),
                "to everything nearby",
                "{everybody}"
            );
        }
        assert_eq!(whereto("192.168.1.1", 443), "to 192.168.1.1, port 443");
        assert_eq!(whereto("fd12::1", 53), "to fd12::1, port 53");
    }
}
