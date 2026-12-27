//! What was measured, as the documents tell it: it is kept in `docs/assets/numbers.json`, and the tables are made
//! of it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Trouble;
use crate::speed::{Unit, What};

/// The phone folded and unfolded, by the names of the screens that are measured.
pub const FOLDED: &str = "small";
pub const UNFOLDED: &str = "open";

pub type Speeds = BTreeMap<String, BTreeMap<What, f64>>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Numbers {
    /// For each screen that was measured.
    pub speed: Speeds,
    pub weight: Weight,
    pub memory: Memory,
}

/// Bytes on the way to the phone, packed as they are sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weight {
    pub program: u64,
    pub fonts: u64,
    pub icons: u64,
    pub styles: u64,
    /// The page itself, its scripts, and what tells Android how to install it.
    pub rest: u64,
}

/// What the programs have in memory during one hour of a print, in megabytes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// Where it was measured.
    pub on: String,
    /// The service before anybody has opened the app.
    pub alone: f64,
    /// The service after every minute.
    pub spool: Vec<f64>,
    /// The program that passes on the camera's picture while somebody watches.
    pub go2rtc: Vec<f64>,
}

impl Numbers {
    /// Nothing at all if nobody has measured anything yet.
    pub fn read(folder: &Path) -> Result<Self, Trouble> {
        match fs::read(file(folder)) {
            Ok(text) => Ok(serde_json::from_slice(&text).map_err(io::Error::from)?),
            Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(why) => Err(why.into()),
        }
    }

    pub fn write(&self, folder: &Path) -> Result<(), Trouble> {
        let mut text = serde_json::to_string_pretty(self).map_err(io::Error::from)?;
        text.push('\n');
        fs::create_dir_all(folder)?;
        Ok(fs::write(file(folder), text)?)
    }

    /// Both screens for one thing, the folded one first.
    pub fn both(&self, what: What) -> Option<[f64; 2]> {
        let one = |screen: &str| self.speed.get(screen)?.get(&what).copied();
        Some([one(FOLDED)?, one(UNFOLDED)?])
    }

    /// The table of all speeds, in Markdown.
    pub fn speeds(&self) -> String {
        let mut table =
            "| What was measured | Folded | Unfolded | At most |\n| --- | --: | --: | --: |\n"
                .to_owned();
        for what in What::ALL {
            if let Some([folded, unfolded]) = self.both(what) {
                let [folded, unfolded] = [folded, unfolded].map(|value| said(value, what.unit()));
                let most = what
                    .at_most()
                    .map_or_else(|| "no limit".to_owned(), |most| said(most, what.unit()));
                let name = capital(what.name());
                // Nothing goes wrong when a text is written into another one.
                writeln!(table, "| {name} | {folded} | {unfolded} | {most} |").unwrap_or_default();
            }
        }
        table
    }
}

impl Weight {
    /// Weighs what `cargo pack` has made.
    pub fn of(pages: &Path) -> Result<Self, Trouble> {
        let mut weight = Self::default();
        for folder in [pages.to_owned(), pages.join("a")] {
            for entry in fs::read_dir(folder)? {
                let path = entry?.path();
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if name.ends_with(".br") || path.is_dir() {
                    continue;
                }
                // The packed one goes over the net, if there is one.
                let packed = PathBuf::from(format!("{}.br", path.display()));
                let bytes = fs::metadata(if packed.exists() { &packed } else { &path })?.len();
                let part = match path.extension().and_then(|kind| kind.to_str()) {
                    Some("wasm") => &mut weight.program,
                    Some("woff2") => &mut weight.fonts,
                    Some("png" | "svg") => &mut weight.icons,
                    Some("css") => &mut weight.styles,
                    _ => &mut weight.rest,
                };
                *part += bytes;
            }
        }
        Ok(weight)
    }

    pub fn parts(self) -> [(&'static str, u64); 5] {
        [
            ("Program", self.program),
            ("Fonts", self.fonts),
            ("Icons", self.icons),
            ("Styles", self.styles),
            ("Page and scripts", self.rest),
        ]
    }

    pub fn total(self) -> u64 {
        self.parts().into_iter().map(|(_, bytes)| bytes).sum()
    }
}

fn file(folder: &Path) -> PathBuf {
    folder.join("numbers.json")
}

/// A value with its unit.
pub fn said(value: f64, unit: Unit) -> String {
    match unit {
        Unit::Milliseconds => format!("{value:.0} ms"),
        Unit::Frames if value == 1.0 => "1 frame".to_owned(),
        Unit::Frames => format!("{value:.0} frames"),
        Unit::Places if value == 0.0 => "none".to_owned(),
        Unit::Places => format!("{value:.0}"),
    }
}

/// Begins a sentence.
pub fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// Puts a table between `<!-- numbers:name -->` and the next `<!-- /numbers -->`. `None` if a document has no
/// such place.
pub fn fill_in(document: &str, name: &str, table: &str) -> Option<String> {
    let begin = format!("<!-- numbers:{name} -->\n");
    let (before, rest) = document.split_once(&begin)?;
    let (_, after) = rest.split_once("<!-- /numbers -->")?;
    Some(format!(
        "{before}{begin}\n{table}\n<!-- /numbers -->{after}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers() -> Numbers {
        let screen = |tab, moved| BTreeMap::from([(What::Tab, tab), (What::Moved, moved)]);
        Numbers {
            speed: BTreeMap::from([
                (FOLDED.to_owned(), screen(34.0, 0.0)),
                (UNFOLDED.to_owned(), screen(40.0, 0.0)),
            ]),
            ..Numbers::default()
        }
    }

    #[test]
    fn what_was_measured_is_read_again_as_it_was() -> Result<(), Trouble> {
        let folder = tempfile::tempdir()?;
        assert_eq!(Numbers::read(folder.path())?, Numbers::default());
        numbers().write(folder.path())?;
        assert_eq!(Numbers::read(folder.path())?, numbers());
        Ok(())
    }

    #[test]
    fn a_table_has_only_what_was_measured() {
        let table = numbers().speeds();
        let lines: Vec<&str> = table.lines().skip(2).collect();
        assert_eq!(
            lines,
            [
                "| Changing the tab, the slowest of ten | 34 ms | 40 ms | 50 ms |",
                "| Parts of the page that have moved by themselves | none | none | none |",
            ]
        );
    }

    #[test]
    fn a_table_takes_the_place_of_the_last_one() {
        let document = "a\n<!-- numbers:speed -->\nold\n<!-- /numbers -->\nb\n";
        let once = fill_in(document, "speed", "| 1 |\n").expect("it has the place");
        assert_eq!(
            once,
            "a\n<!-- numbers:speed -->\n\n| 1 |\n\n<!-- /numbers -->\nb\n"
        );
        assert_eq!(fill_in(&once, "speed", "| 1 |\n").as_deref(), Some(&*once));
        assert_eq!(fill_in(document, "weight", ""), None);
    }

    #[test]
    fn the_packed_file_is_what_a_phone_loads() -> Result<(), Trouble> {
        let folder = tempfile::tempdir()?;
        let put = |name: &str, size: usize| fs::write(folder.path().join(name), vec![0; size]);
        fs::create_dir(folder.path().join("a"))?;
        put("index.html", 50)?;
        put("index.html.br", 5)?;
        put("a/app.wasm", 900)?;
        put("a/app.wasm.br", 300)?;
        put("a/inter.woff2", 40)?;
        let weight = Weight::of(folder.path())?;
        assert_eq!((weight.program, weight.fonts, weight.rest), (300, 40, 5));
        assert_eq!(weight.total(), 345);
        Ok(())
    }
}
