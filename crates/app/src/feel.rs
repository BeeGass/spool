//! How the app answers a finger: a key sinks when it is touched, not when it is let go, and what was
//! thrown goes on at the speed of the finger.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use js_sys::{Array, Object, Reflect};
use leptos::prelude::{TimeoutHandle, window_event_listener_untyped};
use leptos::prelude::{document, set_timeout_with_handle, window};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element, Event, HtmlElement, PointerEvent};

use crate::borrowed::{self, fixed};
use crate::store;

// `web-sys` has it only behind a flag, because its form was still open when that was written.
#[wasm_bindgen]
extern "C" {
    type Moving;

    #[wasm_bindgen(method, js_name = animate)]
    fn animate(this: &Moving, frames: &Array, how: &Object) -> Animation;

    #[wasm_bindgen(method, js_name = getAnimations)]
    fn animations(this: &Moving) -> Array;
}

/// Milliseconds of vibration: a key, a step of a scale, a key that is locked.
const KEY: f64 = 12.0;
const STEP: f64 = 6.0;
const LOCKED: [f64; 3] = [12.0, 40.0, 12.0];

/// Everything that shows when it is touched.
const PARTS: &str = ".key, .touch, .go, .private, .line, .file, .newest, .slot, .play, .tabs a, \
    .segments > button, .segments > a, .stepper button, .colours button";

/// Of these the ones that lie in a list. They wait a moment, because most touches there are the beginning
/// of a scroll.
const IN_A_LIST: &str = ".line, .file, .newest";
const MOMENT: Duration = Duration::from_millis(70);

/// Everything that is felt.
const FELT: &str =
    ".key, .stepper button, .segments > button, .switch, .tick, .colours button, .play";

#[derive(Default)]
struct Touch {
    part: Option<Element>,
    waits: Option<TimeoutHandle>,
}

thread_local! {
    static TOUCH: RefCell<Touch> = RefCell::default();
    /// Whether the last touch was on the left half of the screen.
    static LEFT: Cell<bool> = const { Cell::new(false) };
    static NO_SCROLL: Closure<dyn FnMut(Event)> = Closure::new(|event: Event| no_scroll(&event));
}

/// Whether the phone vibrates with the keys. Belongs to the phone, and is on until somebody switches it off.
pub fn is_felt() -> bool {
    store::read("felt").as_deref() != Some("no")
}

pub fn set_felt(on: bool) {
    store::write("felt", if on { "yes" } else { "no" });
    // The touch itself came while it was still off. So this one shows what it is like.
    vibrate(&[KEY]);
}

fn vibrate(pattern: &[f64]) {
    let navigator = window().navigator();
    // Before the first touch is over the browser refuses, and would write that into its console.
    if is_felt() && navigator.user_activation().has_been_active() {
        let pattern: Array = pattern.iter().map(|ms| JsValue::from_f64(*ms)).collect();
        navigator.vibrate_with_pattern(&pattern);
    }
}

/// One step of a scale.
pub fn step() {
    vibrate(&[STEP]);
}

/// Listens to every touch in the whole app, so that no key has to do it for itself.
pub fn listen() {
    window_event_listener_untyped("pointerdown", |event| {
        if let Some(event) = event.dyn_ref::<PointerEvent>()
            && event.is_primary()
            && event.button() == 0
        {
            touched(event);
        }
    });
    window_event_listener_untyped("pointerup", |_| released());
    window_event_listener_untyped("pointercancel", |_| released());
}

fn touched(event: &PointerEvent) {
    released();
    let middle = root().map_or(0, |root| root.client_width() / 2);
    LEFT.set(event.client_x() < middle);
    if let Some(part) = closest(event, FELT) {
        let locked = part.get_attribute("aria-disabled").as_deref() == Some("true");
        vibrate(if locked { &LOCKED } else { &[KEY] });
    }
    let Some(part) = closest(event, PARTS) else {
        return;
    };
    let show = {
        let part = part.clone();
        move || mark(&part, true)
    };
    let waits = if part.matches(IN_A_LIST).unwrap_or(false) {
        set_timeout_with_handle(show, MOMENT).ok()
    } else {
        show();
        None
    };
    TOUCH.with_borrow_mut(|touch| {
        *touch = Touch {
            part: Some(part),
            waits,
        };
    });
}

/// Also called by a drag that has begun: from then on it is no longer a press.
pub fn released() {
    let touch = TOUCH.with_borrow_mut(std::mem::take);
    if let Some(waits) = touch.waits {
        waits.clear();
    }
    if let Some(part) = touch.part {
        mark(&part, false);
    }
}

/// For `touchmove` on everything that a finger pulls. The style sheet says already that nothing scrolls there,
/// but Chrome still takes a flick for the beginning of a scroll, and swallows the next tap, because a tap stops
/// one.
pub fn no_scroll(event: &Event) {
    if event.cancelable() {
        event.prevent_default();
    }
}

