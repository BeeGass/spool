//! The picture with the numbers next to it: the upper part of the Print tab in every layout.

use leptos::prelude::*;
use spool_core::cool;
use spool_core::route::Route;
use spool_core::texts;
use spool_core::time::Timestamp;
use spool_core::view::{Job, Screen, Source, View};
use spool_core::words;

use crate::camera::{self, Place};
use crate::parts::{Cell, cells, each, icon};
use crate::signals::{Signal, memo};
use crate::state::{App, Face};
use crate::when;

use super::{state, temperatures};

/// What the display says. Which of it is seen depends on the layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tell {
    /// The large number, and what it counts.
    pub count: Option<[String; 2]>,
    /// The smaller one, and what is said about it.
    pub foot: Option<[String; 2]>,
    /// In the place of the large number, where there is nothing to count.
    pub words: String,
    pub since: String,
}

/// `437`, and `of 500` with whatever follows.
fn layer(job: Option<&Job>, then: &str) -> Option<[String; 2]> {
    let job = job?;
    Some([job.layer?.to_string(), format!("of {}{then}", job.layers?)])
}

fn percent(job: Option<&Job>) -> String {
    job.and_then(|job| job.percent)
        .map_or_else(|| "–".to_owned(), |percent| format!("{percent}%"))
}

/// The spool that gave most of a print.
pub fn main_spool(job: &Job) -> Option<Source> {
    let most = job.needs.iter().max_by_key(|(_, grams)| *grams);
    most.map(|(source, _)| *source).or(job.feeding)
}

pub fn tell(app: App) -> Tell {
    let face = app.face();
    let now = app.now.get();
    let passed = |since: Timestamp| words::a_while(now.minutes_since(since));
    let done = |job: Option<&Job>| {
        job.and_then(|job| job.done_at)
            .map_or_else(String::new, |at| format!("Done about {}", app.time(at)))
    };
    app.view.with(|view| {
        let job = view.job.as_ref();
        if face == Face::Offline {
            let since = match app.link.get() {
                crate::state::Link::Down { since } => format!("for {}", passed(since)),
                _ => String::new(),
            };
            return Tell {
                foot: layer(job, &format!(", at {}", app.time(view.at))),
                words: "Can’t reach your server".to_owned(),
                since,
                ..Tell::default()
            };
        }
        if face == Face::Opening {
            return Tell {
                words: "Connecting".to_owned(),
                ..Tell::default()
            };
        }
        let heard = view.heard.unwrap_or(view.at);
        match &view.screen {
            Screen::Guard { since } => Tell {
                foot: layer(job, &format!(", at {}", app.time(heard))),
                words: "The printer’s Wi-Fi is off".to_owned(),
                since: format!("since {}", app.time(*since)),
                ..Tell::default()
            },
            Screen::NoAnswer { since } => Tell {
                foot: layer(job, &format!(", at {}", app.time(heard))),
                words: "The printer isn’t answering".to_owned(),
                since: format!("for {}", passed(*since)),
                ..Tell::default()
            },
            Screen::RanOut { from, since, .. } => Tell {
                foot: layer(job, " layers"),
                words: format!("{} ran out", texts::place_of(*from)),
                since: format!("{} ago", passed(*since)),
                ..Tell::default()
            },
            Screen::NeedsLook { message, since } => {
                let parts = job.map_or(0, |job| job.parts.len());
                let look = texts::look(&message.code, None, parts);
                Tell {
                    foot: layer(job, " layers"),
                    words: look.title.to_owned(),
                    since: format!("{} ago", passed(*since)),
                    ..Tell::default()
                }
            }
            Screen::Paused { since } => Tell {
                count: Some(when::left(job.and_then(|job| job.left))),
                foot: Some([percent(job), "Waiting for you".to_owned()]),
                since: format!("for {}", passed(*since)),
                ..Tell::default()
            },
            Screen::Printing => Tell {
                count: Some(when::left(job.and_then(|job| job.left))),
                foot: Some([percent(job), done(job)]),
                ..Tell::default()
            },
            Screen::Stopped { at, .. } => Tell {
                count: layer(job, " layers"),
                foot: Some([percent(job), format!("at {}", app.time(*at))]),
                words: "Stopped".to_owned(),
                since: format!("at {}", app.time(*at)),
            },
            Screen::GettingReady {
                starts_in, since, ..
            } => Tell {
                count: starts_in.map(|minutes| [minutes.to_string(), "min to start".to_owned()]),
                foot: job
                    .and_then(|job| job.left)
                    .map(|left| [words::hours(left), done(job)]),
                words: "Getting ready".to_owned(),
                since: format!("for {}", passed(*since)),
            },
            Screen::Finished { at, cool, cool_in } => Tell {
                count: cool_in
                    .filter(|_| !cool)
                    .map(|minutes| [minutes.to_string(), "min to cool".to_owned()]),
                foot: job.and_then(|job| Some([words::hours(job.took(now)?), used(view, job)])),
                words: if *cool {
                    "The bed is cool"
                } else {
                    "The bed is cooling"
                }
                .to_owned(),
                since: format!("at {}", app.time(*at)),
            },
            Screen::Nothing => Tell {
                foot: view.heat.bed.now.map(|bed| {
                    let cool = cool::is_cool(bed, view.heat.chamber.now);
                    let about = if cool { "the bed is cool" } else { "the bed" };
                    [format!("{bed}°"), about.to_owned()]
                }),
                words: "Nothing is printing".to_owned(),
                since: view
                    .last
                    .as_ref()
                    .map_or_else(String::new, |last| format!("since {}", app.time(last.at))),
                ..Tell::default()
            },
        }
    })
}

