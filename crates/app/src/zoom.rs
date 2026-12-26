//! Looking closer at the full picture: two fingers make it larger, one finger moves it around, and two taps
//! do it in one step.
//!
//! While a finger is down, the picture is where the finger is. When it is let go, a spring takes over at the
//! speed of the finger, and the next touch catches it on its way.

use leptos::prelude::window;
use web_sys::{Animation, HtmlElement, PointerEvent};

use crate::borrowed::{self, fixed, within};
use crate::feel::{self, Glide, Trace};
use crate::link::running;
use crate::signals::{Kept, Node};

/// How much larger the picture gets.
const MOST: f64 = 5.0;

/// The same for two taps.
const CLOSER: f64 = 2.5;

/// Between two taps that belong together: milliseconds, and pixels.
const SOON: f64 = 300.0;
const NEAR: f64 = 36.0;

/// A finger that has moved less than this many pixels has only tapped.
const STILL: f64 = 8.0;

/// A picture that is thrown goes on for this many milliseconds of its speed.
const GOES_ON: f64 = 160.0;

/// Beyond its edge the picture follows the finger by this part of the way.
const GIVES: f64 = 0.35;

type Point = [f64; 2];

/// How large the picture is, and where its top left corner lies.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lie {
    scale: f64,
    at: Point,
}

impl Lie {
    const WHOLE: Self = Self {
        scale: 1.0,
        at: [0.0, 0.0],
    };

    fn style(self) -> String {
        let [x, y] = self.at;
        let (x, y, scale) = (fixed(x, 1), fixed(y, 1), fixed(self.scale, 4));
        format!("translate({x}px, {y}px) scale({scale})")
    }

    /// From the browser's `matrix(a, b, c, d, x, y)`.
    fn read(matrix: &str) -> Self {
        let inside = matrix.trim_start_matches("matrix(").trim_end_matches(')');
        let values: Vec<f64> = inside.split(',').filter_map(borrowed::number).collect();
        match values.as_slice() {
            &[scale, _, _, _, x, y] => Self { scale, at: [x, y] },
            _ => Self::WHOLE,
        }
    }

    /// `by` times as large, with the spot that was at `from` now at `to`.
    fn held(self, from: Point, to: Point, by: f64) -> Self {
        let along = |axis: usize| to[axis] - (from[axis] - self.at[axis]) * by;
        Self {
            scale: self.scale * by,
            at: [along(0), along(1)],
        }
    }

    /// The nearest place where the picture fills its frame, and is not larger than it may be.
    fn settled(self, frame: Point, about: Point) -> Self {
        let scale = within(self.scale, 1.0, MOST);
        let lie = self.held(about, about, scale / self.scale);
        let inside = |axis: usize| within(lie.at[axis], frame[axis] * (1.0 - scale), 0.0);
        Self {
            scale,
            at: [inside(0), inside(1)],
        }
    }

    /// One finger moves it, and has to pull harder beyond the edges.
    fn pushed(self, frame: Point, by: Point) -> Self {
        let along = |axis: usize| {
            let least = frame[axis] * (1.0 - self.scale);
            soft(hard(self.at[axis], least) + by[axis], least)
        };
        Self {
            scale: self.scale,
            at: [along(0), along(1)],
        }
    }
}

/// Where the picture is when the finger has pulled it to `at`. Its edges are at `least` and 0.
fn soft(at: f64, least: f64) -> f64 {
    let edge = within(at, least, 0.0);
    edge + (at - edge) * GIVES
}

/// The reverse: where the finger must have pulled it.
fn hard(at: f64, least: f64) -> f64 {
    let edge = within(at, least, 0.0);
    edge + (at - edge) / GIVES
}

/// Smaller than the frame or larger than it may be, the picture gives way less and less.
fn yielding(scale: f64) -> f64 {
    if scale > MOST {
        MOST * borrowed::pow(scale / MOST, 0.3)
    } else if scale < 1.0 {
        borrowed::pow(scale, 0.4)
    } else {
        scale
    }
}

