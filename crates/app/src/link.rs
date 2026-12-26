//! The live connection to the service.
//!
//! The first message is the whole state, the next ones only what has changed. The connection ends when the
//! phone is put away, and begins again the moment it is looked at.

use std::cell::RefCell;
use std::time::Duration;

use js_sys::Uint8Array;
use leptos::prelude::{
    TimeoutHandle, document, set_interval, set_timeout, set_timeout_with_handle, window,
    window_event_listener_untyped,
};
use spool_core::patch::Received;
use spool_core::texts::Text;
use spool_core::time::Timestamp;
use spool_core::view::View;
use spool_core::wire;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::spawn_local;
use web_sys::{BinaryType, Event, MessageEvent, VisibilityState, WebSocket};

use crate::pages::{drying, loading};
use crate::state::{App, Link};
use crate::{camera, phone, store, when};

/// Milliseconds without a sign of life after which the connection counts as lost.
const LOST: f64 = 12_000.0;

/// The same for a connection that has not brought anything yet: the page says that there is none, and goes
/// on waiting for it. Without a network the browser would keep silent about it for minutes.
const LATE: f64 = 5_000.0;

/// The service says something every five seconds. When its last sign is older than this after the phone has
/// slept, the connection is most likely gone.
const DOUBTFUL: f64 = 6_000.0;

/// How long the answer to a question may take after the phone has slept.
const ANSWER: Duration = Duration::from_millis(1500);

/// A phone that is put away for longer than this lets go of the connection.
const AWAY: Duration = Duration::from_secs(20);

/// An answer that takes longer than this came over mobile data.
const FAR: f64 = 60.0;

/// Seconds until the next try, by how many have failed.
fn wait(failed: u32) -> Duration {
    Duration::from_millis(match failed {
        0 => 0,
        1 => 500,
        2 => 1000,
        3 => 2000,
        4 => 5000,
        _ => 10_000,
    })
}

type Handler<T> = Closure<dyn FnMut(T)>;

/// One connection. The three handlers live as long as it does.
struct Line {
    socket: WebSocket,
    received: Received,
    /// The whole state has arrived, and only changes follow.
    whole: bool,
    opened: Handler<Event>,
    message: Handler<MessageEvent>,
    closed: Handler<Event>,
}

impl Line {
    fn new(app: App, socket: WebSocket) -> Self {
        let line = Self {
            socket,
            received: Received::default(),
            whole: false,
            opened: Closure::new(move |_: Event| ask()),
            message: Closure::new(move |event: MessageEvent| {
                let data = event.data();
                match data.as_string() {
                    Some(version) => check(&version),
                    None => take(app, &Uint8Array::new(&data).to_vec()),
                }
            }),
            closed: Closure::new(move |_: Event| failed(app)),
        };
        let socket = &line.socket;
        socket.set_binary_type(BinaryType::Arraybuffer);
        socket.set_onopen(Some(line.opened.as_ref().unchecked_ref()));
        socket.set_onmessage(Some(line.message.as_ref().unchecked_ref()));
        socket.set_onclose(Some(line.closed.as_ref().unchecked_ref()));
        line
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        // Closing a socket that is closed already does nothing.
        let closed = self.socket.close();
        debug_assert!(closed.is_ok());
    }
}

