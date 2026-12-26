//! Checks the pages in Chrome, with a printer made of software and the example evening of the documents.
//!
//! - `look pages` opens every page in Chrome, takes a picture of each, and checks the rules for all pages.
//! - `look speed` measures how fast the app opens and answers.
//! - `look touch` uses it with fingers.

mod chrome;
mod pages;
mod speed;
mod touch;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use lexopt::prelude::*;
use spool_demo::{Plan, Programs, Things};
use spool_server::Logins;

use chrome::Chrome;
use pages::Wanted;

const HELP: &str = "\
Checks the pages of SPOOL in Chrome, with a printer made of software. `cargo pack` has to come first.

cargo look pages  [--out <folder>] [--only <page>]… [--screen <name>]… [--in <look>]…
                  [--letters <100>] [--locale <en-GB>] [--sharp <2>] [--at-once <3>]
cargo look speed  [--screen <name>]… [--rounds <3>]
cargo look touch  [--only <play>]… [--screen <name>]… [--at-once <3>] [--slower <1>]

  --pages    what `cargo pack` has made, if it is not in target/app
  --texts    the printer's own texts
  --photo    a photo for the camera
  --out      where the pictures go, target/look
  --only     only pages, or plays, whose names begin with this
  --screen   cover, small, open, open-small, side or table
  --in       dark or daylight
  --letters  their size in percent of the usual one, as somebody can set it on the phone
  --locale   Android's language: en-US has 9:34 PM in place of 21:34
  --slower   the browser takes so many times longer for everything
  --rounds   how often everything is measured. The middle one counts
  --go2rtc, --ffmpeg, --chrome   programs that are not on the PATH
";

#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    #[error(transparent)]
    Flags(#[from] lexopt::Error),
    #[error("{0}")]
    Usage(String),
    #[error(transparent)]
    System(#[from] std::io::Error),
    #[error(transparent)]
    Example(#[from] spool_demo::Trouble),
    #[error("Chrome: {0}")]
    Browser(String),
    #[error("something that ran next to it has ended")]
    Ended,
}

enum What {
    Pages(Wanted),
    Speed(speed::Wanted),
    Touch(Wanted),
}

struct Asked {
    what: What,
    chrome: PathBuf,
    programs: Programs,
    pages: PathBuf,
    texts: Option<PathBuf>,
    photo: Option<PathBuf>,
}

fn asked() -> Result<Option<Asked>, Trouble> {
    let program = |variable: &str, usual: &str| {
        std::env::var_os(variable).map_or_else(|| usual.into(), PathBuf::from)
    };
    let usual = if cfg!(target_os = "macos") {
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    } else {
        "chromium"
    };
    let mut chrome = program("CHROME", usual);
    let mut programs = Programs {
        go2rtc: program("GO2RTC", "go2rtc"),
        ffmpeg: program("FFMPEG", "ffmpeg"),
    };
    let mut pages = PathBuf::from("target/app");
    let (mut texts, mut photo) = (None, None);
    let mut wanted = Wanted {
        out: "target/look".into(),
        at_once: 3,
        ..Wanted::default()
    };
    let mut rounds = 3;
    let mut command = None;
    let mut given = lexopt::Parser::from_env();
    while let Some(next) = given.next()? {
        match next {
            Value(name) if command.is_none() => command = Some(name.string()?),
            Long("pages") => pages = given.value()?.into(),
            Long("texts") => texts = Some(given.value()?.into()),
            Long("photo") => photo = Some(given.value()?.into()),
            Long("chrome") => chrome = given.value()?.into(),
            Long("go2rtc") => programs.go2rtc = given.value()?.into(),
            Long("ffmpeg") => programs.ffmpeg = given.value()?.into(),
            Long("out") => wanted.out = given.value()?.into(),
            Long("only") => wanted.only.push(given.value()?.string()?),
            Long("screen") => wanted.screens.push(given.value()?.string()?),
            Long("in") => wanted.looks.push(given.value()?.string()?),
            Long("letters") => wanted.setup.letters = given.value()?.parse()?,
            Long("locale") => wanted.setup.locale = given.value()?.string()?,
            Long("sharp") => wanted.setup.sharp = given.value()?.parse()?,
            Long("slower") => wanted.setup.slower = given.value()?.parse()?,
            Long("at-once") => wanted.at_once = given.value()?.parse()?,
            Long("rounds") => rounds = given.value()?.parse()?,
            Short('h') | Long("help") => return Ok(None),
            other => return Err(other.unexpected().into()),
        }
    }
    let what = match command.as_deref() {
        Some("pages") => What::Pages(wanted),
        Some("speed") => What::Speed(speed::Wanted {
            screens: wanted.screens,
            rounds,
        }),
        Some("touch") => What::Touch(wanted),
        Some(other) => return Err(Trouble::Usage(format!("there is no `look {other}`"))),
        None => return Ok(None),
    };
    Ok(Some(Asked {
        what,
        chrome,
        programs,
        pages,
        texts,
        photo,
    }))
}

async fn run(asked: Asked) -> Result<bool, Trouble> {
    let things = Things::make(&asked.programs.ffmpeg).await?;
    if !things.has_pictures() {
        return Err(Trouble::Usage("ffmpeg is missing".into()));
    }
    let plan = Plan {
        programs: asked.programs,
        pages: asked.pages,
        things,
        texts: asked.texts,
        photo: asked.photo,
        port: 0,
        address: String::new(),
        logins: Logins::Here,
    };
    match asked.what {
        What::Pages(wanted) => {
            let chrome = Arc::new(Chrome::start(&asked.chrome).await?);
            let wrong = pages::check(&plan, Arc::clone(&chrome), wanted).await?;
            tell(&wrong, chrome).await
        }
        What::Speed(wanted) => speed::measure(&plan, &asked.chrome, &wanted).await,
        What::Touch(wanted) => {
            let chrome = Arc::new(Chrome::start(&asked.chrome).await?);
            let wrong = touch::check(&plan, Arc::clone(&chrome), &wanted).await?;
            tell(&wrong, chrome).await
        }
    }
}

/// Says what is wrong, and closes the browser. The answer is whether nothing is.
async fn tell(wrong: &[String], chrome: Arc<Chrome>) -> Result<bool, Trouble> {
    for line in wrong {
        println!("{line}");
    }
    if let Some(chrome) = Arc::into_inner(chrome) {
        chrome.end().await?;
    }
    Ok(wrong.is_empty())
}

#[tokio::main]
async fn main() -> ExitCode {
    let asked = match asked() {
        Ok(Some(asked)) => asked,
        Ok(None) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(why) => {
            eprintln!("{why}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    match run(asked).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
