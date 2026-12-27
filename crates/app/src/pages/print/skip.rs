//! Leaving out the part that went wrong, so that the others can be finished.

use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use spool_core::route::Route;
use spool_core::texts::text;
use spool_core::view::{Do, Part};
use spool_core::wire;
use web_sys::MouseEvent;

use crate::borrowed::{fixed, hypot, within};
use crate::parts::{back_bar, key, picture, yes_or_no};
use crate::signals::{Node, RwSignal, effect, memo};
use crate::state::App;
use crate::{feel, fetch};

/// A part from above. Everything in thousandths of the plate, from the top left.
#[derive(Clone, Debug, PartialEq)]
struct Shape {
    id: u32,
    outlines: Vec<Vec<[u16; 2]>>,
    /// The corners of the box around it: left, top, right, bottom.
    frame: [f64; 4],
}

/// How far next to a part a finger may come down, as a share of what is shown.
const NEAR: f64 = 0.09;

/// `None` for a part without an outline.
fn shape(part: Part) -> Option<Shape> {
    let corners = part.outlines.iter().flatten();
    let frame = corners.fold(None, |frame: Option<[f64; 4]>, [x, y]| {
        let (x, y) = (f64::from(*x), f64::from(*y));
        let [left, top, right, bottom] = frame.unwrap_or([x, y, x, y]);
        Some([left.min(x), top.min(y), right.max(x), bottom.max(y)])
    })?;
    Some(Shape {
        id: part.id,
        outlines: part.outlines,
        frame,
    })
}

impl Shape {
    fn path(&self) -> String {
        let mut path = String::new();
        for outline in &self.outlines {
            for (at, [x, y]) in outline.iter().enumerate() {
                path += &format!("{}{x} {y}", if at == 0 { 'M' } else { 'L' });
            }
            path.push('Z');
        }
        path
    }

    fn middle(&self) -> [f64; 2] {
        let [left, top, right, bottom] = self.frame;
        [(left + right) / 2.0, (top + bottom) / 2.0]
    }

    /// Whether a spot lies inside one of its outlines.
    fn holds(&self, x: f64, y: f64) -> bool {
        self.outlines.iter().any(|outline| {
            let mut inside = false;
            let mut before = outline.last();
            for corner in outline {
                if let Some(before) = before {
                    let [ax, ay] = before.map(f64::from);
                    let [bx, by] = corner.map(f64::from);
                    if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
                        inside = !inside;
                    }
                }
                before = Some(corner);
            }
            inside
        })
    }

    /// How far a spot is from the box around it.
    fn away(&self, x: f64, y: f64) -> f64 {
        let [left, top, right, bottom] = self.frame;
        let (dx, dy) = (
            (left - x).max(x - right).max(0.0),
            (top - y).max(y - bottom).max(0.0),
        );
        hypot(dx, dy)
    }
}

/// What is shown of the plate: a square around all parts, so that small ones are easy to touch too.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Window {
    left: f64,
    top: f64,
    size: f64,
}

impl Window {
    /// Of the plate, in thousandths. So one small part alone still lies on a plate.
    const LEAST: f64 = 340.0;

    fn around(shapes: &[Shape]) -> Self {
        let all = shapes.iter().map(|shape| shape.frame);
        let [left, top, right, bottom] = all
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
            .unwrap_or([0.0, 0.0, 1000.0, 1000.0]);
        let size = within((right - left).max(bottom - top) * 1.16, Self::LEAST, 1000.0);
        let begin = |from: f64, to: f64| within((from + to - size) / 2.0, 0.0, 1000.0 - size);
        Self {
            left: begin(left, right),
            top: begin(top, bottom),
            size,
        }
    }

    /// Where a place on the plate is in the window, in percent.
    fn place(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [x - self.left, y - self.top].map(|way| way / self.size * 100.0)
    }
}

/// The part under a finger, or else the nearest one that is not further away than `near`.
fn touched(shapes: &[Shape], x: f64, y: f64, near: f64) -> Option<u32> {
    if let Some(shape) = shapes.iter().find(|shape| shape.holds(x, y)) {
        return Some(shape.id);
    }
    let nearest = shapes
        .iter()
        .min_by(|a, b| a.away(x, y).total_cmp(&b.away(x, y)))?;
    (nearest.away(x, y) < near).then_some(nearest.id)
}

/// The outlines on the plate. `None` until they have arrived.
type Shapes = RwSignal<Option<Arc<Vec<Shape>>>>;

