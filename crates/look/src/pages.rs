//! Every state of every page, opened on every screen of the phone: it takes a picture of each and checks the
//! rules that all pages have to keep.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use pretend::{Habits, Scene};
use serde_json::Value;
use spool_core::time::Timestamp;
use spool_core::view::Source;
use tokio::sync::Mutex;

use crate::Trouble;
use crate::chrome::{Chrome, Screen, Tab};
use spool_demo::{Evening, House, Plan, Story, at};

/// The rules, as a script that says what is wrong.
pub const RULES: &str = include_str!("rules.js");

pub const SCREENS: [Screen; 6] = [
    Screen {
        name: "cover",
        width: 443,
        height: 946,
        below: 24,
        is_folded: false,
    },
    // With Android's larger display size, and what its own bar at the top leaves.
    Screen {
        name: "small",
        width: 411,
        height: 875,
        below: 24,
        is_folded: false,
    },
    Screen {
        name: "open",
        width: 852,
        height: 883,
        below: 24,
        is_folded: false,
    },
    Screen {
        name: "open-small",
        width: 852,
        height: 839,
        below: 24,
        is_folded: false,
    },
    Screen {
        name: "side",
        width: 994,
        height: 443,
        below: 0,
        is_folded: false,
    },
    Screen {
        name: "table",
        width: 883,
        height: 852,
        below: 24,
        is_folded: true,
    },
];

pub const LOOKS: [&str; 2] = ["dark", "daylight"];

/// What happens after a page was opened.
#[derive(Clone, Copy)]
enum Step {
    GoTo(Scene),
    /// So many minutes pass at once.
    Skip(u64),
    Habit(fn(&mut Habits)),
    TakeOut(Source),
    /// The printer has no filament box. What was in slot 1 hangs outside.
    WithoutBox,
    SwitchOff,
    Alarm,
    StopService,
    /// From now on the net takes only so many bytes in a second.
    Slow(u32),
    /// Until this is so in the page.
    Until(&'static str),
    /// Taps on what has this name.
    Tap(&'static str),
    /// Any other script.
    Run(&'static str),
}

/// One state of one page.
pub struct Case {
    pub name: &'static str,
    route: &'static str,
    evening: Evening,
    steps: Vec<Step>,
    /// Steps that are taken again on every screen, because what they show goes away by itself.
    each: Vec<Step>,
    /// Only these screens have such a page. Empty for all.
    screens: &'static [&'static str],
    /// It may be longer than the screen, because it is a list.
    scrolls: bool,
    /// The browser writes down by itself what the service has refused, and every try to reach it that failed.
    complains: bool,
}

fn case(name: &'static str, route: &'static str, now: Timestamp, scene: Scene) -> Case {
    let evening = Evening {
        story: Story::Trophy,
        now,
        scene,
        is_new: false,
        guarded: true,
    };
    Case {
        name,
        route,
        evening,
        steps: Vec::new(),
        each: Vec::new(),
        screens: &[],
        scrolls: false,
        complains: false,
    }
}

impl Case {
    fn story(mut self, story: Story) -> Self {
        self.evening.story = story;
        self
    }

    fn before_setup(mut self) -> Self {
        self.evening.is_new = true;
        self
    }

    /// On a computer without the guard.
    fn unguarded(mut self) -> Self {
        self.evening.guarded = false;
        self
    }

    fn then(mut self, steps: impl IntoIterator<Item = Step>) -> Self {
        self.steps.extend(steps);
        self
    }

    /// A tap on a key that is locked, and the notice that says why.
    fn asks_why(mut self, key: &'static str) -> Self {
        self.each.push(Step::Tap(key));
        self
    }

    fn on(mut self, screens: &'static [&'static str]) -> Self {
        self.screens = screens;
        self
    }

    fn scrolls(mut self) -> Self {
        self.scrolls = true;
        self
    }

    fn complains(mut self) -> Self {
        self.complains = true;
        self
    }

    /// Whether everything has to be in reach at once. The cover on its side is too low for that.
    fn has_to_fit(&self, screen: &str) -> bool {
        !self.scrolls && screen != "side"
    }

    fn is_on(&self, screen: &str) -> bool {
        self.screens.is_empty() || self.screens.contains(&screen)
    }

    /// What the phone's own clock shows. New York is five hours behind Greenwich in winter.
    fn clock(&self) -> String {
        let minutes = (self.evening.now.seconds() / 60 - 5 * 60).rem_euclid(24 * 60);
        format!("{}:{:02}", minutes / 60, minutes % 60)
    }
}

/// The screens of the folded phone.
const FOLDED: &[&str] = &["cover", "small"];

/// Everything on the page Connect the printer is done.
pub const GREEN: &str =
    "document.querySelectorAll('.tab[data-on] .check[data-is=done]').length === 5";

/// The server has said what the password is.
const HAS_PASSWORD: &str =
    "look.find('Show the Wi-Fi password')?.matches(':not([aria-disabled=true])')";

/// What the printer made of software shows as its access code and its serial number.
const TYPES: &str = "['12345678', '20P9AA000000001'].forEach((text, at) => {
  const line = document.querySelectorAll('.tab[data-on] .input')[at];
  line.value = text;
  line.dispatchEvent(new Event('input', { bubbles: true }));
})";

