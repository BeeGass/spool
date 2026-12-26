//! A small renderer: bodies made of triangles, seen from somewhere, in one light. Enough for the pictures of
//! the samples and for the inside of a printer.

/// Millimetres: to the right, to the back, up.
pub type Point = [f64; 3];

pub fn plus(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn minus(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn times(a: Point, by: f64) -> Point {
    [a[0] * by, a[1] * by, a[2] * by]
}

pub fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn unit(a: Point) -> Point {
    let length = dot(a, a).sqrt();
    if length > 0.0 {
        times(a, 1.0 / length)
    } else {
        a
    }
}

/// Triangles whose corners run against the clock when they are seen from outside of the body.
#[derive(Clone, Debug, Default)]
pub struct Body(pub Vec<[Point; 3]>);

impl Body {
    /// Four corners in one plane, against the clock.
    pub fn quad(&mut self, [a, b, c, d]: [Point; 4]) {
        self.0.push([a, b, c]);
        self.0.push([a, c, d]);
    }

    /// A curved surface: rows of points around something, each row closed to a ring. Seen from outside, the
    /// points of a row run against the clock and the rows go up.
    pub fn rings(&mut self, rows: usize, around: usize, point: impl Fn(usize, usize) -> Point) {
        let row = |n: usize| -> Vec<Point> { (0..around).map(|step| point(n, step)).collect() };
        let mut below = row(0);
        for n in 1..rows {
            let above = row(n);
            for step in 0..around {
                let next = (step + 1) % around;
                self.quad([below[step], below[next], above[next], above[step]]);
            }
            below = above;
        }
    }

    /// A flat shape with holes that is given a thickness. Outer lines run against the clock, holes with it.
    /// `place` turns and moves it to where it belongs.
    pub fn extruded(
        &mut self,
        outlines: &[Vec<[f64; 2]>],
        [from, to]: [f64; 2],
        place: impl Fn(Point) -> Point,
    ) {
        let at = |[x, y]: [f64; 2], z: f64| place([x, y, z]);
        let edges: Vec<[[f64; 2]; 2]> = outlines
            .iter()
            .flat_map(|line| {
                line.iter()
                    .zip(line.iter().cycle().skip(1))
                    .map(|(&a, &b)| [a, b])
            })
            .collect();
        for &[a, b] in &edges {
            self.quad([at(a, from), at(b, from), at(b, to), at(a, to)]);
        }
        // Between two neighbouring corners, seen from the side, the shape is made of stripes with straight
        // edges. Two stripes that lie above each other never cross.
        let mut cuts: Vec<f64> = edges.iter().map(|[a, _]| a[0]).collect();
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        for pair in cuts.windows(2) {
            let [left, right] = [pair[0], pair[1]];
            let middle = left.midpoint(right);
            let height = |[a, b]: [[f64; 2]; 2], x: f64| {
                a[1] + (b[1] - a[1]) * ((x - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0)
            };
            let mut crossing: Vec<[[f64; 2]; 2]> = edges
                .iter()
                .copied()
                .filter(|[a, b]| (a[0] < middle) != (b[0] < middle))
                .collect();
            crossing.sort_by(|&a, &b| height(a, middle).total_cmp(&height(b, middle)));
            for stripe in crossing.as_chunks::<2>().0 {
                let corners = [
                    [left, height(stripe[0], left)],
                    [right, height(stripe[0], right)],
                    [right, height(stripe[1], right)],
                    [left, height(stripe[1], left)],
                ];
                self.quad(corners.map(|corner| at(corner, to)));
                let [a, b, c, d] = corners.map(|corner| at(corner, from));
                self.quad([a, d, c, b]);
            }
        }
    }

    /// A box between two opposite corners.
    pub fn block(&mut self, from: Point, to: Point) {
        let outline = vec![
            [from[0], from[1]],
            [to[0], from[1]],
            [to[0], to[1]],
            [from[0], to[1]],
        ];
        self.extruded(&[outline], [from[2], to[2]], |point| point);
    }

    pub fn moved(mut self, by: Point) -> Self {
        for corner in self.0.iter_mut().flatten() {
            *corner = plus(*corner, by);
        }
        self
    }

    /// Everything below this height.
    pub fn below(&self, height: f64) -> Self {
        let mut rest = Self::default();
        for &triangle in &self.0 {
            let corners = cut(triangle, |point| height - point[2]);
            for n in 2..corners.len() {
                rest.0.push([corners[0], corners[n - 1], corners[n]]);
            }
        }
        rest
    }

    /// Its shadow on the ground, as something flat that faces up.
    pub fn shadow(&self, light: Light) -> Self {
        let [x, y, z] = light.from;
        let flat = |[a, b, up]: Point| [a - up * x / z, b - up * y / z, 0.0];
        let faces_up = |[a, b, c]: [Point; 3]| cross(minus(b, a), minus(c, a))[2] >= 0.0;
        let triangles = self.0.iter().map(|triangle| {
            let [a, b, c] = triangle.map(flat);
            if faces_up([a, b, c]) {
                [a, b, c]
            } else {
                [a, c, b]
            }
        });
        Self(triangles.collect())
    }

    /// Its content in cubic millimetres. It is negative when the triangles are the wrong way round.
    #[cfg(test)]
    pub fn volume(&self) -> f64 {
        self.0
            .iter()
            .map(|&[a, b, c]| dot(a, cross(b, c)) / 6.0)
            .sum()
    }
}

/// The part of a triangle where `keep` is not negative.
fn cut(triangle: [Point; 3], keep: impl Fn(Point) -> f64) -> Vec<Point> {
    let mut rest = Vec::with_capacity(4);
    for n in 0..3 {
        let (a, b) = (triangle[n], triangle[(n + 1) % 3]);
        let (from, to) = (keep(a), keep(b));
        if from >= 0.0 {
            rest.push(a);
        }
        if (from >= 0.0) != (to >= 0.0) {
            rest.push(plus(a, times(minus(b, a), from / (from - to))));
        }
    }
    rest
}

/// The middle of the longest side. Two triangles that make a rectangle have it in common, so they are equally
/// bright.
fn middle([a, b, c]: [Point; 3]) -> Point {
    let length = |[from, to]: [Point; 2]| dot(minus(to, from), minus(to, from));
    let mut longest = [a, b];
    for side in [[b, c], [c, a]] {
        if length(side) > length(longest) {
            longest = side;
        }
    }
    times(plus(longest[0], longest[1]), 0.5)
}

/// How a body looks.
#[derive(Clone, Copy, Debug)]
pub struct Paint {
    /// Red, green and blue from 0 to 1.
    pub colour: [f64; 3],
    /// How bright the inside is where a body is cut open or seen from behind.
    pub inside: f64,
    /// How much of the light it throws back like a mirror.
    pub gloss: f64,
}

impl Paint {
    pub fn plastic(colour: [u8; 3]) -> Self {
        Self {
            colour: colour.map(|part| f64::from(part) / 255.0),
            inside: 0.55,
            gloss: 0.14,
        }
    }

    pub fn dull(colour: [u8; 3]) -> Self {
        Self {
            gloss: 0.03,
            ..Self::plastic(colour)
        }
    }
}

/// Where the light comes from, and how strong it is.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub from: Point,
    /// Of the light that comes from everywhere.
    pub shade: f64,
    pub power: f64,
    /// Without one the light is equally strong everywhere, like the light of the sun.
    pub lamp: Option<Lamp>,
}

/// A lamp that is so near that its light gets weaker with the distance.
#[derive(Clone, Copy, Debug)]
pub struct Lamp {
    pub at: Point,
    /// The distance at which half of the light is left, in millimetres.
    pub reach: f64,
}

impl Light {
    fn power_at(self, point: Point) -> f64 {
        match self.lamp {
            Some(Lamp { at, reach }) => {
                let way = minus(point, at);
                self.power / (1.0 + dot(way, way) / (reach * reach))
            }
            None => self.power,
        }
    }
}

/// Red, green, blue, and how much it covers.
pub type Pixel = [u8; 4];

fn shine(paint: Paint, light: Light, normal: Point, at: Point, to_eye: Point) -> Pixel {
    let power = light.power_at(at);
    let is_front = dot(normal, to_eye) >= 0.0;
    let normal = if is_front {
        normal
    } else {
        times(normal, -1.0)
    };
    let direct = dot(normal, light.from).max(0.0);
    let half = unit(plus(light.from, to_eye));
    let mirror = dot(normal, half).max(0.0).powi(10);
    let from_above = normal[2] * 0.5 + 0.5;
    let [red, green, blue] = paint.colour.map(|part| {
        let lit = if is_front {
            let body = part * (light.shade * (0.55 + 0.45 * from_above) + 0.62 * direct);
            body + paint.gloss * (0.35 * from_above + mirror)
        } else {
            part * paint.inside * (0.75 + 0.25 * direct)
        };
        (lit * power * 255.0).round().clamp(0.0, 255.0) as u8
    });
    [red, green, blue, 255]
}

/// Where somebody looks from, and how large they see it.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    from: Point,
    right: Point,
    up: Point,
    ahead: Point,
    /// Pixels for one millimetre, or with perspective for one millimetre at a distance of one millimetre.
    zoom: f64,
    /// The pixel in the direction of view.
    middle: [f64; 2],
    perspective: bool,
}

/// Nothing nearer than this is drawn with perspective, in millimetres.
const NEAREST: f64 = 5.0;

impl Eye {
    /// From very far away in a direction, so that parallel lines stay parallel.
    pub fn far(ahead: Point, zoom: f64, middle: [f64; 2]) -> Self {
        let ahead = unit(ahead);
        // Straight down, the back of the plate is at the top of the picture.
        let right = if ahead[0].abs() + ahead[1].abs() < 1e-9 {
            [1.0, 0.0, 0.0]
        } else {
            unit(cross(ahead, [0.0, 0.0, 1.0]))
        };
        Self {
            from: [0.0; 3],
            right,
            up: cross(right, ahead),
            ahead,
            zoom,
            middle,
            perspective: false,
        }
    }

    pub fn near(from: Point, at: Point, zoom: f64, middle: [f64; 2]) -> Self {
        Self {
            from,
            perspective: true,
            ..Self::far(minus(at, from), zoom, middle)
        }
    }

    /// The same picture with more or fewer pixels.
    pub fn enlarged(self, by: f64) -> Self {
        Self {
            zoom: self.zoom * by,
            middle: self.middle.map(|part| part * by),
            ..self
        }
    }

    fn depth(&self, point: Point) -> f64 {
        dot(minus(point, self.from), self.ahead)
    }

    /// Where a point is in the picture, and how near it is. The nearer, the larger.
    pub fn see(&self, point: Point) -> Point {
        let point = minus(point, self.from);
        let depth = dot(point, self.ahead);
        let (zoom, near) = if self.perspective {
            (self.zoom / depth, 1.0 / depth)
        } else {
            (self.zoom, -depth)
        };
        [
            self.middle[0] + zoom * dot(point, self.right),
            self.middle[1] - zoom * dot(point, self.up),
            near,
        ]
    }

    fn towards(&self, point: Point) -> Point {
        if self.perspective {
            unit(minus(self.from, point))
        } else {
            times(self.ahead, -1.0)
        }
    }
}

#[derive(Clone, Debug)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Pixel>,
    near: Vec<f32>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0; 4]; width * height],
            near: vec![f32::NEG_INFINITY; width * height],
        }
    }

    pub fn draw(&mut self, body: &Body, paint: Paint, light: Light, eye: &Eye) {
        self.each(body, eye, |normal, middle| {
            shine(paint, light, normal, middle, eye.towards(middle))
        });
    }

    /// Every pixel of the body gets the same colour.
    pub fn mark(&mut self, body: &Body, colour: Pixel, eye: &Eye) {
        self.each(body, eye, |_, _| colour);
    }

    fn each(&mut self, body: &Body, eye: &Eye, colour: impl Fn(Point, Point) -> Pixel) {
        for &triangle in &body.0 {
            let [a, b, c] = triangle;
            let normal = unit(cross(minus(b, a), minus(c, a)));
            let colour = colour(normal, middle(triangle));
            if eye.perspective && triangle.iter().any(|&point| eye.depth(point) < NEAREST) {
                let corners = cut(triangle, |point| eye.depth(point) - NEAREST);
                for n in 2..corners.len() {
                    self.fill(
                        [corners[0], corners[n - 1], corners[n]].map(|point| eye.see(point)),
                        colour,
                    );
                }
            } else {
                self.fill(triangle.map(|point| eye.see(point)), colour);
            }
        }
    }

    /// One triangle, line by line.
    fn fill(&mut self, corners: [Point; 3], colour: Pixel) {
        let [a, b, c] = corners;
        let (ab, ac) = (minus(b, a), minus(c, a));
        let area = ab[0] * ac[1] - ac[0] * ab[1];
        if area.abs() < 1e-9 {
            return;
        }
        let across = (ab[2] * ac[1] - ac[2] * ab[1]) / area;
        let down = (ac[2] * ab[0] - ab[2] * ac[0]) / area;
        let ys = corners.map(|corner| corner[1]);
        let first = (ys.iter().copied().fold(f64::INFINITY, f64::min) - 0.5).ceil();
        let last = (ys.iter().copied().fold(f64::NEG_INFINITY, f64::max) - 0.5).ceil();
        let rows = first.clamp(0.0, self.height as f64) as usize
            ..last.clamp(0.0, self.height as f64) as usize;
        for row in rows {
            let y = row as f64 + 0.5;
            let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
            for n in 0..3 {
                let (from, to) = (corners[n], corners[(n + 1) % 3]);
                if (from[1] <= y) != (to[1] <= y) {
                    let x = from[0] + (to[0] - from[0]) * (y - from[1]) / (to[1] - from[1]);
                    left = left.min(x);
                    right = right.max(x);
                }
            }
            let start = (left - 0.5).ceil().clamp(0.0, self.width as f64) as usize;
            let end = (right - 0.5).ceil().clamp(0.0, self.width as f64) as usize;
            if start >= end {
                continue;
            }
            let mut near = (a[2] + across * (start as f64 + 0.5 - a[0]) + down * (y - a[1])) as f32;
            let across = across as f32;
            let line = row * self.width;
            let pixels = &mut self.pixels[line + start..line + end];
            for (pixel, nearest) in pixels
                .iter_mut()
                .zip(&mut self.near[line + start..line + end])
            {
                if near > *nearest {
                    *nearest = near;
                    *pixel = colour;
                }
                near += across;
            }
        }
    }

    /// Half as wide and half as high, with soft edges. What is nearest stays the nearest, so that more can be
    /// drawn into it.
    pub fn halved(&self) -> Self {
        let mut small = Self::new(self.width / 2, self.height / 2);
        for (row, line) in small.pixels.chunks_exact_mut(self.width / 2).enumerate() {
            let above = 2 * row * self.width;
            let below = above + self.width;
            let nearest = &mut small.near[row * (self.width / 2)..];
            for (column, (pixel, nearest)) in line.iter_mut().zip(nearest).enumerate() {
                let from = [above, above + 1, below, below + 1].map(|at| at + 2 * column);
                *nearest = from
                    .iter()
                    .map(|&at| self.near[at])
                    .fold(f32::NEG_INFINITY, f32::max);
                let four = from.map(|at| self.pixels[at]);
                let cover: u32 = four.iter().map(|part| u32::from(part[3])).sum();
                if cover == 0 {
                    continue;
                }
                let mix = |n: usize| {
                    let sum: u32 = four
                        .iter()
                        .map(|part| u32::from(part[n]) * u32::from(part[3]))
                        .sum();
                    ((sum + cover / 2) / cover) as u8
                };
                *pixel = [mix(0), mix(1), mix(2), (cover / 4) as u8];
            }
        }
        small
    }
}

