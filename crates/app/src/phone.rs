//! What the phone is like at the moment: how wide, how folded, on which network. Most of it comes from the
//! small script beside the program, `static/phone.js`, because it has no typed way in from Rust yet.

use js_sys::Promise;
use leptos::prelude::window;
use wasm_bindgen::prelude::*;
use web_sys::{Blob, Element, MediaQueryList};

use crate::state::App;

/// From this size on a page has two halves. The same as in `static/styles.css`.
const WIDE: &str = "(min-width: 700px) and (min-height: 600px)";

/// The cover on its side, also the same as there.
const SIDEWAYS: &str = "(min-width: 700px) and (max-height: 599px)";

/// Half open on a table: folded, with one half of the screen above the other.
const STANDS: &str = "(device-posture: folded) and (vertical-viewport-segments: 2)";

#[wasm_bindgen]
extern "C" {
    type Picture;

    #[wasm_bindgen(thread_local_v2, js_namespace = phone, js_name = picture)]
    static PICTURE: Picture;

    #[wasm_bindgen(method)]
    fn listen(this: &Picture, tell: &Closure<dyn FnMut(String)>);

    #[wasm_bindgen(method, js_name = "move")]
    fn move_to(this: &Picture, place: &Element);

    #[wasm_bindgen(method)]
    fn start(this: &Picture, address: &str);

    #[wasm_bindgen(method)]
    fn stop(this: &Picture);

    #[wasm_bindgen(method)]
    fn photo(this: &Picture) -> Promise;

    #[wasm_bindgen(js_namespace = phone, js_name = network)]
    fn network_name() -> String;

    /// Keeps the screen on, or lets it go dark again.
    #[wasm_bindgen(js_namespace = phone)]
    pub fn awake(on: bool);

    /// Turns the page on its side and hides Android's own bars, or undoes both.
    #[wasm_bindgen(js_namespace = phone)]
    pub fn turn(on: bool);

    #[wasm_bindgen(js_namespace = phone, js_name = watchTurn)]
    fn watch_turn_with(tell: &Closure<dyn FnMut()>);

    /// Fetches the newest version of these pages and opens it. Does that once.
    #[wasm_bindgen(js_namespace = phone)]
    pub fn renew();
}

/// Is told `live`, `waiting` or `none`.
pub fn on_picture(tell: impl FnMut(String) + 'static) {
    let tell = Closure::new(tell);
    PICTURE.with(|picture| picture.listen(&tell));
    // The picture lives as long as the app.
    tell.forget();
}

/// Puts the live picture into a place on a page.
pub fn show_picture_in(place: &Element) {
    PICTURE.with(|picture| picture.move_to(place));
}

pub fn start_picture(address: &str) {
    PICTURE.with(|picture| picture.start(address));
}

pub fn stop_picture() {
    PICTURE.with(Picture::stop);
}

/// The last frame of the live picture, if there was one.
pub async fn photo() -> Option<Blob> {
    let photo = PICTURE.with(Picture::photo);
    crate::fetch::wait(photo).await.ok()
}

/// What the phone says about its network. With a private network on top it often says nothing.
pub fn is_on_mobile_data() -> Option<bool> {
    match network_name().as_str() {
        "cellular" => Some(true),
        "" => None,
        _ => Some(false),
    }
}

fn query(about: &str) -> Option<MediaQueryList> {
    window().match_media(about).ok().flatten()
}

/// Tells whenever something about the screen has changed.
pub fn follow(about: &str, tell: impl Fn(bool) + 'static) {
    let Some(query) = query(about) else {
        return;
    };
    let told = {
        let query = query.clone();
        Closure::<dyn FnMut()>::new(move || tell(query.matches()))
    };
    query.set_onchange(Some(told.as_ref().unchecked_ref()));
    // As long as the app is open.
    told.forget();
}

fn is(about: &str) -> bool {
    query(about).is_some_and(|query| query.matches())
}

/// Whether the pages have two halves now.
pub fn is_wide() -> bool {
    is(WIDE)
}

/// Whether the cover is turned on its side.
pub fn is_sideways() -> bool {
    is(SIDEWAYS)
}

/// Whether the phone stands half open on a table.
pub fn stands() -> bool {
    is(STANDS)
}

pub fn watch_shape(app: App) {
    follow(WIDE, move |wide| app.wide.set(wide));
    follow(SIDEWAYS, move |sideways| app.sideways.set(sideways));
    follow(STANDS, move |stands| app.stands.set(stands));
}

/// Is told when Android's own gesture has undone `turn`.
pub fn watch_turn(tell: impl FnMut() + 'static) {
    let tell = Closure::new(tell);
    watch_turn_with(&tell);
    // As long as the app is open.
    tell.forget();
}
