//! The printer cannot be seen: the phone does not reach the server, the server does not reach the printer,
//! or the guard has switched the Wi-Fi off. Three lines say how far the way still works.

use leptos::prelude::*;
use spool_core::route::Route;
use spool_core::texts;
use spool_core::view::{Do, Screen, View};

use crate::link;
use crate::parts::{Key, check, do_key, key};
use crate::signals::{Signal, memo};
use crate::state::{App, Face, Link};
use crate::when;

use super::band;

/// One line of the way from the phone to the printer.
type Mark = (&'static str, Signal<&'static str>, Signal<String>);

/// What one of these pages says.
struct Gone {
    title: &'static str,
    first: Signal<String>,
    second: Signal<String>,
    marks: Vec<Mark>,
    key: Key,
    note: Signal<&'static str>,
}

const BY_ITSELF: &str = "It also tries by itself every 10 seconds.";

pub fn story(app: App, face: Face) -> AnyView {
    let gone = match face {
        Face::Guard => guard(app),
        Face::NoAnswer => no_answer(app),
        // The other faces have pages of their own.
        _ => offline(app),
    };
    let marks: Vec<AnyView> = gone
        .marks
        .into_iter()
        .map(|(title, is, says)| check(is, title, says))
        .collect();
    view! {
        <div class="story">
            {band(app)}
            <div class="left">
                <div class="text">
                    <h1 class="t1">{gone.title}</h1>
                    <p class="p">{gone.first}</p>
                </div>
                <p class="p second">{gone.second}</p>
            </div>
            <div class="right">
                <div class="marks" role="list">{marks}</div>
                <div class="try">
                    {gone.key.main().class("big").view()}
                    <p class="s">{gone.note}</p>
                </div>
            </div>
        </div>
    }
    .into_any()
}

fn words(words: &'static str) -> Signal<String> {
    Signal::stored(words.to_owned())
}

