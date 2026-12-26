//! Dark, daylight, or like the phone. Belongs to the phone and is kept there.
//!
//! `static/look.js` puts the kept look on the page before anything is drawn, and `static/styles.css` has the
//! colours.

use leptos::prelude::{document, request_idle_callback, window};

use crate::signals::effect;
use crate::state::App;
use crate::{feel, phone, store};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Dark,
    Daylight,
    Phone,
}

impl Look {
    pub const ALL: [Self; 3] = [Self::Dark, Self::Daylight, Self::Phone];

    pub fn words(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Daylight => "Daylight",
            Self::Phone => "Like the phone",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Daylight => "daylight",
            Self::Phone => "phone",
        }
    }
}

pub fn chosen() -> Look {
    let kept = store::read("look");
    Look::ALL
        .into_iter()
        .find(|look| kept.as_deref() == Some(look.name()))
        .unwrap_or(Look::Dark)
}

pub fn choose(look: Look) {
    store::write("look", look.name());
    if let Some(root) = feel::root() {
        let done = root.set_attribute("data-look", look.name());
        debug_assert!(done.is_ok());
    }
    tint();
}

/// The bar with the clock and the battery above the app takes the colour of the page below it.
fn tint() {
    let colour = feel::root()
        .and_then(|root| window().get_computed_style(&root).ok().flatten())
        .and_then(|style| style.get_property_value("background-color").ok());
    let bar = document()
        .query_selector("meta[name='theme-color']")
        .ok()
        .flatten();
    if let (Some(bar), Some(colour)) = (bar, colour) {
        let done = bar.set_attribute("content", &colour);
        debug_assert!(done.is_ok());
    }
}

/// Which page is open decides about the colour too: the full picture is dark up to the edge.
pub fn follow(app: App) {
    effect(move || {
        app.route.track();
        app.wide.track();
        app.stands.get();
        // Asking for a colour makes the browser work out the page, so that waits until nothing else is to do.
        request_idle_callback(tint);
    });
    phone::follow("(prefers-color-scheme: light)", |_| tint());
}
