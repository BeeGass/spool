//! The plots of the documents, as SVG. Each is drawn for a light and for a dark page.

use std::fmt::Write as _;

use crate::memory;
use crate::numbers::{Memory, Numbers, capital, said};
use crate::speed::What;

/// The colours of one page. The two for what was measured can be told apart from each other and from both
/// backgrounds, also by somebody who does not see all colours, and nothing depends on them alone.
#[derive(Clone, Copy)]
struct Ink {
    name: &'static str,
    text: &'static str,
    soft: &'static str,
    grid: &'static str,
    base: &'static str,
    /// The way up to a limit.
    track: &'static str,
    measured: &'static str,
    /// The same for a program of somebody else.
    helper: &'static str,
}

const INKS: [Ink; 2] = [
    Ink {
        name: "light",
        text: "#191919",
        soft: "#666666",
        grid: "#e7e7e7",
        base: "#c2c2c2",
        track: "#efefec",
        measured: "#f15a38",
        helper: "#3987e5",
    },
    Ink {
        name: "dark",
        text: "#efefef",
        soft: "#9c9c9c",
        grid: "#303030",
        base: "#474747",
        track: "#22262c",
        measured: "#f15a38",
        helper: "#3987e5",
    },
];

/// What is held against its limit in the plot. The others are in the table: one frame is one frame.
const SPEEDS: [(What, &str); 7] = [
    (What::LastKnown, "Tap on the icon, last known page"),
    (What::Present, "Tap on the icon, present state"),
    (What::Live, "Tap on the icon, live picture"),
    (What::Tab, "Change the tab"),
    (What::File, "Open a file"),
    (What::Report, "From the printer’s report to the page"),
    (What::Behind, "How far the live picture is behind"),
];

/// Everything that can be drawn from what was measured, with the names of the files.
pub fn all(numbers: &Numbers) -> Vec<(String, String)> {
    let mut plots = Vec::new();
    for ink in INKS {
        for (name, plot) in [
            ("speed", speed(numbers, ink)),
            ("weight", weight(numbers, ink)),
            ("memory", memory(&numbers.memory, ink)),
        ] {
            plots.extend(plot.map(|plot| (format!("{name}-{}.svg", ink.name), plot)));
        }
    }
    plots
}

/// A drawing that grows line by line.
struct Drawing {
    ink: Ink,
    width: f64,
    height: f64,
    inside: String,
}

/// Where a text is held.
#[derive(Clone, Copy)]
enum Held {
    Left,
    Right,
    Middle,
}

impl Drawing {
    fn new(ink: Ink, width: f64, height: f64) -> Self {
        Self {
            ink,
            width,
            height,
            inside: String::new(),
        }
    }

    fn add(&mut self, part: std::fmt::Arguments<'_>) {
        // Nothing goes wrong when a text is written into another one.
        self.inside.write_fmt(part).unwrap_or_default();
        self.inside.push('\n');
    }

    /// `y` is where the letters stand.
    fn text(&mut self, at: (f64, f64), held: Held, class: &str, text: &str) {
        let anchor = match held {
            Held::Left => "",
            Held::Right => r#" text-anchor="end""#,
            Held::Middle => r#" text-anchor="middle""#,
        };
        let (x, y) = at;
        self.add(format_args!(
            r#"<text x="{x:.1}" y="{y:.1}" class="{class}"{anchor}>{text}</text>"#
        ));
    }

    fn line(&mut self, from: (f64, f64), to: (f64, f64), colour: &str) {
        let ((x1, y1), (x2, y2)) = (from, to);
        self.add(format_args!(
            r#"<path d="M{x1:.1} {y1:.1}L{x2:.1} {y2:.1}" stroke="{colour}" fill="none"/>"#
        ));
    }

    /// Stands on the line at its left, and is round where it ends.
    fn bar(&mut self, at: (f64, f64), size: (f64, f64), colour: &str) {
        const ROUND: f64 = 4.0;
        let ((x, y), (width, height)) = (at, size);
        let round = ROUND.min(width).min(height / 2.0);
        let (across, down) = (width - round, height - 2.0 * round);
        self.add(format_args!(
            r#"<path d="M{x:.1} {y:.1}h{across:.1}a{round:.1} {round:.1} 0 0 1 {round:.1} {round:.1}v{down:.1}a{round:.1} {round:.1} 0 0 1 -{round:.1} {round:.1}h-{across:.1}z" fill="{colour}"/>"#
        ));
    }

    /// The heading, and one line below it.
    fn heading(&mut self, title: &str, below: &str) {
        self.text((0.0, 16.0), Held::Left, "t", title);
        self.text((0.0, 36.0), Held::Left, "s", below);
    }