fn is(is: &'static str) -> Signal<&'static str> {
    Signal::stored(is)
}

fn offline(app: App) -> Gone {
    let network = app.network;
    let first = memo(move || {
        let at = app.view.with(|view| view.at);
        let at = app.time(at);
        app.view
            .with(|view| texts::carries_on(view.job.as_ref(), Some(&at), &|at| app.time(at)))
    });
    let second = memo(move || {
        if network.get() {
            "Check that it is on. If you reach it through Tailscale, check that Tailscale is on too."
        } else {
            "The phone has no network. The app goes on by itself when it is back."
        }
        .to_owned()
    });
    let since = memo(move || match app.link.get() {
        Link::Down { since } if network.get() => format!("no answer since {}", app.time(since)),
        _ => "can’t be reached without a network".to_owned(),
    });
    let phone_is = memo(move || if network.get() { "done" } else { "wrong" });
    let phone_says = memo(move || {
        if network.get() {
            "online"
        } else {
            "no network"
        }
        .to_owned()
    });
    let server_is = memo(move || if network.get() { "wrong" } else { "open" });
    Gone {
        title: "Can’t reach your server",
        first,
        second,
        marks: vec![
            ("This phone", phone_is, phone_says),
            ("Your server", server_is, since),
            (
                "The printer",
                is("open"),
                words("can’t be seen without the server"),
            ),
        ],
        key: key(app, "Try now")
            .sign("retry")
            .on(move || link::again(app)),
        note: is(BY_ITSELF),
    }
}

fn since(view: &View) -> Option<spool_core::time::Timestamp> {
    match view.screen {
        Screen::NoAnswer { since } | Screen::Guard { since } => Some(since),
        _ => None,
    }
}

fn no_answer(app: App) -> Gone {
    let first = memo(move || {
        app.view
            .with(|view| texts::carries_on(view.job.as_ref(), None, &|at| app.time(at)))
    });
    let wifi = app.see(|view| view.guard.wifi);
    let joined = app.see(|view| view.guard.joined);
    let alone = app.see(|view| view.guard.absent);
    let second = memo(move || {
        match (wifi.get(), joined.get()) {
            _ if alone.get() => {
                "Check that it is switched on. If it is, its address may have changed. It shows it under Settings, Wi-Fi."
            }
            (Some(false), _) => "Your server has to be looked at. It has sent you a message about it.",
            (_, Some(true)) => "If nothing is printing, switch it off and on again.",
            _ => {
                "Check that it is switched on. If it is, turn Wi-Fi off and on again on the printer’s own screen."
            }
        }
        .to_owned()
    });
    let wifi_is = memo(move || {
        if wifi.get() == Some(false) {
            "wrong"
        } else {
            "done"
        }
    });
    let wifi_says = memo(move || {
        if wifi.get() == Some(false) {
            "not running"
        } else {
            "working"
        }
        .to_owned()
    });
    let printer_says = memo(move || {
        let (left, silent) = app.view.with(|view| {
            let silent = view.heard.or_else(|| since(view));
            (view.guard.since.or(silent), silent)
        });
        let at = |at: Option<_>| at.map_or_else(String::new, |at| when::around(at, app.now.get()));
        match (wifi.get(), joined.get()) {
            (Some(false), _) => "can’t be seen without its Wi-Fi".to_owned(),
            (_, Some(true)) => format!("in the Wi-Fi, but silent since {}", at(silent)),
            (_, Some(false)) => format!("left the Wi-Fi at {}", at(left)),
            (_, None) => format!("silent since {}", at(silent)),
        }
    });
    let printer_is = memo(move || {
        if wifi.get() == Some(false) {
            "open"
        } else {
            "wrong"
        }
    });
    let app_works = ("This app", is("done"), words("working"));
    let printer = ("The printer", printer_is, printer_says);
    let marks = if alone.get_untracked() {
        vec![app_works, printer]
    } else {
        vec![
            app_works,
            ("The printer’s Wi-Fi", wifi_is, wifi_says),
            printer,
        ]
    };
    Gone {
        title: "The printer isn’t answering",
        first,
        second,
        marks,
        key: do_key(app, "Try now", |_| Do::TryNow).sign("retry"),
        note: is(BY_ITSELF),
    }
}

fn guard(app: App) -> Gone {
    let at = memo(move || {
        let at = app.view.with(since);
        at.map_or_else(String::new, |at| app.time(at))
    });
    let counted = app.see(|view| view.guard.off.is_some_and(|off| off.packets > 0));
    let note = memo(move || {
        if counted.get() {
            "Nothing left the house."
        } else {
            // Whoever says more than that would be guessing.
            "The rules were missing for up to 10 seconds."
        }
    });
    Gone {
        title: "The printer’s Wi-Fi is off",
        first: switched_off(app),
        second: words("Look at what it tried first. The key for the Wi-Fi is on the same page."),
        marks: vec![
            ("This app", is("done"), words("working")),
            (
                "The printer’s Wi-Fi",
                is("wrong"),
                memo(move || format!("switched off at {}", at.get())),
            ),
            (
                "The printer",
                is("open"),
                words("can’t be seen without its Wi-Fi"),
            ),
        ],
        key: key(app, "See what it tried").sign("log").to(Route::Log),
        note,
    }
}

/// Why the Wi-Fi is off, and what that means for a print. The Log tab says the same.
pub fn switched_off(app: App) -> Signal<String> {
    memo(move || {
        let (at, prints) = app.view.with(|view| {
            let prints = view.job.as_ref().is_some_and(|job| job.ended.is_none());
            (since(view), prints)
        });
        let at = at.map_or_else(String::new, |at| format!(" at {}", app.time(at)));
        let then = if prints {
            "The print carries on from the printer’s own USB stick. The app can’t follow it until the Wi-Fi is back."
        } else {
            "The app can’t see the printer until the Wi-Fi is back."
        };
        format!("Your server switched it off{at}, to be safe. {then}")
    })
}