/// The same, with its address before them.
pub const TYPES_WHERE: &str = "['127.0.0.1', '12345678', '20P9AA000000001'].forEach((text, at) => {
  const line = document.querySelectorAll('.tab[data-on] .input')[at];
  line.value = text;
  line.dispatchEvent(new Event('input', { bubbles: true }));
})";

/// The service has said that it wants to know where the printer is.
pub const ASKS_WHERE: &str = "document.querySelectorAll('.tab[data-on] .input').length === 3";

/// The alarm is in the log. The browser has not drawn a line that is far below, so its `innerText` is empty.
const WRITTEN: &str = "document.querySelector('.tab[data-on] .diary .event .title')?.textContent === 'Wi-Fi switched off'";

/// What got past the first wall is among the latest tries.
const TRIED: &str = "document.querySelector('.tab[data-on] .stops .event .title')?.textContent === 'Your home network'";

/// Another app has shared a file of 6.3 MB with this one. `static/sw.js` would put it there and open the page.
const SHARES: &str = "(async () => {
  const cache = await caches.open('shared');
  const file = new Blob([new Uint8Array(6300000)]);
  await cache.put('/shared', new Response(file, { headers: { 'X-Name': 'phone-stand.gcode.3mf' } }));
  location.href = '/files/add?shared=1';
})()";

/// Looks for a file that is not there.
const SEARCHES: &str = "(() => {
  const line = document.querySelector('.search input');
  line.value = 'gear';
  line.dispatchEvent(new Event('input', { bubbles: true }));
})()";

/// The first part of the shared file is there already.
const UNDER_WAY: &str = "/^(0\\.[1-9]|[1-6]\\.\\d) of 6\\.3 MB/.test(document.querySelector('.arriving .scale')?.getAttribute('aria-label'))";

/// The service has read the shared file, and there is nothing in it.
const REFUSED: &str =
    "document.querySelector('.adds .notice')?.innerText.includes('can’t be read')";

/// Print offers the file again that has not started.
const NOT_STARTED: &str = "document.querySelector('.new .label')?.textContent === 'Not started'";

/// The app has heard that there is no filament box, and speaks of none of its slots any more.
const NO_BOX: &str = "document.body.innerText.includes('No filament box') && !document.body.innerText.includes('Slot ')";

/// All but the cover on its side, which has only two keys next to the picture.
const UPRIGHT: &[&str] = &["cover", "small", "open", "open-small", "table"];

