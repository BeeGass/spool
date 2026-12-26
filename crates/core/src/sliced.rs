//! Reading a sliced file: what it prints, for how long, from which filaments, its pictures, and where its
//! parts lie on the plate.
//!
//! A file may come from anywhere, so nothing in it is trusted. Only entries with known names are read, each
//! up to a limit, and nothing is ever unpacked to the disk.

mod outline;

use std::fmt::Write as _;
use std::io::{Read, Seek};

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use zip::ZipArchive;
use zip::result::ZipError;

use crate::api::LARGEST_FILE;
use crate::time::Timestamp;
use crate::tint::Rgb;
use crate::view::{FileId, Need, Origin, Part, Refused, Side, Sides, Sliced};
use crate::words::{ends_with, title};

const LARGEST_ENTRY: u64 = 64 * 1024 * 1024;

/// The maker's number for the X2D.
const THIS_PRINTER: &str = "N6";

/// What is known about a file from outside of it.
#[derive(Clone, Debug)]
pub struct Arrival {
    /// The name it was sent with.
    pub name: String,
    pub size: u64,
    pub fingerprint: String,
    pub at: Timestamp,
    pub from: Origin,
}

/// One plate of a file, with everything the pages show about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plate {
    pub sliced: Sliced,
    /// PNG, seen from the front.
    pub picture: Option<Vec<u8>>,
    /// PNG, seen from above. The outlines of the parts fit on it.
    pub from_above: Option<Vec<u8>>,
    pub parts: Vec<Part>,
}

/// Names a file by its content. It is fed while the file arrives, so that nothing is read twice.
#[derive(Clone, Default)]
pub struct Fingerprint(Sha256);

impl Fingerprint {
    pub fn add(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// The first 16 of its hexadecimal digits.
    pub fn finish(self) -> String {
        self.0
            .finalize()
            .iter()
            .take(8)
            .fold(String::new(), |mut text, byte| {
                write!(text, "{byte:02x}").expect("a String takes everything");
                text
            })
    }
}

/// Reads a file that has arrived. The result has one entry for each plate, because a print is always one.
pub fn read(file: impl Read + Seek, arrival: &Arrival) -> Result<Vec<Plate>, Refused> {
    if arrival.size > LARGEST_FILE {
        return Err(Refused::TooBig);
    }
    let mut archive = ZipArchive::new(file).map_err(|error| match error {
        // A plain model or a plain list of commands, and not half of an archive.
        ZipError::InvalidArchive(_) if !ends_with(&arrival.name, ".3mf") => Refused::NotSliced,
        _ => Refused::Unreadable,
    })?;
    let list = entry(&mut archive, "Metadata/slice_info.config")?.ok_or(Refused::NotSliced)?;
    let list = String::from_utf8(list).map_err(|_| Refused::Unreadable)?;
    let mut plates = plates(&list).ok_or(Refused::Unreadable)?;
    if let Some(other) = plates.iter().find(|plate| plate.model != THIS_PRINTER) {
        return Err(Refused::OtherPrinter {
            model: other.model.clone(),
        });
    }
    plates.retain(|plate| {
        archive
            .index_for_name(&format!("Metadata/plate_{}.gcode", plate.number))
            .is_some()
    });
    if plates.is_empty() {
        return Err(Refused::NotSliced);
    }
    let layer_height = entry(&mut archive, "Metadata/project_settings.config")?
        .and_then(|settings| serde_json::from_slice::<ProjectSettings>(&settings).ok())
        .and_then(|settings| settings.layer_height?.parse::<f32>().ok())
        .map(|mm| (mm * 100.0).round() as u16);
    let several = plates.len() > 1;
    plates
        .into_iter()
        .map(|plate| {
            let number = plate.number;
            let mut picture = |name: &str| -> Result<Option<Vec<u8>>, Refused> {
                let bytes = entry(&mut archive, &format!("Metadata/{name}_{number}.png"))?;
                Ok(bytes.filter(|bytes| bytes.starts_with(b"\x89PNG\r\n\x1a\n")))
            };
            let front = picture("plate")?;
            let from_above = picture("top")?;
            let map = picture("pick")?;
            let parts = map.map_or_else(Vec::new, |map| outline::parts(&map, &plate.objects));
            let sliced = plate.sliced(arrival, layer_height, several, &parts)?;
            Ok(Plate {
                sliced,
                picture: front,
                from_above,
                parts,
            })
        })
        .collect()
}

/// The name on the printer's stick. Only what every file system and every part of the printer can take.
pub fn on_stick(name: &str) -> String {
    let mut plain = String::new();
    for c in title(name).chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
            plain.push(c);
        } else if !plain.ends_with('-') {
            plain.push('-');
        }
    }
    let plain = plain.trim_matches(['-', '.']);
    let plain = if plain.is_empty() { "print" } else { plain };
    format!("{plain:.60}.gcode.3mf")
}

/// One entry of the archive, or `None` if there is none with this name.
fn entry(
    archive: &mut ZipArchive<impl Read + Seek>,
    name: &str,
) -> Result<Option<Vec<u8>>, Refused> {
    let file = match archive.by_name(name) {
        Ok(file) => file,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(_) => return Err(Refused::Unreadable),
    };
    // The size in the archive's own list may be a lie, so the reading itself has the limit.
    let mut bytes = Vec::new();
    file.take(LARGEST_ENTRY + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Refused::Unreadable)?;
    if bytes.len() as u64 > LARGEST_ENTRY {
        return Err(Refused::Unreadable);
    }
    Ok(Some(bytes))
}

