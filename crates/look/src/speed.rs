//! How fast the app opens and answers. It is measured in a browser that is slowed down to a quarter of its
//! speed, and held against the numbers in docs/explanation/speed-and-feel.md.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pretend::Scene;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tempfile::TempDir;
use tokio::time::sleep;

use crate::Trouble;
use crate::chrome::{Chrome, Point, Screen, Tab};
use crate::numbers::{FOLDED, Speeds, UNFOLDED};
use crate::pages::{SCREENS, Setup, begin};
use spool_demo::{Evening, House, Plan, Story, at};

/// Runs in the page before anything of its own.
const SCRIPT: &str = include_str!("speed.js");

/// The browser takes so many times longer for everything. That is slower than the phone.
const SLOWER: f64 = 4.0;

/// So many milliseconds the service seems to be away while a key is tried, which must not wait for it.
const FAR_AWAY: u32 = 400;

/// A page without anything in it, which takes the place of the app.
const NOTHING: &str = "about:blank";

/// Between the moment when the page begins to watch, and what it watches for.
const HEAD_START: Duration = Duration::from_millis(100);

/// After a page was opened, before the next one is.
const REST: Duration = Duration::from_millis(300);

const TABS: [&str; 5] = ["Files", "Filament", "Control", "Log", "Print"];
const FILES: [&str; 2] = ["cable-clip", "spiral-vase"];

#[derive(Clone, Debug)]
pub struct Wanted {
    /// Empty for the folded and the open phone.
    pub screens: Vec<String>,
    pub rounds: u32,
}

/// Something that is measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum What {
    FirstVisit,
    LastKnown,
    Present,
    Live,
    Down,
    Answer,
    Tab,
    File,
    Report,
    Behind,
    Work,
    Moved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Milliseconds,
    Frames,
    Places,
}

impl What {
    pub const ALL: [Self; 12] = [
        Self::FirstVisit,
        Self::LastKnown,
        Self::Present,
        Self::Live,
        Self::Down,
        Self::Answer,
        Self::Tab,
        Self::File,
        Self::Report,
        Self::Behind,
        Self::Work,
        Self::Moved,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FirstVisit => "the first visit ever, until there is a page",
            Self::LastKnown => "from the icon to the last known page",
            Self::Present => "from the icon to the present state",
            Self::Live => "from the icon to the live picture, with the camera asleep",
            Self::Down => "from the touch until the key is down",
            Self::Answer => "from lifting the finger to \"Pausing\"",
            Self::Tab => "changing the tab, the slowest of ten",
            Self::File => "opening a file, the slowest of four",
            Self::Report => "from a report of the printer to the page",
            Self::Behind => "how far the live picture is behind",
            Self::Work => "the longest work that held the page up later",
            Self::Moved => "parts of the page that have moved by themselves",
        }
    }

    pub fn unit(self) -> Unit {
        match self {
            Self::Down | Self::Answer => Unit::Frames,
            Self::Moved => Unit::Places,
            Self::FirstVisit
            | Self::LastKnown
            | Self::Present
            | Self::Live
            | Self::Tab
            | Self::File
            | Self::Report
            | Self::Behind
            | Self::Work => Unit::Milliseconds,
        }
    }

    /// What docs/explanation/speed-and-feel.md promises.
    pub fn at_most(self) -> Option<f64> {
        match self {
            Self::FirstVisit => None,
            Self::LastKnown => Some(300.0),
            Self::Present => Some(500.0),
            Self::Live | Self::Behind => Some(1000.0),
            Self::Down | Self::Answer => Some(1.0),
            Self::Tab | Self::File | Self::Work => Some(50.0),
            Self::Report => Some(100.0),
            Self::Moved => Some(0.0),
        }
    }

    /// What counts of several rounds. A computer that had something else to do for a moment must not spoil a
    /// time. But something that moves only now and then is wrong too.
    fn of(self, mut values: Vec<f64>) -> Option<f64> {
        values.sort_by(f64::total_cmp);
        match self {
            Self::Moved => values.last().copied(),
            _ => values.get(values.len() / 2).copied(),
        }
    }
}

