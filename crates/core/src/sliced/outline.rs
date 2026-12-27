//! From the slicer's map of a plate to the outlines of its parts.
//!
//! The map is a picture from above in which the colour of a pixel is the number of the part under it.

use std::collections::HashMap;
use std::io::Cursor;

use png::{ColorType, Decoder, Limits, Transformations};

use crate::view::Part;

const MOST_MEMORY: usize = 64 * 1024 * 1024;

/// Spots smaller than this many pixels are left out. A finger could not hit them anyway.
const SMALLEST: usize = 12;

/// How many separate pieces of one part are drawn, the largest first.
const MOST_PIECES: usize = 16;

/// How far an outline may be from the edge of the part, in pixels. It turns the stairs of a slanted edge into
/// a straight line.
const TOLERANCE: f32 = 1.1;

type Corner = [i32; 2];

/// The parts in reading order, from the back left to the front right. Those that the map does not show are
/// left out.
pub fn parts(png: &[u8], objects: &[(u32, String)]) -> Vec<Part> {
    let Some(map) = Map::read(png) else {
        return Vec::new();
    };
    let mut pieces = map.pieces();
    let mut parts: Vec<(Part, Bounds)> = objects
        .iter()
        .filter_map(|(id, name)| {
            // The colour has room for the lower three bytes only.
            let mut own = pieces.remove(&(id & 0xFF_FFFF))?;
            own.sort_by_key(|piece| std::cmp::Reverse(piece.pixels));
            own.truncate(MOST_PIECES);
            let bounds = own.iter().map(|piece| piece.bounds).reduce(Bounds::with)?;
            let outlines = own
                .iter()
                .map(|piece| map.scaled(&simplified(&map.edge(piece.start))))
                .collect();
            let part = Part {
                id: *id,
                name: name.clone(),
                outlines,
            };
            Some((part, bounds))
        })
        .collect();
    parts.sort_by_key(|(_, bounds)| bounds.middle()[1]);
    let mut rows: Vec<Vec<(Part, Bounds)>> = Vec::new();
    for (part, bounds) in parts {
        match rows.last_mut() {
            // In one row with the others as long as its middle is beside the first of them.
            Some(row) if row[0].1.is_beside(bounds) => row.push((part, bounds)),
            _ => rows.push(vec![(part, bounds)]),
        }
    }
    rows.into_iter()
        .flat_map(|mut row| {
            row.sort_by_key(|(_, bounds)| bounds.middle()[0]);
            row
        })
        .map(|(part, _)| part)
        .collect()
}

/// The numbers of the parts, pixel by pixel, 0 where there is none.
struct Map {
    width: usize,
    height: usize,
    ids: Vec<u32>,
}

/// Pixels of one part that touch each other.
struct Piece {
    /// The first one in reading order.
    start: usize,
    pixels: usize,
    bounds: Bounds,
}

#[derive(Clone, Copy)]
struct Bounds {
    from: Corner,
    to: Corner,
}

impl Bounds {
    fn with(self, other: Self) -> Self {
        Self {
            from: [0, 1].map(|axis| self.from[axis].min(other.from[axis])),
            to: [0, 1].map(|axis| self.to[axis].max(other.to[axis])),
        }
    }

    fn middle(self) -> Corner {
        [0, 1].map(|axis| (self.from[axis] + self.to[axis]) / 2)
    }

    fn is_beside(self, other: Self) -> bool {
        (self.from[1]..=self.to[1]).contains(&other.middle()[1])
    }
}

