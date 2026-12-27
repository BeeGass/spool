//! What was filmed: the player, and the list of all videos.
//!
//! The folded phone has the player above the list, the unfolded one on the right half. Folding makes another
//! `<video>`, so where it was and whether it played is kept here, and the new one goes on from there.

use leptos::prelude::*;
use spool_core::route::{Route, Tab};
use spool_core::time::Timestamp;
use spool_core::view::Timelapse;
use spool_core::words;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::HtmlVideoElement;

use crate::parts::{blank, each, fact, icon, key, lazy_picture, lines, title_bar, when};
use crate::scale::{Draw, Drawn, Range, Scale};
use crate::signals::{Kept, Node, RwSignal, Signal, effect, memo, memo_after};
use crate::state::{App, Ask};

#[derive(Clone, Copy)]
pub struct Reel {
    app: App,
    /// The video in the player.
    film: Signal<Option<Timelapse>>,
    /// The one that `at` and `long` are about.
    about: Kept<Option<String>>,
    /// Seconds from its beginning.
    at: RwSignal<f64>,
    plays: RwSignal<bool>,
    /// A finger is on the scale. The video waits until it is lifted.
    held: RwSignal<bool>,
    /// How long it is, from the video itself. The list does not always know.
    long: RwSignal<Option<f64>>,
}

impl Reel {
    pub fn new(app: App, last: Signal<Route>) -> Self {
        let on = app.is_on(Tab::Files);
        let film = memo_after(move |before: Option<&Option<Timelapse>>| {
            app.timelapses.with(|films| {
                let films = films.as_deref()?;
                let find = |name: &str| films.iter().find(|film| film.name == name);
                let asked = last.with(|route| match route {
                    Route::Timelapse(name) => find(name),
                    _ => None,
                });
                let before = before
                    .and_then(Option::as_ref)
                    .filter(|_| on.get())
                    .and_then(|film| find(&film.name));
                asked.or(before).or(films.first()).cloned()
            })
        });
        let reel = Self {
            app,
            film,
            about: Kept::new(None),
            at: RwSignal::new(0.0),
            plays: RwSignal::new(false),
            held: RwSignal::new(false),
            long: RwSignal::new(None),
        };
        reel.follow(last);
        reel
    }

    fn name(self) -> Signal<Option<String>> {
        memo(move || {
            self.film
                .with(|film| film.as_ref().map(|film| film.name.clone()))
        })
    }

    /// Whoever chooses a video wants to see it, so it begins by itself. It ends when its page is left.
    fn follow(self, last: Signal<Route>) {
        let name = self.name();
        let asked = memo(move || {
            last.with(|route| match route {
                Route::Timelapse(name) => Some(name.clone()),
                _ => None,
            })
        });
        effect(move || {
            let (name, asked) = (name.get(), asked.get());
            // Nobody has touched the app yet when it was opened with this address.
            let touched = window().navigator().user_activation().has_been_active();
            self.plays.set(touched && asked.is_some() && asked == name);
        });
        let on = self
            .app
            .on(|route| matches!(route, Route::Timelapses | Route::Timelapse(_)));
        effect(move || {
            if !on.get() && self.plays.get_untracked() {
                self.plays.set(false);
            }
        });
    }

    fn length(self) -> Signal<f64> {
        memo(move || {
            let known = self
                .film
                .with(|film| film.as_ref().and_then(|film| film.seconds));
            self.long.get().or(known.map(f64::from)).unwrap_or_default()
        })
    }

    fn turn(self) {
        self.plays.set(!self.plays.get_untracked());
    }
}

/// Where the video of this name lies on the service.
pub fn address(name: &str) -> String {
    let page = Route::Timelapse(name.to_owned()).path();
    page.replacen("/files/", "/app/", 1)
}

/// `today, 18:07 to 21:38`.
fn made(film: &Timelapse, now: Timestamp) -> String {
    use crate::when::{clock, date, day, day_name};
    let began = film.started.unwrap_or(film.ended);
    let which = day(began);
    let today = day(now);
    let word = if today.0 - which.0 < 2 {
        day_name(which, today).to_ascii_lowercase()
    } else {
        date(began)
    };
    match film.started {
        Some(started) => format!("{word}, {} to {}", clock(started), clock(film.ended)),
        None => format!("{word}, until {}", clock(film.ended)),
    }
}

/// `0:12`.
fn shown(seconds: f64) -> String {
    words::clip(seconds as u16)
}

