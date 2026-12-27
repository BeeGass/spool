//! The picture of the printer.
//!
//! There is one live picture for the whole app, and it moves to the page that shows it. Below it always lies
//! the last single picture, so a page is never empty while the live one starts.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use leptos::prelude::*;
use spool_core::route::Route;
use spool_core::time::Timestamp;
use spool_core::view::{Screen, View};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Blob, Cache, Headers, Response, ResponseInit, Url, VisibilityState};

use crate::link::{self, running};
use crate::pages::loading::is_by_hand;
use crate::parts::icon;
use crate::signals::{Node, RwSignal, effect, memo};
use crate::state::{App, Face, Link};
use crate::zoom::Zoom;
use crate::{feel, fetch, phone};

/// Milliseconds without a touch after which the live picture ends.
const REST: f64 = 10.0 * 60.0 * 1000.0;

/// How often a single picture is fetched on mobile data.
const OFTEN: Duration = Duration::from_secs(10);

/// The live picture goes on for this long after its page was left, so that coming back shows it at once.
const LINGER: Duration = Duration::from_secs(8);

/// Where the last picture is kept on the phone.
const CACHE: &str = "camera";
const NAME: &str = "/last-picture";

/// What the live picture is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Live,
    Waiting,
    /// The service has none at the moment.
    Nothing,
}

/// A place on a page where the picture can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Print,
    /// Before a print is started: is the last part still on the bed?
    Bed,
    Loading,
    FirstStart,
    /// The same page again, opened from the settings.
    Reconnect,
}

#[derive(Clone, Copy)]
pub struct Camera {
    pub seen: RwSignal<Seen>,
    /// The address of the last single picture, and when it was taken.
    pub still: RwSignal<Option<String>>,
    pub taken: RwSignal<Option<Timestamp>>,
    /// Over mobile data. Empty until that is known.
    far: RwSignal<Option<bool>>,
    /// Nobody has touched the phone for a while.
    rests: RwSignal<bool>,
    /// The live picture was asked for on mobile data.
    asked: RwSignal<bool>,
    hidden: RwSignal<bool>,
}

thread_local! {
    static TOUCHED: Cell<f64> = const { Cell::new(0.0) };
    static ENDS: RefCell<Option<TimeoutHandle>> = const { RefCell::new(None) };
}

impl Camera {
    pub fn new() -> Self {
        Self {
            seen: RwSignal::new(Seen::Waiting),
            still: RwSignal::new(None),
            taken: RwSignal::new(None),
            far: RwSignal::new(None),
            rests: RwSignal::new(false),
            asked: RwSignal::new(false),
            hidden: RwSignal::new(false),
        }
    }

    /// Single pictures instead of a live one, until somebody asks for it.
    fn saves(self) -> bool {
        !self.asked.get() && self.far.get() == Some(true)
    }
}

/// The page that has the picture now. Where a layout has no room for it, nothing is loaded either.
pub fn place(app: App) -> Option<Place> {
    let wide = app.wide.get();
    app.route.with(|route| match route {
        Route::Print | Route::Picture | Route::Parts => {
            if app.needs_setup() {
                return wide.then_some(Place::FirstStart);
            }
            let hidden = *route == Route::Print
                && app
                    .view
                    .with(|view| matches!(view.screen, Screen::RanOut { .. }));
            (wide || app.sideways.get() || !hidden).then_some(Place::Print)
        }
        Route::FirstStart => wide.then_some(Place::Reconnect),
        // Before a print is started. While one runs, no other one can be.
        Route::Files | Route::File(_) => {
            let page = wide || *route != Route::Files;
            let quiet = app.view.with(|view| !view.is_printing());
            let file = app
                .files
                .with(|files| files.as_deref().is_some_and(|files| !files.is_empty()));
            (page && quiet && file).then_some(Place::Bed)
        }
        // Folded the slots have that place, unless somebody has to look at the nozzle.
        Route::Loading | Route::Filament => app.view.with(|view| {
            let loading = view.loading.as_ref()?;
            let look = *route == Route::Loading && is_by_hand(loading);
            (wide || look).then_some(Place::Loading)
        }),
        Route::Spools(_)
        | Route::AddFile
        | Route::Timelapses
        | Route::Timelapse(_)
        | Route::Spool(_)
        | Route::Drying
        | Route::Heat
        | Route::Air
        | Route::Move
        | Route::Log
        | Route::Stopped
        | Route::Settings => None,
    })
}

/// The service was asked for a sign of life, and this is how long its answer took. Only the first answer of
/// a connection counts, so that the picture does not change its ways in the middle.
pub fn far(app: App, far: bool) {
    let camera = app.camera;
    if camera.far.get_untracked().is_none() {
        camera
            .far
            .set(Some(phone::is_on_mobile_data().unwrap_or(far)));
    }
}

