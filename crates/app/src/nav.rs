//! Going from page to page, and back.
//!
//! What the back gesture does follows from the page and not from how it was reached: from a file it leads
//! to the list, from the list to Print, and from Print out of the app. For that the browser's history always
//! holds the way from Print to the present page, and nothing else.

use std::cell::RefCell;

use js_sys::Reflect;
use leptos::prelude::{document, window, window_event_listener_untyped};
use spool_core::route::{Route, Tab};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, MouseEvent, PopStateEvent};

use crate::feel;
use crate::flight::Flight;
use crate::state::App;

/// The way from Print to a page.
fn trail(route: &Route) -> Vec<Route> {
    let mut trail = vec![route.clone()];
    let mut at = route.clone();
    while let Some(parent) = at.parent() {
        trail.push(parent.clone());
        at = parent;
    }
    if at != Route::Print {
        trail.push(Route::Print);
    }
    trail.reverse();
    trail
}

/// What the browser's history holds: how many pages of ours, and the address of the last one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    depth: usize,
    address: String,
}

/// One change to the browser's history.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    /// The browser tells later that it is done, and only then the rest can follow.
    Back(usize),
    Replace(usize, String),
    Push(usize, String),
}

/// What has to be done so that the history holds `trail`. The addresses further down may be old ones: they
/// are only seen after going back to them, and are put right then.
fn steps(kept: &Kept, trail: &[Route]) -> Vec<Step> {
    if trail.len() < kept.depth {
        return vec![Step::Back(kept.depth - trail.len())];
    }
    let mut steps = Vec::new();
    let here = kept.depth.max(1);
    let address = trail[here - 1].path();
    if kept.depth == 0 || address != kept.address {
        steps.push(Step::Replace(here, address));
    }
    for (at, route) in trail.iter().enumerate().skip(here) {
        steps.push(Step::Push(at + 1, route.path()));
    }
    steps
}

struct Nav {
    trail: Vec<Route>,
    kept: Kept,
    /// A step back is under way.
    moving: bool,
}

thread_local! {
    static NAV: RefCell<Nav> = const {
        RefCell::new(Nav {
            trail: Vec::new(),
            kept: Kept { depth: 0, address: String::new() },
            moving: false,
        })
    };
}

/// The page that the address in the browser stands for.
pub fn first() -> Route {
    here()
        .and_then(|address| Route::parse(&address))
        .unwrap_or_default()
}

fn here() -> Option<String> {
    window().location().pathname().ok()
}

fn depth_of(state: &JsValue) -> Option<usize> {
    state.as_f64().map(|depth| depth as usize)
}

/// Follows the links of the app and the browser's own back.
pub fn listen(app: App) {
    let trail = trail(&app.route.get_untracked());
    NAV.with_borrow_mut(|nav| {
        let depth = window()
            .history()
            .ok()
            .and_then(|history| depth_of(&history.state().ok()?));
        nav.kept = Kept {
            // After a reload the history still holds the way here.
            depth: depth.filter(|depth| *depth == trail.len()).unwrap_or(0),
            address: here().unwrap_or_default(),
        };
        nav.trail = trail;
    });
    settle();
    window_event_listener_untyped("popstate", move |event| {
        if let Some(event) = event.dyn_ref::<PopStateEvent>() {
            went(app, event);
        }
    });
    window_event_listener_untyped("click", move |event| {
        if let Some(event) = event.dyn_ref::<MouseEvent>() {
            follow(app, event);
        }
    });
}

/// Opens a page.
pub fn go(app: App, route: Route) {
    NAV.with_borrow_mut(|nav| nav.trail = trail(&route));
    show(app, route);
    settle();
}

/// What the arrow at the top does.
pub fn back(app: App) {
    if let Some(parent) = app.route.get_untracked().parent() {
        go(app, parent);
    }
}

fn settle() {
    let steps = NAV.with_borrow_mut(|nav| {
        if nav.moving {
            return Vec::new();
        }
        let steps = steps(&nav.kept, &nav.trail);
        for step in &steps {
            match step {
                Step::Back(_) => nav.moving = true,
                Step::Replace(depth, address) | Step::Push(depth, address) => {
                    nav.kept = Kept {
                        depth: *depth,
                        address: address.clone(),
                    };
                }
            }
        }
        steps
    });
    let Ok(history) = window().history() else {
        return;
    };
    for step in steps {
        let done = match step {
            Step::Back(by) => history.go_with_delta(-(by as i32)),
            Step::Replace(depth, address) => {
                history.replace_state_with_url(&JsValue::from_f64(depth as f64), "", Some(&address))
            }
            Step::Push(depth, address) => {
                history.push_state_with_url(&JsValue::from_f64(depth as f64), "", Some(&address))
            }
        };
        // The browser refuses only after hundreds of changes in half a minute. Then the back gesture leads
        // out of the app sooner, and the pages still work.
        debug_assert!(done.is_ok());
    }
}