/// The same for a part that is pulled only at times. At other times nothing may listen there: the browser asks
/// whoever listens before it scrolls, and begins late.
pub fn pulls(part: &HtmlElement, is_pulled: bool) {
    let done = NO_SCROLL.with(|listener| {
        let listener = listener.as_ref().unchecked_ref();
        if is_pulled {
            part.add_event_listener_with_callback("touchmove", listener)
        } else {
            part.remove_event_listener_with_callback("touchmove", listener)
        }
    });
    debug_assert!(done.is_ok());
}

/// Whether the last touch was on the left half of the screen.
pub fn was_left() -> bool {
    LEFT.get()
}

/// For something that lies so many pixels below its place.
pub fn down_by(y: f64) -> String {
    format!("translateY({}px)", fixed(y, 1))
}

/// Where something is that a finger pulls: below its place exactly at the finger, above it less and less.
pub fn stretch(y: f64) -> f64 {
    if y >= 0.0 {
        y
    } else {
        -12.0 * borrowed::ln(1.0 - y / 12.0)
    }
}

/// Whether something that was pulled down by `y` goes away when it is let go, and does not spring back.
/// `way` is how far down it is out of sight.
pub fn goes(y: f64, way: f64, speed: f64) -> bool {
    /// Pixels per millisecond downwards that are enough, however short the way was.
    const FLICK: f64 = 0.5;
    /// The part of its way that is enough without any speed.
    const FAR: f64 = 0.45;
    speed > FLICK || (y > way * FAR && speed > -FLICK / 2.0)
}

fn mark(part: &Element, down: bool) {
    let done = if down {
        part.set_attribute("data-down", "")
    } else {
        part.remove_attribute("data-down")
    };
    debug_assert!(done.is_ok());
}

/// The nearest part around the finger that fits.
pub fn closest(event: &Event, kind: &str) -> Option<Element> {
    event
        .target()?
        .dyn_into::<Element>()
        .ok()?
        .closest(kind)
        .ok()
        .flatten()
}

/// Whether Android is set to remove animations.
pub fn is_calm() -> bool {
    window()
        .match_media("(prefers-reduced-motion: reduce)")
        .ok()
        .flatten()
        .is_some_and(|query| query.matches())
}

/// A movement in the browser's own words: how far along it is at even steps of time.
#[derive(Clone, Debug, PartialEq)]
pub struct Glide {
    pub easing: String,
    pub milliseconds: f64,
}

/// Milliseconds between two steps.
const APART: f64 = 16.0;

/// A spring from one place to another that begins with the speed of the finger, in pixels per millisecond.
/// It comes to rest without swinging back and forth.
pub fn glide(from: f64, to: f64, speed: f64) -> Option<Glide> {
    // How stiff it is: with this it arrives after about 300 milliseconds.
    const PULL: f64 = 0.019;
    let way = to - from;
    if way.abs() < 1.0 {
        return None;
    }
    let mut along = vec![0.0];
    for step in 1..60 {
        let time = f64::from(step) * APART;
        // A spring that is damped just enough: x(t) = (a + b t) e^(-pull t), measured from its end.
        let left = (-way + (speed - PULL * way) * time) * borrowed::exp(-PULL * time);
        along.push(1.0 + left / way);
        if left.abs() < 0.5 {
            break;
        }
    }
    let milliseconds = along.len() as f64 * APART;
    along.push(1.0);
    let steps: Vec<String> = along.iter().map(|part| fixed(*part, 3)).collect();
    Some(Glide {
        easing: format!("linear({})", steps.join(",")),
        milliseconds,
    })
}

/// One property of a style, at the beginning of a movement and at its end.
pub type Change<'a> = (&'a str, [String; 2]);

/// Moves something with one value of its style from here to there, and it stays there. It can be caught on
/// the way.
pub fn animate(part: &HtmlElement, style: &str, way: [String; 2], glide: &Glide) -> Animation {
    run(part, &[(style, way)], glide, "forwards")
}

/// Lets something that is at its place already come there from elsewhere. Afterwards nothing is left of it.
pub fn arrive(part: &HtmlElement, changes: &[Change], glide: &Glide) {
    run(part, changes, glide, "none");
}

fn run(part: &HtmlElement, changes: &[Change], glide: &Glide, after: &str) -> Animation {
    let [from, to] = [0, 1].map(|end| {
        let values = changes.iter();
        let values: Vec<_> = values
            .map(|(name, way)| (*name, (&way[end]).into()))
            .collect();
        object(&values)
    });
    let frames = Array::of2(&from, &to);
    let how = object(&[
        ("easing", glide.easing.as_str().into()),
        (
            "duration",
            if is_calm() { 0.0 } else { glide.milliseconds }.into(),
        ),
        ("fill", after.into()),
    ]);
    part.unchecked_ref::<Moving>().animate(&frames, &how)
}

