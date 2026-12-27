//! The Print tab: what the printer is doing, and what can be done about it now.
//!
//! The picture and the numbers next to it always stay. What is below them is made anew only when something
//! else goes on. `static/styles.css` arranges the same pieces for all four layouts.

mod display;
mod full;
mod gone;
mod idle;
mod job;
mod skip;
mod waits;

use leptos::prelude::*;
use spool_core::route::Route;
use spool_core::view::Heater;
use spool_core::words;

use crate::parts::{Cell, back_bar, cells, each, icon_as, light_key, state_word, when};
use crate::signals::{Signal, memo};
use crate::state::{App, Face, Link};

use display::Tell;
pub use gone::switched_off;
pub use idle::bell;
pub use job::{layers, speeds};

/// What the styles have to know about this tab.
#[derive(Clone, Copy)]
pub struct Marks {
    pub face: Signal<&'static str>,
    pub open: Signal<&'static str>,
    /// The display shows a number, and not a few words.
    pub counts: Signal<bool>,
    /// Half open the name of the print stands below the state, and not since when it is so.
    pub names: Signal<bool>,
    tell: Signal<Tell>,
}

impl Marks {
    pub fn new(app: App) -> Self {
        let tell = memo(move || display::tell(app));
        Self {
            face: memo(move || match app.face() {
                Face::Printing | Face::Paused | Face::Stopped => "printing",
                Face::Preparing => "preparing",
                Face::Look => "look",
                Face::RanOut => "ran-out",
                Face::Finished => "finished",
                Face::Ready => "ready",
                Face::Offline | Face::NoAnswer | Face::Guard => "gone",
                Face::Opening => "opening",
            }),
            open: app.on(|route| match route {
                Route::Picture => "picture",
                Route::Parts => "parts",
                _ => "print",
            }),
            counts: memo(move || tell.with(|tell| tell.count.is_some())),
            names: memo(move || {
                matches!(
                    app.face(),
                    Face::Printing
                        | Face::Paused
                        | Face::Stopped
                        | Face::Preparing
                        | Face::Finished
                )
            }),
            tell,
        }
    }
}

/// What is below the picture. Between two pages of the same story the keys stay where they are, so Pause
/// turns into Resume under the finger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Story {
    Opening,
    Job,
    Look,
    RanOut,
    Preparing,
    Finished,
    Ready,
    Gone(Face),
}

fn story(face: Face) -> Story {
    match face {
        Face::Opening => Story::Opening,
        Face::Printing | Face::Paused | Face::Stopped => Story::Job,
        Face::Look => Story::Look,
        Face::RanOut => Story::RanOut,
        Face::Preparing => Story::Preparing,
        Face::Finished => Story::Finished,
        Face::Ready => Story::Ready,
        Face::Offline | Face::NoAnswer | Face::Guard => Story::Gone(face),
    }
}

pub fn page(app: App, marks: Marks) -> AnyView {
    let setup = memo(move || app.needs_setup());
    each(setup, move |setup| {
        if setup {
            super::first_start::page(app, false)
        } else {
            print(app, marks)
        }
    })
}

fn print(app: App, marks: Marks) -> AnyView {
    let story = memo(move || story(app.face()));
    let picture = app.on(|route| *route == Route::Picture);
    let parts = app.on(|route| *route == Route::Parts);
    view! {
        <div class="pane">
            {each(parts, move |parts| {
                if parts {
                    back_bar(app, "Skip a part", ().into_any())
                } else {
                    top(app, marks.tell)
                }
            })}
            {when(picture, move || full::top(app))}
            {display::display(app, marks.tell)}
            {each(story, move |story| match story {
                Story::Opening => ().into_any(),
                Story::Job => job::story(app),
                Story::Look => waits::look(app),
                Story::RanOut => waits::ran_out(app, marks.tell),
                Story::Preparing => job::preparing(app),
                Story::Finished => idle::finished(app),
                Story::Ready => idle::ready(app),
                Story::Gone(face) => gone::story(app, face),
            })}
            {beside_picture(app)}
            {when(parts, move || skip::page(app))}
            {when(picture, move || full::below(app, marks.tell))}
        </div>
    }
    .into_any()
}

