//! Sliced files for trying the console out, complete with pictures and a map of their parts. They are made
//! by the program itself: the numbers come from the example evening, and the pictures are
//! drawn when somebody asks for them.

use std::fmt::Write as _;
use std::io::{self, Cursor, Write as _};
use std::path::Path;
use std::sync::LazyLock;

use spool_core::view::Side;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::draw::{Body, Canvas, Eye, Light, Paint, Point, Shadow, unit};
use crate::film;
pub use crate::film::Video;
use crate::machine::job::{Course, Filament, Plan, Shape};
use crate::shapes::{self, PLATE};

/// One file, as it would come from the slicer.
#[derive(Clone, Debug)]
pub struct Sample {
    /// The name it is sent with, `hinge-bracket.gcode.3mf`.
    pub name: &'static str,
    pub content: Vec<u8>,
}

/// What the evening says about a file.
struct Story {
    name: &'static str,
    file: &'static str,
    minutes: u32,
    layers: u32,
    /// Minutes after the start at which a layer begins.
    known: &'static [(f64, u32)],
    filaments: &'static [Thread],
    parts: &'static [u32],
    /// The colour of the pictures. Black is a little lighter there, so that it can be seen on a dark page.
    paint: [u8; 3],
    bytes: usize,
}

struct Thread {
    kind: &'static str,
    code: &'static str,
    colour: &'static str,
    side: Side,
    grams: f64,
}

const fn thread(
    kind: &'static str,
    code: &'static str,
    colour: &'static str,
    side: Side,
    grams: f64,
) -> Thread {
    Thread {
        kind,
        code,
        colour,
        side,
        grams,
    }
}

const WHITE: [u8; 3] = [0xF5, 0xF4, 0xF0];
const BLACK: [u8; 3] = [0x44, 0x46, 0x4A];
const BLUE: [u8; 3] = [0x34, 0x68, 0xB2];

/// The oldest first.
static STORIES: [Story; 5] = [
    Story {
        name: "spiral-vase",
        file: "spiral-vase.gcode.3mf",
        minutes: 134,
        layers: 600,
        known: &[],
        filaments: &[thread("PLA", "GFA01", "#F5F4F0", Side::Left, 74.02)],
        parts: &[187],
        paint: WHITE,
        bytes: 6_300_000,
    },
    Story {
        name: "knurled-knob",
        file: "knurled-knob.gcode.3mf",
        minutes: 36,
        layers: 72,
        known: &[],
        filaments: &[thread("PLA", "GFA00", "#161616", Side::Left, 12.03)],
        parts: &[187],
        paint: BLACK,
        bytes: 1_600_000,
    },
    Story {
        name: "cable-clip",
        file: "cable-clip.gcode.3mf",
        minutes: 48,
        layers: 90,
        known: &[(22.0, 38)],
        filaments: &[thread("PETG", "GFG99", "#3468B2", Side::Left, 19.04)],
        parts: &[187, 203, 219, 235, 251, 267],
        paint: BLUE,
        bytes: 2_100_000,
    },
    Story {
        name: "globe-trophy",
        file: "globe-trophy.gcode.3mf",
        minutes: 207,
        layers: 500,
        known: &[(180.0, 431), (185.0, 437)],
        filaments: &[thread("PLA", "GFA01", "#F5F4F0", Side::Left, 68.02)],
        parts: &[187],
        paint: WHITE,
        bytes: 14_200_000,
    },
    Story {
        name: "hinge-bracket",
        file: "hinge-bracket.gcode.3mf",
        minutes: 112,
        layers: 280,
        known: &[],
        filaments: &[
            thread("PLA", "GFA00", "#161616", Side::Left, 41.01),
            thread("PLA-S", "GFS02", "#FFFFFF", Side::Right, 5.02),
        ],
        parts: &[187],
        paint: BLACK,
        bytes: 9_800_000,
    },
];

/// The files of the example evening, the oldest first.
pub fn all() -> Vec<Sample> {
    static ALL: LazyLock<Vec<Sample>> = LazyLock::new(|| {
        std::thread::scope(|scope| {
            STORIES
                .each_ref()
                .map(|story| scope.spawn(|| story.sample()))
                .into_iter()
                .map(|thread| thread.join().expect("a sample can always be drawn"))
                .collect()
        })
    });
    ALL.clone()
}