/// The folded phone: the player on top, and below it all other videos.
pub fn list(reel: Reel) -> AnyView {
    let app = reel.app;
    let films = memo(move || {
        app.timelapses
            .with(|films| films.as_deref().cloned().unwrap_or_default())
    });
    let none = memo(move || {
        app.timelapses
            .with(|films| films.as_deref().is_some_and(Vec::is_empty))
    });
    let folded = memo(move || !app.wide.get());
    let name = reel.name();
    view! {
        <div class="stack g14">
            {when(folded, move || player(reel))}
            <div class="files clips">{lines(films, move |film, _| row(app, &film, name))}</div>
        </div>
        {when(none, || view! {
            <div class="stack g6 first">
                <h2 class="t1">"No timelapses yet"</h2>
                <p class="p">"Tick Timelapse when you start a print."</p>
            </div>
        }.into_any())}
    }
    .into_any()
}

/// The right half of the unfolded one.
pub fn detail(reel: Reel) -> AnyView {
    let app = reel.app;
    let there = memo(move || reel.film.with(Option::is_some));
    each(there, move |there| {
        if !there {
            return view! {
                <div class="body">{blank("camera", "Nothing here yet", "The newest timelapse shows here")}</div>
            }
            .into_any();
        }
        let see = move |look: fn(&Timelapse, Timestamp) -> String| {
            memo(move || {
                let now = app.now.get();
                reel.film.with(|film| {
                    film.as_ref()
                        .map(|film| look(film, now))
                        .unwrap_or_default()
                })
            })
        };
        let layers = see(|film, _| {
            film.layers
                .map_or_else(|| "–".to_owned(), |layers| layers.to_string())
        });
        view! {
            {title_bar("", ().into_any())}
            <div class="body watch">
                {player(reel)}
                <div class="facts">
                    {fact("Made", see(made))}
                    {fact("Layers", layers)}
                    {fact("Size", see(|film, _| words::about(film.size)))}
                    {fact("Kept", "on the USB stick, until you delete it")}
                </div>
            </div>
        }
        .into_any()
    })
}

fn row(app: App, film: &Timelapse, open: Signal<Option<String>>) -> AnyView {
    let name = film.name.clone();
    let is = memo(move || {
        open.with(|open| open.as_ref() == Some(&name))
            .then_some("true")
    });
    let (ended, size) = (film.ended, words::about(film.size));
    let small = memo(move || format!("{}, {size}", crate::when::short_day(ended, app.now.get())));
    let long = film.seconds.map(words::clip).unwrap_or_default();
    view! {
        <a class="file clip line" href=Route::Timelapse(film.name.clone()).path() aria-current=is>
            <span class="tile">{lazy_picture(format!("{}/picture", address(&film.name)))}</span>
            <span class="grow stack">
                <span class="name cut">{film.title.clone()}</span>
                <span class="s cut">{small}</span>
            </span>
            <span class="n s">{long}</span>
        </a>
    }
    .into_any()
}

fn player(reel: Reel) -> AnyView {
    each(reel.name(), move |name| match name {
        Some(name) => screen(reel, &name),
        None => ().into_any(),
    })
}

fn video_in(place: Option<web_sys::HtmlElement>) -> Option<HtmlVideoElement> {
    place?.dyn_into().ok()
}

/// Moves the video to where the finger is. The browser needs a moment for every place, and until it is done
/// only the latest wish is kept, so the picture follows as fast as it can and never lags behind.
#[derive(Clone, Copy)]
struct Seek {
    place: Node,
    next: Kept<Option<f64>>,
}

impl Seek {
    fn to(self, at: f64) {
        let Some(video) = video_in(self.place.get_untracked()) else {
            return;
        };
        if video.seeking() {
            self.next.set(Some(at));
        } else {
            video.set_current_time(at);
        }
    }

    fn done(self) {
        if let Some(at) = self.next.take() {
            self.to(at);
        }
    }
}