#[derive(Deserialize)]
struct ProjectSettings {
    layer_height: Option<String>,
}

/// A `<plate>` as the slicer describes it.
#[derive(Default)]
struct Described {
    number: u8,
    seconds: f32,
    model: String,
    /// In tenths of a millimetre, left first.
    nozzles: Vec<u8>,
    /// One for each filament of the file: 1 for the left nozzle, 2 for the right one.
    sides: Vec<u8>,
    /// The printer can only leave out what the slicer has marked.
    has_marks: bool,
    timelapse: bool,
    filaments: Vec<Filament>,
    objects: Vec<(u32, String)>,
}

struct Filament {
    number: u8,
    kind: String,
    colour: Rgb,
    weight: u16,
}

/// Reads `slice_info.config`. `None` when it is not well formed.
fn plates(text: &str) -> Option<Vec<Described>> {
    let mut reader = Reader::from_str(text);
    let mut plates = Vec::new();
    let mut open: Option<Described> = None;
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) => match (tag.name().0, &mut open) {
                ("plate", _) => {
                    open = Some(Described {
                        timelapse: true,
                        ..Described::default()
                    });
                }
                ("metadata", Some(plate)) => {
                    plate.take(&value(&tag, "key")?, &value(&tag, "value")?);
                }
                ("filament", Some(plate)) => plate.filaments.push(Filament {
                    number: value(&tag, "id")?.parse().ok()?,
                    kind: value(&tag, "type")?,
                    colour: value(&tag, "color")
                        .and_then(|colour| Rgb::parse(&colour))
                        .unwrap_or(Rgb([0xFF; 3])),
                    weight: value(&tag, "used_g")
                        .and_then(|grams| grams.parse::<f32>().ok())
                        .map_or(0, |grams| (grams * 10.0).round() as u16),
                }),
                ("object", Some(plate)) if value(&tag, "skipped").as_deref() != Some("true") => {
                    let id = value(&tag, "identify_id")?.parse().ok()?;
                    plate
                        .objects
                        .push((id, value(&tag, "name").unwrap_or_default()));
                }
                _ => {}
            },
            Event::End(tag) if tag.name().0 == "plate" => plates.extend(open.take()),
            Event::Eof => return Some(plates),
            _ => {}
        }
    }
}

fn value(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    let attribute = tag.try_get_attribute(name).ok()??;
    let value = attribute.normalized_value(XmlVersion::Explicit1_0).ok()?;
    Some(value.into_owned())
}

impl Described {
    fn take(&mut self, key: &str, value: &str) {
        let numbers = || value.split([' ', ',', ';']).filter(|part| !part.is_empty());
        match key {
            "index" => self.number = value.parse().unwrap_or(0),
            "prediction" => self.seconds = value.parse().unwrap_or(0.0),
            "printer_model_id" => value.clone_into(&mut self.model),
            "nozzle_diameters" => {
                self.nozzles = numbers()
                    .filter_map(|size| size.parse::<f32>().ok())
                    .map(|mm| (mm * 10.0).round() as u8)
                    .collect();
            }
            "filament_maps" => {
                self.sides = numbers().filter_map(|side| side.parse().ok()).collect();
            }
            "label_object_enabled" => self.has_marks = value == "true",
            "timelapse_type" => self.timelapse = value != "-1",
            _ => {}
        }
    }

    fn sliced(
        self,
        arrival: &Arrival,
        layer_height: Option<u16>,
        several: bool,
        outlined: &[Part],
    ) -> Result<Sliced, Refused> {
        let side = |number: u8| match self.sides.get(usize::from(number).checked_sub(1)?) {
            Some(1) => Some(Side::Left),
            Some(2) => Some(Side::Right),
            _ => None,
        };
        let filaments = self
            .filaments
            .iter()
            .map(|filament| {
                Some(Need {
                    number: filament.number,
                    kind: filament.kind.clone(),
                    colour: filament.colour,
                    side: side(filament.number)?,
                    weight: filament.weight,
                })
            })
            .collect::<Option<Vec<_>>>()
            // Without that nobody can say which spool may be used.
            .ok_or(Refused::Unreadable)?;
        let nozzle = |side: Side, at: usize| {
            filaments
                .iter()
                .any(|need| need.side == side)
                .then(|| self.nozzles.get(at).copied())
                .flatten()
        };
        let title = title(&arrival.name);
        let parts = if !self.has_marks {
            Vec::new()
        } else if outlined.len() == self.objects.len() {
            outlined.iter().map(|part| part.id).collect()
        } else {
            self.objects.iter().map(|(id, _)| *id).collect()
        };
        Ok(Sliced {
            id: FileId(format!("{}-{}", arrival.fingerprint, self.number)),
            name: if several {
                format!("{title}, plate {}", self.number)
            } else {
                title
            },
            on_stick: on_stick(&arrival.name),
            plate: self.number,
            minutes: (self.seconds / 60.0).round() as u32,
            nozzles: Sides {
                left: nozzle(Side::Left, 0),
                right: nozzle(Side::Right, 1),
            },
            filaments,
            of_filaments: u8::try_from(self.sides.len()).unwrap_or(u8::MAX),
            layer_height,
            parts,
            size: arrival.size,
            arrived: arrival.at,
            from: arrival.from,
            fresh: true,
            timelapse: self.timelapse,
        })
    }
}