/// The video that the printer would make of one of them. An error if there is none with this name.
pub async fn video(ffmpeg: &Path, name: &str, seconds: u32) -> io::Result<Video> {
    let story = STORIES.iter().find(|story| story.name == name);
    let story = story.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, name.to_owned()))?;
    film::timelapse(ffmpeg, story.plan(), seconds).await
}

/// What the printer needs to know about one of them, without reading the file.
pub(crate) fn plan(name: &str) -> Plan {
    STORIES
        .iter()
        .find(|story| story.name == name)
        .expect("the scenes only name samples")
        .plan()
}

/// The colour in which one of them is shown.
pub(crate) fn paint(name: &str) -> Option<[u8; 3]> {
    let story = STORIES.iter().find(|story| story.name == name)?;
    Some(story.paint)
}

/// The shape that a line of a file names, if the file is one of these.
pub(crate) fn named(line: &str) -> Option<&'static str> {
    let name = line.strip_prefix(NAMED)?;
    STORIES
        .iter()
        .map(|story| story.name)
        .find(|&known| known == name)
}

/// The line in a file by which `pretend` knows its shape again.
const NAMED: &str = "; a sample of pretend: ";

const LIGHT: Light = Light {
    from: [0.27, -0.46, 0.84],
    shade: 0.62,
    power: 0.87,
    lamp: None,
};

/// Every picture is this wide and high.
const SIZE: usize = 512;

/// How much of a picture the body fills.
const FILLED: f64 = 0.80;

/// So many pixels before the edge of a picture a shadow begins to fade.
const FADES: f64 = 90.0;

impl Story {
    fn plan(&self) -> Plan {
        Plan {
            course: Course::through(self.minutes, self.layers, self.known),
            filaments: self
                .filaments
                .iter()
                .zip(1..)
                .map(|(thread, number)| Filament {
                    number,
                    kind: thread.kind.to_owned(),
                    side: thread.side,
                    grams: thread.grams,
                })
                .collect(),
            parts: self.parts.to_vec(),
            shape: Shape::Sample(self.name),
        }
    }

    fn sample(&self) -> Sample {
        let bodies = shapes::sample(self.name);
        let entries = [
            ("[Content_Types].xml", CONTENT_TYPES.as_bytes().to_vec()),
            ("3D/3dmodel.model", MODEL.as_bytes().to_vec()),
            ("Metadata/slice_info.config", self.slice_info().into_bytes()),
            (
                "Metadata/project_settings.config",
                PROJECT_SETTINGS.as_bytes().to_vec(),
            ),
            ("Metadata/plate_1.png", from_the_front(&bodies, self.paint)),
            ("Metadata/top_1.png", from_above(&bodies, self.paint)),
            ("Metadata/pick_1.png", map(&bodies, self.parts)),
        ];
        // The rest of the file is what the printer does, line by line, up to the size that the story names.
        let without = archive(&entries, &[]).len();
        let gcode = self.gcode(self.bytes - without);
        Sample {
            name: self.file,
            content: archive(&entries, &gcode),
        }
    }

