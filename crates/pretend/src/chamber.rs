//! The inside of the printer as its camera sees it: walls, the bed with the print on it, and the head that
//! moves over it.

use std::f64::consts::TAU;

use crate::draw::{Body, Canvas, Eye, Lamp, Light, Paint, Point, unit};
use crate::machine::job::Shape;
use crate::shapes::{self, PLATE};

/// Everything that makes one picture different from another.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// What lies on the bed, and how much of it is there, from 0 to 1.
    pub print: Option<(Shape, f64)>,
    pub colour: [u8; 3],
    pub light: bool,
    /// The head is printing. Otherwise it waits at the back.
    pub moves: bool,
}

/// Everything that stands still, drawn once.
pub struct Scenery {
    still: Canvas,
    eye: Eye,
    light: Light,
    /// The middle of the print, and how far the head goes from there.
    path: Option<[[f64; 2]; 2]>,
}

/// The room around the bed, in millimetres: left, front, floor, and right, back, ceiling. The bed is as
/// wide as the plate, and the nozzle is always at a height of 0.
const FROM: Point = [-58.0, -60.0, -330.0];
const TO: Point = [314.0, 330.0, 110.0];

const WALLS: [u8; 3] = [0x4A, 0x4D, 0x50];
const BED: [u8; 3] = [0x5B, 0x55, 0x4B];
const FRAME: [u8; 3] = [0x33, 0x35, 0x38];
const HEAD: [u8; 3] = [0x6C, 0x70, 0x74];
const COVER: [u8; 3] = [0x9A, 0x9F, 0xA3];
const METAL: [u8; 3] = [0xB8, 0x96, 0x52];
const RAILS: [u8; 3] = [0x8C, 0x90, 0x94];

/// How much of the light is left in a shadow.
const SHADED: f64 = 0.66;

/// Where the head waits.
const PARKED: [f64; 2] = [232.0, 262.0];

fn light(is_on: bool) -> Light {
    Light {
        from: unit([-0.35, -0.55, 0.85]),
        shade: 0.60,
        power: if is_on { 1.35 } else { 0.10 },
        lamp: Some(Lamp {
            at: [20.0, -20.0, 95.0],
            reach: 330.0,
        }),
    }
}

/// A flat rectangle in many small ones, so that it is not equally bright everywhere.
fn tiled(corner: Point, right: Point, up: Point) -> Body {
    const TILES: usize = 14;
    let at = |a: usize, b: usize| {
        let (a, b) = (a as f64 / TILES as f64, b as f64 / TILES as f64);
        [0, 1, 2].map(|n| corner[n] + right[n] * a + up[n] * b)
    };
    let mut body = Body::default();
    for a in 0..TILES {
        for b in 0..TILES {
            body.quad([at(a, b), at(a + 1, b), at(a + 1, b + 1), at(a, b + 1)]);
        }
    }
    body
}

fn walls() -> Body {
    let [wide, deep, high] = [0, 1, 2].map(|n| TO[n] - FROM[n]);
    let mut walls = tiled(
        [FROM[0], TO[1], FROM[2]],
        [wide, 0.0, 0.0],
        [0.0, 0.0, high],
    );
    for side in [
        // The left one, the right one, and the floor.
        tiled(FROM, [0.0, deep, 0.0], [0.0, 0.0, high]),
        tiled([TO[0], TO[1], FROM[2]], [0.0, -deep, 0.0], [0.0, 0.0, high]),
        tiled(FROM, [wide, 0.0, 0.0], [0.0, deep, 0.0]),
    ] {
        walls.0.extend(side.0);
    }
    walls
}

/// The nozzle, its body and its cover, with the tip of the nozzle at 0.
fn head() -> [(Body, Paint); 3] {
    let mut nozzle = Body::default();
    nozzle.rings(3, 12, |row, step| {
        let turn = TAU * step as f64 / 12.0;
        let (radius, height) = [(0.6, 0.0), (4.5, 6.0), (4.5, 12.0)][row];
        [radius * turn.cos(), radius * turn.sin(), height]
    });
    let mut body = Body::default();
    body.block([-27.0, -20.0, 12.0], [27.0, 26.0, 74.0]);
    let mut cover = Body::default();
    cover.block([-22.0, -24.0, 24.0], [22.0, -20.0, 70.0]);
    [
        (nozzle, Paint::plastic(METAL)),
        (body, Paint::plastic(HEAD)),
        (cover, Paint::plastic(COVER)),
    ]
}

