//! Nothing is printing: a print has just ended, or the printer waits for the next one.

use leptos::prelude::*;
use spool_core::cool::COOL;
use spool_core::route::Route;
use spool_core::view::{Do, Job, Last, Minutes, Origin, Screen, Sliced, Timelapse, View, Wish};
use spool_core::words;

use crate::parts::{Lamp, each, icon_as, key, lamp, light_key, picture, when};
use crate::press::is_start;
use crate::scale::{Range, Scale, Zone};
use crate::signals::{Signal, memo, memo_after};
use crate::state::App;

use super::band;
use super::job::failed;

/// Where the scale of a cooling bed ends, in degrees.
const ROOM: i32 = 20;

/// The hottest that most beds are.
const WARM: i32 = 60;

fn bed_scale(app: App) -> AnyView {
    let bed = app.see(|view| view.heat.bed.now);
    // From the hottest that was seen, so that the pointer moves and the scale stays.
    let from = memo_after(move |before: Option<&i32>| {
        let now = bed.get().map_or(0, |bed| i32::from(bed.div_ceil(10) * 10));
        now.max(before.copied().unwrap_or(WARM))
    });
    let range = memo(move || {
        let from = from.get();
        Range::new(from, ROOM, if from > 80 { [2, 10, 20] } else { [1, 5, 10] })
    });
    let said = memo(move || {
        bed.get()
            .map_or_else(|| "–".to_owned(), |bed| format!("{bed} °C"))
    });
    let zone = Signal::stored(Some(Zone {
        is: "cool",
        from: i32::from(COOL),
        to: ROOM,
    }));
    let scale = Scale {
        range,
        value: memo(move || bed.get().map(f64::from)),
        mark: None,
        zone: Some(zone),
        name: memo(move || format!("The bed, {}", said.get())),
        unit: "",
    };
    view! {
        <div class="gauge">
            <div class="apart base"><span class="label">"Bed"</span><span class="n">{said}</span></div>
            {scale.view()}
        </div>
    }
    .into_any()
}

/// What to do with the part now.
fn cooling(cool: bool, minutes: Option<Minutes>) -> String {
    let then = "Then it comes off without force.";
    match minutes {
        _ if cool => "The bed is cool, so it comes off without force.".to_owned(),
        Some(0 | 1) => {
            format!("Leave it on the bed until the bed is cool, in about a minute. {then}")
        }
        Some(minutes) => {
            format!("Leave it on the bed until the bed is cool, in about {minutes} minutes. {then}")
        }
        None => format!("Leave it on the bed until the bed is cool. {then}"),
    }
}

fn is_cooling(view: &View) -> Option<(bool, Option<Minutes>)> {
    match view.screen {
        Screen::Finished { cool, cool_in, .. } => Some((cool, cool_in)),
        _ => None,
    }
}

/// The video of a print is the newest one that ended after the print began.
fn video_of<'a>(job: &Job, videos: &'a [Timelapse]) -> Option<&'a Timelapse> {
    let started = job.started?;
    videos
        .iter()
        .filter(|video| video.ended >= started)
        .max_by_key(|video| video.ended)
}

/// Where the video of this print is.
#[derive(Clone, Debug, PartialEq)]
enum Video {
    /// It was not filmed, or nobody knows whether it was.
    None,
    /// The printer is still writing it.
    Soon,
    There {
        name: String,
        seconds: Option<u16>,
    },
}

