//! Draws the pictures of the documents: real pages of the app in the frame of a phone, and what was measured. They
//! are made again whenever a page has changed, so they never show something that is not there.

use std::fmt::Write as _;
use std::fs;
use std::path::{MAIN_SEPARATOR, Path};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use spool_demo::Plan;

use crate::Trouble;
use crate::chrome::{Chrome, Screen};
use crate::numbers::{Numbers, Weight, fill_in};
use crate::pages::{LOOKS, SCREENS, Shot, Wanted, is_wanted, shoot};
use crate::plots;

const STYLES: &str = include_str!("draw.css");
const ICON: &str = include_str!("../../app/static/icons/icon.svg");
const FONTS: [(u32, &[u8]); 2] = [
    (
        400,
        include_bytes!("../../app/static/fonts/inter-400.woff2"),
    ),
    (
        600,
        include_bytes!("../../app/static/fonts/inter-600.woff2"),
    ),
];

/// Reception, Wi-Fi and battery, as Android shows them.
const SIGNS: &str = r#"<span class="signs"><svg viewBox="0 0 18 15"><path d="M9 14.4.7 4.1a13.4 13.4 0 0 1 16.6 0Z"/></svg><svg viewBox="0 0 15 15"><path d="M15 .6V14.4H1.2Z"/></svg><svg viewBox="0 0 9 15"><path d="M3 .6h3v1.5h1.6c.5 0 .9.4.9.9v10.5c0 .5-.4.9-.9.9H1.4a.9.9 0 0 1-.9-.9V3c0-.5.4-.9.9-.9H3Z"/></svg></span>"#;

/// Pixels of a picture for each one of a board, so that it is sharp on every screen.
const SHARP: f64 = 2.0;

/// The document whose tables come from the numbers, seen from the folder with the pictures.
const TABLES: &str = "../explanation/speed-and-feel.md";

/// A phone on a board: what it shows, where its upper left corner is, and how large one pixel of its page gets.
#[derive(Clone, Copy, Debug)]
struct Phone {
    shot: Shot,
    left: f64,
    top: f64,
    size: f64,
}

const fn phone(case: &'static str, screen: &'static str, left: f64, top: f64, size: f64) -> Phone {
    Phone {
        shot: Shot { case, screen },
        left,
        top,
        size,
    }
}

/// One picture: `<name>-dark.webp` and `<name>-light.webp`. What lies around the phones is transparent.
struct Board {
    name: &'static str,
    width: u32,
    height: u32,
    phones: &'static [Phone],
}

/// The phone is as high unfolded as it is folded, but there a pixel of a page is larger.
const BOARDS: [Board; 7] = [
    Board {
        name: "hero",
        width: 1020,
        height: 740,
        phones: &[
            phone("print-printing", "open-small", 14.0, 10.0, 0.753),
            phone("log", "cover", 698.0, 10.0, 0.671),
        ],
    },
    Board {
        name: "pages",
        width: 1020,
        height: 736,
        phones: &[
            phone("files-start", "cover", 14.0, 10.0, 0.665),
            phone("filament-printing", "cover", 355.0, 10.0, 0.665),
            phone("control-heat", "cover", 696.0, 10.0, 0.665),
        ],
    },
    Board {
        name: "trouble",
        width: 1020,
        height: 736,
        phones: &[
            phone("print-look", "cover", 14.0, 10.0, 0.665),
            phone("print-ran-out", "cover", 355.0, 10.0, 0.665),
            phone("print-wifi-off", "cover", 696.0, 10.0, 0.665),
        ],
    },
    Board {
        name: "held",
        width: 1020,
        height: 520,
        phones: &[
            phone("print-printing", "table", 80.0, 14.0, 0.5),
            phone("print-picture", "side", 590.0, 130.0, 0.41),
        ],
    },
    Board {
        name: "start",
        width: 780,
        height: 850,
        phones: &[phone("files-start", "open-small", 14.0, 10.0, 0.86)],
    },
    Board {
        name: "log",
        width: 780,
        height: 850,
        phones: &[phone("log", "open-small", 14.0, 10.0, 0.86)],
    },
    Board {
        name: "connect",
        width: 780,
        height: 850,
        phones: &[phone("first-start-typed", "open-small", 14.0, 10.0, 0.86)],
    },
];