pub fn page(app: App) -> AnyView {
    let file = app.see(|view| view.job.as_ref().and_then(|job| job.file.clone()));
    let shapes: Shapes = RwSignal::new(None);
    effect(move || {
        let Some(file) = file.get() else {
            shapes.set(Some(Arc::default()));
            return;
        };
        spawn_local(async move {
            // The phone may keep the answer for ever, so the address says in which form it is.
            let address = format!("/app/files/{}/parts?form={}", file.0, wire::VERSION);
            let parts: Vec<Part> = fetch::get(&address).await.unwrap_or_default();
            shapes.set(Some(Arc::new(
                parts.into_iter().filter_map(shape).collect(),
            )));
        });
    });
    let chosen = RwSignal::new(None::<u32>);
    let number = move |part: u32| {
        app.view
            .with(|view| view.job.as_ref().and_then(|job| job.number_of(part)))
    };
    let words = memo(move || match chosen.get().and_then(number) {
        Some(number) => format!("Skip part {number}"),
        None => "Skip".to_owned(),
    });
    let locked = memo(move || match chosen.get() {
        Some(part) => app.lock(&Do::Skip { part }, None),
        None => Some(text(
            "No part is chosen",
            "Tap the one that went wrong first.",
        )),
    });
    view! {
        <div class="beyond skipping">
            <div class="left">
                <div class="unfolded">{back_bar(app, "Skip a part", ().into_any())}</div>
                <p class="p">
                    "Tap the part that went wrong. The printer leaves it out and finishes the others."
                </p>
                <p class="p for-good">"A part you skip can’t be brought back in this print."</p>
            </div>
            <div class="right">
                {plate(app, shapes, chosen)}
                <div class="skip-keys">
                    {key(app, "Cancel").class("quiet big").to(Route::Print).view()}
                    {key(app, words).danger().class("big").locked(locked).on(move || {
                        if let Some(part) = chosen.get_untracked() {
                            app.press(Do::Skip { part });
                            app.go(Route::Print);
                        }
                    }).view()}
                </div>
            </div>
        </div>
    }
    .into_any()
}