/// The browser has gone to another place of its history: because of a step back of ours, or because of the
/// gesture or the key for it.
fn went(app: App, event: &PopStateEvent) {
    let depth = depth_of(&event.state());
    let address = here().unwrap_or_default();
    let shown = NAV.with_borrow_mut(|nav| {
        let ours = std::mem::take(&mut nav.moving);
        nav.kept = Kept {
            depth: depth.unwrap_or(0),
            address: address.clone(),
        };
        if ours {
            return None;
        }
        match depth {
            Some(depth) if (1..=nav.trail.len()).contains(&depth) => nav.trail.truncate(depth),
            _ => nav.trail = trail(&Route::parse(&address).unwrap_or_default()),
        }
        nav.trail.last().cloned()
    });
    if let Some(route) = shown {
        let drawn_by_browser = Reflect::get(event, &JsValue::from_str("hasUAVisualTransition"))
            .is_ok_and(|drawn| drawn.is_truthy());
        if drawn_by_browser {
            app.route.set(route);
        } else {
            show(app, route);
        }
    }
    settle();
}

/// A click on a link to one of our pages.
fn follow(app: App, event: &MouseEvent) {
    if event.default_prevented()
        || event.button() != 0
        || event.ctrl_key()
        || event.meta_key()
        || event.shift_key()
        || event.alt_key()
    {
        return;
    }
    let Some(link) = feel::closest(event, "a[href^='/']:not([download])") else {
        return;
    };
    let Some(route) = link.get_attribute("href").and_then(|to| Route::parse(&to)) else {
        return;
    };
    event.prevent_default();
    if route == app.route.get_untracked() {
        to_the_top();
    } else {
        go(app, route);
    }
}

/// Tapping the tab that is open already.
fn to_the_top() {
    let Ok(panes) = document().query_selector_all(".tab[data-on] .pane:not([data-away])") else {
        return;
    };
    for at in 0..panes.length() {
        if let Some(pane) = panes
            .item(at)
            .and_then(|node| node.dyn_into::<Element>().ok())
        {
            let options = web_sys::ScrollToOptions::new();
            options.set_top(0.0);
            options.set_behavior(web_sys::ScrollBehavior::Smooth);
            pane.scroll_to_with_scroll_to_options(&options);
        }
    }
}

/// Shows a page. On the folded phone the picture of a file flies from the list to its page, and back.
fn show(app: App, route: Route) {
    // A notice belongs to the page on which it came up.
    app.hush();
    // Unfolded, both are on the screen already.
    let flies = !app.wide.get_untracked() && !feel::is_calm();
    let flight = flies.then(|| Flight::between(&app.route.get_untracked(), &route));
    app.route.set(route);
    if let Some(flight) = flight.flatten() {
        spawn_local(async move {
            leptos::task::tick().await;
            flight.land();
        });
    }
}

/// Where a tab leads: to the page that was open there last, and from the open tab to its first page. The
/// page that connects the printer is no such page: it is over once it was left.
pub fn tab_address(app: App, tab: Tab, last: Route) -> String {
    if app.route.get().tab() == tab || last == Route::FirstStart {
        tab.first_page().path()
    } else {
        last.path()
    }
}

#[cfg(test)]
mod tests {
    use spool_core::view::FileId;

    use super::*;

    fn file() -> Route {
        Route::File(FileId("ab-1".into()))
    }

    fn kept(depth: usize, address: &str) -> Kept {
        Kept {
            depth,
            address: address.into(),
        }
    }

    #[test]
    fn every_page_leads_back_to_print() {
        assert_eq!(trail(&Route::Print), [Route::Print]);
        assert_eq!(trail(&file()), [Route::Print, Route::Files, file()]);
        assert_eq!(trail(&Route::Air), [Route::Print, Route::Air]);
        assert_eq!(
            trail(&Route::FirstStart),
            [Route::Print, Route::Log, Route::Settings, Route::FirstStart]
        );
    }

    #[test]
    fn a_page_that_is_opened_from_outside_gets_the_way_back_to_print() {
        assert_eq!(
            steps(&kept(0, "/files/ab-1"), &trail(&file())),
            [
                Step::Replace(1, "/".into()),
                Step::Push(2, "/files".into()),
                Step::Push(3, "/files/ab-1".into()),
            ]
        );
    }

    #[test]
    fn nothing_happens_when_the_history_is_right_already() {
        assert_eq!(steps(&kept(3, "/files/ab-1"), &trail(&file())), []);
    }

    #[test]
    fn another_tab_takes_the_place_of_the_one_before() {
        assert_eq!(
            steps(&kept(2, "/files"), &trail(&Route::Filament)),
            [Step::Replace(2, "/filament".into())]
        );
    }

    #[test]
    fn from_a_deep_page_the_history_first_goes_back() {
        assert_eq!(
            steps(&kept(4, "/first-start"), &trail(&Route::Filament)),
            [Step::Back(2)]
        );
        // Then it stands on Log, and that becomes Filament.
        assert_eq!(
            steps(&kept(2, "/log"), &trail(&Route::Filament)),
            [Step::Replace(2, "/filament".into())]
        );
    }

    #[test]
    fn a_deeper_page_of_another_tab_keeps_a_true_way_back() {
        // The history says Print, Files. Now a spool on Filament is opened.
        let spool = Route::parse("/filament/slot/2").expect("a page");
        assert_eq!(
            steps(&kept(2, "/files"), &trail(&spool)),
            [
                Step::Replace(2, "/filament".into()),
                Step::Push(3, "/filament/slot/2".into()),
            ]
        );
    }
}
