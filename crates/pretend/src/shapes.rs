//! The bodies of the samples, standing on a plate of 256 by 256 mm.

use std::f64::consts::{PI, TAU};

use crate::draw::{Body, Point};

/// The side of the plate, in millimetres.
pub const PLATE: f64 = 256.0;

const MIDDLE: f64 = PLATE / 2.0;

fn circle(middle: [f64; 2], radius: f64, corners: usize, is_hole: bool) -> Vec<[f64; 2]> {
    (0..corners)
        .map(|n| {
            let turn = TAU * n as f64 / corners as f64 * if is_hole { -1.0 } else { 1.0 };
            [
                middle[0] + radius * turn.cos(),
                middle[1] + radius * turn.sin(),
            ]
        })
        .collect()
}

fn rectangle([x0, y0]: [f64; 2], [x1, y1]: [f64; 2]) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

/// A plate that stands up: what was to the back points up, and its thickness points to the front.
fn upright(y: f64, z: f64) -> impl Fn(Point) -> Point {
    move |[a, b, c]| [a, y - c, z + b]
}

/// A line around an upright axis, from the middle of the bottom up the outside, over the rim and down the
/// inside. `radius` can make it anything but round.
fn turned(
    body: &mut Body,
    line: &[[f64; 2]],
    around: usize,
    radius: impl Fn(f64, [f64; 2]) -> f64,
) {
    body.rings(line.len(), around, |row, step| {
        let turn = TAU * step as f64 / around as f64;
        let radius = radius(turn, line[row]);
        [radius * turn.cos(), radius * turn.sin(), line[row][1]]
    });
}

/// A globe of worn bricks on four legs, broken open at the top, on a pedestal. 100 mm high.
fn globe_trophy() -> Vec<Body> {
    const RADIUS: f64 = 31.0;
    const CENTRE: f64 = 72.6;
    const ROWS: usize = 88;
    const AROUND: usize = 200;
    let mut body = Body::default();
    body.block([-33.0, -33.0, 0.0], [33.0, 33.0, 6.0]);
    body.block([-26.0, -26.0, 6.0], [26.0, 26.0, 32.0]);
    // A frame on the front and one on the left side.
    let frame = [
        rectangle([-19.0, 0.0], [19.0, 17.0]),
        vec![[-17.0, 2.0], [-17.0, 15.0], [17.0, 15.0], [17.0, 2.0]],
    ];
    body.extruded(&frame, [0.0, 1.0], upright(-26.0, 10.5));
    body.extruded(&frame, [0.0, 1.0], |[a, b, c]| [-26.0 - c, -a, 10.5 + b]);
    for (x, y) in [(-13.0, -13.0), (13.0, -13.0), (13.0, 13.0), (-13.0, 13.0)] {
        let mut leg = Body::default();
        turned(
            &mut leg,
            &[[0.0, 32.0], [5.2, 32.0], [4.0, 48.5], [0.0, 48.5]],
            28,
            |_, point| point[0],
        );
        body.0.extend(leg.moved([x, y, 0.0]).0);
    }
    // How far down from the top the hole reaches, with a broken edge.
    let rim = |turn: f64| {
        let teeth = |count: f64, shift: f64| ((turn * count + shift) / TAU).fract().abs() - 0.5;
        0.70 + 0.16 * teeth(5.0, 0.4) - 0.22 * teeth(3.0, 2.0) + 0.09 * (turn * 11.0).sin()
    };
    // The joints between the bricks, 1 in the middle of one.
    let joint = |turn: f64, down: f64| {
        let wave = 0.045 * (turn * 9.0).sin();
        let row = (down + wave) / 0.36;
        let along = turn / TAU * 9.0 + 0.5 * (row.floor() % 2.0) + 0.10 * (down * 9.0).sin();
        let near = |place: f64, width: f64| {
            let away = (place - place.round()).abs() / width;
            (1.0 - away * away).max(0.0)
        };
        near(row, 0.16).max(near(along, 0.10 / down.sin().max(0.2)))
    };
    body.rings(2 * ROWS, AROUND, |row, step| {
        let turn = TAU * step as f64 / AROUND as f64;
        let edge = rim(turn);
        let outside = row < ROWS;
        let part = if outside {
            row as f64 / (ROWS - 1) as f64
        } else {
            (2 * ROWS - 1 - row) as f64 / (ROWS - 1) as f64
        };
        let down = PI - (PI - edge) * part;
        let radius = if outside {
            RADIUS - 1.5 * joint(turn, down)
        } else {
            RADIUS - 3.5
        };
        let flat = radius * down.sin();
        [
            flat * turn.cos(),
            flat * turn.sin(),
            CENTRE + radius * down.cos(),
        ]
    });
    vec![body.moved([MIDDLE, MIDDLE, 0.0])]
}