/// `68 g, slot 2 at 45%`.
fn used(view: &View, job: &Job) -> String {
    let grams = job.grams().map(|grams| format!("{grams} g"));
    let left = main_spool(job).and_then(|source| {
        let percent = view.spool(source)?.percent()?;
        match source {
            Source::Slot(slot) => Some(format!("slot {slot} at {percent}%")),
            Source::Outside(_) => None,
        }
    });
    let parts: Vec<String> = [grams, left].into_iter().flatten().collect();
    parts.join(", ")
}

/// What a finished print has cost: time, filament, and what is left of it.
fn costs(app: App) -> AnyView {
    let job = |pick: fn(&View, &Job) -> Option<String>| {
        app.see(move |view| view.job.as_ref().and_then(|job| pick(view, job)))
    };
    let or_dash =
        |text: Signal<Option<String>>| memo(move || text.get().unwrap_or_else(|| "–".to_owned()));
    let or_nothing = |text: Signal<Option<String>>| memo(move || text.get().unwrap_or_default());
    let bright = || Signal::stored(false);
    cells(vec![
        Cell {
            label: "Took".into(),
            number: or_dash(job(|view, job| Some(words::hours(job.took(view.at)?)))),
            note: or_nothing(job(|_, job| {
                Some(match job.paused {
                    0 => "without a pause".to_owned(),
                    paused => format!("{paused} min paused"),
                })
            })),
            dim: bright(),
        },
        Cell {
            label: "Used".into(),
            number: or_dash(job(|_, job| Some(format!("{} g", job.grams()?)))),
            note: or_nothing(job(|view, job| match job.needs.as_slice() {
                [(source, _)] => {
                    let spool = view.spool(*source)?;
                    let kind = spool_core::materials::said(&spool.kind);
                    Some(match spool.colour {
                        Some(colour) => format!("{} {kind}", colour.name()),
                        None => kind.to_owned(),
                    })
                }
                [] => None,
                several => Some(format!("{} filaments", words::number(several.len()))),
            })),
            dim: bright(),
        },
        Cell {
            label: or_nothing(job(|_, job| {
                Some(match main_spool(job) {
                    Some(source @ Source::Slot(_)) => words::source(source),
                    _ => "Spool".to_owned(),
                })
            })),
            number: or_dash(job(|view, job| {
                let percent = view.spool(main_spool(job)?)?.percent()?;
                Some(format!("{percent}%"))
            })),
            note: or_nothing(job(|view, job| {
                let known = main_spool(job)
                    .and_then(|source| view.spool(source))
                    .is_some_and(|spool| spool.grams.is_some());
                Some(if known { "still on it" } else { "not known" }.to_owned())
            })),
            dim: bright(),
        },
    ])
}

pub fn display(app: App, tell: Signal<Tell>) -> AnyView {
    let gone = memo(move || {
        matches!(
            app.face(),
            Face::Offline | Face::NoAnswer | Face::Guard | Face::Opening
        )
    });
    let larger = view! {
        <a class="touch wide" href=Route::Picture.path() aria-label="Full picture" hidden=gone>
            {icon("full")}
        </a>
    }
    .into_any();
    let finished = memo(move || app.face() == Face::Finished);
    view! {
        <div class="display screen">
            {camera::lens(app, Place::Print, "", larger)}
            {numbers(app, tell)}
            {each(finished, move |finished| if finished { costs(app) } else { temperatures(app) })}
        </div>
    }
    .into_any()
}

/// The words and numbers next to the picture.
pub fn numbers(app: App, tell: Signal<Tell>) -> AnyView {
    let text = |pick: fn(&Tell) -> &str| memo(move || tell.with(|tell| pick(tell).to_owned()));
    // `3 h 27` is three times as wide as `27`, and `431` is between them.
    let wide = memo(move || {
        tell.with(|tell| {
            let [number, _] = tell.count.as_ref()?;
            match number.chars().count() {
                0..=2 => None,
                3 => Some("a little"),
                _ => Some("very"),
            }
        })
    });
    let footless = memo(move || tell.with(|tell| tell.foot.is_none()));
    let name = app.see(|view| {
        view.job
            .as_ref()
            .map(|job| job.name.clone())
            .unwrap_or_default()
    });
    let layer = app.see(|view| {
        layer(view.job.as_ref(), "").map_or_else(String::new, |[at, of]| format!("Layer {at} {of}"))
    });
    let words = text(|tell| &tell.words);
    let since = text(|tell| &tell.since);
    let count = text(|tell| tell.count.as_ref().map_or("", |[number, _]| number));
    let unit = text(|tell| tell.count.as_ref().map_or("", |[_, unit]| unit));
    let foot = text(|tell| tell.foot.as_ref().map_or("", |[number, _]| number));
    let about = text(|tell| tell.foot.as_ref().map_or("", |[_, about]| about));
    view! {
        <div class="tell">
            <div class="who">
                {state(app)}
                <span class="name s cut">{name}</span>
                <span class="since s">{since}</span>
            </div>
            <div class="count" data-wide=wide>
                <span class="n">{count}</span>
                <span class="unit">{unit}</span>
            </div>
            <p class="words">{words}</p>
            <div class="foot" hidden=footless>
                <span class="n">{foot}</span>
                <span class="s">{about}</span>
                <span class="s layer">{layer}</span>
            </div>
        </div>
    }
    .into_any()
}
