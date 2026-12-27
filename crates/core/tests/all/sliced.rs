//! Reading sliced files. The files are made here, with the entries and the words that OrcaSlicer writes.

use std::io::{Cursor, Write as _};
use std::sync::LazyLock;

use proptest::prelude::*;
use spool_core::api::LARGEST_FILE;
use spool_core::sliced::{self, Arrival, Fingerprint, Plate};
use spool_core::view::{Origin, Part, Refused, Side};
use spool_core::{texts, words};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::evening::{at, cable_clips, hinge_bracket};

const HINGE_BRACKET: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <header>
    <header_item key="X-BBL-Client-Type" value="slicer"/>
    <header_item key="OrcaSlicer-Version" value="2.4.0"/>
  </header>
  <plate>
    <metadata key="index" value="1"/>
    <metadata key="extruder_type" value="0 0"/>
    <metadata key="printer_model_id" value="N6"/>
    <metadata key="nozzle_diameters" value="0.4,0.4"/>
    <metadata key="timelapse_type" value="0"/>
    <metadata key="prediction" value="6718"/>
    <metadata key="weight" value="46.03"/>
    <metadata key="label_object_enabled" value="true"/>
    <metadata key="filament_maps" value="1 2"/>
    <object identify_id="187" name="hinge &amp; bracket" skipped="false" />
    <filament id="1" tray_info_idx="GFA00" type="PLA" color="#161616" used_m="13.75" used_g="41.01" />
    <filament id="2" tray_info_idx="GFS02" type="PLA-S" color="#FFFFFF" used_m="1.68" used_g="5.02"/>
  </plate>
</config>
"##;

/// Where the six clips lie: three beside each other, twice. The lower row stands a little askew.
const CLIPS: [(u32, [u32; 2]); 6] = [
    (187, [40, 60]),
    (203, [200, 64]),
    (219, [360, 58]),
    (235, [40, 300]),
    (251, [200, 310]),
    (267, [360, 296]),
];

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, content) in entries {
        archive.start_file(*name, options).expect("a new entry");
        archive.write_all(content).expect("room in memory");
    }
    archive.finish().expect("a whole archive").into_inner()
}

/// A picture of 512 by 512 pixels, made from the colour of each.
fn picture(colour: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 512, 512);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let pixels: Vec<u8> = (0..512 * 512)
        .flat_map(|at| colour(at % 512, at / 512))
        .collect();
    let mut writer = encoder.write_header().expect("room in memory");
    writer.write_image_data(&pixels).expect("all its pixels");
    writer.finish().expect("a whole picture");
    bytes
}

/// The colour that the slicer gives the part with this number.
fn colour_of(id: u32) -> [u8; 4] {
    let [r, g, b, _] = id.to_le_bytes();
    [r, g, b, 0xFF]
}

fn read(name: &str, file: &[u8]) -> Result<Vec<Plate>, Refused> {
    let mut fingerprint = Fingerprint::default();
    fingerprint.add(file);
    let arrival = Arrival {
        name: name.into(),
        size: file.len() as u64,
        fingerprint: fingerprint.finish(),
        at: at(22, 5).wall,
        from: Origin::Laptop,
    };
    sliced::read(Cursor::new(file), &arrival)
}

fn hinge_bracket_file() -> Vec<u8> {
    archive(&[
        ("Metadata/plate_1.gcode", b"G28\n"),
        (
            "Metadata/plate_1.png",
            &picture(|_, _| [0x20, 0x20, 0x20, 0xFF]),
        ),
        ("Metadata/slice_info.config", HINGE_BRACKET.as_bytes()),
        (
            "Metadata/project_settings.config",
            br#"{"layer_height": "0.2", "nozzle_diameter": ["0.4", "0.4"]}"#,
        ),
    ])
}