/// What a page shows when the state is there.
const fn face(name: &'static str) -> &'static str {
    // One text for each, because a script is put together only once.
    name
}

/// All states. The names begin with their tab.
pub fn cases() -> Vec<Case> {
    use Step::*;
    let evening = at(0, 21, 7);
    let ready = at(0, 22, 7);
    let finished = face("document.querySelector('[data-face=finished]')");
    let gone = face("document.querySelector('[data-face=gone]')");
    vec![
        case("print-printing", "/", evening, Scene::Printing),
        case("print-paused", "/", evening, Scene::Printing).then([
            GoTo(Scene::Paused),
            Until("document.querySelector('.state')?.innerText.includes('Paused')"),
        ]),
        case("print-speed", "/", evening, Scene::Printing)
            .on(FOLDED)
            .then([Tap("Speed")]),
        case("print-stop", "/", evening, Scene::Printing)
            .on(UPRIGHT)
            .then([Tap("Stop")]),
        case("print-parts", "/", at(0, 14, 27), Scene::Parts).story(Story::Clips),
        case("print-skip", "/print/parts", at(0, 14, 27), Scene::Parts)
            .story(Story::Clips)
            .then([Tap("Part 4")]),
        case("print-picture", "/print/picture", evening, Scene::Printing),
        case("print-look", "/", at(0, 21, 14), Scene::Look),
        case("print-look-parts", "/", at(0, 14, 29), Scene::LookParts).story(Story::Clips),
        case("print-ran-out", "/", at(0, 14, 41), Scene::RanOut).story(Story::Clips),
        case("print-preparing", "/", at(0, 22, 12), Scene::Preparing),
        case("print-finished", "/", at(0, 21, 37), Scene::Printing).then([
            Skip(1),
            GoTo(Scene::Finished),
            Until(finished),
        ]),
        case("print-stopped", "/", evening, Scene::Printing).then([
            GoTo(Scene::Stopped),
            Until("document.querySelector('.state')?.innerText.includes('Stopped')"),
        ]),
        case("print-ready", "/", ready, Scene::Ready),
        case("print-first-day", "/", ready, Scene::Ready).story(Story::FirstDay),
        // The file breaks off on its way to the printer.
        case("print-not-started", "/files", ready, Scene::Ready).then([
            Habit(|habits| habits.cut_transfer_after = Some(2_000_000)),
            Run("look.open('hinge-bracket')"),
            Tap("The bed is clear"),
            Until("look.find('Start print')?.ariaDisabled !== 'true'"),
            Tap("Start print"),
            Until(NOT_STARTED),
        ]),
        case("print-no-answer", "/", evening, Scene::Printing).then([
            SwitchOff,
            Skip(1),
            Until(gone),
            Skip(3),
        ]),
        case("print-no-answer-unguarded", "/", evening, Scene::Printing)
            .unguarded()
            .then([SwitchOff, Skip(1), Until(gone), Skip(3)]),
        case("print-no-connection", "/", evening, Scene::Printing)
            .then([StopService, Until(gone)])
            .complains(),
        case("print-wifi-off", "/", evening, Scene::Printing).then([Alarm, Until(gone)]),
        case("print-notice", "/", at(0, 14, 41), Scene::RanOut)
            .story(Story::Clips)
            .on(UPRIGHT)
            .asks_why("Resume"),
        case("files-prints", "/files", ready, Scene::Ready).scrolls(),
        case("files-nothing-found", "/files", ready, Scene::Ready).then([
            Run(SEARCHES),
            Until("document.body.innerText.includes('No file is called “gear”')"),
        ]),
        case("files-first-day", "/files", ready, Scene::Ready).story(Story::FirstDay),
        case("files-start", "/files", ready, Scene::Ready)
            .then([Run("look.open('hinge-bracket')")]),
        case("files-spools", "/files", ready, Scene::Ready)
            .then([Run("look.open('hinge-bracket')"), Tap("PLA Basic black")]),
        case("files-delete", "/files", ready, Scene::Ready)
            .then([Run("look.open('hinge-bracket')"), Tap("Delete this file")]),
        case("files-without-box", "/files", ready, Scene::Ready)
            .then([WithoutBox, Run("look.open('hinge-bracket')")]),
        case("files-add", "/files/add", ready, Scene::Ready).scrolls(),
        // It has to be under way until the last picture is taken, also on a computer that is busy. This way it
        // takes a minute and three quarters. A slower rate later on would not change what is already going.
        case("files-arriving", "/files/add", ready, Scene::Ready)
            .then([Slow(60_000), Run(SHARES), Until(UNDER_WAY)])
            .scrolls(),
        case("files-refused", "/files/add", ready, Scene::Ready)
            .then([Run(SHARES), Until(REFUSED)])
            .scrolls()
            .complains(),
        case("files-timelapses", "/files/timelapses", ready, Scene::Ready).scrolls(),
        case("files-video", "/files/timelapses", ready, Scene::Ready)
            .then([
                Tap("cable-clip"),
                Tap("Play"),
                Until("document.querySelector('.player[data-playing]')"),
            ])
            .scrolls(),
        case("files-notice", "/files", ready, Scene::Ready)
            .then([Run("look.open('hinge-bracket')")])
            .asks_why("Start print"),
        case("filament-printing", "/filament", evening, Scene::Printing),
        case("filament-ready", "/filament", ready, Scene::Ready),
        case(
            "filament-chip",
            "/filament/slot/2",
            evening,
            Scene::Printing,
        ),
        case("filament-form", "/filament/slot/3", ready, Scene::Ready),
        case(
            "filament-outside",
            "/filament/outside/right",
            ready,
            Scene::Ready,
        ),
        case("filament-without-box", "/filament", ready, Scene::Ready)
            .then([WithoutBox, Until(NO_BOX)]),
        case(
            "filament-loading",
            "/filament/loading",
            ready,
            Scene::Loading,
        ),
        case("filament-stuck", "/filament/loading", ready, Scene::Stuck),
        case("filament-asks", "/filament/loading", ready, Scene::Asks),
        case(
            "filament-dry",
            "/filament/drying",
            at(0, 22, 20),
            Scene::Ready,
        )
        .story(Story::Dry),
        case(
            "filament-drying",
            "/filament/drying",
            at(0, 23, 0),
            Scene::Drying,
        )
        .story(Story::Dry),
        case("filament-notice", "/filament", evening, Scene::Printing).asks_why("Unload"),
        case(
            "filament-dry-notice",
            "/filament/drying",
            at(0, 22, 20),
            Scene::Ready,
        )
        .asks_why("Start drying"),
        case("control-heat", "/control", ready, Scene::Ready),
        case(
            "control-heat-printing",
            "/control",
            evening,
            Scene::Printing,
        ),
        case("control-air", "/control/air", ready, Scene::Ready),
        case("control-move", "/control/move", ready, Scene::Ready),
        case(
            "control-move-locked",
            "/control/move",
            evening,
            Scene::Printing,
        ),
        case("control-notice", "/control/move", evening, Scene::Printing).asks_why("Back"),
        case("log", "/log", at(0, 22, 10), Scene::Preparing).scrolls(),
        case("log-unguarded", "/log", at(0, 22, 10), Scene::Preparing)
            .unguarded()
            .scrolls(),
        case(
            "log-stopped",
            "/log/stopped",
            at(0, 22, 10),
            Scene::Preparing,
        ),
        case(
            "log-stopped-after",
            "/log/stopped",
            evening,
            Scene::Printing,
        )
        .then([Alarm, Until(TRIED)])
        .scrolls(),
        case("log-settings", "/log/settings", ready, Scene::Ready).scrolls(),
        case("log-wifi-off", "/log", evening, Scene::Printing)
            .then([Alarm, Until(WRITTEN)])
            .scrolls(),
        case("first-start", "/", ready, Scene::Ready)
            .story(Story::FirstDay)
            .before_setup(),
        case("first-start-password", "/", ready, Scene::Ready)
            .story(Story::FirstDay)
            .before_setup()
            .then([Until(HAS_PASSWORD), Tap("Show the Wi-Fi password")]),
        case("first-start-typed", "/", ready, Scene::Ready)
            .story(Story::FirstDay)
            .before_setup()
            .then([Run(TYPES), Until(GREEN)]),
        case("first-start-again", "/first-start", ready, Scene::Ready).then([Until(GREEN)]),
        case("first-start-unguarded", "/", ready, Scene::Ready)
            .story(Story::FirstDay)
            .before_setup()
            .unguarded()
            .then([Until(ASKS_WHERE)]),
        case("first-start-unguarded-typed", "/", ready, Scene::Ready)
            .story(Story::FirstDay)
            .before_setup()
            .unguarded()
            .then([Until(ASKS_WHERE), Run(TYPES_WHERE), Until(GREEN)]),
        case("print-took-out", "/", at(0, 14, 41), Scene::RanOut)
            .story(Story::Clips)
            .then([
                TakeOut(Source::Slot(1)),
                Habit(|habits| habits.door_open = true),
            ]),
    ]
}

/// How the phone is set up.
#[derive(Clone, Debug)]
pub struct Setup {
    /// Pixels of a picture for each one of the page.
    pub sharp: f64,
    /// Android's language. It decides between 21:34 and 9:34 PM.
    pub locale: String,
    /// The size of the letters, in percent of the usual one.
    pub letters: u32,
    /// The browser takes so many times longer for everything.
    pub slower: f64,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            sharp: 2.0,
            locale: "en-GB".into(),
            letters: USUAL,
            slower: 1.0,
        }
    }
}

