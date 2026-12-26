//! A print that runs, waits because somebody pressed Pause, was stopped, or is about to begin.

use leptos::prelude::*;
use spool_core::route::Route;
use spool_core::texts::{self, Text};
use spool_core::tint::Rgb;
use spool_core::view::{Copied, Do, Job, Screen, Speed, Step, View};
use spool_core::words;

use crate::pages::control::speed_shown;
use crate::parts::{
    Key, Segment, check, do_key, each, icon_as, key, light_key, notice, segments, swatch, when,
};
use crate::press::is_about_the_print;
use crate::scale::{Range, Scale};
use crate::signals::{Signal, memo};
use crate::state::{App, Ask, Face};

use super::{band, state};

pub fn name(app: App) -> Signal<String> {
    app.see(|view| {
        view.job
            .as_ref()
            .map(|job| job.name.clone())
            .unwrap_or_default()
    })
}

/// How far the print is: in layers, or in percent when the printer does not say how many there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Progress {
    layers: bool,
    at: Option<u32>,
    of: u32,
}

fn progress(job: Option<&Job>) -> Progress {
    match job.and_then(|job| Some((job.layer, job.layers?))) {
        Some((at, of)) => Progress {
            layers: true,
            at,
            of,
        },
        None => Progress {
            layers: false,
            at: job.and_then(|job| job.percent).map(u32::from),
            of: 100,
        },
    }
}

impl Progress {
    /// `431 of 500`, or `87%`.
    fn said(self) -> String {
        match (self.at, self.layers) {
            (Some(at), true) => format!("{at} of {}", self.of),
            (Some(at), false) => format!("{at}%"),
            (None, _) => "–".to_owned(),
        }
    }
}

/// The layers on the scale. Folded the name of the print stands above it.
pub fn layers(app: App, named: bool) -> AnyView {
    let progress = app.see(|view| progress(view.job.as_ref()));
    let range = memo(move || Range::counting(progress.get().of));
    let value = memo(move || progress.get().at.map(f64::from));
    let said = memo(move || progress.get().said());
    let what = memo(move || {
        if progress.get().layers {
            "Layer"
        } else {
            "Percent"
        }
        .to_owned()
    });
    let whole = memo(move || {
        let progress = progress.get();
        if progress.layers {
            format!("Layer {}", progress.said())
        } else {
            progress.said()
        }
    });
    let scale = Scale {
        range,
        value,
        mark: None,
        zone: None,
        name: whole,
        unit: "",
    };
    let name = name(app);
    view! {
        <div class="gauge">
            {named.then(|| view! {
                <div class="apart base folded">
                    <h1 class="t1 cut">{name}</h1>
                    <span class="n">{whole}</span>
                </div>
            }.into_any())}
            <div class="apart base" class:unfolded=named>
                <span class="label">{what}</span>
                <span class="n">{said}</span>
            </div>
            {scale.view()}
        </div>
    }
    .into_any()
}

/// The key that did not work, until the next press.
pub fn trouble(app: App) -> Signal<Option<Text>> {
    let failed = failed(app, is_about_the_print);
    memo(move || failed.with(|failed| failed.as_ref().map(|(_, text)| text.clone())))
}

/// The same, for some of the keys, and with what was asked for.
pub fn failed(app: App, about: fn(&Do) -> bool) -> Signal<Option<(Do, Text)>> {
    memo(move || {
        if !app.presses.with(Vec::is_empty) {
            return None;
        }
        app.view.with(|view| {
            if view.waits_for(about).is_some() {
                return None;
            }
            let (what, why) = view.failed().filter(|(what, _)| about(what))?;
            Some((what.clone(), texts::failure(what, why)))
        })
    })
}

pub fn trouble_notice(trouble: Signal<Option<Text>>) -> AnyView {
    let text = |pick: fn(Text) -> String| memo(move || trouble.get().map(pick).unwrap_or_default());
    notice(
        "alert".into(),
        text(|text| text.title),
        text(|text| text.detail),
    )
}

/// What a line about the spool in use says.
#[derive(Clone, Debug, PartialEq)]
struct InUse {
    path: String,
    colour: Option<Rgb>,
    name: String,
    place: String,
    left: String,
    aloud: String,
}

fn in_use(view: &View) -> Option<InUse> {
    let source = view.job.as_ref()?.feeding?;
    let spool = view.spool(source)?;
    let name = texts::spool_name(spool);
    let place = words::source(source);
    let percent = spool.percent();
    let aloud = match percent {
        Some(percent) => format!("{name}, {place}, {percent} percent left"),
        None => format!("{name}, {place}"),
    };
    Some(InUse {
        path: Route::Spool(source).path(),
        colour: spool.colour,
        name,
        place: match source {
            spool_core::view::Source::Slot(_) => {
                format!("{place}, {} nozzle", view.side_of(source).name())
            }
            spool_core::view::Source::Outside(_) => place,
        },
        left: percent.map_or_else(|| "?".to_owned(), |percent| format!("{percent}%")),
        aloud,
    })
}

