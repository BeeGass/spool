//! Connecting the printer. Most of it is done on the printer's own screen, and five lines turn green by
//! themselves meanwhile. Only two things have to be typed here: the access code and the serial number. If
//! the printer is not in a Wi-Fi of the server's own, its address too.

use std::time::Duration;

use leptos::prelude::*;
use leptos::task::spawn_local;
use spool_core::api::{Entrance, FirstStart};
use spool_core::first::{self, Login};
use spool_core::route::Route;
use spool_core::texts::text;

use crate::camera::{self, Place};
use crate::fetch::{self, Trouble};
use crate::parts::{back_bar, check, each, field, key, when};
use crate::press::{no_answer, unreachable};
use crate::signals::{Later, RwSignal, effect, memo};
use crate::state::{App, Link};

/// As many letters as the printer shows.
const CODE: usize = 8;
const SERIAL: usize = 15;

/// What was typed is sent this long after the last letter.
const PAUSE: Duration = Duration::from_millis(700);

/// The lines to type into.
#[derive(Clone, Copy)]
struct Form {
    app: App,
    /// What the service knows already.
    known: RwSignal<Option<FirstStart>>,
    code: RwSignal<String>,
    serial: RwSignal<String>,
    address: RwSignal<String>,
    /// Something was typed that has not been sent.
    fresh: RwSignal<bool>,
    sends: Later,
}

/// One of the lines.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Typed {
    Code,
    Serial,
    Address,
}

/// Whether there is enough to try it, while somebody is `typing` in one of the lines. A code that is too short
/// would only be refused, and half an address may belong to something else.
fn is_whole(what: &Entrance, known: &FirstStart, typing: Option<Typed>) -> bool {
    let Entrance {
        code,
        serial,
        address,
    } = what;
    let letters = code.trim().chars().count();
    let code = if letters == 0 {
        known.has_code
    } else {
        typing.is_none() || letters >= CODE
    };
    let has_address = typing != Some(Typed::Address) && !address.trim().is_empty();
    let address = !known.wants_address || has_address;
    code && serial.trim().chars().count() == SERIAL && address
}

/// `wkcr mhtz bqpd xvne ysga`: this is typed on a small screen, letter by letter.
fn in_fours(password: &str) -> String {
    let letters: Vec<char> = password.chars().collect();
    let groups: Vec<String> = letters
        .chunks(4)
        .map(|four| four.iter().collect())
        .collect();
    groups.join(" ")
}

impl Form {
    fn new(app: App) -> Self {
        Self {
            app,
            known: RwSignal::new(None),
            code: RwSignal::new(String::new()),
            serial: RwSignal::new(String::new()),
            address: RwSignal::new(String::new()),
            fresh: RwSignal::new(false),
            sends: Later::new(),
        }
    }

    async fn ask(self) {
        let known = fetch::get::<FirstStart>("/app/first-start").await;
        let Some(known) = known.ok().filter(|_| !self.known.is_gone()) else {
            return;
        };
        for (line, known) in [(self.serial, &known.serial), (self.address, &known.address)] {
            if let Some(known) = known
                && line.with_untracked(String::is_empty)
            {
                line.set(known.clone());
            }
        }
        self.known.set(Some(known));
    }

    fn typed(self, which: Typed) {
        self.fresh.set(true);
        self.sends.start(PAUSE, move || self.send(Some(which)));
    }

    fn send(self, typing: Option<Typed>) {
        // The browser can report the last letters when the page is already going away.
        if self.known.is_gone() {
            return;
        }
        let what = Entrance {
            code: self.code.get_untracked(),
            serial: self.serial.get_untracked(),
            address: self.address.get_untracked(),
        };
        let whole = self.known.with_untracked(|known| {
            let nothing = FirstStart::default();
            is_whole(&what, known.as_ref().unwrap_or(&nothing), typing)
        });
        if !self.fresh.get_untracked() || !whole {
            return;
        }
        self.fresh.set(false);
        let app = self.app;
        spawn_local(async move {
            match fetch::send("POST", "/app/first-start", &what).await {
                Ok(_) => self.ask().await,
                Err(Trouble::No(422, _)) => app.say(text(
                    "Some of these letters can’t be right",
                    "Type them the way the printer shows them.",
                )),
                Err(why) => {
                    self.fresh.set(true);
                    app.say(no_answer(&why));
                }
            }
        });
    }