/// How dark each spot is, from 0 to 1, for soft shadows.
pub struct Shadow {
    size: usize,
    dark: Vec<f32>,
}

impl Shadow {
    /// The shadow of bodies on the ground, in a square picture of so many pixels.
    pub fn cast(bodies: &[&Body], light: Light, eye: &Eye, size: usize) -> Self {
        let mut canvas = Canvas::new(size, size);
        for body in bodies {
            canvas.mark(&body.shadow(light), [0, 0, 0, 255], eye);
        }
        let dark = canvas
            .pixels
            .iter()
            .map(|pixel| f32::from(u8::from(pixel[3] > 0)))
            .collect();
        Self { size, dark }
    }

    /// Smears it out, first along the lines and then across them, three times.
    pub fn softened(mut self, reach: usize) -> Self {
        for _ in 0..3 {
            for _ in 0..2 {
                let mut turned = vec![0.0; self.dark.len()];
                for (n, line) in self.dark.chunks_exact(self.size).enumerate() {
                    let mut sum: f32 = line[..reach].iter().sum();
                    for at in 0..self.size {
                        sum += line.get(at + reach).copied().unwrap_or(0.0);
                        turned[at * self.size + n] = sum / (2 * reach + 1) as f32;
                        sum -= at.checked_sub(reach).map_or(0.0, |before| line[before]);
                    }
                }
                self.dark = turned;
            }
        }
        self
    }