fn spool_line(app: App) -> AnyView {
    let spool = app.see(in_use);
    let there = memo(move || spool.with(Option::is_some));
    let text = move |pick: fn(&InUse) -> &str| {
        memo(move || spool.with(|spool| spool.as_ref().map(pick).unwrap_or_default().to_owned()))
    };
    let colour = memo(move || spool.with(|spool| spool.as_ref().and_then(|spool| spool.colour)));
    when(there, move || {
        view! {
            <a class="list-line line" href=text(|spool| &spool.path) aria-label=text(|spool| &spool.aloud)>
                {swatch(colour, "swatch")}
                <span class="grow stack">
                    <span class="b cut">{text(|spool| &spool.name)}</span>
                    <span class="s cut">{text(|spool| &spool.place)}</span>
                </span>
                <span class="n">{text(|spool| &spool.left)}</span>
                {icon_as("next", "i i20")}
            </a>
        }
        .into_any()
    })
}

/// `6 on the plate`, and after one was left out `5 of 6 on the plate`.
fn on_the_plate(job: &Job) -> String {
    let (all, gone) = (job.parts.len(), job.skipped.len());
    if gone == 0 {
        format!("{all} on the plate")
    } else {
        format!("{} of {all} on the plate", all - gone.min(all))
    }
}

/// Whether there is a part that could be left out.
fn has_several(view: &View) -> bool {
    view.is_printing() && view.job.as_ref().is_some_and(|job| job.parts.len() > 1)
}

/// What the print is made from, or the key that did not work.
fn about(app: App) -> AnyView {
    let trouble = trouble(app);
    let fine = memo(move || trouble.with(Option::is_none));
    let several = app.see(has_several);
    let parts = app.see(|view| view.job.as_ref().map(on_the_plate).unwrap_or_default());
    let empty = app.see(|view| !has_several(view) && in_use(view).is_none());
    let bare = memo(move || empty.get() || (!fine.get() && !several.get()));
    each(fine, move |fine| {
        view! {
            {if fine { band(app) } else { trouble_notice(trouble) }}
            <div class="feed lying" hidden=bare>
                {fine.then(|| spool_line(app))}
                {when(several, move || view! {
                    <a class="list-line line" href=Route::Parts.path()>
                        <span class="b grow">"Skip a part"</span>
                        <span class="s">{parts}</span>
                        {icon_as("next", "i i20")}
                    </a>
                }.into_any())}
            </div>
        }
        .into_any()
    })
}

/// Pause, and Resume in the same place.
pub fn go_on(app: App) -> Key {
    let paused = app.see(View::is_paused);
    let words = memo(move || if paused.get() { "Resume" } else { "Pause" }.to_owned());
    let sign = memo(move || if paused.get() { "play" } else { "pause" });
    do_key(app, words, |view| {
        if view.is_paused() {
            Do::Resume
        } else {
            Do::Pause
        }
    })
    .signs(sign)
    .main()
    .class("go-on")
}

/// Stop asks first.
pub fn stop(app: App, words: &'static str) -> Key {
    let stops = memo(move || app.pending(|what| *what == Do::Stop));
    let words = memo(move || {
        if stops.get() {
            texts::doing(&Do::Stop)
        } else {
            words
        }
        .to_owned()
    });
    key(app, words)
        .sign("stop")
        .class("stop")
        .locked(memo(move || app.lock(&Do::Stop, None)))
        .on(move || {
            if !stops.get_untracked() {
                app.asks.set(Some(Ask::Stop));
            }
        })
}

/// How fast it prints, as four keys next to each other.
pub fn speeds(app: App) -> AnyView {
    let shown = speed_shown(app);
    let choices = Speed::ALL.map(|speed| Segment {
        words: speed.name().to_owned(),
        small: Some(format!("{}%", speed.percent())),
    });
    let chosen = memo(move || {
        let shown = shown.get()?;
        Speed::ALL.iter().position(|speed| *speed == shown)
    });
    let locked = memo(move || {
        app.lock(
            &Do::Speed {
                to: Speed::Standard,
            },
            None,
        )
    });
    segments(
        app,
        "Print speed",
        choices.into(),
        chosen,
        locked,
        move |at| {
            app.press(Do::Speed { to: Speed::ALL[at] });
        },
    )
}