/// Two plates at a right angle with holes for screws, two ribs, and half of a hinge on top. 56 mm high.
fn hinge_bracket() -> Vec<Body> {
    let mut body = Body::default();
    let base = [
        rectangle([0.0, 0.0], [72.0, 46.0]),
        circle([18.0, 15.0], 3.4, 28, true),
        circle([54.0, 15.0], 3.4, 28, true),
    ];
    body.extruded(&base, [0.0, 5.0], |point| point);
    let back = [
        rectangle([0.0, 0.0], [72.0, 43.0]),
        circle([18.0, 25.0], 3.4, 28, true),
        circle([54.0, 25.0], 3.4, 28, true),
    ];
    body.extruded(&back, [0.0, 5.0], upright(46.0, 5.0));
    // Around each hole the plate is sunken for the head of the screw.
    for x in [18.0, 54.0] {
        let ring = [
            circle([0.0, 0.0], 6.0, 32, false),
            circle([0.0, 0.0], 3.4, 32, true),
        ];
        body.extruded(&ring, [0.0, 0.5], |[a, b, c]| [x + a, 15.0 + b, 5.0 + c]);
        body.extruded(&ring, [0.0, 0.5], |[a, b, c]| [x + a, 41.0 - c, 30.0 + b]);
    }
    for x in [0.0, 67.0] {
        let rib = vec![[0.0, 0.0], [30.0, 0.0], [0.0, 32.0]];
        // Its thickness points to the right, and its slope to the front.
        body.extruded(&[rib], [0.0, 5.0], move |[a, b, c]| {
            [x + 5.0 - c, 41.0 - a, 5.0 + b]
        });
    }
    for x in [0.0, 28.5, 57.0] {
        let knuckle = [
            circle([0.0, 0.0], 6.0, 36, false),
            circle([0.0, 0.0], 2.4, 24, true),
        ];
        body.extruded(&knuckle, [0.0, 15.0], move |[a, b, c]| {
            [x + c, 43.0 + a, 50.0 + b]
        });
    }
    vec![body.moved([MIDDLE - 36.0, MIDDLE - 23.0, 0.0])]
}

/// Six clips that hold a cable, each on a small foot. 18 mm high.
fn cable_clips() -> Vec<Body> {
    let mut clip = Body::default();
    clip.block([-14.0, -8.0, 0.0], [14.0, 8.0, 2.4]);
    // A ring with a gap at the top right. The end of the outside is where the inside begins.
    let (from, to) = (85.0_f64.to_radians(), 395.0_f64.to_radians());
    let arc = |radius: f64, back: bool| {
        (0..=60).map(move |n| {
            let part = f64::from(if back { 60 - n } else { n }) / 60.0;
            let turn = from + (to - from) * part;
            [radius * turn.cos(), radius * turn.sin()]
        })
    };
    let ring: Vec<[f64; 2]> = arc(8.2, false).chain(arc(5.6, true)).collect();
    clip.extruded(&[ring], [-7.0, 7.0], upright(0.0, 9.8));
    [
        [-44.0, 20.0],
        [0.0, 20.0],
        [44.0, 20.0],
        [-44.0, -20.0],
        [0.0, -20.0],
        [44.0, -20.0],
    ]
    .map(|[x, y]| clip.clone().moved([MIDDLE + x, MIDDLE + y, 0.0]))
    .into()
}