/// The keys next to the picture while the folded phone lies on its side. Nothing else is there then.
fn beside_picture(app: App) -> AnyView {
    let goes_on = memo(move || {
        matches!(
            app.face(),
            Face::Printing | Face::Paused | Face::Look | Face::RanOut
        )
    });
    view! {
        <div class="beside-picture">
            {light_key(app).view()}
            {when(goes_on, move || job::go_on(app).view())}
        </div>
    }
    .into_any()
}

/// The state in a word with its dot, as at the top of every layout.
fn state(app: App) -> AnyView {
    let tone = memo(move || app.face().tone());
    let word = memo(move || crate::app::word(app));
    state_word(tone, word)
}

/// What stands at the right end of the top line.
#[derive(Clone, Debug, PartialEq)]
enum End {
    Private,
    Said(String),
}

/// The top line of the folded phone.
fn top(app: App, tell: Signal<Tell>) -> AnyView {
    let end = memo(move || {
        let face = app.face();
        // Until the first state is here, what is on the page is as old as this says.
        if app.link.get() != Link::Up && face != Face::Offline {
            let at = app.view.with(|view| view.at);
            return End::Said(if face == Face::Opening {
                String::new()
            } else {
                format!("at {}", app.time(at))
            });
        }
        match face {
            Face::Printing | Face::Paused | Face::Stopped | Face::Preparing | Face::Ready => {
                let guard = app.view.with(|view| view.guard);
                if guard.wifi == Some(true) && guard.got_past == 0 {
                    End::Private
                } else {
                    End::Said(String::new())
                }
            }
            Face::Finished => End::Said(tell.with(|tell| tell.since.replacen("at ", "", 1))),
            Face::Opening
            | Face::Look
            | Face::RanOut
            | Face::Offline
            | Face::NoAnswer
            | Face::Guard => End::Said(tell.with(|tell| tell.since.clone())),
        }
    });
    let end = each(end, |end| match end {
        End::Private => view! {
            <a class="private" href="/log" aria-label="Private: nothing has left the house">
                {icon_as("lock", "i i18")}
                "Private"
            </a>
        }
        .into_any(),
        End::Said(words) => view! { <span class="s">{words}</span> }.into_any(),
    });
    view! { <header class="bar">{state(app)}{end}</header> }.into_any()
}

/// When the numbers on the page are from, if they are no longer true for sure.
fn stale(app: App) -> Option<String> {
    let at = app.view.with(|view| match app.face() {
        Face::Offline => Some(view.at),
        Face::NoAnswer | Face::Guard => Some(view.heard.unwrap_or(view.at)),
        _ => None,
    })?;
    Some(app.time(at))
}

/// The four temperatures.
fn temperatures(app: App) -> AnyView {
    let stale = memo(move || stale(app));
    let one = |heater: Heater, label: &'static str| {
        let warmth = app.see(move |view| view.heat.of(heater));
        Cell {
            label: label.into(),
            number: memo(move || words::degrees(warmth.get().now)),
            note: memo(move || match stale.get() {
                Some(at) => format!("at {at}"),
                None => words::target(warmth.get(), heater == Heater::Chamber),
            }),
            dim: memo(move || {
                stale.with(Option::is_some) || warmth.get().target.is_none_or(|target| target == 0)
            }),
        }
    };
    cells(vec![
        one(Heater::Left, "Left"),
        one(Heater::Right, "Right"),
        one(Heater::Bed, "Bed"),
        one(Heater::Chamber, "Chamber"),
    ])
}

/// The same below the crease, for the phone that stands half open.
fn band(app: App) -> AnyView {
    view! { <div class="screen band standing">{temperatures(app)}</div> }.into_any()
}