    /// `says` is for somebody who cannot see it.
    fn done(self, says: &str) -> String {
        let Self {
            ink,
            width,
            height,
            inside,
        } = self;
        let (text, soft) = (ink.text, ink.soft);
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:.0} {height:.0}" width="{width:.0}" height="{height:.0}" role="img" aria-label="{says}">
<style>text{{font:13px system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;fill:{text}}}.t{{font-size:15px;font-weight:600}}.s,.n{{fill:{soft}}}.b{{font-weight:600}}.n,.b{{font-variant-numeric:tabular-nums}}</style>
{inside}</svg>
"#
        )
    }
}

/// Each bar runs on a track that ends at its own limit, so one look tells how much is left. The slower one of
/// the folded and the unfolded phone counts.
fn speed(numbers: &Numbers, ink: Ink) -> Option<String> {
    const ROW: f64 = 34.0;
    const TOP: f64 = 62.0;
    const TRACK: (f64, f64) = (300.0, 380.0);
    const THICK: f64 = 12.0;
    let rows = SPEEDS.into_iter().filter_map(|(what, name)| {
        let [folded, unfolded] = numbers.both(what)?;
        Some((name, what, folded.max(unfolded), what.at_most()?))
    });
    let rows: Vec<_> = rows.collect();
    if rows.is_empty() {
        return None;
    }
    let height = TOP + ROW * rows.len() as f64;
    let mut drawing = Drawing::new(ink, 840.0, height);
    drawing.heading(
        "How fast the app answers",
        "In a browser that is slowed down to a quarter of its speed. Each grey track ends at the limit.",
    );
    let (left, long) = TRACK;
    let mut says = "How fast the app answers.".to_owned();
    for (row, (name, what, value, most)) in rows.into_iter().enumerate() {
        let middle = TOP + ROW * (row as f64 + 0.5);
        let bar = middle - THICK / 2.0;
        drawing.text((0.0, middle + 4.5), Held::Left, "", name);
        drawing.bar((left, bar), (long, THICK), ink.track);
        let share = (value / most).clamp(0.02, 1.0);
        drawing.bar((left, bar), (long * share, THICK), ink.measured);
        let (is, most) = (said(value, what.unit()), said(most, what.unit()));
        let right = left + long + 14.0;
        drawing.add(format_args!(
            r#"<text x="{right:.1}" y="{:.1}" class="b">{is}<tspan class="n" font-weight="400"> of {most}</tspan></text>"#,
            middle + 4.5
        ));
        write!(says, " {}: {is} of {most}.", capital(name)).unwrap_or_default();
    }
    drawing.line((left, TOP), (left, height), ink.base);
    Some(drawing.done(&says))
}

fn kilobytes(bytes: u64) -> String {
    format!("{:.0} KB", bytes as f64 / 1000.0)
}

/// What comes over the air at the first visit.
fn weight(numbers: &Numbers, ink: Ink) -> Option<String> {
    const ROW: f64 = 34.0;
    const TOP: f64 = 62.0;
    const LEFT: f64 = 124.0;
    const LONG: f64 = 220.0;
    const THICK: f64 = 14.0;
    let parts = numbers.weight.parts();
    let largest = parts.iter().map(|(_, bytes)| *bytes).max()?;
    if largest == 0 {
        return None;
    }
    let height = TOP + ROW * parts.len() as f64;
    let mut drawing = Drawing::new(ink, 410.0, height);
    let total = kilobytes(numbers.weight.total());
    drawing.heading(
        "What a phone loads, once",
        &format!("{total} altogether, compressed. Then it stays on the phone."),
    );
    let mut says = format!("What a phone loads once, {total} altogether.");
    for (row, (name, bytes)) in parts.into_iter().enumerate() {
        let middle = TOP + ROW * (row as f64 + 0.5);
        let width = (LONG * bytes as f64 / largest as f64).max(2.0);
        drawing.text((0.0, middle + 4.5), Held::Left, "", name);
        drawing.bar((LEFT, middle - THICK / 2.0), (width, THICK), ink.measured);
        let bytes = kilobytes(bytes);
        drawing.text((LEFT + width + 9.0, middle + 4.5), Held::Left, "b", &bytes);
        write!(says, " {name}: {bytes}.").unwrap_or_default();
    }
    drawing.line((LEFT, TOP), (LEFT, height), ink.base);
    Some(drawing.done(&says))
}