pub fn story(app: App) -> AnyView {
    let name = name(app);
    let stopped = memo(move || app.face() == Face::Stopped);
    let several = app.see(has_several);
    let times = memo(move || {
        let (started, done, ended) = app.view.with(|view| {
            let job = view.job.as_ref();
            (
                job.and_then(|job| job.started),
                job.and_then(|job| job.done_at),
                job.and_then(|job| job.ended),
            )
        });
        let started = started.map(|at| format!("started {}", app.time(at)));
        let done = match ended {
            Some(at) => Some(format!("stopped {}", app.time(at))),
            None => done.map(|at| format!("done about {}", app.time(at))),
        };
        let parts: Vec<String> = [started, done].into_iter().flatten().collect();
        words::sentence(&parts.join(", "))
    });
    let speed = speed_shown(app);
    let speed_name = memo(move || speed.get().map_or("", Speed::name).to_owned());
    let light = move || light_key(app).view();
    let full = move || {
        key(app, "Full picture")
            .sign("full")
            .class("full quiet")
            .to(Route::Picture)
            .view()
    };
    view! {
        <div class="story">
            <div class="left">
                <div class="stack g4 unfolded lying">
                    <div class="apart">
                        <h1 class="t1 cut">{name}</h1>
                        {state(app)}
                    </div>
                    <p class="p cut">{times}</p>
                </div>
                {layers(app, true)}
                {about(app)}
            </div>
            <div class="right">
                {each(stopped, move |stopped| if stopped {
                    view! {
                        <div class="job-keys" data-over="">
                            {key(app, "Choose the next file").sign("files").class("next").to(Route::Files).view()}
                            {light()}
                            {full()}
                        </div>
                    }.into_any()
                } else {
                    view! {
                        <div class="job-keys">
                            {go_on(app).view()}
                            {stop(app, "Stop").view()}
                            {when(several, move || {
                                key(app, "Skip a part").class("skip").to(Route::Parts).view()
                            })}
                            {light()}
                            {key(app, "Speed")
                                .sign("speed")
                                .class("speed quiet spread")
                                .value(speed_name)
                                .locked(memo(move || app.lock(&Do::Speed { to: Speed::Standard }, None)))
                                .on(move || app.asks.set(Some(Ask::Speed)))
                                .view()}
                            {full()}
                        </div>
                        <div class="stack g8 unfolded">
                            <span class="label lying">"Speed"</span>{speeds(app)}
                        </div>
                    }.into_any()
                })}
            </div>
        </div>
    }
    .into_any()
}

/// How far the printer has got before the first line is drawn.
fn preparation(view: &View) -> Option<(Step, Option<Copied>, Option<u32>)> {
    match view.screen {
        Screen::GettingReady {
            step,
            copied,
            starts_in,
            ..
        } => Some((step, copied, starts_in)),
        _ => None,
    }
}

pub fn preparing(app: App) -> AnyView {
    let sentence = memo(move || {
        let (starts_in, done) = app.view.with(|view| {
            let starts_in = preparation(view).and_then(|(_, _, starts_in)| starts_in);
            (starts_in, view.job.as_ref().and_then(|job| job.done_at))
        });
        let starts = match starts_in {
            Some(0) => Some("Printing starts in a moment".to_owned()),
            Some(1) => Some("Printing starts in about a minute".to_owned()),
            Some(minutes) => Some(format!("Printing starts in about {minutes} minutes")),
            None => None,
        };
        let done = done.map(|at| format!("will be done about {}.", app.time(at)));
        match (starts, done) {
            (Some(starts), Some(done)) => format!("{starts}, and {done}"),
            (Some(starts), None) => format!("{starts}."),
            (None, Some(done)) => format!("It {done}"),
            (None, None) => "The printer warms up and gets the bed ready.".to_owned(),
        }
    });
    let line = move |step: Step, title: &'static str| {
        let is = app.see(move |view| match preparation(view) {
            Some((now, _, _)) if now == step => "now",
            Some((now, _, _)) if now < step => "open",
            _ => "done",
        });
        let title = memo(move || match (step, is.get()) {
            (Step::Copying, "done") => "File copied to the printer".to_owned(),
            _ => title.to_owned(),
        });
        let detail = app.see(move |view| {
            let copied = preparation(view)
                .filter(|(now, _, _)| *now >= step)
                .and_then(|(_, copied, _)| copied);
            let shown = step != Step::Heating || is.get() == "now";
            shown
                .then(|| texts::step_detail(step, view, copied))
                .flatten()
                .unwrap_or_default()
        });
        check(is, title, detail)
    };
    let levels = app.see(|view| view.job.as_ref().is_some_and(|job| job.level_bed));
    view! {
        <div class="story">
            {band(app)}
            <div class="left">
                <div class="text lying">
                    <h1 class="t1 cut">{name(app)}</h1>
                    <p class="p">{sentence}</p>
                </div>
                <div class="keys last">
                    {stop(app, "Stop").class("big").view()}
                    {light_key(app).class("light spread big").view()}
                </div>
            </div>
            <div class="right">
                <div class="marks" role="list">
                    {line(Step::Copying, "Copying the file to the printer")}
                    {line(Step::Heating, "Heating")}
                    {when(levels, move || line(Step::Levelling, "Levelling the bed"))}
                    {line(Step::FirstLayer, "First layer")}
                </div>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_in_layers_or_in_percent() {
        let mut job = Job {
            percent: Some(87),
            ..Job::default()
        };
        assert_eq!(progress(Some(&job)).said(), "87%");
        (job.layer, job.layers) = (Some(431), Some(500));
        assert_eq!(progress(Some(&job)).said(), "431 of 500");
        assert_eq!(progress(None).said(), "–");
    }

    #[test]
    fn the_plate_says_how_many_parts_are_still_printed() {
        let mut job = Job {
            parts: vec![1, 2, 3, 4, 5, 6],
            ..Job::default()
        };
        assert_eq!(on_the_plate(&job), "6 on the plate");
        job.skipped = vec![4];
        assert_eq!(on_the_plate(&job), "5 of 6 on the plate");
    }
}