pub fn finished(app: App) -> AnyView {
    let bed = app.see(|view| is_cooling(view).unwrap_or_default());
    let title = app.see(|view| {
        let name = view.job.as_ref().map(|job| job.name.as_str());
        format!("{} is finished", name.unwrap_or("The print"))
    });
    let sentence = memo(move || {
        let (cool, minutes) = bed.get();
        // On the table the minutes stand above it, as large as can be.
        cooling(cool, minutes.filter(|_| !app.stands.get()))
    });
    let video = memo(move || {
        app.view.with(|view| {
            let Some(job) = &view.job else {
                return Video::None;
            };
            let there = app.timelapses.with(|videos| {
                let video = video_of(job, videos.as_deref()?)?;
                Some(Video::There {
                    name: video.name.clone(),
                    seconds: video.seconds,
                })
            });
            there.unwrap_or(match job.timelapse {
                Some(true) => Video::Soon,
                Some(false) | None => Video::None,
            })
        })
    });
    let watch = move |words: &'static str, class: &'static str| {
        each(video, move |video| match video {
            Video::None => ().into_any(),
            Video::Soon => key(app, words)
                .sign("camera")
                .class(class)
                .locked(Signal::stored(Some(spool_core::texts::text(
                    "The timelapse isn’t here yet",
                    "The printer is still writing it. It shows up by itself.",
                ))))
                .view(),
            Video::There { name, seconds } => {
                let watch = key(app, words)
                    .sign("camera")
                    .class(class)
                    .to(Route::Timelapse(name));
                match seconds {
                    Some(seconds) if words.len() > 10 => watch.number(words::clip(seconds)),
                    _ => watch,
                }
                .view()
            }
        })
    };
    let warm = memo(move || !bed.get().0);
    let again = app.see(|view| view.job.as_ref().and_then(|job| job.file.clone()));
    view! {
        <div class="story">
            <div class="left">
                <div class="text">
                    <h1 class="t1">{title}</h1>
                    <p class="p">{sentence}</p>
                </div>
                <div class="keys unfolded lying">
                    {light_key(app).view()}
                    {watch("Timelapse", "quiet")}
                </div>
            </div>
            <div class="right">
                {bed_scale(app)}
                <div class="tell-me">
                    {when(warm, move || bell(app, "Tell me when the bed is cool", Wish::BedCool))}
                    <div class="folded-or-standing">{watch("Watch the timelapse", "spread quiet")}</div>
                </div>
                <div class="keys last">
                    {each(again, move |file| match file {
                        Some(file) => key(app, "Print again").class("quiet").to(Route::File(file)).view(),
                        None => ().into_any(),
                    })}
                    {key(app, "Next file").class("quiet").to(Route::Files).view()}
                    {light_key(app).class("light quiet spread standing").view()}
                </div>
            </div>
        </div>
    }
    .into_any()
}

/// Asks to be told about something once.
pub fn bell(app: App, words: &'static str, about: Wish) -> AnyView {
    let is = app.see(move |view| view.wishes.contains(&about));
    let shown = lamp(
        app,
        move |what| match what {
            Do::TellMe { about: asked, on } if *asked == about => Some(*on),
            _ => None,
        },
        is,
    );
    key(app, words)
        .sign("bell")
        .class("spread quiet")
        .lamp(shown)
        .on(move || {
            app.press(Do::TellMe {
                about,
                on: shown.get_untracked() == Lamp::Off,
            });
        })
        .view()
}

/// `globe-trophy finished at 21:38. The bed has not been marked as clear since.`
fn before(last: &Last, at: &str, bed_is_clear: bool) -> String {
    let ended = if last.finished { "finished" } else { "stopped" };
    let bed = if bed_is_clear {
        "The bed is marked as clear."
    } else {
        "The bed has not been marked as clear since."
    };
    format!("{} {ended} at {at}. {bed}", last.name)
}