    fn slice_info(&self) -> String {
        let mut text = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<config>\n  <header>\n    \
             <header_item key=\"X-BBL-Client-Type\" value=\"slicer\"/>\n    \
             <header_item key=\"X-BBL-Client-Version\" value=\"02.05.00.66\"/>\n  </header>\n  <plate>\n",
        );
        let mut line = |line: std::fmt::Arguments<'_>| {
            writeln!(text, "    {line}").expect("a String takes everything");
        };
        let sides: Vec<&str> = self
            .filaments
            .iter()
            .map(|thread| match thread.side {
                Side::Left => "1",
                Side::Right => "2",
            })
            .collect();
        let grams: f64 = self.filaments.iter().map(|thread| thread.grams).sum();
        for (key, value) in [
            ("index", "1".to_owned()),
            ("printer_model_id", "N6".to_owned()),
            ("nozzle_diameters", "0.4,0.4".to_owned()),
            ("timelapse_type", "0".to_owned()),
            ("prediction", (self.minutes * 60).to_string()),
            ("weight", format!("{grams:.2}")),
            ("outside", "false".to_owned()),
            ("support_used", (self.filaments.len() > 1).to_string()),
            ("label_object_enabled", "true".to_owned()),
            ("filament_maps", sides.join(" ")),
        ] {
            line(format_args!("<metadata key=\"{key}\" value=\"{value}\"/>"));
        }
        for part in self.parts {
            line(format_args!(
                "<object identify_id=\"{part}\" name=\"{}\" skipped=\"false\" />",
                self.name
            ));
        }
        for (thread, id) in self.filaments.iter().zip(1..) {
            // 1.24 g for each cubic centimetre, on a thread of 1.75 mm.
            let metres = thread.grams / (1.24 * 2.405);
            line(format_args!(
                "<filament id=\"{id}\" tray_info_idx=\"{}\" type=\"{}\" color=\"{}\" used_m=\"{metres:.2}\" \
                 used_g=\"{:.2}\" />",
                thread.code, thread.kind, thread.colour, thread.grams
            ));
        }
        text.push_str("  </plate>\n</config>\n");
        text
    }

    /// Exactly so many bytes: the layers with their times, and in each of them moves that go nowhere special.
    fn gcode(&self, bytes: usize) -> Vec<u8> {
        let plan = self.plan();
        let mut text = Vec::with_capacity(bytes);
        text.extend_from_slice(
            format!(
                "; HEADER_BLOCK_START\n{NAMED}{}\n; model printing time: {}m 0s\n; total layer number: {}\n\
                 ; HEADER_BLOCK_END\n",
                self.name, self.minutes, self.layers
            )
            .as_bytes(),
        );
        let moves = moves();
        let mut left = None;
        for layer in 1..=self.layers {
            // The minutes that begin before this layer does.
            let begun = plan.course.begins(layer) as u32;
            let since = left.map_or(0, |left| self.minutes - left + 1);
            for minute in since..=begun {
                let percent = 100 * minute / self.minutes;
                let rest = self.minutes - minute;
                text.extend_from_slice(format!("M73 P{percent} R{rest}\n").as_bytes());
                left = Some(rest);
            }
            text.extend_from_slice(
                format!(
                    "; CHANGE_LAYER\n; Z_HEIGHT: {:.1}\n; layer num/total_layer_count: {layer}/{}\nM73 L{layer}\n",
                    f64::from(layer) * 0.2,
                    self.layers
                )
                .as_bytes(),
            );
            let layers_left = (self.layers - layer + 1) as usize;
            let mut room = (bytes - text.len()) / layers_left;
            room = room.saturating_sub(room % MOVE);
            while room > 0 {
                let part = room.min(moves.len());
                text.extend_from_slice(&moves[..part]);
                room -= part;
            }
        }
        let rest = bytes - text.len();
        text.extend(std::iter::repeat_n(b';', rest));
        text
    }
}

/// The length of one line of `moves`.
const MOVE: usize = 32;

/// Lines that all have the same length, so that any number of them ends at the end of a line.
fn moves() -> Vec<u8> {
    let mut text = String::with_capacity(2000 * MOVE);
    for n in 0..2000 {
        let turn = f64::from(n) * 0.37;
        let away = 12.0 + 9.0 * (f64::from(n) * 0.011).sin();
        writeln!(
            text,
            "G1 X{:07.3} Y{:07.3} E{:09.6}",
            128.0 + away * turn.cos(),
            128.0 + away * turn.sin(),
            0.05 + 0.02 * turn.sin().abs()
        )
        .expect("a String takes everything");
    }
    text.into_bytes()
}

fn archive(entries: &[(&str, Vec<u8>)], gcode: &[u8]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let gcode = ("Metadata/plate_1.gcode", gcode);
    for (name, content) in entries
        .iter()
        .map(|(name, content)| (*name, content.as_slice()))
        .chain([gcode])
    {
        archive
            .start_file(name, options)
            .and_then(|()| Ok(archive.write_all(content)?))
            .expect("the memory takes everything");
    }
    archive
        .finish()
        .expect("the memory takes everything")
        .into_inner()
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
 <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
 <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
 <Default Extension="png" ContentType="image/png"/>
 <Default Extension="gcode" ContentType="text/x.gcode"/>
</Types>
"#;

const MODEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
 <resources/>
 <build/>
</model>
"#;

const PROJECT_SETTINGS: &str = r#"{
    "curr_bed_type": "Textured PEI Plate",
    "layer_height": "0.2",
    "nozzle_diameter": ["0.4", "0.4"],
    "printer_model": "Bambu Lab X2D"
}
"#;

