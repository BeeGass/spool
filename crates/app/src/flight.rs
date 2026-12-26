//! The picture of a file flies from the list to its page, and back.
//!
//! The browser has something of its own for this. It photographs both pages first, which costs the phone two
//! or three frames, and nothing can be touched until it is over. Here the new page is there in the next frame,
//! and only the picture is still on its way.

use leptos::prelude::{document, window};
use spool_core::route::Route;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::borrowed::{self, fixed};
use crate::feel;

/// Where a picture is on the screen, and how round its corners are.
#[derive(Clone, Copy, Debug)]
struct Place {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    corner: f64,
}

impl Place {
    fn of(tile: &HtmlElement) -> Option<Self> {
        let frame = tile.get_bounding_client_rect();
        let style = window().get_computed_style(tile).ok()??;
        let corner = style.get_property_value("border-top-left-radius").ok()?;
        Some(Self {
            x: frame.x() + frame.width() / 2.0,
            y: frame.y() + frame.height() / 2.0,
            width: frame.width(),
            height: frame.height(),
            corner: borrowed::number(&corner).unwrap_or(0.0),
        })
        // What is hidden has no size, and nothing flies to or from there.
        .filter(|place| place.width >= 1.0 && place.height >= 1.0)
    }
}

/// A picture that is about to leave the page.
pub struct Flight {
    from: Place,
    /// What it is called on the next page.
    to: String,
}

impl Flight {
    /// From the list to the page of a file or back, if its picture can be seen there.
    pub fn between(from: &Route, to: &Route) -> Option<Self> {
        let ((Route::Files, Route::File(id)) | (Route::File(id), Route::Files)) = (from, to) else {
            return None;
        };
        // The letters of an id are checked when an address is read, so none of them can end the quotes.
        let name = |route: &Route| match route {
            Route::Files => format!(".file[data-id='{}'] .tile", id.0),
            _ => ".start .tile".to_owned(),
        };
        Some(Self {
            from: Place::of(&part(&name(from))?)?,
            to: name(to),
        })
    }

    /// The next page is there, and has not been drawn yet.
    pub fn land(self) {
        let Some(tile) = part(&self.to) else {
            return;
        };
        // It may still be on its way from the last time.
        feel::stand(&tile);
        let Some(to) = Place::of(&tile) else {
            return;
        };
        let way = borrowed::hypot(self.from.x - to.x, self.from.y - to.y);
        let Some(glide) = feel::glide(way, 0.0, 0.0) else {
            return;
        };
        let [lies, shows] = begin(self.from, to);
        // The browser moves it without the help of the app, so it flies on when that is busy.
        feel::arrive(&tile, &[("transform", lies)], &glide);
        feel::arrive(
            &tile,
            &[
                ("clipPath", shows),
                ("zIndex", ["1", "1"].map(str::to_owned)),
                // More of its ground to the left and right, for as long as it is wider than it will be.
                (
                    "boxShadow",
                    ["0 0 0 200px var(--tile)", "0 0 0 200px var(--tile)"].map(str::to_owned),
                ),
            ],
            &glide,
        );
        // A row of the list is cut off at its edges otherwise.
        if let Some(row) = tile.parent_element().and_then(|row| row.dyn_into().ok()) {
            let seen = ["visible", "visible"].map(str::to_owned);
            feel::arrive(&row, &[("contentVisibility", seen)], &glide);
        }
    }
}

fn part(name: &str) -> Option<HtmlElement> {
    document().query_selector(name).ok()??.dyn_into().ok()
}

/// How it lies and what shows of it, first at the place where it was and then at its own.
///
/// It keeps its form. The pictures fill the height of both places, so what lies in the middle grows evenly,
/// and only the ground beside it comes into sight or goes.
fn begin(from: Place, to: Place) -> [[String; 2]; 2] {
    let scale = from.height / to.height;
    // Less than nothing when it was wider before than it will be.
    let aside = (to.width - from.width / scale) / 2.0;
    let lies = |x: f64, y: f64, scale: f64| {
        let [x, y] = [x, y].map(|pixels| fixed(pixels, 1));
        format!("translate({x}px,{y}px) scale({})", fixed(scale, 4))
    };
    let shows = |aside: f64, corner: f64| {
        let [aside, corner] = [aside, corner].map(|pixels| fixed(pixels, 1));
        format!("inset(0px {aside}px round {corner}px)")
    };
    [
        [
            lies(from.x - to.x, from.y - to.y, scale),
            lies(0.0, 0.0, 1.0),
        ],
        [shows(aside, from.corner / scale), shows(0.0, to.corner)],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const IN_LIST: Place = Place {
        x: 64.0,
        y: 284.0,
        width: 88.0,
        height: 88.0,
        corner: 8.0,
    };
    const ON_PAGE: Place = Place {
        x: 205.0,
        y: 164.0,
        width: 370.0,
        height: 220.0,
        corner: 14.0,
    };

    #[test]
    fn it_begins_as_the_square_that_it_was_in_the_list() {
        let [lies, shows] = begin(IN_LIST, ON_PAGE);
        assert_eq!(
            lies,
            [
                "translate(-141.0px,120.0px) scale(0.4000)",
                "translate(0.0px,0.0px) scale(1.0000)"
            ]
        );
        // 370 wide, of which 220 show: at two fifths of its size that is 88.
        assert_eq!(
            shows,
            [
                "inset(0px 75.0px round 20.0px)",
                "inset(0px 0.0px round 14.0px)"
            ]
        );
    }

    #[test]
    fn on_its_way_back_it_begins_as_wide_as_it_was() {
        let [lies, shows] = begin(ON_PAGE, IN_LIST);
        assert_eq!(lies[0], "translate(141.0px,-120.0px) scale(2.5000)");
        // 88 wide and 30 more on both sides: at two and a half times its size that is 370.
        assert_eq!(shows[0], "inset(0px -30.0px round 5.6px)");
    }
}