    /// How dark it is at a spot, also between two of its own pixels.
    pub fn at(&self, x: f64, y: f64) -> f64 {
        let last = (self.size - 1) as f64;
        let (x, y) = (x.clamp(0.0, last), y.clamp(0.0, last));
        let (column, row) = (x as usize, y as usize);
        let (right, below) = (x - column as f64, y - row as f64);
        let dark = |column: usize, row: usize| {
            let (column, row) = (column.min(self.size - 1), row.min(self.size - 1));
            f64::from(self.dark[row * self.size + column])
        };
        (dark(column, row) * (1.0 - right) + dark(column + 1, row) * right) * (1.0 - below)
            + (dark(column, row + 1) * (1.0 - right) + dark(column + 1, row + 1) * right) * below
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plate_with_a_hole_has_the_right_content_and_the_right_side_out() {
        let mut body = Body::default();
        let outer = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let hole = vec![[4.0, 4.0], [4.0, 6.0], [6.0, 6.0], [6.0, 4.0]];
        body.extruded(&[outer, hole], [0.0, 2.0], |point| point);
        assert!((body.volume() - (100.0 - 4.0) * 2.0).abs() < 1e-6);
        assert!((body.below(1.0).volume() - 96.0).abs() < 40.0);
    }

    #[test]
    fn the_nearer_of_two_bodies_is_seen() {
        let mut canvas = Canvas::new(20, 20);
        let eye = Eye::far([0.0, 0.0, -1.0], 1.0, [0.0, 20.0]);
        let (mut low, mut high) = (Body::default(), Body::default());
        low.block([0.0, 0.0, 0.0], [20.0, 20.0, 1.0]);
        high.block([5.0, 5.0, 0.0], [10.0, 10.0, 9.0]);
        canvas.mark(&high, [1, 1, 1, 255], &eye);
        canvas.mark(&low, [2, 2, 2, 255], &eye);
        let at = |x: usize, y: usize| canvas.pixels[(19 - y) * 20 + x][0];
        assert_eq!([at(1, 1), at(7, 7), at(12, 12)], [2, 1, 2]);
    }
}