/// The card for other websites. GitHub wants it as a PNG of this size.
const CARD: Board = Board {
    name: "social",
    width: 1280,
    height: 640,
    phones: &[phone("print-printing", "cover", 812.0, 54.0, 0.82)],
};

const WORDS: &str = "<h1>SPOOL</h1><h2>Secure Printer Operations, Off-Line</h2>\
<p>A private console for a Bambu Lab 3D printer, on your own hardware, with an app for your phone.</p>";

impl Phone {
    fn html(self, folder: &Path, look: &str) -> Result<String, Trouble> {
        let Phone {
            shot,
            left,
            top,
            size,
        } = self;
        let unknown = || Trouble::Usage(format!("there is no page {}", shot.file(look)));
        let clock = shot.clock().ok_or_else(unknown)?;
        let screen = SCREENS
            .into_iter()
            .find(|screen| screen.name == shot.screen);
        let Screen {
            name,
            width,
            is_folded,
            ..
        } = screen.ok_or_else(unknown)?;
        let page = format!(
            r#"<img src="{}" width="{width}" alt="">"#,
            address(&folder.join(shot.file(look)))
        );
        let inside = if is_folded {
            format!(
                r#"<div class="body up"><div class="glass">{page}</div></div><div class="body down"><div class="glass">{page}<i class="pill"></i></div></div>"#
            )
        } else {
            let status = format!(r#"<div class="status">{clock}{SIGNS}</div>"#);
            // Lying on its side, the picture has the whole glass.
            let (status, pill) = match name {
                "side" => ("", ""),
                _ => (&*status, r#"<i class="pill"></i>"#),
            };
            let crease = match name {
                "open-small" => r#"<i class="crease"></i>"#,
                _ => "",
            };
            format!(
                r#"<div class="body"><div class="glass">{status}{page}<i class="hole"></i>{crease}{pill}</div></div>"#
            )
        };
        Ok(format!(
            r#"<div class="phone {name}" style="--left:{left}px;--top:{top}px;--size:{size}">{inside}</div>"#,
            left = left / size,
            top = top / size,
        ))
    }
}

impl Board {
    fn html(&self, folder: &Path, look: &str, before: &str) -> Result<String, Trouble> {
        let mut fonts = String::new();
        for (weight, font) in FONTS {
            let font = STANDARD.encode(font);
            write!(
                fonts,
                "@font-face{{font-family:Inter;font-weight:{weight};src:url(data:font/woff2;base64,{font})}}"
            )
            .unwrap_or_default();
        }
        let phones = self.phones.iter();
        let phones: Result<String, Trouble> =
            phones.map(|phone| phone.html(folder, look)).collect();
        Ok(format!(
            r#"<!doctype html><html data-look="{look}"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><style>{fonts}{STYLES}</style><body>{before}{}"#,
            phones?
        ))
    }

    /// `kind` is what Chrome calls the kind of the picture.
    async fn take(
        &self,
        chrome: &Chrome,
        folder: &Path,
        html: &str,
        kind: &str,
    ) -> Result<Vec<u8>, Trouble> {
        let file = folder.join("board.html");
        fs::write(&file, html)?;
        let tab = chrome.tab().await?;
        let screen = Screen {
            name: self.name,
            width: self.width,
            height: self.height,
            below: 0,
            is_folded: false,
        };
        tab.screen(screen, SHARP).await?;
        tab.open(&address(&file)).await?;
        tab.until("document.readyState === 'complete' && document.images.length > 0")
            .await?;
        tab.run("Promise.all([document.fonts.ready, ...[...document.images].map((one) => one.decode())]).then(() => 0)")
            .await?;
        let picture = tab.picture_as(kind).await?;
        tab.close().await?;
        Ok(picture)
    }
}

/// A file as Chrome opens it. On Windows its path begins with the letter of a disk.
fn address(file: &Path) -> String {
    let path = file.display().to_string().replace(MAIN_SEPARATOR, "/");
    let slash = if path.starts_with('/') { "" } else { "/" };
    format!("file://{slash}{path}")
}

/// The name of a look in the name of a file, as GitHub calls it.
fn theme(look: &str) -> &str {
    match look {
        "daylight" => "light",
        other => other,
    }
}

/// Puts everything into the folder `out` of what is wanted. The answer says what is wrong with the pages, and
/// then there are no pictures: one of a mistake helps nobody.
pub async fn draw(
    plan: &Plan,
    chrome: Arc<Chrome>,
    wanted: &Wanted,
) -> Result<Vec<String>, Trouble> {
    fs::create_dir_all(&wanted.out)?;
    let boards: Vec<&Board> = BOARDS
        .iter()
        .filter(|board| is_wanted(&wanted.only, board.name))
        .collect();
    let has_card = is_wanted(&wanted.only, CARD.name);
    let work = tempfile::tempdir()?;
    let shots: Vec<Shot> = boards
        .iter()
        .copied()
        .chain(has_card.then_some(&CARD))
        .flat_map(|board| board.phones)
        .map(|phone| phone.shot)
        .collect();
    let pages = Wanted {
        out: work.path().to_owned(),
        ..wanted.clone()
    };
    let wrong = shoot(plan, Arc::clone(&chrome), &shots, &pages).await?;
    if !wrong.is_empty() {
        return Ok(wrong);
    }
    for board in boards {
        for look in LOOKS {
            let html = board.html(work.path(), look, "")?;
            let picture = board.take(&chrome, work.path(), &html, "webp").await?;
            keep(
                wanted,
                &format!("{}-{}.webp", board.name, theme(look)),
                &picture,
            )?;
        }
    }
    if has_card {
        let html = CARD.html(work.path(), LOOKS[0], &format!("{ICON}{WORDS}"))?;
        let html = html.replace("<body>", r#"<body class="card">"#);
        let picture = CARD.take(&chrome, work.path(), &html, "png").await?;
        keep(wanted, &format!("{}.png", CARD.name), &picture)?;
    }
    plot(plan, wanted)?;
    Ok(Vec::new())
}

/// Everything that is made of numbers alone.
fn plot(plan: &Plan, wanted: &Wanted) -> Result<(), Trouble> {
    let mut numbers = Numbers::read(&wanted.out)?;
    numbers.weight = Weight::of(&plan.pages)?;
    numbers.write(&wanted.out)?;
    for (name, plot) in plots::all(&numbers) {
        if is_wanted(&wanted.only, &name) {
            keep(wanted, &name, plot.as_bytes())?;
        }
    }
    let path = wanted.out.join(TABLES);
    if let Ok(document) = fs::read_to_string(&path)
        && let Some(filled) = fill_in(&document, "speed", numbers.speeds().trim_end())
        && filled != document
    {
        fs::write(&path, filled)?;
    }
    Ok(())
}

fn keep(wanted: &Wanted, name: &str, content: &[u8]) -> Result<(), Trouble> {
    fs::write(wanted.out.join(name), content)?;
    println!("{:>9}  {name}", content.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_on_a_board_is_there() {
        let folder = Path::new("/nowhere");
        for board in BOARDS.iter().chain([&CARD]) {
            for look in LOOKS {
                let html = board.html(folder, look, "");
                assert!(html.is_ok_and(|html| html.contains("file:///nowhere/")));
            }
        }
        let gone = phone("print-printing", "nowhere", 0.0, 0.0, 1.0);
        assert!(gone.html(folder, "dark").is_err());
    }

    #[test]
    fn the_phone_shows_the_time_of_its_page() {
        let shot = |case, screen| Shot { case, screen }.clock();
        assert_eq!(shot("print-printing", "cover").as_deref(), Some("21:07"));
        assert_eq!(shot("print-ran-out", "cover").as_deref(), Some("14:41"));
        assert_eq!(shot("print-stop", "side"), None);
    }
}