fn screen(reel: Reel, name: &str) -> AnyView {
    // The same one again was only unfolded or folded, and goes on where it was.
    let about = Some(name.to_owned());
    if reel.about.replace(about.clone()) != about {
        reel.at.set(0.0);
        reel.long.set(None);
    }
    let place = Node::new();
    let seek = Seek {
        place,
        next: Kept::new(None),
    };
    let Reel {
        app,
        film,
        at,
        plays,
        held,
        long,
        ..
    } = reel;
    effect(move || {
        // It was open already on the other half of the phone. A video that is not loaded yet begins there.
        if let Some(video) = video_in(place.get())
            && at.get_untracked() > 0.0
        {
            video.set_current_time(at.get_untracked());
        }
    });
    effect(move || {
        let goes = plays.get() && !held.get();
        if let Some(video) = video_in(place.get()) {
            if goes {
                begin(reel, video);
            } else {
                // Only a video that is gone refuses.
                let paused = video.pause();
                debug_assert!(paused.is_ok());
            }
        }
    });
    let length = reel.length();
    let ready = move || {
        if let Some(video) = video_in(place.get_untracked())
            && video.duration().is_finite()
        {
            long.set(Some(video.duration()));
        }
    };
    let title = memo(move || {
        film.with(|film| {
            film.as_ref()
                .map(|film| film.title.clone())
                .unwrap_or_default()
        })
    });
    let time = memo(move || format!("{} of {}", shown(at.get()), shown(length.get())));
    let busy = memo(move || plays.get() || held.get());
    let said = memo(move || if plays.get() { "Pause" } else { "Play" });
    let source = address(name);
    let delete = {
        let name = name.to_owned();
        move || app.asks.set(Some(Ask::DeleteTimelapse(name.clone())))
    };
    view! {
        <div class="player screen" data-playing=busy on:click=move |_| reel.turn()>
            <video
                node_ref=place
                src=source.clone()
                poster=format!("{source}/picture")
                preload="metadata"
                playsinline
                muted
                on:loadedmetadata=move |_| ready()
                on:seeked=move |_| seek.done()
                on:ended=move |_| plays.set(false)
            ></video>
            <button class="play" type="button" aria-label=said>{icon("play")}</button>
        </div>
        <div class="stack g8">
            <div class="apart base"><span class="t2 cut">{title}</span><span class="n s">{time}</span></div>
            {line(reel, length, seek, time)}
        </div>
        <div class="keys">
            <a class="key quiet" href=source download=move || format!("{}.mp4", title.get())>"Save to phone"</a>
            {key(app, "Delete").class("quiet").on(delete).view()}
        </div>
    }
    .into_any()
}

/// The scale below the video. A tap on it leads there, and a finger can draw the video along it.
fn line(reel: Reel, length: Signal<f64>, seek: Seek, time: Signal<String>) -> AnyView {
    let Reel {
        at, plays, held, ..
    } = reel;
    let go = move |part: f64| {
        // The last picture is a little before the end.
        let to = (part * length.get_untracked())
            .min(length.get_untracked() - 0.05)
            .max(0.0);
        at.set(to);
        seek.to(to);
    };
    let draw = Draw::new(move |drawn| match drawn {
        Drawn::To(part) => {
            if !held.get_untracked() {
                held.set(true);
            }
            go(part);
        }
        Drawn::Tapped(part) => go(part),
        Drawn::Done | Drawn::Dropped => held.set(false),
    });
    let scale = Scale {
        range: memo(move || Range::counting(length.get().round() as u32)),
        value: memo(move || Some(at.get())),
        mark: None,
        zone: None,
        name: "Place in the video".into(),
        unit: "",
    };
    // While it plays, the pointer is put in its place for every frame, so it must not glide there as well.
    let runs = memo(move || plays.get() || held.get());
    scale.along(held.into(), runs, time, draw, move |by| {
        go((at.get_untracked() + f64::from(by)) / length.get_untracked().max(1.0));
    })
}

/// Lets it play, and the pointer go with it.
fn begin(reel: Reel, video: HtmlVideoElement) {
    if video.ended() {
        video.set_current_time(0.0);
    }
    let started = video.play();
    follow(reel, video.clone());
    spawn_local(async move {
        let plays = match started {
            Ok(started) => JsFuture::from(started).await.is_ok(),
            Err(_) => false,
        };
        // The browser has refused it. It also ends here when a finger has stopped it before it had begun, or
        // when another video took its place. That one plays, and must go on.
        let is_refused = !plays && video.is_connected() && video.paused();
        if is_refused && !reel.held.get_untracked() {
            reel.plays.set(false);
        }
    });
}

fn follow(reel: Reel, video: HtmlVideoElement) {
    request_animation_frame(move || {
        if video.is_connected() && !video.paused() {
            if !video.seeking() {
                reel.at.set(video.current_time());
            }
            follow(reel, video);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_has_the_same_name_in_the_address_of_its_page() {
        assert_eq!(address("a b.mp4"), "/app/timelapses/a%20b.mp4");
    }

    #[test]
    fn the_place_in_a_video_is_said_in_whole_seconds() {
        assert_eq!(shown(12.97), "0:12");
        assert_eq!(shown(-0.1), "0:00");
    }
}