pub fn start(app: App) {
    let camera = app.camera;
    TOUCHED.set(running());
    spawn_local(remember(camera));
    phone::on_picture(move |state| {
        let seen = match state.as_str() {
            "live" => Seen::Live,
            "none" => Seen::Nothing,
            _ => Seen::Waiting,
        };
        if camera.seen.get_untracked() == Seen::Live && seen != Seen::Live {
            camera.taken.set(Some(app.now.get_untracked()));
        }
        camera.seen.set(seen);
    });

    window_event_listener_untyped("pointerdown", move |_| {
        TOUCHED.set(running());
        if camera.rests.get_untracked() {
            camera.rests.set(false);
        }
    });
    window_event_listener_untyped("visibilitychange", move |_| {
        let hidden = document().visibility_state() == VisibilityState::Hidden;
        TOUCHED.set(running());
        camera.asked.set(false);
        camera.rests.set(false);
        camera.hidden.set(hidden);
        if hidden && camera.seen.get_untracked() == Seen::Live {
            spawn_local(keep(camera, app.now.get_untracked()));
        }
    });
    set_interval(
        move || {
            let long = running() - TOUCHED.get() > REST;
            // On a table or as large as it gets the picture is what the phone is there for.
            let watched = app.stands.get_untracked()
                || app.route.with_untracked(|route| *route == Route::Picture);
            if long && !watched && !camera.rests.get_untracked() {
                camera.rests.set(true);
            }
        },
        Duration::from_secs(20),
    );

    // How far away the service is has to be found out anew with every connection.
    effect(move || {
        if app.link.get() != Link::Up {
            camera.far.set(phone::is_on_mobile_data());
        }
    });

    // Without its Wi-Fi the printer sends nothing, whatever the phone still has in store.
    let no_wifi = memo(move || app.face() == Face::Guard);
    let lives = memo(move || {
        let is_far = camera.far.get();
        place(app).is_some()
            && !camera.hidden.get()
            && !camera.rests.get()
            && !matches!(app.link.get(), Link::Down { .. })
            && !no_wifi.get()
            && (camera.asked.get() || is_far == Some(false))
    });
    effect(move || {
        let ends = ENDS.with_borrow_mut(Option::take);
        if let Some(ends) = ends {
            ends.clear();
        }
        let at_once = camera.hidden.get_untracked()
            || camera.rests.get_untracked()
            || no_wifi.get_untracked();
        if lives.get() {
            phone::start_picture(&link::camera_address());
        } else if at_once {
            phone::stop_picture();
        } else {
            let ends = set_timeout_with_handle(phone::stop_picture, LINGER).ok();
            ENDS.with_borrow_mut(|old| *old = ends);
        }
    });

    // The last single picture that the service has, when it is newer than ours.
    let newer = memo(move || {
        let still = app.view.with(|view| view.still)?;
        let old = camera.taken.get().is_none_or(|taken| taken < still);
        let asks =
            old && place(app).is_some() && !camera.hidden.get() && app.link.get() == Link::Up;
        asks.then_some(still)
    });
    effect(move || {
        if let Some(still) = newer.get()
            && camera.seen.get_untracked() != Seen::Live
        {
            spawn_local(fetch_still(camera, format!("/app/still?at={}", still.0)));
        }
    });

    // On mobile data one picture every ten seconds.
    let often = memo(move || {
        place(app).is_some()
            && camera.saves()
            && !camera.hidden.get()
            && !camera.rests.get()
            && app.link.get() == Link::Up
    });
    effect(move || {
        if often.get() {
            let next = move || spawn_local(fetch_still(camera, "/app/still?fresh=1".to_owned()));
            next();
            if let Ok(timer) = set_interval_with_handle(next, OFTEN) {
                on_cleanup(move || timer.clear());
            }
        }
    });
}

async fn fetch_still(camera: Camera, address: String) {
    if let Ok(Some((picture, taken))) = fetch::picture(&address).await {
        show(camera, &picture, taken.map(|taken| Timestamp(taken as i64)));
    }
}

/// Shows a single picture in the place of the one before.
fn show(camera: Camera, picture: &Blob, taken: Option<Timestamp>) {
    let Ok(address) = Url::create_object_url_with_blob(picture) else {
        return;
    };
    if let Some(before) = camera.still.get_untracked() {
        // The browser keeps drawing the old one until the new one is ready.
        let freed = Url::revoke_object_url(&before);
        debug_assert!(freed.is_ok());
    }
    camera.still.set(Some(address));
    camera.taken.set(taken);
}