fn middle(a: Point, b: Point) -> Point {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn apart(a: Point, b: Point) -> f64 {
    borrowed::hypot(a[0] - b[0], a[1] - b[1])
}

#[derive(Clone, Copy)]
struct Finger {
    id: i32,
    /// Where it was when this part of the gesture began.
    from: Point,
    at: Point,
}

/// What the fingers are doing now.
#[derive(Clone)]
struct Hold {
    fingers: Vec<Finger>,
    /// The picture when this part of the gesture began.
    lie: Lie,
    /// There was a second finger, or one of them has moved.
    moved: bool,
    traces: [Trace; 2],
}

impl Hold {
    /// Where the picture has to be now.
    fn now(&self, frame: Point) -> Lie {
        match self.fingers.as_slice() {
            [one] if self.lie.scale > 1.001 => self
                .lie
                .pushed(frame, [one.at[0] - one.from[0], one.at[1] - one.from[1]]),
            [a, b] => {
                let wider = apart(a.at, b.at) / apart(a.from, b.from).max(1.0);
                let scale = yielding(self.lie.scale * wider);
                self.lie.held(
                    middle(a.from, b.from),
                    middle(a.at, b.at),
                    scale / self.lie.scale,
                )
            }
            _ => self.lie,
        }
    }
}

/// How the picture gets from one place to another.
fn way(from: Lie, to: Lie, frame: Point, speed: Point) -> Option<Glide> {
    let step = [to.at[0] - from.at[0], to.at[1] - from.at[1]];
    let length = borrowed::hypot(step[0], step[1]);
    // Where only the size changes, the edge of the picture is what moves.
    let grown = (to.scale - from.scale).abs() * frame[0] / 2.0;
    if length < grown {
        return feel::glide(0.0, grown, 0.0);
    }
    let along = (speed[0] * step[0] + speed[1] * step[1]) / length.max(1.0);
    feel::glide(0.0, length, along)
}

#[derive(Clone, Copy)]
pub struct Zoom {
    /// What gets larger. Its parent is the frame that it fills.
    part: Node,
    lie: Kept<Lie>,
    hold: Kept<Option<Hold>>,
    /// The last tap: when and where.
    tap: Kept<Option<(f64, Point)>>,
    moves: Kept<Option<Animation>>,
}

impl Zoom {
    pub fn new(part: Node) -> Self {
        Self {
            part,
            lie: Kept::new(Lie::WHOLE),
            hold: Kept::new(None),
            tap: Kept::new(None),
            moves: Kept::new(None),
        }
    }

    fn part(self) -> Option<HtmlElement> {
        self.part.get_untracked()
    }

    /// The size of the frame.
    fn frame(part: &HtmlElement) -> Point {
        [
            f64::from(part.offset_width()).max(1.0),
            f64::from(part.offset_height()).max(1.0),
        ]
    }

    fn put(self, part: &HtmlElement, lie: Lie) {
        self.lie.set(lie);
        let done = part.style().set_property("transform", &lie.style());
        debug_assert!(done.is_ok());
    }

    /// Stops a movement where it is.
    fn catch(self, part: &HtmlElement) {
        let Some(movement) = self.moves.take() else {
            return;
        };
        let matrix = window()
            .get_computed_style(part)
            .ok()
            .flatten()
            .and_then(|style| style.get_property_value("transform").ok())
            .unwrap_or_default();
        self.put(part, Lie::read(&matrix));
        movement.cancel();
    }

    /// Where a finger is in the frame.
    fn place(part: &HtmlElement, event: &PointerEvent) -> Option<Point> {
        let frame = part.parent_element()?.get_bounding_client_rect();
        Some([
            f64::from(event.client_x()) - frame.left(),
            f64::from(event.client_y()) - frame.top(),
        ])
    }

    /// From here on the fingers that are down now lead.
    fn begin(self, fingers: Vec<Finger>, moved: bool) {
        let lie = self.lie.get();
        self.hold.set(Some(Hold {
            fingers: fingers
                .into_iter()
                .map(|finger| Finger {
                    from: finger.at,
                    ..finger
                })
                .collect(),
            lie,
            moved,
            traces: [Trace::default(), Trace::default()],
        }));
    }

    pub fn down(self, event: &PointerEvent) {
        let Some(part) = self.part() else {
            return;
        };
        let Some(at) = Self::place(&part, event) else {
            return;
        };
        self.catch(&part);
        let before = self.hold.get();
        let (mut fingers, moved) =
            before.map_or((Vec::new(), false), |hold| (hold.fingers, hold.moved));
        fingers.retain(|finger| finger.id != event.pointer_id());
        // A third finger has nothing to say.
        if fingers.len() < 2 {
            fingers.push(Finger {
                id: event.pointer_id(),
                from: at,
                at,
            });
            let two = fingers.len() == 2;
            self.begin(fingers, moved || two);
        }
    }

    pub fn moves(self, event: &PointerEvent) {
        let Some(mut hold) = self.hold.get() else {
            return;
        };
        // A mouse that was let go outside the window.
        if event.buttons() == 0 {
            self.up(event);
            return;
        }
        let Some(part) = self.part() else {
            return;
        };
        let Some(at) = Self::place(&part, event) else {
            return;
        };
        let Some(finger) = hold
            .fingers
            .iter_mut()
            .find(|finger| finger.id == event.pointer_id())
        else {
            return;
        };
        finger.at = at;
        let way = apart(finger.from, at);
        if !hold.moved && way > STILL {
            hold.moved = true;
            // Else the picture would jump by the pixels that were waited for.
            let waited =
                |axis: usize| finger.from[axis] + (at[axis] - finger.from[axis]) * STILL / way;
            finger.from = [waited(0), waited(1)];
        }
        if hold.moved {
            let lie = hold.now(Self::frame(&part));
            let now = running();
            for (axis, trace) in hold.traces.iter_mut().enumerate() {
                trace.add(now, lie.at[axis]);
            }
            self.put(&part, lie);
        }
        self.hold.set(Some(hold));
    }

    pub fn up(self, event: &PointerEvent) {
        let Some(hold) = self.hold.get() else {
            return;
        };
        let Some(part) = self.part() else {
            return;
        };
        let mut fingers = hold.fingers.clone();
        fingers.retain(|finger| finger.id != event.pointer_id());
        if fingers.len() == hold.fingers.len() {
            return;
        }
        if !fingers.is_empty() {
            self.begin(fingers, true);
            return;
        }
        self.hold.set(None);
        let frame = Self::frame(&part);
        let lie = self.lie.get();
        if hold.moved {
            let now = running();
            let speed = [hold.traces[0].speed(now), hold.traces[1].speed(now)];
            let thrown = Lie {
                scale: lie.scale,
                at: [
                    lie.at[0] + speed[0] * GOES_ON,
                    lie.at[1] + speed[1] * GOES_ON,
                ],
            };
            let about = [frame[0] / 2.0, frame[1] / 2.0];
            self.glide(&part, thrown.settled(frame, about), speed);
            return;
        }
        let Some(at) = Self::place(&part, event) else {
            return;
        };
        let now = running();
        let twice = self
            .tap
            .get()
            .is_some_and(|(then, there)| now - then < SOON && apart(there, at) < NEAR);
        self.tap.set((!twice).then_some((now, at)));
        if twice {
            let to = if lie.scale > 1.05 {
                Lie::WHOLE
            } else {
                lie.held(at, at, CLOSER / lie.scale).settled(frame, at)
            };
            self.glide(&part, to, [0.0, 0.0]);
        }
    }

    fn glide(self, part: &HtmlElement, to: Lie, speed: Point) {
        let from = self.lie.get();
        // The movement lies above this, so nothing has to be done when it is over.
        self.put(part, to);
        if let Some(glide) = way(from, to, Self::frame(part), speed) {
            let movement = feel::animate(part, "transform", [from.style(), to.style()], &glide);
            self.moves.set(Some(movement));
        }
    }

    /// The whole picture again, at once.
    pub fn end(self) {
        self.hold.set(None);
        if self.lie.get() == Lie::WHOLE {
            return;
        }
        if let Some(part) = self.part() {
            self.catch(&part);
            self.put(&part, Lie::WHOLE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Point = [800.0, 450.0];

    fn finger(id: i32, from: Point, at: Point) -> Finger {
        Finger { id, from, at }
    }

    fn hold(lie: Lie, fingers: Vec<Finger>) -> Hold {
        Hold {
            fingers,
            lie,
            moved: true,
            traces: [Trace::default(), Trace::default()],
        }
    }

    /// Where a spot of the picture is seen.
    fn seen(lie: Lie, spot: Point) -> Point {
        [
            lie.at[0] + spot[0] * lie.scale,
            lie.at[1] + spot[1] * lie.scale,
        ]
    }

    #[test]
    fn what_is_between_two_fingers_stays_between_them() {
        let two = hold(
            Lie::WHOLE,
            vec![
                finger(1, [300.0, 200.0], [200.0, 220.0]),
                finger(2, [500.0, 200.0], [620.0, 220.0]),
            ],
        );
        let lie = two.now(FRAME);
        assert!((lie.scale - 2.1).abs() < 0.001, "{lie:?}");
        let middle = seen(lie, [400.0, 200.0]);
        assert!(apart(middle, [410.0, 220.0]) < 0.01, "{middle:?}");
    }

    #[test]
    fn beyond_its_limits_the_picture_gives_way_less_and_less() {
        assert!(yielding(9.0) < 6.5 && yielding(9.0) > MOST);
        assert!(yielding(0.4) > 0.6 && yielding(0.4) < 1.0);
        let large = Lie {
            scale: 2.0,
            at: [0.0, 0.0],
        };
        let pulled = large.pushed(FRAME, [100.0, 0.0]);
        assert_eq!(pulled.at[0], 35.0);
        // Caught there, it does not jump.
        assert_eq!(pulled.pushed(FRAME, [0.0, 0.0]), pulled);
    }

    #[test]
    fn one_finger_moves_only_what_is_larger_than_its_frame() {
        let one = vec![finger(1, [100.0, 100.0], [40.0, 80.0])];
        assert_eq!(hold(Lie::WHOLE, one.clone()).now(FRAME), Lie::WHOLE);
        let large = Lie {
            scale: 2.0,
            at: [-200.0, -100.0],
        };
        assert_eq!(hold(large, one).now(FRAME).at, [-260.0, -120.0]);
    }

    #[test]
    fn let_go_it_fills_its_frame_again() {
        let away = Lie {
            scale: 2.0,
            at: [90.0, -900.0],
        };
        let settled = away.settled(FRAME, [400.0, 225.0]);
        assert_eq!(settled.at, [0.0, -450.0]);
        let small = Lie {
            scale: 0.7,
            at: [50.0, 60.0],
        };
        assert_eq!(small.settled(FRAME, [400.0, 225.0]), Lie::WHOLE);
        let huge = Lie {
            scale: 6.0,
            at: [-1000.0, -1000.0],
        };
        assert_eq!(huge.settled(FRAME, [400.0, 225.0]).scale, MOST);
    }

    #[test]
    fn the_browsers_matrix_is_read_back() {
        let lie = Lie::read("matrix(2.5, 0, 0, 2.5, -120.5, 30)");
        assert_eq!((lie.scale, lie.at), (2.5, [-120.5, 30.0]));
        assert_eq!(Lie::read("none"), Lie::WHOLE);
    }

    #[test]
    fn a_picture_that_only_shrinks_has_a_way_as_well() {
        let small = Lie {
            scale: 0.8,
            at: [0.0, 0.0],
        };
        assert!(way(small, Lie::WHOLE, FRAME, [0.0, 0.0]).is_some());
        assert_eq!(way(Lie::WHOLE, Lie::WHOLE, FRAME, [0.0, 0.0]), None);
    }
}
