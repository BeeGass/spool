//! Numbers the way the pages write them.

use crate::view::{Minutes, Source, Warmth};

/// `220°`, or a dash when the printer has not said it.
pub fn degrees(value: Option<u16>) -> String {
    value.map_or_else(|| "–".to_owned(), |value| format!("{value}°"))
}

/// The small line below a temperature.
pub fn target(warmth: Warmth, chamber: bool) -> String {
    match warmth.target {
        Some(0) if chamber => "not heated".to_owned(),
        Some(0) => "off".to_owned(),
        Some(target) => format!("set {target}"),
        None => String::new(),
    }
}

/// `0 h 40`, `1 h 52`, `3 h 31`. For places that say what it is next to it.
pub fn hours(minutes: Minutes) -> String {
    format!("{} h {:02}", minutes / 60, minutes % 60)
}

/// `48 min`, `1 h 52 min`, `12 h`. For the middle of a sentence.
pub fn duration(minutes: Minutes) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// `4 minutes`, `1 minute`, `2 hours`.
pub fn a_while(minutes: Minutes) -> String {
    match minutes {
        0 => "a moment".to_owned(),
        1 => "1 minute".to_owned(),
        2..=89 => format!("{minutes} minutes"),
        90..=2879 => format!("{} hours", (minutes + 30) / 60),
        _ => format!("{} days", (minutes + 720) / 1440),
    }
}

/// `14.2 MB`, `480 KB`, `1.1 GB`.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        1_000_000..1_000_000_000 => format!("{} MB", tenths(bytes, 1_000_000)),
        _ => format!("{} GB", tenths(bytes, 1_000_000_000)),
    }
}

/// `24 MB`. For videos, about which a tenth says nothing.
pub fn about(bytes: u64) -> String {
    match bytes {
        1_000_000..1_000_000_000 => format!("{} MB", (bytes + 500_000) / 1_000_000),
        _ => size(bytes),
    }
}

/// `8.1 of 9.8 MB`.
pub fn part_of(done: u64, of: u64) -> String {
    if of < 1_000_000 {
        return format!("{} of {} KB", done.div_ceil(1000), of.div_ceil(1000));
    }
    format!(
        "{} of {} MB",
        tenths(done.min(of), 1_000_000),
        tenths(of, 1_000_000)
    )
}

fn tenths(bytes: u64, unit: u64) -> String {
    let tenths = (bytes * 10 + unit / 2) / unit;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// `0.4` from tenths of a millimetre.
pub fn nozzle(tenths: u8) -> String {
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// `0.20 mm` from hundredths of a millimetre.
pub fn layer_height(hundredths: u16) -> String {
    format!("{}.{:02} mm", hundredths / 100, hundredths % 100)
}

/// `0:38`.
pub fn clip(seconds: u16) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// `Slot 2`, `Outside, on the left`.
pub fn source(source: Source) -> String {
    match source {
        Source::Slot(slot) => format!("Slot {slot}"),
        Source::Outside(side) => format!("Outside, on the {}", side.name()),
    }
}

/// The first letter large.
pub fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// The name of a file, without its folder and its ending.
pub fn title(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let name = [".gcode.3mf", ".3mf", ".gcode"]
        .iter()
        .find(|ending| ends_with(name, ending))
        .map_or(name, |ending| &name[..name.len() - ending.len()]);
    let title: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect::<String>()
        .trim()
        .to_owned();
    if title.is_empty() {
        "print".to_owned()
    } else {
        title
    }
}

/// Whether a name has this ending, in small or in large letters.
pub fn ends_with(name: &str, ending: &str) -> bool {
    name.len()
        .checked_sub(ending.len())
        .and_then(|at| name.get(at..))
        .is_some_and(|end| end.eq_ignore_ascii_case(ending))
}

/// Numbers up to ten in letters, as in a sentence.
pub fn number(n: usize) -> String {
    const WORDS: [&str; 11] = [
        "none", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    WORDS
        .get(n)
        .map_or_else(|| n.to_string(), |word| (*word).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_as_on_the_pages() {
        assert_eq!(
            (hours(112), hours(680), hours(40)),
            ("1 h 52".into(), "11 h 20".into(), "0 h 40".into())
        );
        assert_eq!(
            (duration(112), duration(48), duration(720)),
            ("1 h 52 min".into(), "48 min".into(), "12 h".into())
        );
        assert_eq!(
            (size(14_200_000), size(480_000), size(1_073_741_824)),
            ("14.2 MB".into(), "480 KB".into(), "1.1 GB".into())
        );
        assert_eq!(
            (about(23_900_000), about(480_000)),
            ("24 MB".into(), "480 KB".into())
        );
        assert_eq!(part_of(8_100_000, 9_800_000), "8.1 of 9.8 MB");
        assert_eq!(
            (nozzle(4), layer_height(20), clip(38)),
            ("0.4".into(), "0.20 mm".into(), "0:38".into())
        );
        assert_eq!(
            (degrees(Some(220)), degrees(None)),
            ("220°".into(), "–".into())
        );
        assert_eq!(
            (a_while(1), a_while(4), a_while(130)),
            ("1 minute".into(), "4 minutes".into(), "2 hours".into())
        );
        assert_eq!((number(5), number(12)), ("five".into(), "12".into()));
    }
}