    fn finish(self) {
        let app = self.app;
        spawn_local(async move {
            match fetch::tell("POST", "/app/first-start/finish").await {
                Ok(_) => app.go(Route::Print),
                Err(Trouble::No(409, _)) => app.say(not_yet()),
                Err(why) => app.say(no_answer(&why)),
            }
        });
    }

    fn line(self, name: &'static str, which: Typed) -> AnyView {
        let known = self.known;
        let value = match which {
            Typed::Code => self.code,
            Typed::Serial => self.serial,
            Typed::Address => self.address,
        };
        let secret = which == Typed::Code;
        let empty = memo(move || match which {
            Typed::Code
                if known.with(|known| known.as_ref().is_some_and(|known| known.has_code)) =>
            {
                "••••••••"
            }
            Typed::Code => "8 letters and digits",
            Typed::Serial => "15 letters and digits",
            Typed::Address => "192.168.1.40",
        });
        field(
            name,
            view! {
                <input
                    class="input n"
                    type=if secret { "password" } else { "text" }
                    // Otherwise the browser would offer to keep the code, and take it out of the house.
                    autocomplete=if secret { "one-time-code" } else { "off" }
                    autocapitalize=if which == Typed::Serial { "characters" } else { "off" }
                    inputmode=if which == Typed::Address { "decimal" } else { "text" }
                    spellcheck="false"
                    enterkeyhint="done"
                    maxlength="64"
                    placeholder=empty
                    prop:value=value.read_only().live()
                    on:input=move |event| {
                        value.set(event_target_value(&event));
                        self.typed(which);
                    }
                    on:change=move |_| self.send(None)
                />
            }
            .into_any(),
        )
    }
}

fn not_yet() -> spool_core::texts::Text {
    text(
        "Not every line is green yet",
        "Each one checks itself as soon as it is done.",
    )
}

/// `back` when it was opened from the settings. Before the first print there is nothing to go back to.
pub fn page(app: App, back: bool) -> AnyView {
    let form = Form::new(app);
    // After every connection anew: opening this page also opens the printer's Wi-Fi for it.
    effect(move || {
        if app.connected.get() > 0 {
            spawn_local(form.ask());
        }
    });
    let lines: Vec<AnyView> = (0..5).map(|at| line(app, at)).collect();
    let green = app.see(|view| first::lines(view).iter().all(|line| line.done));
    let locked = memo(move || match app.link.get() {
        Link::Down { .. } => Some(unreachable()),
        Link::Starting | Link::Up => (!green.get()).then(not_yet),
    });
    let other = app.see(|view| view.reach.login == Some(Login::OtherCertificate));
    let note = memo(move || {
        if other.get() {
            "If you have reset or repaired the printer, type its code again. If not, look at the Log first."
        } else {
            "They stay on your server. The code is never shown."
        }
    });
    let wants_address = memo(move || {
        form.known
            .with(|known| known.as_ref().is_some_and(|known| known.wants_address))
    });
    let place = if back {
        Place::Reconnect
    } else {
        Place::FirstStart
    };
    const TITLE: &str = "Connect the printer";
    view! {
        <div class="pane whole setup">
            {back.then(|| back_bar(app, TITLE, ().into_any()))}
            <div class="body halves">
                <div class="half">
                    <div class="stack g6">
                        {(!back).then(|| view! { <h1 class="t1">{TITLE}</h1> }.into_any())}
                        <p class="p">"Do these on the printer’s own screen. Each line checks itself."</p>
                    </div>
                    <div class="marks" role="list">{lines}</div>
                    {password(app, form.known)}
                </div>
                <div class="half">
                    <div class="screen unfolded">{camera::lens(app, place, "", ().into_any())}</div>
                    <div class="stack g14">
                        {when(wants_address, move || {
                            form.line("Address, from the Wi-Fi page", Typed::Address)
                        })}
                        {form.line("Access code, from the LAN Only page", Typed::Code)}
                        {form.line("Serial number, from the Device page", Typed::Serial)}
                    </div>
                    <p class="s">{note}</p>
                    {key(app, "Finish").main().class("big").locked(locked).on(move || form.finish()).view()}
                </div>
            </div>
        </div>
    }
    .into_any()
}