/// A round knob with grooves for the fingers and a button in its sunken top. 14.4 mm high.
fn knurled_knob() -> Vec<Body> {
    let mut body = Body::default();
    let line = [
        [0.0, 0.0],
        [17.0, 0.0],
        [18.5, 1.5],
        [18.5, 12.0],
        [17.0, 13.6],
        [14.6, 13.6],
        [13.6, 10.4],
        [8.6, 10.4],
        [8.2, 13.6],
        [7.2, 14.4],
        [0.0, 14.4],
    ];
    turned(&mut body, &line, 216, |turn, [radius, height]| {
        let is_grip = radius > 18.0 && (1.0..=12.5).contains(&height);
        radius
            + if is_grip {
                0.9 * (turn * 27.0).cos()
            } else {
                0.0
            }
    });
    vec![body.moved([MIDDLE, MIDDLE, 0.0])]
}

/// A vase with a wall of a single line, twisted on its way up. 120 mm high.
fn spiral_vase() -> Vec<Body> {
    const HEIGHT: f64 = 120.0;
    let wide = |height: f64| {
        let part = height / HEIGHT;
        24.0 + 13.0 * (PI * (part * 1.02).min(1.0)).sin() + 5.0 * (part - 0.86).max(0.0) / 0.14
    };
    let steps = 60;
    let up = (0..=steps).map(|n| HEIGHT * f64::from(n) / f64::from(steps));
    let mut line = vec![[0.0, 0.0]];
    line.extend(up.clone().map(|height| [wide(height), height]));
    line.extend(
        up.rev()
            .take_while(|&height| height >= 2.0)
            .map(|height| [wide(height) - 1.6, height]),
    );
    line.push([0.0, 2.0]);
    let mut body = Body::default();
    turned(&mut body, &line, 180, |turn, [radius, height]| {
        let flutes = (12.0 * (turn + 1.1 * height / HEIGHT)).cos();
        radius * (1.0 + 0.055 * flutes)
    });
    vec![body.moved([MIDDLE, MIDDLE, 0.0])]
}

/// The parts of a sample in the order of their numbers.
pub fn sample(name: &str) -> Vec<Body> {
    match name {
        "globe-trophy" => globe_trophy(),
        "hinge-bracket" => hinge_bracket(),
        "cable-clip" => cable_clips(),
        "knurled-knob" => knurled_knob(),
        "spiral-vase" => spiral_vase(),
        _ => Vec::new(),
    }
}

/// Bodies with the outlines of the parts in a file, straight up to the height of the print. The outlines
/// are in thousandths of the plate's width, from the back left.
pub fn outlines(outlines: &[Vec<[u16; 2]>], height: f64) -> Vec<Body> {
    outlines
        .iter()
        .map(|line| {
            let mut line: Vec<[f64; 2]> = line
                .iter()
                .map(|corner| corner.map(|part| f64::from(part) / 1000.0 * PLATE))
                .map(|[x, y]| [x, PLATE - y])
                .collect();
            let twice_the_area: f64 = line
                .iter()
                .zip(line.iter().cycle().skip(1))
                .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
                .sum();
            if twice_the_area < 0.0 {
                line.reverse();
            }
            let mut body = Body::default();
            body.extruded(&[line], [0.0, height], |point| point);
            body
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sample_is_closed_and_the_right_way_round() {
        for (name, parts, height) in [
            ("globe-trophy", 1, 100.0),
            ("hinge-bracket", 1, 56.0),
            ("cable-clip", 6, 18.0),
            ("knurled-knob", 1, 14.4),
            ("spiral-vase", 1, 120.0),
        ] {
            let bodies = sample(name);
            assert_eq!(bodies.len(), parts, "{name}");
            for body in &bodies {
                assert!(body.volume() > 1000.0, "{name}: {}", body.volume());
                let heights = body.0.iter().flatten().map(|point| point[2]);
                let highest = heights.clone().fold(f64::MIN, f64::max);
                assert!((highest - height).abs() < 0.5, "{name}: {highest}");
                assert!(heights.fold(f64::MAX, f64::min).abs() < 1e-9, "{name}");
            }
        }
    }

    #[test]
    fn outlines_from_a_file_become_bodies_that_stand_on_the_plate() {
        let square = vec![[250, 250], [750, 250], [750, 500], [250, 500]];
        let bodies = outlines(&[square], 10.0);
        assert!((bodies[0].volume() - 128.0 * 64.0 * 10.0).abs() < 1.0);
    }
}
