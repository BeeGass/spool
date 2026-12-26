//! Every sample is a file that the service can read, with the numbers of the story.

use std::collections::BTreeSet;
use std::io::Cursor;

use pretend::samples::{self, Sample};
use spool_core::sliced::{self, Arrival, Plate};
use spool_core::time::Timestamp;
use spool_core::view::{Origin, Side};

/// The one plate of a sample, as the service reads it.
pub fn plate(sample: &Sample) -> Plate {
    let arrival = Arrival {
        name: sample.name.to_owned(),
        size: sample.content.len() as u64,
        fingerprint: sample.name.trim_end_matches(".gcode.3mf").to_owned(),
        at: Timestamp::default(),
        from: Origin::Laptop,
    };
    let mut plates = sliced::read(Cursor::new(&sample.content), &arrival).expect("a sliced file");
    assert_eq!(plates.len(), 1, "{}", sample.name);
    plates.remove(0)
}

#[test]
fn every_sample_has_the_numbers_of_the_story() {
    let plates: Vec<Plate> = samples::all().iter().map(plate).collect();
    let seen: Vec<_> = plates
        .iter()
        .map(|plate| {
            let sliced = &plate.sliced;
            let needs: Vec<_> = sliced
                .filaments
                .iter()
                .map(|need| (need.kind.as_str(), need.side, need.weight))
                .collect();
            (sliced.name.as_str(), sliced.minutes, sliced.size, needs)
        })
        .collect();
    let left = |kind, weight| vec![(kind, Side::Left, weight)];
    assert_eq!(
        seen,
        [
            ("spiral-vase", 134, 6_300_000, left("PLA", 740)),
            ("knurled-knob", 36, 1_600_000, left("PLA", 120)),
            ("cable-clip", 48, 2_100_000, left("PETG", 190)),
            ("globe-trophy", 207, 14_200_000, left("PLA", 680)),
            (
                "hinge-bracket",
                112,
                9_800_000,
                vec![("PLA", Side::Left, 410), ("PLA-S", Side::Right, 50)]
            ),
        ]
    );
    for plate in &plates {
        assert_eq!(plate.sliced.nozzles.left, Some(4), "{}", plate.sliced.name);
        assert_eq!(plate.sliced.layer_height, Some(20));
        assert!(plate.sliced.timelapse);
    }
}

#[test]
fn the_map_of_the_clips_gives_six_outlines_and_the_others_give_one() {
    for sample in samples::all() {
        let plate = plate(&sample);
        let parts: Vec<u32> = plate.parts.iter().map(|part| part.id).collect();
        assert_eq!(parts, plate.sliced.parts, "{}", sample.name);
        let expected: &[u32] = match sample.name {
            "cable-clip.gcode.3mf" => &[187, 203, 219, 235, 251, 267],
            _ => &[187],
        };
        assert_eq!(parts, expected, "{}", sample.name);
        for part in &plate.parts {
            assert_eq!(part.outlines.len(), 1, "{} {}", sample.name, part.id);
            assert!(part.outlines[0].len() >= 4);
        }
    }
}

#[test]
fn the_pictures_have_nothing_behind_the_part() {
    for sample in samples::all() {
        let plate = plate(&sample);
        for picture in [plate.picture, plate.from_above] {
            let picture = picture.expect("a picture");
            let mut reader = png::Decoder::new(Cursor::new(picture))
                .read_info()
                .expect("a PNG");
            let mut pixels = vec![0; reader.output_buffer_size().expect("a small picture")];
            let info = reader.next_frame(&mut pixels).expect("a complete picture");
            assert_eq!((info.width, info.height), (512, 512), "{}", sample.name);
            assert_eq!(info.color_type, png::ColorType::Rgba);
            let covered: BTreeSet<u8> = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[3])
                .collect();
            assert!(covered.contains(&0) && covered.contains(&255));
            assert_eq!(pixels[3], 0, "{}: its corner is empty", sample.name);
        }
    }
}