/// One line of the answer.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Line {
    what: What,
    value: f64,
}

impl Line {
    fn is_kept(self) -> bool {
        self.what.at_most().is_none_or(|most| self.value <= most)
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let unit = match self.what.unit() {
            Unit::Milliseconds => " ms",
            Unit::Frames => " fr",
            Unit::Places => "   ",
        };
        write!(f, "  {:<58}{:>5.0}{unit}", self.what.name(), self.value)?;
        if let Some(most) = self.what.at_most() {
            write!(f, "  of {most}")?;
        }
        if !self.is_kept() {
            write!(f, "  TOO MUCH")?;
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
struct Round {
    numbers: Vec<(What, f64)>,
    /// What helps to find the reason for a bad number.
    notes: Vec<String>,
}

fn number(value: &Value) -> Result<f64, Trouble> {
    let number = value.as_f64();
    number.ok_or_else(|| Trouble::Browser(format!("this should be a number: {value}")))
}

/// Milliseconds since 1970, as the page counts them.
fn milliseconds(time: SystemTime) -> f64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    since.as_secs_f64() * 1000.0
}

/// Prints what it finds. The answer has all of it, and whether every promise is kept.
pub async fn measure(
    plan: &Plan,
    chrome: &Path,
    wanted: &Wanted,
) -> Result<(Speeds, bool), Trouble> {
    let mut all_kept = true;
    let mut speeds = Speeds::new();
    let usual = [FOLDED.to_owned(), UNFOLDED.to_owned()];
    let names = if wanted.screens.is_empty() {
        &usual[..]
    } else {
        &wanted.screens
    };
    // One after the other: they would take the computer away from each other.
    for screen in SCREENS
        .into_iter()
        .filter(|screen| names.iter().any(|name| name == screen.name))
    {
        let mut rounds = Vec::new();
        for _ in 0..wanted.rounds.max(1) {
            rounds.push(round(plan, chrome, screen).await?);
        }
        println!("{}, {} x {}", screen.name, screen.width, screen.height);
        let mut found = BTreeMap::new();
        for what in What::ALL {
            let values = rounds.iter().flat_map(|round| &round.numbers);
            let values = values
                .filter(|(of, _)| *of == what)
                .map(|(_, value)| *value);
            if let Some(value) = what.of(values.collect()) {
                let line = Line { what, value };
                all_kept &= line.is_kept();
                println!("{line}");
                found.insert(what, value.round());
            }
        }
        speeds.insert(screen.name.to_owned(), found);
        let mut notes: Vec<String> = rounds.into_iter().flat_map(|round| round.notes).collect();
        notes.sort();
        notes.dedup();
        for note in notes {
            println!("    {note}");
        }
    }
    Ok((speeds, all_kept))
}

async fn round(plan: &Plan, chrome: &Path, screen: Screen) -> Result<Round, Trouble> {
    let evening = Evening {
        story: Story::Trophy,
        now: at(0, 21, 7),
        scene: Scene::Printing,
        is_new: false,
        guarded: true,
    };
    let house = House::start(plan, evening).await?;
    let mut round = Round::default();
    let result = round.take(&house, chrome, screen).await;
    house.end().await?;
    result.map(|()| round)
}

/// The phone, with what it has kept the last time.
async fn phone(program: &Path, kept: TempDir, screen: Screen) -> Result<(Chrome, Tab), Trouble> {
    let chrome = Chrome::start_with(program, kept).await?;
    let tab = chrome.usual_tab().await?;
    let setup = Setup {
        slower: SLOWER,
        ..Setup::default()
    };
    begin(&tab, screen, &setup, SCRIPT).await?;
    Ok((chrome, tab))
}

impl Round {
    fn add(&mut self, what: What, value: f64) {
        self.numbers.push((what, value));
    }

    async fn take(&mut self, house: &House, chrome: &Path, screen: Screen) -> Result<(), Trouble> {
        // The first visit brings the app onto the phone. The log has no picture, so the camera sleeps on.
        let (browser, tab) = phone(chrome, tempfile::tempdir()?, screen).await?;
        open(&tab, &format!("{}/log", house.address())).await?;
        let any = tab.run("speed.start.any").await?;
        self.add(What::FirstVisit, number(&any["at"])?);
        tab.run("speed.is_installed()").await?;
        sleep(Duration::from_secs(1)).await;
        self.noted(&tab, "at the first visit").await?;
        open(&tab, NOTHING).await?;
        let kept = browser.close().await?;

        // Something happens while the app is closed.
        house.printer.go_to(Scene::Paused);
        // A real camera has its picture ready.
        house.printer.prepare_picture().await?;
        sleep(Duration::from_secs(1)).await;

        // Now somebody taps the icon. This browser has to begin from what is on the phone.
        let (browser, tab) = phone(chrome, kept, screen).await?;
        open(&tab, &house.address()).await?;
        for (what, when) in [
            (What::LastKnown, "known"),
            (What::Present, "present"),
            (What::Live, "live"),
        ] {
            let seen = tab.run(&format!("speed.start.{when}")).await?;
            self.add(what, number(&seen["at"])?);
        }
        sleep(Duration::from_secs(1)).await;

        self.report(house, &tab).await?;
        self.behind(house, &tab).await?;
        self.tabs(&tab).await?;
        self.files(&tab).await?;
        self.key(&tab).await?;
        let longest = self.noted(&tab, "later").await?;
        self.add(What::Work, longest);
        browser.end().await
    }

    /// The printer goes on.
    async fn report(&mut self, house: &House, tab: &Tab) -> Result<(), Trouble> {
        let goes_on = async {
            sleep(HEAD_START).await;
            let at = milliseconds(SystemTime::now());
            house.printer.go_to(Scene::Printing);
            at
        };
        let seen = tab.run("speed.first(() => speed.state() === 'Printing')");
        let (seen, at) = tokio::join!(seen, goes_on);
        self.add(What::Report, number(&seen?["clock"])? - at);
        Ok(())
    }

    /// The light goes off, and the room gets dark in the picture.
    async fn behind(&mut self, house: &House, tab: &Tab) -> Result<(), Trouble> {
        let switches = async {
            sleep(HEAD_START).await;
            tap(tab, "Light").await
        };
        let (seen, switched) = tokio::join!(tab.run("speed.darkens()"), switches);
        switched?;
        let sent = house.printer.picture_changed();
        let sent = sent.ok_or_else(|| Trouble::Browser("the picture is dark by itself".into()))?;
        self.add(What::Behind, number(&seen?)? - milliseconds(sent));
        Ok(())
    }

    /// Every tab twice, because at its first time it may still have something to do.
    async fn tabs(&mut self, tab: &Tab) -> Result<(), Trouble> {
        let mut slowest = 0.0_f64;
        for name in TABS.into_iter().chain(TABS) {
            slowest = slowest.max(opens(tab, name, "opens").await?);
        }
        self.add(What::Tab, slowest);
        Ok(())
    }

    /// The same with files, and back to the list after each of them.
    async fn files(&mut self, tab: &Tab) -> Result<(), Trouble> {
        opens(tab, "Files", "opens").await?;
        let mut slowest = 0.0_f64;
        for name in FILES.into_iter().chain(FILES) {
            slowest = slowest.max(opens(tab, name, "shows").await?);
            tab.run("history.back()").await?;
            sleep(REST).await;
        }
        self.add(What::File, slowest);
        opens(tab, "Print", "opens").await?;
        Ok(())
    }

    /// What a finger does to a key, with a service that is far away.
    async fn key(&mut self, tab: &Tab) -> Result<(), Trouble> {
        tab.net(FAR_AWAY, None).await?;
        let place = place(tab, "Pause").await?;
        for (what, watches, touch) in [
            (What::Down, "speed.sinks('Pause')", Some(place)),
            (What::Answer, "speed.becomes('Pause', 'Pausing')", None),
        ] {
            let touches = async {
                sleep(HEAD_START).await;
                finger(tab, touch).await
            };
            let (seen, touched) = tokio::join!(tab.run(watches), touches);
            touched?;
            self.add(what, number(&seen?["frames"])?);
        }
        tab.net(0, None).await?;
        tab.run("speed.first(() => speed.state() === 'Paused')")
            .await?;
        sleep(Duration::from_secs(1)).await;
        Ok(())
    }

    /// Takes over what the page has noted about itself. The answer is its longest piece of work.
    async fn noted(&mut self, tab: &Tab, when: &str) -> Result<f64, Trouble> {
        let mut longest = 0.0_f64;
        for work in tab
            .run("speed.work()")
            .await?
            .as_array()
            .into_iter()
            .flatten()
        {
            let (begin, time) = (number(&work[0])?, number(&work[1])?);
            longest = longest.max(time);
            self.notes
                .push(format!("{time:.0} ms of work {when}, after {begin:.0} ms"));
        }
        let moved = tab.run("speed.moved").await?;
        let moved: Vec<&str> = moved
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        self.add(What::Moved, moved.len() as f64);
        self.notes.extend(
            moved
                .into_iter()
                .map(|part| format!("moved {when}: {part}")),
        );
        Ok(longest)
    }
}

/// Opens an address, and comes back when the new page has taken the place of the old one.
async fn open(tab: &Tab, address: &str) -> Result<(), Trouble> {
    tab.open(address).await?;
    tab.until(&format!("location.href.startsWith({address:?})"))
        .await
}

async fn place(tab: &Tab, name: &str) -> Result<Point, Trouble> {
    let place = tab.run(&format!("speed.place({name:?})")).await?;
    Ok((number(&place[0])?, number(&place[1])?))
}

/// A finger lies on this place, or on none any more.
async fn finger(tab: &Tab, at: Option<Point>) -> Result<(), Trouble> {
    match at {
        Some(at) => tab.touch("touchStart", &[at]).await,
        None => tab.touch("touchEnd", &[]).await,
    }
}

async fn tap(tab: &Tab, name: &str) -> Result<(), Trouble> {
    let place = place(tab, name).await?;
    finger(tab, Some(place)).await?;
    sleep(Duration::from_millis(60)).await;
    finger(tab, None).await
}

/// Taps on something that opens a page, and tells how many milliseconds later it is there.
async fn opens(tab: &Tab, name: &str, how: &str) -> Result<f64, Trouble> {
    let taps = async {
        sleep(HEAD_START).await;
        tap(tab, name).await
    };
    let watches = format!("speed.{how}({name:?})");
    let (opened, tapped) = tokio::join!(tab.run(&watches), taps);
    tapped?;
    sleep(REST).await;
    number(&opened?["time"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_slow_round_does_not_count_but_one_movement_does() {
        assert_eq!(What::Tab.of(vec![90.0, 20.0, 30.0]), Some(30.0));
        assert_eq!(What::Moved.of(vec![0.0, 2.0, 0.0]), Some(2.0));
        assert_eq!(What::Tab.of(Vec::new()), None);
    }

    #[test]
    fn a_line_says_whether_the_promise_is_kept() {
        let line = |what, value| Line { what, value };
        assert!(line(What::Tab, 50.0).is_kept());
        assert!(!line(What::Tab, 50.4).is_kept());
        assert!(line(What::FirstVisit, 9000.0).is_kept());
        assert!(!line(What::Moved, 1.0).is_kept());
        assert_eq!(
            line(What::Report, 140.0).to_string(),
            "  from a report of the printer to the page                    140 ms  of 100  TOO MUCH"
        );
    }
}