async fn cache() -> Result<Cache, JsValue> {
    fetch::wait(window().caches()?.open(CACHE)).await
}

/// The picture that was on the page when the app was put away.
async fn remember(camera: Camera) {
    let kept: Result<Response, JsValue> =
        async { fetch::wait(cache().await?.match_with_str(NAME)).await }.await;
    let Ok(kept) = kept else {
        return;
    };
    let taken = fetch::taken(&kept).map(|taken| Timestamp(taken as i64));
    let Ok(picture) = kept.blob() else {
        return;
    };
    if let Ok(picture) = fetch::wait::<Blob>(picture).await
        && camera.still.get_untracked().is_none()
    {
        show(camera, &picture, taken);
    }
}

async fn keep(camera: Camera, at: Timestamp) {
    let Some(photo) = phone::photo().await else {
        return;
    };
    show(camera, &photo, Some(at));
    let kept: Result<JsValue, JsValue> = async {
        let headers = Headers::new()?;
        headers.set(spool_core::api::TAKEN, &at.0.to_string())?;
        let init = ResponseInit::new();
        init.set_headers(&headers);
        let kept = Response::new_with_opt_blob_and_init(Some(&photo), &init)?;
        wasm_bindgen_futures::JsFuture::from(cache().await?.put_with_str(NAME, &kept)).await
    }
    .await;
    // Without room on the phone the next start begins with an empty place.
    drop(kept);
}

/// The place of the picture on a page. `more` is what else lies on top of it.
pub fn lens(app: App, at: Place, class: &'static str, more: AnyView) -> AnyView {
    let camera = app.camera;
    let frame = Node::new();
    let here = memo(move || place(app) == Some(at));
    effect(move || {
        if here.get()
            && let Some(frame) = frame.get()
        {
            phone::show_picture_in(&frame);
        }
    });
    let live = memo(move || camera.seen.get() == Seen::Live);
    // The camera has a line of its own and may go on when the printer has stopped answering.
    let old = memo(move || {
        let alone = matches!(app.link.get(), Link::Down { .. }) || !app.view.with(View::answers);
        !live.get() && alone
    });
    let can_ask = memo(move || !live.get() && !old.get() && (camera.rests.get() || camera.saves()));
    let empty = memo(move || !live.get() && camera.taken.get().is_none());
    let words = memo(move || {
        if live.get() {
            return "Live".to_owned();
        }
        match camera.taken.get() {
            None => String::new(),
            Some(taken) if can_ask.get() => format!("{}, tap for live", app.time(taken)),
            Some(taken) => format!("Last picture, {}", app.time(taken)),
        }
    });
    let alt = memo(move || {
        if live.get() {
            "The printer, live"
        } else {
            "The last picture of the printer"
        }
    });
    let still = memo(move || camera.still.get());
    let no_still = memo(move || still.with(Option::is_none));
    let not_empty = memo(move || !empty.get());
    let cannot_ask = memo(move || !can_ask.get());
    // Looking closer is for the large picture. Elsewhere a finger scrolls the page.
    let zoom = Zoom::new(frame);
    let closer = memo(move || {
        let large = app.sideways.get() || app.route.with(|route| *route == Route::Picture);
        at == Place::Print && large
    });
    let layout = memo(move || (closer.get(), app.wide.get(), app.sideways.get()));
    effect(move || {
        layout.track();
        zoom.end();
    });
    let whole = Node::new();
    effect(move || {
        let is_pulled = closer.get();
        if let Some(whole) = whole.get() {
            feel::pulls(&whole, is_pulled);
        }
    });
    view! {
        <div
            class=format!("lens {class}")
            node_ref=whole
            data-old=old
            data-closer=closer
            on:pointerdown=move |event| if closer.get_untracked() { zoom.down(&event) }
            on:pointermove=move |event| zoom.moves(&event)
            on:pointerup=move |event| zoom.up(&event)
            on:pointercancel=move |event| zoom.up(&event)
        >
            <div class="frame" node_ref=frame>
                <img src=still alt=alt hidden=no_still decoding="async"/>
            </div>
            <div class="nothing" hidden=not_empty>
                {icon("camera")}
                <span class="b">"No picture yet"</span>
                {matches!(at, Place::FirstStart | Place::Reconnect).then(|| {
                    view! { <span class="s">"It appears here once Liveview is on"</span> }.into_any()
                })}
            </div>
            <span class="said" data-live=live hidden=empty>
                <span class="dot"></span>
                {words}
            </span>
            <button
                class="live-please"
                type="button"
                aria-label="Show the live picture"
                hidden=cannot_ask
                on:click=move |_| {
                    camera.rests.set(false);
                    camera.asked.set(true);
                }
            ></button>
            {more}
        </div>
    }
    .into_any()
}