impl Scenery {
    pub fn new(view: &View, width: usize, height: usize) -> Self {
        let size = width as f64;
        let eye = Eye::near(
            [18.0, -235.0, 118.0],
            [134.0, 150.0, -48.0],
            0.92 * size,
            [size / 2.0, height as f64 / 2.0],
        );
        let light = light(view.light);
        let mut large = Canvas::new(2 * width, 2 * height);
        let twice = eye.enlarged(2.0);
        large.draw(&walls(), Paint::dull(WALLS), light, &twice);
        let (bodies, whole) = match &view.print {
            Some((Shape::Sample(name), _)) => (shapes::sample(name), None),
            Some((Shape::Outlines(outlines, height), _)) => {
                (shapes::outlines(outlines, *height), Some(*height))
            }
            None => (Vec::new(), None),
        };
        let highest = whole.unwrap_or_else(|| {
            let heights = bodies.iter().flat_map(|body| body.0.iter().flatten());
            heights.map(|point| point[2]).fold(0.0, f64::max)
        });
        let grown = highest * view.print.as_ref().map_or(0.0, |(_, grown)| *grown);
        // The bed goes down while the print grows. After a print, and before one, it has gone all the way.
        let down = if view.moves {
            grown
        } else {
            grown.max(70.0) + 40.0
        };
        let mut bed = tiled([0.0, 0.0, -down], [PLATE, 0.0, 0.0], [0.0, PLATE, 0.0]);
        bed.quad([
            [0.0, 0.0, -down - 5.0],
            [PLATE, 0.0, -down - 5.0],
            [PLATE, 0.0, -down],
            [0.0, 0.0, -down],
        ]);
        large.draw(&bed, Paint::dull(BED), light, &twice);
        let mut frame = Body::default();
        frame.block([-14.0, 8.0, -down - 26.0], [270.0, 300.0, -down - 5.5]);
        large.draw(&frame, Paint::dull(FRAME), light, &twice);
        // Two rails on which the head goes to the back and to the front.
        let mut rails = Body::default();
        rails.block([-50.0, -40.0, 40.0], [-40.0, 320.0, 50.0]);
        rails.block([298.0, -40.0, 40.0], [308.0, 320.0, 50.0]);
        large.draw(&rails, Paint::plastic(RAILS), light, &twice);
        let paint = Paint {
            inside: 0.82,
            ..Paint::plastic(view.colour)
        };
        let shaded = Light {
            power: SHADED * light.power,
            ..light
        };
        let mut path: Option<[[f64; 2]; 2]> = None;
        for body in &bodies {
            let body = body.below(grown);
            // Nothing of the shadow hangs over the edge of the bed. It lies a little above it to be seen.
            let mut shadow = body.shadow(light);
            for part in shadow
                .0
                .iter_mut()
                .flatten()
                .flat_map(|point| &mut point[..2])
            {
                *part = part.clamp(0.0, PLATE);
            }
            let shadow = shadow.moved([0.0, 0.0, 0.3 - down]);
            large.draw(&shadow, Paint::dull(BED), shaded, &twice);
            let body = body.moved([0.0, 0.0, -down]);
            // The nozzle only goes where the last layer is.
            let top = body.0.iter().flatten().filter(|point| point[2] > -1.0);
            for point in top {
                let [from, to] = path.get_or_insert([[f64::MAX; 2], [f64::MIN; 2]]);
                for axis in 0..2 {
                    from[axis] = from[axis].min(point[axis]);
                    to[axis] = to[axis].max(point[axis]);
                }
            }
            large.draw(&body, paint, light, &twice);
        }
        Self {
            still: large.halved(),
            eye,
            light,
            path: path.filter(|_| view.moves),
        }
    }

    /// The picture at one moment, with `part` from 0 to 1 in a film that begins again at its end.
    pub fn frame(&self, part: f64) -> Canvas {
        let at = match self.path {
            Some([from, to]) => {
                // Around the print, and a few times across it.
                let turn = part * TAU;
                let swing = [
                    0.62 * (2.0 * turn).cos() + 0.38 * (7.0 * turn).cos(),
                    0.62 * (2.0 * turn).sin() + 0.38 * (5.0 * turn).sin(),
                ];
                [0, 1].map(|axis| {
                    let half = (to[axis] - from[axis]) / 2.0;
                    from[axis] + half + half * swing[axis]
                })
            }
            None => PARKED,
        };
        let mut picture = self.still.clone();
        let mut beam = Body::default();
        beam.block([-45.0, at[1] + 26.0, 34.0], [303.0, at[1] + 36.0, 54.0]);
        picture.draw(&beam, Paint::plastic(RAILS), self.light, &self.eye);
        for (body, paint) in head() {
            let body = body.moved([at[0], at[1], 0.0]);
            picture.draw(&body, paint, self.light, &self.eye);
        }
        picture
    }
}