pub fn ready(app: App) -> AnyView {
    // A start that did not work stands here until the next press, with its file to try again.
    let failed = failed(app, is_start);
    let card = memo(move || {
        let not_started = failed.with(|failed| match failed {
            Some((Do::Start { file, .. }, _)) => app.file(file),
            _ => None,
        });
        match not_started {
            Some(file) => Some(("Not started", file)),
            None => app
                .view
                .with(|view| Some(("Newest file", view.newest.clone()?))),
        }
    });
    // The first day: there is no file, and nothing was printed.
    let fresh = app.see(|view| view.newest.is_none() && view.last.is_none());
    let title = memo(move || {
        if let Some((_, text)) = failed.get() {
            return text.title;
        }
        if fresh.get() {
            "Nothing has been printed yet"
        } else {
            "Nothing is printing"
        }
        .to_owned()
    });
    let sentence = memo(move || {
        if let Some((_, text)) = failed.get() {
            return text.detail;
        }
        app.view.with(|view| match &view.last {
            Some(last) => before(last, &app.time(last.at), view.bed_clear.is_some()),
            None if view.newest.is_none() => {
                "Send a file from the laptop, or choose one on this phone.".to_owned()
            }
            None => "Nothing has been printed yet.".to_owned(),
        })
    });
    view! {
        <div class="story">
            <div class="left">
                <div class="text">
                    <h1 class="t1">{title}</h1>
                    <p class="p">{sentence}</p>
                </div>
                {band(app)}
                <div class="keys small-keys">
                    {light_key(app).view()}
                    {key(app, "Warm it up").sign("thermo").class("quiet").to(Route::Heat).view()}
                </div>
            </div>
            <div class="right">
                {each(card, move |file| match file {
                    Some((label, file)) => file_card(app, label, &file),
                    None => ().into_any(),
                })}
                {key(app, "Choose a file").sign("files").main().class("next big").to(Route::Files).view()}
            </div>
        </div>
    }
    .into_any()
}

/// A file that is most often the next one to be printed: the newest, or one that has not started.
fn file_card(app: App, label: &'static str, file: &Sliced) -> AnyView {
    let arrived = file.arrived;
    let from = match file.from {
        Origin::Laptop => "From the laptop",
        Origin::Phone => "From this phone",
    };
    let route = Route::File(file.id.clone());
    let plate = format!("/app/files/{}/plate.png", file.id.0);
    let costs = format!("{}, {} g", words::duration(file.minutes), file.grams());
    view! {
        <div class="new">
            <span class="label">{label}</span>
            <a class="newest" href=route.path()>
                <span class="tile">{picture(plate, "")}</span>
                <span class="grow stack">
                    <span class="t2 cut">{file.name.clone()}</span>
                    <span class="s cut">{costs}</span>
                    <span class="s cut">{move || format!("{from}, {}", app.time(arrived))}</span>
                </span>
                {icon_as("next", "i i20")}
            </a>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use spool_core::time::Timestamp;

    use super::*;

    #[test]
    fn the_sentence_about_the_bed_names_the_minutes_only_when_it_knows_them() {
        assert_eq!(
            cooling(false, Some(10)),
            "Leave it on the bed until the bed is cool, in about 10 minutes. Then it comes off without force."
        );
        assert!(!cooling(false, None).contains("about"));
        assert_eq!(
            cooling(true, None),
            "The bed is cool, so it comes off without force."
        );
    }

    #[test]
    fn the_video_of_a_print_ended_after_the_print_began() {
        let video = |name: &str, ended| Timelapse {
            name: name.into(),
            title: String::new(),
            seconds: None,
            size: 0,
            started: None,
            ended: Timestamp(ended),
            layers: None,
            file: None,
        };
        let job = Job {
            started: Some(Timestamp(100)),
            ..Job::default()
        };
        let videos = [video("new", 300), video("old", 50)];
        assert_eq!(
            video_of(&job, &videos).map(|v| v.name.as_str()),
            Some("new")
        );
        assert_eq!(video_of(&job, &videos[1..]), None);
        assert_eq!(video_of(&Job::default(), &videos), None);
    }

    #[test]
    fn the_print_before_says_how_it_ended() {
        let last = Last {
            name: "globe-trophy".into(),
            at: Timestamp(0),
            finished: true,
        };
        assert_eq!(
            before(&last, "21:38", false),
            "globe-trophy finished at 21:38. The bed has not been marked as clear since."
        );
        let stopped = Last {
            finished: false,
            ..last
        };
        assert!(before(&stopped, "21:38", true).starts_with("globe-trophy stopped at 21:38."));
    }
}
