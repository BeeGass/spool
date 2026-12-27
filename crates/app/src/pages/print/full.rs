//! The picture as large as it gets, with only what one needs next to it.

use leptos::prelude::*;
use spool_core::route::Route;
use spool_core::view::View;

use crate::parts::{light_key, touch, when};
use crate::signals::Signal;
use crate::state::App;

use super::display::{Tell, numbers};
use super::job::{go_on, layers};
use super::state;

pub fn top(app: App) -> AnyView {
    view! {
        <header class="closer top">
            {state(app)}
            {touch("close", "Close the full picture", move || app.go(Route::Print))}
        </header>
    }
    .into_any()
}

pub fn below(app: App, tell: Signal<Tell>) -> AnyView {
    let prints = app.see(|view: &View| view.is_printing());
    view! {
        <div class="closer below">
            <div class="stack g14">
                {numbers(app, tell)}
                {when(prints, move || layers(app, false))}
            </div>
            <div class="stack g14">
                {when(prints, move || go_on(app).class("go-on big").view())}
                {light_key(app).view()}
                <p class="s centre">"Pinch the picture to look closer."</p>
            </div>
        </div>
    }
    .into_any()
}
