//! The pages.
//!
//! The program runs in the phone's browser. It gets the whole state of the printer from the service on
//! the server, draws it, and sends back what is pressed. What a page says and what may be pressed when is not
//! decided here but in `spool-core`, which the service uses as well.

mod app;
mod borrowed;
mod camera;
mod feel;
mod fetch;
mod flight;
mod link;
mod look;
mod nav;
mod pages;
mod panel;
mod parts;
mod phone;
mod press;
mod scale;
mod signals;
mod state;
mod store;
mod toast;
mod when;
mod zoom;

use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

/// Milliseconds within which the pages are not opened a second time by themselves.
const AGAIN: f64 = 10_000.0;

/// Called by the browser as soon as the program is there.
#[wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|trouble| broke(&trouble.to_string())));
    leptos::mount::mount_to_body(app::app);
}

/// A mistake in the program ends it, and the page would stay as it is without any life in it. So the page is
/// opened anew. If that ends the same way at once, it stays, so that it doesn't go round in circles.
fn broke(what: &str) {
    web_sys::console::error_1(&JsValue::from_str(what));
    let window = leptos::prelude::window();
    let Ok(Some(kept)) = window.session_storage() else {
        return;
    };
    let now = js_sys::Date::now();
    let before = kept.get_item("broke").ok().flatten();
    let before = before.and_then(|time| borrowed::number(&time));
    if now - before.unwrap_or(0.0) > AGAIN
        && kept.set_item("broke", &(now as u64).to_string()).is_ok()
        && let Err(refused) = window.location().reload()
    {
        web_sys::console::error_1(&refused);
    }
}