/// The plate from above with all parts on it. A touch anywhere on a part chooses it.
fn plate(app: App, shapes: Shapes, chosen: RwSignal<Option<u32>>) -> AnyView {
    let choose = move |part: u32| match app.lock(&Do::Skip { part }, None) {
        Some(why) => app.say_why(why),
        None => {
            feel::step();
            chosen.set(Some(part));
        }
    };
    let gone = app.see(|view| {
        view.job
            .as_ref()
            .map(|job| job.skipped.clone())
            .unwrap_or_default()
    });
    let all = app.see(|view| {
        view.job
            .as_ref()
            .map(|job| job.parts.clone())
            .unwrap_or_default()
    });
    let above = app.see(|view| {
        let file = view.job.as_ref().and_then(|job| job.file.as_ref());
        file.map(|file| format!("/app/files/{}/above.png", file.0))
            .unwrap_or_default()
    });
    let is_chosen = move |part: u32| memo(move || chosen.get() == Some(part));
    let is_gone = move |part: u32| memo(move || gone.with(|gone| gone.contains(&part)));
    let place = Node::new();
    let tapped = move |event: MouseEvent| {
        let Some(plate) = place.get_untracked() else {
            return;
        };
        let frame = plate.get_bounding_client_rect();
        let share = |at: i32, from: f64, size: f64| (f64::from(at) - from) / size.max(1.0);
        let part = shapes.with_untracked(|shapes| {
            let shapes = shapes.as_ref()?;
            let Window { left, top, size } = Window::around(shapes);
            let x = left + size * share(event.client_x(), frame.left(), frame.width());
            let y = top + size * share(event.client_y(), frame.top(), frame.height());
            touched(shapes, x, y, size * NEAR)
        });
        if let Some(part) = part {
            choose(part);
        }
    };
    let button = move |at: usize, part: u32, middle: Option<[f64; 2]>| {
        let pressed = yes_or_no(is_chosen(part));
        let gone = is_gone(part);
        let off = memo(move || gone.get().then_some("true"));
        let left = middle.map(|[x, _]| fixed(x, 1) + "%");
        let top = middle.map(|[_, y]| fixed(y, 1) + "%");
        view! {
            <button type="button" aria-pressed=pressed aria-disabled=off aria-label=format!("Part {}", at + 1)
                style:left=left style:top=top
                on:click=move |event| {
                    // Otherwise the plate below would choose once more.
                    event.stop_propagation();
                    choose(part);
                }
            ><span class="n">{at + 1}</span></button>
        }
        .into_any()
    };
    let drawn = move || {
        let shapes = shapes.get()?;
        let parts = all.get();
        if shapes.is_empty() {
            let numbers: Vec<AnyView> = parts
                .into_iter()
                .enumerate()
                .map(|(at, part)| button(at, part, None))
                .collect();
            return Some(view! { <div class="plate numbers-only">{numbers}</div> }.into_any());
        }
        let window = Window::around(&shapes);
        let Window { left, top, size } = window;
        let moved = format!(
            "scale({}) translate({}%, {}%)",
            fixed(1000.0 / size, 4),
            fixed(-left / 10.0, 2),
            fixed(-top / 10.0, 2)
        );
        let seen = [left, top, size, size].map(|part| fixed(part, 1)).join(" ");
        let outlines: Vec<AnyView> = shapes
            .iter()
            .map(|shape| {
                let (id, path) = (shape.id, shape.path());
                view! { <g data-chosen=is_chosen(id) data-gone=is_gone(id)><path d=path></path></g> }
                    .into_any()
            })
            .collect();
        let numbers: Vec<AnyView> = parts
            .into_iter()
            .enumerate()
            .filter_map(|(at, part)| {
                let shape = shapes.iter().find(|shape| shape.id == part)?;
                Some(button(at, part, Some(window.place(shape.middle()))))
            })
            .collect();
        Some(
            view! {
                <div class="plate" node_ref=place on:click=tapped>
                    <div class="above" style:transform=moved>{picture(above, "")}</div>
                    <svg viewBox=seen aria-hidden="true">{outlines}</svg>
                    {numbers}
                </div>
            }
            .into_any(),
        )
    };
    view! { <div class="screen plate-screen">{drawn}</div> }.into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(id: u32, left: u16, top: u16, size: u16) -> Shape {
        let part = Part {
            id,
            name: String::new(),
            outlines: vec![vec![
                [left, top],
                [left + size, top],
                [left + size, top + size],
                [left, top + size],
            ]],
        };
        shape(part).expect("an outline")
    }

    #[test]
    fn a_part_is_chosen_by_a_touch_on_it_or_next_to_it() {
        let shapes = [square(11, 100, 100, 100), square(12, 400, 100, 300)];
        let at = |x, y| touched(&shapes, x, y, 90.0);
        assert_eq!(at(150.0, 150.0), Some(11));
        assert_eq!(at(650.0, 380.0), Some(12));
        assert_eq!(at(215.0, 90.0), Some(11), "a little beside it");
        assert_eq!(at(900.0, 900.0), None, "nothing is there");
    }

    #[test]
    fn the_view_is_as_close_as_the_parts_allow() {
        // Two parts that lie 300 apart, the outer one at the edge of the plate.
        let shapes = [square(1, 900, 400, 100), square(2, 500, 400, 100)];
        let window = Window::around(&shapes);
        assert_eq!(window.size, 580.0);
        assert_eq!(window.left, 420.0, "it never goes over the edge");
        assert_eq!(window.top, 160.0);
        assert_eq!(window.place([1000.0, 450.0]), [100.0, 50.0]);

        let alone = Window::around(&[square(1, 480, 480, 40)]);
        assert_eq!(
            (alone.size, alone.place([500.0, 500.0])),
            (Window::LEAST, [50.0; 2])
        );
        assert_eq!(Window::around(&[]).size, 1000.0);
    }

    #[test]
    fn inside_a_ring_of_another_part_the_smaller_one_is_meant() {
        // An L-shaped part whose box holds the other one.
        let around = shape(Part {
            id: 1,
            name: String::new(),
            outlines: vec![vec![
                [0, 0],
                [600, 0],
                [600, 100],
                [100, 100],
                [100, 600],
                [0, 600],
            ]],
        })
        .expect("an outline");
        let shapes = [around, square(2, 300, 300, 100)];
        assert_eq!(touched(&shapes, 350.0, 350.0, 90.0), Some(2));
        assert_eq!(touched(&shapes, 50.0, 500.0, 90.0), Some(1));
    }

    #[test]
    fn an_outline_becomes_a_closed_path() {
        assert_eq!(square(1, 10, 20, 5).path(), "M10 20L15 20L15 25L10 25Z");
        let nothing = Part {
            id: 1,
            name: String::new(),
            outlines: Vec::new(),
        };
        assert_eq!(shape(nothing), None);
    }
}