/// The usual size of the letters.
const USUAL: u32 = 100;

/// Which states, screens and looks somebody wants to see.
#[derive(Clone, Debug, Default)]
pub struct Wanted {
    pub only: Vec<String>,
    pub screens: Vec<String>,
    pub looks: Vec<String>,
    /// Where the pictures go.
    pub out: PathBuf,
    pub setup: Setup,
    /// So many states at the same time.
    pub at_once: usize,
}

pub fn is_wanted(list: &[String], name: &str) -> bool {
    list.is_empty() || list.iter().any(|part| name.starts_with(part.as_str()))
}

/// Works through a list, so many at the same time. The answer is everything that was wrong.
pub async fn share_out<T, F>(
    mut list: Vec<T>,
    at_once: usize,
    work: impl Fn(T) -> F + Clone + Send + 'static,
) -> Result<Vec<String>, Trouble>
where
    T: Send + 'static,
    F: Future<Output = Vec<String>> + Send,
{
    list.reverse();
    let list = Arc::new(Mutex::new(list));
    let workers: Vec<_> = (0..at_once.max(1))
        .map(|_| {
            let (list, work) = (Arc::clone(&list), work.clone());
            tokio::spawn(async move {
                let mut wrong = Vec::new();
                loop {
                    let Some(next) = list.lock().await.pop() else {
                        return wrong;
                    };
                    wrong.extend(work(next).await);
                }
            })
        })
        .collect();
    let mut wrong = Vec::new();
    for worker in workers {
        wrong.extend(worker.await.map_err(|_| Trouble::Ended)?);
    }
    Ok(wrong)
}