/// One hour of a print, minute by minute.
fn memory(memory: &Memory, ink: Ink) -> Option<String> {
    const PLOT: (f64, f64, f64, f64) = (28.0, 62.0, 282.0, 142.0);
    const STEP: f64 = 10.0;
    let (left, top, wide, high) = PLOT;
    let ceiling = memory::AT_MOST;
    let y = |megabytes: f64| top + high * (1.0 - megabytes / ceiling);
    let mut drawing = Drawing::new(ink, 410.0, 232.0);
    drawing.heading(
        "Memory on the server",
        "Megabytes in one hour of a print, while two phones watch",
    );
    let mut line = 0.0;
    while line <= ceiling {
        let (at, colour) = (y(line), if line == 0.0 { ink.base } else { ink.grid });
        drawing.line((left, at), (left + wide, at), colour);
        drawing.text(
            (left - 8.0, at + 4.5),
            Held::Right,
            "n",
            &format!("{line:.0}"),
        );
        line += STEP;
    }
    for minute in [0.0, 20.0, 40.0, 60.0] {
        let held = if minute == 0.0 {
            Held::Left
        } else {
            Held::Middle
        };
        let text = if minute == 0.0 {
            "0 min".to_owned()
        } else {
            format!("{minute:.0}")
        };
        let across = left + wide * minute / 60.0;
        drawing.text((across, top + high + 20.0), held, "n", &text);
    }
    let mut says = "Memory on the server during one hour of a print with two phones.".to_owned();
    for (name, values, colour) in [
        ("go2rtc", &memory.go2rtc, ink.helper),
        ("SPOOL", &memory.spool, ink.measured),
    ] {
        let last = values.last().copied()?;
        let step = wide / values.len().saturating_sub(1).max(1) as f64;
        let mut way = String::new();
        for (minute, megabytes) in values.iter().enumerate() {
            let how = if minute == 0 { 'M' } else { 'L' };
            let across = left + step * minute as f64;
            write!(way, "{how}{across:.1} {:.1}", y(*megabytes)).unwrap_or_default();
        }
        drawing.add(format_args!(
            r#"<path d="{way}" fill="none" stroke="{colour}" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>"#
        ));
        let (right, at) = (left + wide, y(last));
        drawing.add(format_args!(
            r#"<circle cx="{right:.1}" cy="{at:.1}" r="4" fill="{colour}"/>"#
        ));
        drawing.add(format_args!(
            r#"<text x="{:.1}" y="{:.1}" class="b">{last:.0} MB<tspan class="n" font-weight="400"> {name}</tspan></text>"#,
            right + 10.0,
            at + 4.5
        ));
        let most = values.iter().copied().fold(0.0, f64::max);
        write!(
            says,
            " {name}: {last:.0} MB at the end, at most {most:.0} MB."
        )
        .unwrap_or_default();
    }
    Some(drawing.done(&says))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::numbers::{FOLDED, UNFOLDED, Weight};

    fn numbers() -> Numbers {
        let screen = |known| BTreeMap::from([(What::LastKnown, known), (What::Down, 1.0)]);
        Numbers {
            speed: BTreeMap::from([
                (FOLDED.to_owned(), screen(210.0)),
                (UNFOLDED.to_owned(), screen(240.0)),
            ]),
            weight: Weight {
                program: 273_000,
                fonts: 44_000,
                ..Weight::default()
            },
            memory: Memory {
                spool: vec![12.0, 15.4, 15.2],
                go2rtc: vec![22.0, 24.9, 23.1],
                ..Memory::default()
            },
        }
    }

    #[test]
    fn nothing_is_drawn_of_what_nobody_has_measured() {
        assert!(all(&Numbers::default()).is_empty());
        let names: Vec<String> = all(&numbers()).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names.len(), 6);
        assert!(names.contains(&"speed-dark.svg".to_owned()));
    }

    #[test]
    fn the_slower_screen_counts_and_fills_its_part_of_the_track() {
        let plot = speed(&numbers(), INKS[0]).expect("there are numbers");
        assert!(plot.contains("240 ms") && plot.contains(" of 300 ms"));
        // Four fifths of 380, without the round end.
        assert!(plot.contains("h300.0a4.0"), "{plot}");
        assert!(!plot.contains("frame"));
    }

    #[test]
    fn a_page_without_pictures_still_has_the_numbers() {
        let plot = weight(&numbers(), INKS[1]).expect("there are numbers");
        assert!(plot.contains(
            r#"aria-label="What a phone loads once, 317 KB altogether. Program: 273 KB."#
        ));
        let plot = memory(&numbers().memory, INKS[1]).expect("there are numbers");
        assert!(plot.contains("SPOOL: 15 MB at the end, at most 15 MB."));
        assert!(plot.contains("go2rtc: 23 MB at the end, at most 25 MB."));
    }
}