#[derive(Default)]
struct State {
    line: Option<Line>,
    failed: u32,
    next: Option<TimeoutHandle>,
    away: Option<TimeoutHandle>,
    /// When the service said something last, on the phone's running clock.
    heard: f64,
    /// When it was asked for a sign.
    asked: Option<f64>,
    /// Milliseconds that the server's clock is ahead of the phone's.
    ahead: i64,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Milliseconds since the app was opened. Unlike the time of day it never jumps.
pub fn running() -> f64 {
    window().performance().map_or(0.0, |clock| clock.now())
}

fn is_hidden() -> bool {
    document().visibility_state() == VisibilityState::Hidden
}

pub fn start(app: App) {
    connect(app);
    set_interval(move || beat(app), Duration::from_secs(1));
    window_event_listener_untyped("visibilitychange", move |_| looked_at(app));
    window_event_listener_untyped("pageshow", move |_| looked_at(app));
    window_event_listener_untyped("pagehide", move |_| keep(app));
    window_event_listener_untyped("online", move |_| {
        app.network.set(true);
        again(app);
    });
    window_event_listener_untyped("offline", move |_| {
        app.network.set(false);
        lost(app);
    });
}

/// Tries at once, whatever was planned.
pub fn again(app: App) {
    STATE.with_borrow_mut(|state| state.failed = 0);
    connect(app);
}

fn address(path: &str) -> String {
    let location = window().location();
    let safe = location
        .protocol()
        .is_ok_and(|protocol| protocol == "https:");
    let scheme = if safe { "wss" } else { "ws" };
    format!("{scheme}://{}{path}", location.host().unwrap_or_default())
}

/// The address of the live picture.
pub fn camera_address() -> String {
    address("/app/camera")
}

fn connect(app: App) {
    let planned = STATE.with_borrow_mut(|state| {
        state.line = None;
        state.next.take()
    });
    if let Some(planned) = planned {
        planned.clear();
    }
    let Ok(socket) = WebSocket::new(&address("/app/live")) else {
        failed(app);
        return;
    };
    let line = Line::new(app, socket);
    STATE.with_borrow_mut(|state| {
        state.asked = None;
        state.heard = running();
        state.line = Some(line);
    });
}

/// Asks for a sign of life. The time until it comes tells how far away the service is.
fn ask() {
    STATE.with_borrow_mut(|state| {
        if let Some(line) = &state.line
            && line.socket.ready_state() == WebSocket::OPEN
            && line.socket.send_with_str(".").is_ok()
        {
            state.asked = Some(running());
        }
    });
}

/// The first message says from which sources the service was built. If this page is from others, it is an old
/// one, and cannot read anything that follows.
fn check(version: &str) {
    if version != wire::VERSION {
        STATE.with_borrow_mut(|state| state.line = None);
        phone::renew();
    }
}

fn take(app: App, message: &[u8]) {
    if message.is_empty() {
        let trip = STATE.with_borrow_mut(|state| {
            state.heard = running();
            state.asked.take().map(|asked| state.heard - asked)
        });
        if let Some(trip) = trip {
            camera::far(app, trip > FAR);
        }
        return;
    }
    let view = STATE.with_borrow_mut(|state| {
        state.heard = running();
        let line = state.line.as_mut()?;
        let first = !std::mem::replace(&mut line.whole, true);
        let view = line.received.take(message).ok()?;
        state.failed = 0;
        state.ahead = view.at.0 - when::phone().0;
        Some((view, first))
    });
    match view {
        Some((view, first)) => show(app, view, first),
        // Something was lost on the way. A new connection begins with the whole state.
        None => failed(app),
    }
}

fn show(app: App, view: View, first: bool) {
    app.now.set(view.at);
    let news = app.view.with_untracked(|before| news(app, before, &view));
    app.view.set(view);
    app.settle_presses();
    if first {
        app.link.set(Link::Up);
        app.connected.update(|count| *count += 1);
    }
    if let Some((icon, text)) = news {
        spawn_local(async move {
            // The page about it closes by itself now, and it would take the notice with it.
            leptos::task::tick().await;
            app.say_with(icon, text);
        });
    }
}

/// What is worth a notice in a new state: a key that had no effect, or filament that has arrived.
fn news(app: App, before: &View, now: &View) -> Option<(&'static str, Text)> {
    // The first one after the start is not news, only the state.
    if before.at == Timestamp::default() {
        return None;
    }
    let failed = app.failed_since(before, now).map(|text| ("alert", text));
    failed.or_else(|| {
        loading::is_over(before, now)
            .or_else(|| drying::is_over(before, now))
            .map(|text| ("check", text))
    })
}

/// The connection ended, or never came about.
fn failed(app: App) {
    let wait = STATE.with_borrow_mut(|state| {
        state.line = None;
        state.failed += 1;
        wait(state.failed)
    });
    // One lost connection is nothing to report: the next try is only half a second away.
    if STATE.with_borrow(|state| state.failed) > 2 {
        lost(app);
    }
    if is_hidden() {
        return;
    }
    let next = set_timeout_with_handle(move || connect(app), wait).ok();
    let before = STATE.with_borrow_mut(|state| std::mem::replace(&mut state.next, next));
    if let Some(before) = before {
        before.clear();
    }
}

fn lost(app: App) {
    if !matches!(app.link.get_untracked(), Link::Down { .. }) {
        app.link.set(Link::Down { since: now() });
    }
}

/// The time of the server.
fn now() -> Timestamp {
    let ahead = STATE.with_borrow(|state| state.ahead);
    Timestamp(when::phone().0 + ahead)
}

/// Once a second while somebody looks.
fn beat(app: App) {
    if is_hidden() {
        return;
    }
    let now = now();
    if (now.0 - app.now.get_untracked().0).abs() >= 5000 {
        app.now.set(now);
        ask();
    }
    let (late, silent) = STATE.with_borrow(|state| match &state.line {
        Some(line) => {
            let silent = running() - state.heard;
            (!line.whole && silent > LATE, silent > LOST)
        }
        None => (false, false),
    });
    if late || silent {
        lost(app);
    }
    if silent {
        connect(app);
    }
}

fn looked_at(app: App) {
    let away = STATE.with_borrow_mut(|state| state.away.take());
    if let Some(away) = away {
        away.clear();
    }
    if is_hidden() {
        keep(app);
        let away =
            set_timeout_with_handle(|| STATE.with_borrow_mut(|state| state.line = None), AWAY);
        STATE.with_borrow_mut(|state| state.away = away.ok());
        return;
    }
    app.now.set(now());
    let sure = STATE.with_borrow(|state| {
        state.line.as_ref().is_some_and(|line| line.whole) && running() - state.heard < DOUBTFUL
    });
    if !sure {
        // What is on the page may be hours old. It says so until the new state is here.
        if app.link.get_untracked() == Link::Up {
            app.link.set(Link::Starting);
        }
        again(app);
        return;
    }
    let before = STATE.with_borrow(|state| state.heard);
    ask();
    set_timeout(
        move || {
            if STATE.with_borrow(|state| state.heard) == before && !is_hidden() {
                again(app);
            }
        },
        ANSWER,
    );
}

/// Keeps the state for the next time the app is opened.
pub fn keep(app: App) {
    app.view.with_untracked(|view| {
        if view.at != Timestamp::default()
            && let Ok(bytes) = wire::write(view)
        {
            store::keep("view", &bytes);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_tries_follow_quickly_and_later_ones_every_ten_seconds() {
        let waits: Vec<u128> = (1..8).map(|failed| wait(failed).as_millis()).collect();
        assert_eq!(waits, [500, 1000, 2000, 5000, 10_000, 10_000, 10_000]);
    }
}