fn line(app: App, at: usize) -> AnyView {
    let line = app.see(move |view| first::lines(view)[at]);
    let is = memo(move || match line.get() {
        first::Line { done: true, .. } => "done",
        first::Line { wrong: true, .. } => "wrong",
        _ => "open",
    });
    let title = memo(move || line.get().title);
    let says = memo(move || line.get().says);
    check(is, title, says)
}

/// The name and the password of the printer's own Wi-Fi, for as long as they are needed. Nothing without one.
fn password(app: App, known: RwSignal<Option<FirstStart>>) -> AnyView {
    let has_one =
        memo(move || known.with(|known| known.as_ref().is_none_or(|known| known.wifi.is_some())));
    let shown = RwSignal::new(false);
    let name = memo(move || {
        known.with(|known| {
            let wifi = known.as_ref().and_then(|known| known.wifi.as_ref());
            wifi.map(|wifi| wifi.name.clone()).unwrap_or_default()
        })
    });
    let words = memo(move || {
        known.with(|known| {
            let wifi = known.as_ref().and_then(|known| known.wifi.as_ref());
            let password = wifi.and_then(|wifi| wifi.password.as_deref());
            password.map(in_fours).unwrap_or_default()
        })
    });
    let locked = memo(move || {
        words.with(String::is_empty).then(|| {
            text(
                "There is no password yet",
                "Your server makes one when it starts the printer’s Wi-Fi.",
            )
        })
    });
    let layout = memo(move || has_one.get().then(|| shown.get()));
    each(layout, move |layout| match layout {
        None => ().into_any(),
        Some(true) => view! {
            <div class="screen password">
                <span class="grow stack g4">
                    <span class="s">{name}</span>
                    <span class="n lcd">{words}</span>
                </span>
                {key(app, "Hide").class("short").on(move || shown.set(false)).view()}
            </div>
        }
        .into_any(),
        Some(false) => key(app, "Show the Wi-Fi password")
            .sign("wifi")
            .class("quiet")
            .locked(locked)
            .on(move || shown.set(true))
            .view(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NUMBER: &str = "20P0AB412345678";

    fn typed(code: &str, serial: &str, address: &str) -> Entrance {
        Entrance {
            code: code.into(),
            serial: serial.into(),
            address: address.into(),
        }
    }

    #[test]
    fn a_code_is_tried_when_it_is_whole_or_when_nobody_types_any_more() {
        let known = FirstStart::default();
        let typing = Some(Typed::Serial);
        assert!(is_whole(&typed("12345678", NUMBER, ""), &known, typing));
        assert!(!is_whole(&typed("1234", NUMBER, ""), &known, typing));
        assert!(is_whole(&typed("1234", NUMBER, ""), &known, None));
        assert!(!is_whole(&typed("12345678", "20P0AB", ""), &known, None));
    }

    #[test]
    fn a_code_that_the_service_has_need_not_be_typed_again() {
        let known = FirstStart {
            has_code: true,
            ..FirstStart::default()
        };
        let entrance = typed("", NUMBER, "");
        assert!(is_whole(&entrance, &known, Some(Typed::Serial)));
        assert!(!is_whole(&entrance, &FirstStart::default(), None));
    }

    #[test]
    fn an_address_is_only_tried_when_nobody_types_it_any_more() {
        let known = FirstStart {
            wants_address: true,
            ..FirstStart::default()
        };
        let is_whole =
            |address, typing| is_whole(&typed("12345678", NUMBER, address), &known, typing);
        assert!(!is_whole("192.168.1.4", Some(Typed::Address)));
        assert!(is_whole("192.168.1.40", Some(Typed::Code)));
        assert!(is_whole("192.168.1.40", None));
        assert!(!is_whole(" ", None));
    }

    #[test]
    fn the_password_is_shown_in_groups_of_four() {
        assert_eq!(in_fours("wkcrmhtzbqpdxvneysga"), "wkcr mhtz bqpd xvne ysga");
        assert_eq!(in_fours(""), "");
    }
}