fn parts_of(map: &[u8], objects: &[(u32, &str)]) -> Vec<Part> {
    let list: String = objects
        .iter()
        .map(|(id, name)| format!(r#"<object identify_id="{id}" name="{name}" skipped="false" />"#))
        .collect();
    let list = HINGE_BRACKET.replace(
        r#"<object identify_id="187" name="hinge &amp; bracket" skipped="false" />"#,
        &list,
    );
    let file = archive(&[
        ("Metadata/plate_1.gcode", b"G28\n"),
        ("Metadata/slice_info.config", list.as_bytes()),
        ("Metadata/pick_1.png", map),
    ]);
    read("clips.gcode.3mf", &file)
        .expect("a sliced file")
        .remove(0)
        .parts
}

#[test]
fn hinge_bracket_reads_as_in_the_design() {
    let file = hinge_bracket_file();
    let plates = read("hinge-bracket.gcode.3mf", &file).expect("a sliced file");
    let [plate] = plates.as_slice() else {
        panic!("{} plates", plates.len());
    };
    let expected = spool_core::view::Sliced {
        id: plate.sliced.id.clone(),
        size: file.len() as u64,
        ..hinge_bracket()
    };
    assert_eq!(plate.sliced, expected);
    assert_eq!(plate.sliced.grams(), 46);
    assert!(plate.picture.is_some());
    assert_eq!(
        (&plate.from_above, plate.parts.len()),
        (&None, 0),
        "the file has no map"
    );
}

#[test]
fn a_file_is_named_by_its_content() {
    let mut fingerprint = Fingerprint::default();
    fingerprint.add(b"ab");
    fingerprint.add(b"c");
    // The well known SHA-256 of "abc" begins with it.
    assert_eq!(fingerprint.finish(), "ba7816bf8f01cfea");
    let plates = read("a.gcode.3mf", &hinge_bracket_file()).expect("a sliced file");
    let id = &plates[0].sliced.id.0;
    assert_eq!((id.len(), &id[16..]), (18, "-1"));
}

#[test]
fn a_file_for_another_printer_is_refused_with_its_name() {
    let list = HINGE_BRACKET.replace("\"N6\"", "\"C12\"");
    let file = archive(&[
        ("Metadata/plate_1.gcode", b"G28\n"),
        ("Metadata/slice_info.config", list.as_bytes()),
    ]);
    let refused = read("cube.gcode.3mf", &file).expect_err("it is for a P1S");
    let words = texts::refused("cube.gcode.3mf", &refused);
    assert_eq!(
        (words.title.as_str(), words.detail.as_str()),
        (
            "This file is for another printer",
            "It was sliced for a P1S. Choose the X2D in OrcaSlicer and slice it again."
        )
    );
}

#[test]
fn a_file_that_is_not_sliced_is_refused() {
    let without_commands = archive(&[("Metadata/slice_info.config", HINGE_BRACKET.as_bytes())]);
    let only_a_model = archive(&[("3D/3dmodel.model", b"<model/>")]);
    let nothing_sliced = archive(&[(
        "Metadata/slice_info.config",
        b"<config><header/></config>".as_slice(),
    )]);
    for file in [without_commands, only_a_model, nothing_sliced] {
        assert_eq!(read("cube.3mf", &file), Err(Refused::NotSliced));
    }
    assert_eq!(read("cube.stl", b"solid cube"), Err(Refused::NotSliced));
    let words = texts::refused("cube.3mf", &Refused::NotSliced);
    assert_eq!(words.title, "cube.3mf isn’t sliced");
}

#[test]
fn a_broken_file_is_refused() {
    let whole = hinge_bracket_file();
    let half = &whole[..whole.len() / 2];
    assert_eq!(read("cube.gcode.3mf", half), Err(Refused::Unreadable));
    let without_sides = HINGE_BRACKET.replace("\"1 2\"", "\"\"");
    let file = archive(&[
        ("Metadata/plate_1.gcode", b"G28\n"),
        ("Metadata/slice_info.config", without_sides.as_bytes()),
    ]);
    assert_eq!(
        read("cube.gcode.3mf", &file),
        Err(Refused::Unreadable),
        "nobody knows which nozzle prints what"
    );
}

#[test]
fn an_entry_that_grows_beyond_the_limit_is_refused() {
    // 65 MB of nothing, which take 64 KB in the archive.
    let bomb = archive(&[
        ("Metadata/plate_1.gcode", b"G28\n"),
        ("Metadata/slice_info.config", &vec![0; 65 * 1024 * 1024]),
    ]);
    assert!(bomb.len() < 100_000);
    assert_eq!(read("cube.gcode.3mf", &bomb), Err(Refused::Unreadable));
}

#[test]
fn a_file_above_1_gb_is_refused_before_it_is_opened() {
    let arrival = Arrival {
        name: "a.gcode.3mf".into(),
        size: LARGEST_FILE + 1,
        fingerprint: String::new(),
        at: at(22, 5).wall,
        from: Origin::Phone,
    };
    assert_eq!(
        sliced::read(Cursor::new(b""), &arrival),
        Err(Refused::TooBig)
    );
}

#[test]
fn six_parts_give_six_outlines() {
    let map = picture(|x, y| {
        CLIPS
            .iter()
            .find(|(_, [left, top])| {
                (*left..left + 100).contains(&x) && (*top..top + 80).contains(&y)
            })
            .map_or([0; 4], |(id, _)| colour_of(*id))
    });
    // The slicer lists them in another order than they lie in.
    let objects = [251, 187, 267, 219, 235, 203].map(|id| (id, "cable-clip"));
    let parts = parts_of(&map, &objects);
    let numbers: Vec<u32> = parts.iter().map(|part| part.id).collect();
    assert_eq!(numbers, cable_clips().parts, "row by row, from the left");
    for (part, (_, [left, top])) in parts.iter().zip(CLIPS) {
        let scaled = |pixel: u32| (pixel as f32 * 1000.0 / 512.0).round() as u16;
        let [l, r, t, b] = [left, left + 100, top, top + 80].map(scaled);
        assert_eq!(part.outlines, [[[l, t], [r, t], [r, b], [l, b]]]);
    }
}

#[test]
fn a_slanted_edge_is_a_line_and_a_word_has_an_outline_for_each_letter() {
    // A triangle, a ring, and a speck that is too small to matter.
    let map = picture(|x, y| {
        let from_middle = (f64::from(x) - 380.0).hypot(f64::from(y) - 120.0);
        let triangle = (20..220).contains(&y) && x >= 20 && x < y;
        if triangle || (40.0..70.0).contains(&from_middle) || (x < 3 && y < 3) {
            colour_of(0x01_02_03)
        } else {
            [0; 4]
        }
    });
    let parts = parts_of(&map, &[(0x01_02_03, "word")]);
    let [triangle, ring] = parts[0].outlines.as_slice() else {
        panic!("{:?}", parts[0].outlines);
    };
    assert!(triangle.len() <= 4, "{triangle:?}");
    assert!((8..60).contains(&ring.len()), "{ring:?}");
}

#[test]
fn what_the_slicer_has_not_marked_cannot_be_left_out() {
    let list = HINGE_BRACKET.replace(
        r#"key="label_object_enabled" value="true""#,
        r#"key="label_object_enabled" value="false""#,
    );
    let file = archive(&[
        ("Metadata/plate_1.gcode", b"G28\n"),
        ("Metadata/slice_info.config", list.as_bytes()),
    ]);
    let plates = read("a.gcode.3mf", &file).expect("a sliced file");
    assert_eq!(plates[0].sliced.parts, [0_u32; 0]);
}

#[test]
fn each_plate_of_a_file_is_an_entry_of_its_own() {
    let second = HINGE_BRACKET
        .replace("key=\"index\" value=\"1\"", "key=\"index\" value=\"2\"")
        .replace("6718", "1200")
        .replace(
            r##"<filament id="2" tray_info_idx="GFS02" type="PLA-S" color="#FFFFFF" used_m="1.68" used_g="5.02"/>"##,
            "",
        );
    let plate = |list: &str| {
        let from = list.find("<plate>").expect("a plate");
        let to = list.find("</plate>").expect("its end") + "</plate>".len();
        list[from..to].to_owned()
    };
    let both = format!(
        "<config>{}{}</config>",
        plate(HINGE_BRACKET),
        plate(&second)
    );
    let file = archive(&[
        ("Metadata/plate_1.gcode", b"G28\n"),
        ("Metadata/plate_2.gcode", b"G28\n"),
        ("Metadata/slice_info.config", both.as_bytes()),
    ]);
    let plates = read("Tray.gcode.3mf", &file).expect("a sliced file");
    let names: Vec<&str> = plates.iter().map(|p| p.sliced.name.as_str()).collect();
    assert_eq!(names, ["Tray, plate 1", "Tray, plate 2"]);
    let second = &plates[1].sliced;
    assert_eq!(
        (second.minutes, second.plate, second.of_filaments),
        (20, 2, 2)
    );
    assert_eq!(
        (second.nozzles.left, second.nozzles.right),
        (Some(4), None),
        "it uses the left nozzle only"
    );
    assert!(second.uses(Side::Left) && !second.uses(Side::Right));
    assert_eq!(second.on_stick, "Tray.gcode.3mf");
    assert_ne!(plates[0].sliced.id, second.id);
}

#[test]
fn names_are_made_fit_for_the_pages_and_for_the_stick() {
    for (sent, title, on_stick) in [
        (
            "hinge-bracket.gcode.3mf",
            "hinge-bracket",
            "hinge-bracket.gcode.3mf",
        ),
        (
            "Hinge bracket (v2).GCODE.3MF",
            "Hinge bracket (v2)",
            "Hinge-bracket-v2.gcode.3mf",
        ),
        ("../../etc/passwd", "passwd", "passwd.gcode.3mf"),
        ("C:\\Users\\x\\cube.3mf", "cube", "cube.gcode.3mf"),
        (
            "Käse\r\nDELE all.gcode.3mf",
            "KäseDELE all",
            "K-seDELE-all.gcode.3mf",
        ),
        (".gcode.3mf", "print", "print.gcode.3mf"),
        ("", "print", "print.gcode.3mf"),
    ] {
        assert_eq!(words::title(sent), title, "{sent}");
        assert_eq!(sliced::on_stick(sent), on_stick, "{sent}");
    }
}

proptest! {
    #[test]
    fn no_name_reaches_the_stick_as_anything_but_a_name(name in "\\PC*|[\\x00-\\x7F]{0,200}") {
        let name = sliced::on_stick(&name);
        prop_assert!(name.len() <= 60 + ".gcode.3mf".len());
        prop_assert!(name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)));
        prop_assert!(name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
    }

    #[test]
    fn a_damaged_file_is_read_or_refused(flips in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..8)) {
        static WHOLE: LazyLock<Vec<u8>> = LazyLock::new(hinge_bracket_file);
        let mut file = WHOLE.clone();
        for (at, value) in flips {
            let at = at.index(file.len());
            file[at] = value;
        }
        let _: Result<Vec<Plate>, Refused> = read("a.gcode.3mf", &file);
    }
}
