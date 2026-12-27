//! The short notice: why a key is locked, what has not worked, and what is done now.
//!
//! Most notices are about the key that was pressed last, so a notice never lies on a key. It takes the
//! lowest place where there is none. It goes away by itself, with the page, after a tap, or when it is
//! pushed down.

use std::time::Duration;

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, PointerEvent};

use crate::borrowed::{fixed, within};
use crate::feel::{self, Trace};
use crate::link::running;
use crate::parts::icon_of;
use crate::signals::{Kept, Node, effect, memo};
use crate::state::App;

/// Pixels between the notice and the keys next to it.
const GAP: f64 = 10.0;

/// Above this are the name of the page and the way back.
const TOP: f64 = 56.0;

/// Pixels after which a touch counts as pushing, and not as a tap.
const BEGINS: f64 = 5.0;

/// So long it stays after a finger has held it and let it go.
const STAYS: Duration = Duration::from_secs(2);

/// What a notice does not lie on. A row of a list or a scale it may cover for a moment.
const KEYS: &str = ".key, .segments, .stepper, .switch, .tick, .input, .pad";

/// The top and the bottom of something on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    top: f64,
    bottom: f64,
}

/// How far up from its usual place the notice has to go. Where there is no room at all it stays.
fn lift(usual: Span, keys: &[Span]) -> f64 {
    let high = usual.bottom - usual.top;
    let mut bottom = usual.bottom;
    while bottom - high >= TOP {
        let next = keys
            .iter()
            .filter(|key| key.top < bottom + GAP && key.bottom > bottom - high - GAP)
            .map(|key| key.top - GAP)
            .reduce(f64::min);
        match next {
            Some(next) => bottom = next,
            None => return usual.bottom - bottom,
        }
    }
    0.0
}

struct Push {
    finger: i32,
    from: f64,
    holds: bool,
    trace: Trace,
}

#[derive(Clone, Copy)]
struct Host {
    app: App,
    /// The place of the notice, and the notice itself.
    place: Node,
    notice: Node,
    push: Kept<Option<Push>>,
}

fn set(part: &HtmlElement, name: &str, value: &str) {
    let done = part.style().set_property(name, value);
    debug_assert!(done.is_ok());
}

fn mark(part: &HtmlElement, name: &str, on: bool) {
    let done = part.toggle_attribute_with_force(name, on);
    debug_assert!(done.is_ok());
}

/// The keys of the open page that are above or below this place.
fn keys(place: &web_sys::DomRect) -> Vec<Span> {
    let all = |under: &web_sys::Element, what: &str| -> Vec<HtmlElement> {
        let found = under.query_selector_all(what).ok();
        let found = found
            .iter()
            .flat_map(|all| (0..all.length()).filter_map(|at| all.item(at)));
        found.filter_map(|node| node.dyn_into().ok()).collect()
    };
    let Some(root) = document().document_element() else {
        return Vec::new();
    };
    let is_seen = |pane: &HtmlElement| {
        window()
            .get_computed_style(pane)
            .ok()
            .flatten()
            .and_then(|style| style.get_property_value("visibility").ok())
            .is_some_and(|value| value == "visible")
    };
    all(&root, ".tab[data-on] .pane")
        .into_iter()
        .filter(is_seen)
        .flat_map(|pane| all(&pane, KEYS))
        .map(|key| key.get_bounding_client_rect())
        .filter(|key| {
            key.height() > 0.0 && key.left() < place.right() && key.right() > place.left()
        })
        .map(|key| Span {
            top: key.top(),
            bottom: key.bottom(),
        })
        .collect()
}

impl Host {
    fn parts(self) -> Option<(HtmlElement, HtmlElement)> {
        Some((self.place.get_untracked()?, self.notice.get_untracked()?))
    }

    /// Takes away what a finger has done to it. From then on the style sheet says where it is.
    fn free(notice: &HtmlElement) {
        mark(notice, "data-held", false);
        for name in ["transform", "opacity"] {
            let done = notice.style().remove_property(name);
            debug_assert!(done.is_ok());
        }
    }

    /// Gives a new notice its place, on the half of the unfolded screen that was touched last.
    fn settle(self) {
        let Some((place, notice)) = self.parts() else {
            return;
        };
        mark(&place, "data-left", feel::was_left());
        let done = place.style().remove_property("transform");
        debug_assert!(done.is_ok());
        Self::free(&notice);
        let usual = place.get_bounding_client_rect();
        let span = Span {
            top: usual.top(),
            bottom: usual.bottom(),
        };
        let up = lift(span, &keys(&usual));
        if up > 0.0 {
            set(&place, "transform", &feel::down_by(-up));
        }
    }

    fn put(self, y: f64) {
        if let Some((_, notice)) = self.parts() {
            let way = Self::way(&notice);
            let shown = fixed(within(1.0 - y / way, 0.0, 1.0), 3);
            set(&notice, "transform", &feel::down_by(y));
            set(&notice, "opacity", &shown);
        }
    }

    /// How far down it has to go to be out of sight.
    fn way(notice: &HtmlElement) -> f64 {
        f64::from(notice.offset_height()) + 24.0
    }