/// The picture on the card of a file: from the front left, with a soft shadow, and nothing behind it.
fn from_the_front(bodies: &[Body], paint: [u8; 3]) -> Vec<u8> {
    let ahead: Point = [0.55, 1.0, -0.72];
    let rough = Eye::far(ahead, 1.0, [0.0, 0.0]);
    let (mut from, mut to) = ([f64::MAX; 2], [f64::MIN; 2]);
    for point in bodies.iter().flat_map(|body| body.0.iter().flatten()) {
        let seen = rough.see(*point);
        for axis in 0..2 {
            from[axis] = from[axis].min(seen[axis]);
            to[axis] = to[axis].max(seen[axis]);
        }
    }
    let size = SIZE as f64;
    let zoom = size * FILLED / (to[0] - from[0]).max(to[1] - from[1]);
    let middle = [0, 1].map(|axis| size / 2.0 - from[axis].midpoint(to[axis]) * zoom);
    let eye = Eye::far(ahead, zoom, middle);
    let light = Light {
        from: unit(LIGHT.from),
        ..LIGHT
    };
    let mut large = Canvas::new(2 * SIZE, 2 * SIZE);
    for body in bodies {
        large.draw(body, Paint::plastic(paint), light, &eye.enlarged(2.0));
    }
    let mut picture = large.halved();
    let coarse = 4;
    let shadow = Shadow::cast(
        &bodies.iter().collect::<Vec<_>>(),
        light,
        &eye.enlarged(1.0 / coarse as f64),
        SIZE / coarse,
    )
    .softened(3);
    for (n, pixel) in picture.pixels.iter_mut().enumerate() {
        if pixel[3] == 255 {
            continue;
        }
        let place = |n: usize| (n as f64 + 0.5) / coarse as f64 - 0.5;
        let (column, row) = (n % SIZE, n / SIZE);
        // A long shadow ends softly before the edge of the picture does it.
        let edge = [column, row, SIZE - 1 - column, SIZE - 1 - row];
        let fades = edge.into_iter().min().unwrap_or(0) as f64 / FADES;
        let dark = 0.34 * fades.min(1.0) * shadow.at(place(column), place(row));
        // The shadow lies behind the soft edge of the body.
        let cover = f64::from(pixel[3]) / 255.0;
        let whole = cover + dark * (1.0 - cover);
        if whole > 0.0 {
            for part in &mut pixel[..3] {
                *part = (f64::from(*part) * cover / whole).round() as u8;
            }
            pixel[3] = (whole * 255.0).round() as u8;
        }
    }
    png(&picture)
}

/// The whole plate from above, the back at the top.
fn above(size: usize) -> Eye {
    let zoom = size as f64 / PLATE;
    Eye::far([0.0, 0.0, -1.0], zoom, [0.0, size as f64])
}

fn from_above(bodies: &[Body], paint: [u8; 3]) -> Vec<u8> {
    let mut large = Canvas::new(2 * SIZE, 2 * SIZE);
    let light = Light {
        from: unit([-0.45, 0.40, 0.75]),
        ..LIGHT
    };
    for body in bodies {
        large.draw(body, Paint::plastic(paint), light, &above(2 * SIZE));
    }
    png(&large.halved())
}

/// The same view, in which the colour of each part is its number.
fn map(bodies: &[Body], parts: &[u32]) -> Vec<u8> {
    let mut canvas = Canvas::new(SIZE, SIZE);
    for (body, part) in bodies.iter().zip(parts) {
        let [red, green, blue, _] = part.to_le_bytes();
        canvas.mark(body, [red, green, blue, 255], &above(SIZE));
    }
    png(&canvas)
}

fn png(picture: &Canvas) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, picture.width as u32, picture.height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(picture.pixels.as_flattened()))
        .expect("the memory takes everything");
    bytes
}