impl Map {
    fn read(png: &[u8]) -> Option<Self> {
        let mut decoder = Decoder::new_with_limits(Cursor::new(png), Limits { bytes: MOST_MEMORY });
        decoder.set_transformations(Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().ok()?;
        let size = reader.output_buffer_size()?;
        if size > MOST_MEMORY {
            return None;
        }
        let mut bytes = vec![0; size];
        let info = reader.next_frame(&mut bytes).ok()?;
        let channels = match info.color_type {
            ColorType::Rgb => 3,
            ColorType::Rgba => 4,
            ColorType::Grayscale | ColorType::GrayscaleAlpha | ColorType::Indexed => return None,
        };
        let ids = bytes[..info.buffer_size()]
            .chunks_exact(channels)
            .map(|pixel| match pixel {
                [_, _, _, 0] => 0,
                pixel => u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0]),
            })
            .collect();
        Some(Self {
            width: info.width as usize,
            height: info.height as usize,
            ids,
        })
    }

    /// 0 also outside of the picture.
    fn id(&self, [x, y]: Corner) -> u32 {
        match (usize::try_from(x), usize::try_from(y)) {
            (Ok(x), Ok(y)) if x < self.width && y < self.height => self.ids[y * self.width + x],
            _ => 0,
        }
    }

    fn corner(&self, at: usize) -> Corner {
        [(at % self.width) as i32, (at / self.width) as i32]
    }

    fn pieces(&self) -> HashMap<u32, Vec<Piece>> {
        let mut seen = vec![false; self.ids.len()];
        let mut found: HashMap<u32, Vec<Piece>> = HashMap::new();
        let mut waiting = Vec::new();
        for start in 0..self.ids.len() {
            let id = self.ids[start];
            if id == 0 || seen[start] {
                continue;
            }
            let first = self.corner(start);
            let mut piece = Piece {
                start,
                pixels: 0,
                bounds: Bounds {
                    from: first,
                    to: first,
                },
            };
            seen[start] = true;
            waiting.push(start);
            while let Some(at) = waiting.pop() {
                let [x, y] = self.corner(at);
                piece.pixels += 1;
                piece.bounds = piece.bounds.with(Bounds {
                    from: [x, y],
                    to: [x, y],
                });
                for next in [[x - 1, y], [x + 1, y], [x, y - 1], [x, y + 1]] {
                    if self.id(next) == id {
                        let next = next[1] as usize * self.width + next[0] as usize;
                        if !seen[next] {
                            seen[next] = true;
                            waiting.push(next);
                        }
                    }
                }
            }
            if piece.pixels >= SMALLEST {
                found.entry(id).or_default().push(piece);
            }
        }
        found
    }

    /// Walks once around a piece, with the piece on the right-hand side, and notes where it turns.
    fn edge(&self, start: usize) -> Vec<Corner> {
        let first = self.corner(start);
        let id = self.ids[start];
        let mut at = first;
        // East, along the upper edge of the first pixel.
        let [mut dx, mut dy] = [1, 0];
        let mut corners = vec![first];
        loop {
            at = [at[0] + dx, at[1] + dy];
            if at == first {
                return corners;
            }
            // The two pixels in front of this corner. A step to the right is (-dy, dx).
            let in_front = |side: [i32; 2]| [0, 1].map(|axis| at[axis] + (side[axis] - 1) / 2);
            let right = in_front([dx - dy, dy + dx]);
            let left = in_front([dx + dy, dy - dx]);
            if self.id(right) != id {
                [dx, dy] = [-dy, dx];
            } else if self.id(left) == id {
                [dx, dy] = [dy, -dx];
            } else {
                continue;
            }
            corners.push(at);
        }
    }

    /// In thousandths of the width.
    fn scaled(&self, corners: &[Corner]) -> Vec<[u16; 2]> {
        let width = self.width as f32;
        corners
            .iter()
            .map(|corner| corner.map(|pixel| (pixel as f32 * 1000.0 / width).round() as u16))
            .collect()
    }
}

/// Leaves out every corner that is hardly off the line between its neighbours.
fn simplified(ring: &[Corner]) -> Vec<Corner> {
    let Some(far) = (0..ring.len()).max_by_key(|&at| {
        let [x, y] = [0, 1].map(|axis| i64::from(ring[at][axis] - ring[0][axis]));
        x * x + y * y
    }) else {
        return Vec::new();
    };
    let mut kept = vec![ring[0]];
    keep(&ring[..=far], &mut kept);
    let back: Vec<Corner> = ring[far..].iter().chain(&ring[..1]).copied().collect();
    keep(&back, &mut kept);
    kept.pop();
    kept
}

/// Adds the corners of a line that matter, without its first one.
fn keep(line: &[Corner], kept: &mut Vec<Corner>) {
    let [Some(&from), Some(&to)] = [line.first(), line.last()] else {
        return;
    };
    let off = |corner: &Corner| {
        let [ax, ay] = [0, 1].map(|axis| (to[axis] - from[axis]) as f32);
        let [bx, by] = [0, 1].map(|axis| (corner[axis] - from[axis]) as f32);
        let length = ax.hypot(ay);
        if length == 0.0 {
            bx.hypot(by)
        } else {
            (ax * by - ay * bx).abs() / length
        }
    };
    let farthest = (1..line.len().saturating_sub(1))
        .map(|at| (at, off(&line[at])))
        .max_by(|a, b| a.1.total_cmp(&b.1));
    match farthest {
        Some((at, distance)) if distance > TOLERANCE => {
            keep(&line[..=at], kept);
            keep(&line[at..], kept);
        }
        _ => kept.push(to),
    }
}