/// Opens them all. The answer says what is wrong with them, one line each.
pub async fn check(
    plan: &Plan,
    chrome: Arc<Chrome>,
    wanted: Wanted,
) -> Result<Vec<String>, Trouble> {
    let mut cases = cases();
    cases.retain(|case| is_wanted(&wanted.only, case.name));
    let list = cases.into_iter().map(|case| (case, wanted.clone()));
    show_all(plan, chrome, list.collect(), wanted.at_once).await
}

/// One page on one screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shot {
    pub case: &'static str,
    pub screen: &'static str,
}

impl Shot {
    /// The name of its picture, in this look.
    pub fn file(self, look: &str) -> String {
        format!("{}.{}.{look}.png", self.case, self.screen)
    }

    /// What the phone's own clock shows there.
    pub fn clock(self) -> Option<String> {
        let case = cases().into_iter().find(|case| case.name == self.case)?;
        case.is_on(self.screen).then(|| case.clock())
    }
}

/// Opens exactly these, in both looks, and leaves their pictures where they are wanted. The answer says what
/// is wrong with them.
pub async fn shoot(
    plan: &Plan,
    chrome: Arc<Chrome>,
    shots: &[Shot],
    wanted: &Wanted,
) -> Result<Vec<String>, Trouble> {
    let list = cases().into_iter().filter_map(|case| {
        let screens = shots.iter().filter(|shot| shot.case == case.name);
        let screens: Vec<String> = screens.map(|shot| shot.screen.to_owned()).collect();
        let wanted = Wanted {
            screens,
            ..wanted.clone()
        };
        (!wanted.screens.is_empty()).then_some((case, wanted))
    });
    show_all(plan, chrome, list.collect(), wanted.at_once).await
}

async fn show_all(
    plan: &Plan,
    chrome: Arc<Chrome>,
    list: Vec<(Case, Wanted)>,
    at_once: usize,
) -> Result<Vec<String>, Trouble> {
    let plan = plan.clone();
    share_out(list, at_once, move |(case, wanted)| {
        let (plan, chrome) = (plan.clone(), Arc::clone(&chrome));
        async move {
            let shown = show(&plan, &chrome, &case, &wanted).await;
            shown.unwrap_or_else(|why| vec![format!("{}: {why}", case.name)])
        }
    })
    .await
}