/// Ends every movement of something, so that it is where it belongs.
pub fn stand(part: &HtmlElement) {
    for movement in part.unchecked_ref::<Moving>().animations() {
        movement.unchecked_into::<Animation>().cancel();
    }
}

/// Tries out a movement where nobody sees it. The browser compiles every part of the program when it is
/// needed for the first time, and without this the first movement of all would begin late.
pub fn rehearse() {
    let part = document().create_element("i").ok();
    let part: Option<HtmlElement> = part.and_then(|part| part.dyn_into().ok());
    if let Some(part) = part
        && let Some(glide) = glide(100.0, 0.0, 0.0)
    {
        let way = [100.0, 0.0].map(down_by);
        arrive(&part, &[("transform", way)], &glide);
        stand(&part);
    }
}

/// An object for the calls of the browser that take their options that way.
pub fn object(values: &[(&str, JsValue)]) -> Object {
    let object = Object::new();
    for (name, value) in values {
        // Setting a property of an object that was just made cannot fail.
        let set = Reflect::set(&object, &JsValue::from_str(name), value);
        debug_assert!(set.is_ok());
    }
    object
}

/// How fast a finger moves, from its last few places. A finger that stood still before it was lifted has
/// no speed.
#[derive(Clone, Debug, Default)]
pub struct Trace {
    places: Vec<(f64, f64)>,
}

impl Trace {
    /// Milliseconds that count.
    const RECENT: f64 = 90.0;

    pub fn add(&mut self, time: f64, place: f64) {
        self.places.retain(|(then, _)| time - then < Self::RECENT);
        self.places.push((time, place));
    }

    /// Pixels per millisecond at the moment `time`.
    pub fn speed(&self, time: f64) -> f64 {
        let recent = |(then, _): &&(f64, f64)| time - then < Self::RECENT;
        match (self.places.iter().find(recent), self.places.last()) {
            (Some((then, from)), Some((last, to))) if last - then > 4.0 => {
                (to - from) / (last - then)
            }
            _ => 0.0,
        }
    }
}

/// The body of the page, for what has to lie above everything else.
pub fn root() -> Option<HtmlElement> {
    document().document_element()?.dyn_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn along(glide: &Glide) -> Vec<f64> {
        let inside = glide
            .easing
            .trim_start_matches("linear(")
            .trim_end_matches(')');
        inside
            .split(',')
            .map(|part| part.parse().expect("a number"))
            .collect()
    }

    #[test]
    fn a_panel_that_is_let_go_comes_to_rest_without_swinging() {
        let glide = glide(120.0, 0.0, 0.0).expect("a way to go");
        let along = along(&glide);
        assert!(along.windows(2).all(|pair| pair[1] >= pair[0]), "{along:?}");
        assert_eq!((along[0], along[along.len() - 1]), (0.0, 1.0));
        assert!((250.0..450.0).contains(&glide.milliseconds), "{glide:?}");
    }

    #[test]
    fn a_flick_goes_on_at_the_speed_of_the_finger() {
        // Down by 400 pixels, thrown with 2 pixels in a millisecond.
        let thrown = along(&glide(0.0, 400.0, 2.0).expect("a way to go"));
        let first = thrown[1] * 400.0 / APART;
        // The spring adds a little. What must never be felt is that it slows down when it is let go.
        assert!(
            (2.0..2.6).contains(&first),
            "{first} pixels in a millisecond"
        );
        let let_go = along(&glide(0.0, 400.0, 0.0).expect("a way to go"));
        assert!(thrown.len() < let_go.len(), "it is there sooner");
    }

    #[test]
    fn a_flick_takes_something_away_and_a_small_pull_does_not() {
        assert!(goes(30.0, 400.0, 0.9), "short, but fast");
        assert!(!goes(30.0, 400.0, 0.1), "it comes back");
        assert!(goes(220.0, 400.0, 0.0), "more than half way");
        assert!(
            !goes(220.0, 400.0, -0.6),
            "thrown back up at the last moment"
        );
    }

    #[test]
    fn pulled_up_it_gives_way_less_and_less() {
        assert_eq!(stretch(25.0), 25.0);
        let (little, much) = (-stretch(-20.0), -stretch(-200.0));
        assert!(
            little < 14.0 && much < 40.0 && much > little,
            "{little} {much}"
        );
    }

    #[test]
    fn nothing_moves_when_it_is_there_already() {
        assert_eq!(glide(0.4, 0.0, 0.0), None);
    }

    #[test]
    fn only_the_last_moments_of_a_drag_count() {
        let mut trace = Trace::default();
        for step in 0..10 {
            trace.add(f64::from(step) * 10.0, f64::from(step) * 5.0);
        }
        assert!((trace.speed(90.0) - 0.5).abs() < 0.01);
        assert_eq!(
            trace.speed(400.0),
            0.0,
            "it stood still before it was let go"
        );
        assert_eq!(Trace::default().speed(1.0), 0.0);
    }
}
