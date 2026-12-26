//! What the printer finds out about a file on the stick before it prints it.

use std::io::{BufRead, BufReader, Cursor};

use spool_core::sliced::{self, Arrival};
use spool_core::time::Timestamp;
use spool_core::view::Origin;
use zip::ZipArchive;

use crate::machine::job::{Course, Filament, Line, Plan, Shape};
use crate::samples;

/// Longer lines than this only hold settings.
const LONGEST_LINE: u64 = 4096;

/// `None` if the plate is not in the file, or if the file makes no sense.
pub fn read(content: &[u8], plate: u8) -> Option<Plan> {
    let arrival = Arrival {
        name: "file.gcode.3mf".into(),
        size: content.len() as u64,
        fingerprint: String::new(),
        at: Timestamp::default(),
        from: Origin::Laptop,
    };
    let known = sliced::read(Cursor::new(content), &arrival)
        .ok()?
        .into_iter()
        .find(|found| found.sliced.plate == plate)?;
    let (lines, sample) = lines(content, plate)?;
    let mut course = Course::read(known.sliced.minutes, lines.into_iter());
    if course.layers() == 0 {
        course = Course::through(known.sliced.minutes.max(1), 1, &[]);
    }
    let layer_height = f64::from(known.sliced.layer_height.unwrap_or(20)) / 100.0;
    let height = f64::from(course.layers()) * layer_height;
    let outlines = known
        .parts
        .iter()
        .flat_map(|part| part.outlines.iter().cloned())
        .collect();
    Some(Plan {
        filaments: known
            .sliced
            .filaments
            .iter()
            .map(|need| Filament {
                number: need.number,
                kind: need.kind.clone(),
                side: need.side,
                grams: f64::from(need.weight) / 10.0,
            })
            .collect(),
        parts: known.sliced.parts.clone(),
        shape: sample.map_or(Shape::Outlines(outlines, height), Shape::Sample),
        course,
    })
}

/// The lines that matter, and the name of the sample if it is one.
fn lines(content: &[u8], plate: u8) -> Option<(Vec<Line>, Option<&'static str>)> {
    let mut archive = ZipArchive::new(Cursor::new(content)).ok()?;
    let entry = archive
        .by_name(&format!("Metadata/plate_{plate}.gcode"))
        .ok()?;
    let mut reader = BufReader::with_capacity(1 << 16, entry);
    let (mut lines, mut sample) = (Vec::new(), None);
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut start = std::io::Read::take(&mut reader, LONGEST_LINE);
        if start.read_until(b'\n', &mut line).ok()? == 0 {
            return Some((lines, sample));
        }
        // Moves are most of a file, and nothing in them matters here.
        match line.first() {
            Some(b'M') => {
                let minutes = std::str::from_utf8(&line)
                    .ok()
                    .and_then(|line| line.strip_prefix("M73 "))
                    .and_then(|line| {
                        line.split_whitespace()
                            .find_map(|word| word.strip_prefix('R'))
                    })
                    .and_then(|minutes| minutes.parse().ok());
                lines.extend(minutes.map(Line::Left));
            }
            Some(b';') => {
                if line.starts_with(b"; CHANGE_LAYER") {
                    lines.push(Line::Layer);
                } else if sample.is_none() {
                    sample = std::str::from_utf8(&line)
                        .ok()
                        .and_then(|line| samples::named(line.trim_end()));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_says_the_same_as_the_story() {
        for sample in samples::all() {
            let plan = read(&sample.content, 1).expect("a sliced file");
            let title = sample.name.trim_end_matches(".gcode.3mf");
            let story = samples::plan(title);
            assert_eq!(plan.course.minutes, story.course.minutes, "{title}");
            assert_eq!(plan.course.layers(), story.course.layers(), "{title}");
            for minute in 0..story.course.minutes {
                let seconds = f64::from(minute) * 60.0;
                let (read, told) = (plan.course.layer(seconds), story.course.layer(seconds));
                assert!(
                    read.abs_diff(told) <= 1,
                    "{title}, minute {minute}: {read} and {told}"
                );
            }
            assert_eq!(plan.parts, story.parts, "{title}");
            assert_eq!(plan.shape, story.shape, "{title}");
            for (read, told) in plan.filaments.iter().zip(&story.filaments) {
                assert_eq!(
                    (read.number, read.side),
                    (told.number, told.side),
                    "{title}"
                );
                assert!((read.grams - told.grams).abs() < 0.1, "{title}");
            }
        }
    }

    #[test]
    fn what_is_no_sliced_file_is_refused() {
        assert_eq!(read(b"G28\n", 1), None);
        let sample = &samples::all()[1];
        assert_eq!(read(&sample.content, 2), None);
        assert_eq!(read(&sample.content[..100_000], 1), None);
    }
}