async fn show(
    plan: &Plan,
    chrome: &Chrome,
    case: &Case,
    wanted: &Wanted,
) -> Result<Vec<String>, Trouble> {
    let screens: Vec<Screen> = SCREENS
        .into_iter()
        .filter(|screen| {
            wanted.screens.is_empty() || wanted.screens.iter().any(|name| name == screen.name)
        })
        .filter(|screen| case.is_on(screen.name))
        .collect();
    let Some(first) = screens.first().copied() else {
        return Ok(Vec::new());
    };
    fs::create_dir_all(&wanted.out)?;
    let mut house = House::start(plan, case.evening).await?;
    let tab = chrome.tab().await?;
    let setup = &wanted.setup;
    let result = async {
        begin(&tab, first, setup, RULES).await?;
        tab.open(&format!("{}{}", house.address(), case.route))
            .await?;
        tab.until("window.look?.is_ready()").await?;
        for step in &case.steps {
            take(&mut house, &tab, *step).await?;
        }
        let mut wrong = Vec::new();
        for screen in &screens {
            tab.screen(*screen, setup.sharp).await?;
            for look in LOOKS
                .into_iter()
                .filter(|look| is_wanted(&wanted.looks, look))
            {
                tab.run(&format!("document.documentElement.dataset.look = '{look}'"))
                    .await?;
                for step in &case.each {
                    take(&mut house, &tab, *step).await?;
                }
                tab.run("look.settle()").await?;
                let picture = tab.picture().await?;
                let name = format!("{}.{}.{look}", case.name, screen.name);
                fs::write(wanted.out.join(format!("{name}.png")), picture)?;
                let usual = setup.letters <= USUAL;
                let fits = usual && case.has_to_fit(screen.name);
                let found = tab.run(&format!("look.check({fits}, {usual})")).await?;
                let found = found
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str);
                wrong.extend(found.map(|what| format!("{name}: {what}")));
            }
        }
        let complaints = tab.complaints().into_iter();
        if !case.complains {
            wrong.extend(complaints.map(|what| format!("{}: {what}", case.name)));
        }
        Ok(wrong)
    }
    .await;
    if result.is_err() {
        // What it looked like helps to understand why.
        if let Ok(picture) = tab.picture().await {
            fs::write(
                wanted.out.join(format!("{}.failed.png", case.name)),
                picture,
            )?;
        }
    }
    let closed = tab.close().await;
    house.end().await?;
    // What went wrong first explains the rest.
    result.and_then(|wrong| closed.map(|()| wrong))
}

/// Makes a tab into the phone of the example. The script runs in every page, before anything of its own.
pub async fn begin(tab: &Tab, screen: Screen, setup: &Setup, script: &str) -> Result<(), Trouble> {
    use serde_json::json;
    let zone = json!({"timezoneId": "America/New_York"});
    tab.call("Emulation.setTimezoneOverride", zone).await?;
    let locale = json!({"locale": setup.locale});
    tab.call("Emulation.setLocaleOverride", locale).await?;
    let scale = json!({"scale": f64::from(setup.letters) / f64::from(USUAL)});
    tab.call("Emulation.setEmulatedOSTextScale", scale).await?;
    let script = json!({"source": script});
    tab.call("Page.addScriptToEvaluateOnNewDocument", script)
        .await?;
    let slower = json!({"rate": setup.slower});
    tab.call("Emulation.setCPUThrottlingRate", slower).await?;
    tab.screen(screen, setup.sharp).await
}

async fn take(house: &mut House, tab: &Tab, step: Step) -> Result<(), Trouble> {
    match step {
        Step::GoTo(scene) => house.printer.go_to(scene),
        Step::Skip(minutes) => house.skip(minutes)?,
        Step::Habit(change) => house.printer.habits(change),
        Step::TakeOut(at) => house.printer.take_out(at),
        Step::WithoutBox => house.printer.without_box(),
        Step::SwitchOff => house.printer.switch_off(),
        Step::Alarm => house.alarm()?,
        Step::StopService => house.stop_service().await?,
        Step::Slow(rate) => tab.net(0, Some(rate)).await?,
        Step::Until(what) => tab.until(what).await?,
        Step::Tap(name) => {
            tab.until(&format!("look.find({name:?})")).await?;
            tab.run(&format!("look.find({name:?}).click()")).await?;
        }
        Step::Run(script) => {
            tab.run(script).await?;
        }
    }
    Ok(())
}