    fn down(self, event: &PointerEvent) {
        if event.is_primary() && event.button() == 0 {
            // It must not go away under a finger.
            self.app.keep_notice();
            self.push.set(Some(Push {
                finger: event.pointer_id(),
                from: f64::from(event.client_y()),
                holds: false,
                trace: Trace::default(),
            }));
        }
    }

    fn moves(self, event: &PointerEvent) {
        let Some((_, notice)) = self.parts() else {
            return;
        };
        let y = self.push.with(|push| {
            let push = push
                .as_mut()
                .filter(|push| push.finger == event.pointer_id())?;
            let at = f64::from(event.client_y());
            push.trace.add(running(), at);
            if !push.holds {
                if (at - push.from).abs() < BEGINS {
                    return None;
                }
                push.holds = true;
                // Else it would jump by the pixels that were waited for.
                push.from += BEGINS.copysign(at - push.from);
                mark(&notice, "data-held", true);
                // Refused only when the finger is gone already.
                let captured = notice.set_pointer_capture(push.finger);
                drop(captured);
            }
            Some(feel::stretch(at - push.from))
        });
        if let Some(y) = y {
            self.put(y);
        }
    }

    fn up(self, event: &PointerEvent) {
        let Some(push) = self.push.take() else {
            return;
        };
        let Some((_, notice)) = self.parts() else {
            return;
        };
        let way = Self::way(&notice);
        let moved = f64::from(event.client_y()) - push.from;
        if push.holds && feel::goes(moved, way, push.trace.speed(running())) {
            mark(&notice, "data-held", false);
            self.put(way);
            self.app.hush();
        } else if push.holds || event.type_() == "pointercancel" {
            Self::free(&notice);
            self.app.hush_after(STAYS);
        } else {
            // It was tapped.
            self.app.hush();
        }
    }
}

/// The one place for all notices, above every page.
pub fn toast(app: App) -> AnyView {
    let host = Host {
        app,
        place: Node::new(),
        notice: Node::new(),
        push: Kept::new(None),
    };
    let settle = move || {
        if app.notice.with_untracked(|notice| notice.shown) {
            host.settle();
        }
    };
    effect(move || {
        app.notice.track();
        // The keys that it has to keep clear of may belong to a page that opens with it.
        request_animation_frame(settle);
    });
    // The phone was opened or turned, or the keyboard came up.
    window_event_listener_untyped("resize", move |_| request_animation_frame(settle));
    effect(move || {
        if app.asks.with(Option::is_none) {
            app.say_what_waited();
        }
    });
    let away = memo(move || !app.notice.with(|notice| notice.shown));
    let sign = memo(move || app.notice.with(|notice| notice.icon));
    let title = memo(move || app.notice.with(|notice| notice.text.title.clone()));
    let detail = memo(move || app.notice.with(|notice| notice.text.detail.clone()));
    view! {
        <div class="toast" role="status" node_ref=host.place>
            <div
                class="notice"
                data-away=away
                data-sign=sign
                node_ref=host.notice
                on:click=move |event| {
                    // From something that is not a finger. A finger has done it already.
                    if event.detail() == 0 {
                        app.hush();
                    }
                }
                on:pointerdown=move |event| host.down(&event)
                on:pointermove=move |event| host.moves(&event)
                on:pointerup=move |event| host.up(&event)
                on:pointercancel=move |event| host.up(&event)
                on:touchmove=move |event| feel::no_scroll(&event)
            >
                {icon_of(sign)}
                <span class="grow stack">
                    <span class="b">{title}</span>
                    <span class="s">{detail}</span>
                </span>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(top: f64, bottom: f64) -> Span {
        Span { top, bottom }
    }

    /// The usual place on the cover: right above the tabs.
    const USUAL: Span = Span {
        top: 727.0,
        bottom: 791.0,
    };

    #[test]
    fn without_keys_it_lies_right_above_the_tabs() {
        assert_eq!(lift(USUAL, &[]), 0.0);
        assert_eq!(lift(USUAL, &[span(200.0, 260.0)]), 0.0);
    }

    #[test]
    fn on_print_it_lies_above_both_rows_of_keys() {
        let keys = [
            span(637.0, 709.0),
            span(637.0, 709.0),
            span(721.0, 777.0),
            span(721.0, 777.0),
        ];
        let up = lift(USUAL, &keys);
        assert_eq!(USUAL.bottom - up, 627.0);
    }

    #[test]
    fn a_gap_between_two_keys_is_used_when_it_is_large_enough() {
        let keys = [span(500.0, 560.0), span(721.0, 777.0)];
        assert_eq!(USUAL.bottom - lift(USUAL, &keys), 711.0);
        // Here the two gaps would not fit in.
        let keys = [span(500.0, 640.0), span(721.0, 777.0)];
        assert_eq!(USUAL.bottom - lift(USUAL, &keys), 490.0);
    }

    #[test]
    fn on_a_page_full_of_keys_it_stays_where_it_is() {
        let keys: Vec<Span> = (0..16)
            .map(|row| span(50.0 * f64::from(row), 50.0 * f64::from(row) + 46.0))
            .collect();
        assert_eq!(lift(USUAL, &keys), 0.0);
    }
}
