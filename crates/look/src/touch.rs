//! Uses the app with fingers, the way somebody does who is in a hurry, and says where it did not do what the
//! finger meant.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use pretend::{Scene, samples};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use crate::Trouble;
use crate::chrome::{Chrome, PATIENCE, Point, Screen, Tab};
use crate::pages::{RULES, SCREENS, Wanted, begin, is_wanted, share_out};
use spool_demo::{Evening, House, Plan, Story, at};

const SCRIPT: &str = include_str!("touch.js");

/// So long a finger lies on the glass when it taps.
const TAP: Duration = Duration::from_millis(50);

/// Between two places of a finger that moves.
const STEP: Duration = Duration::from_millis(12);

/// A finger that has stood still for so long has no speed any more.
const REST: Duration = Duration::from_millis(160);

/// Something that follows from a touch may take so long.
const SOON: Duration = Duration::from_secs(2);

/// So long the service and the printer may take together for something larger, such as copying a file.
const LATER: Duration = Duration::from_secs(12);

/// So long the printer rinses a nozzle after filament has come out of it, and a little more.
const RINSED: Duration = Duration::from_secs(40);

/// A notice may stay so long before it goes by itself.
const READ: Duration = Duration::from_secs(12);

/// So much slower everything moves while a finger has to catch it.
const SLOW: f64 = 0.2;

/// Something that somebody does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Play {
    Question,
    InAHurry,
    Caught,
    Notice,
    Waiting,
    Speed,
    Scale,
    Held,
    Picture,
    Part,
    Tabs,
    Files,
    Film,
    Share,
    Start,
    Pause,
    Load,
    Asks,
    Stuck,
    Connect,
}

impl Play {
    const ALL: [Self; 20] = [
        Self::Question,
        Self::InAHurry,
        Self::Caught,
        Self::Notice,
        Self::Waiting,
        Self::Speed,
        Self::Scale,
        Self::Held,
        Self::Picture,
        Self::Part,
        Self::Tabs,
        Self::Files,
        Self::Film,
        Self::Share,
        Self::Start,
        Self::Pause,
        Self::Load,
        Self::Asks,
        Self::Stuck,
        Self::Connect,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Question => "question",
            Self::InAHurry => "in-a-hurry",
            Self::Caught => "caught",
            Self::Notice => "notice",
            Self::Waiting => "waiting",
            Self::Speed => "speed",
            Self::Scale => "scale",
            Self::Held => "held",
            Self::Picture => "picture",
            Self::Part => "part",
            Self::Tabs => "tabs",
            Self::Files => "files",
            Self::Film => "film",
            Self::Share => "share",
            Self::Start => "start",
            Self::Pause => "pause",
            Self::Load => "load",
            Self::Asks => "asks",
            Self::Stuck => "stuck",
            Self::Connect => "connect",
        }
    }

    /// The page on which it begins, and what has happened until then.
    fn begins(self) -> (&'static str, Evening) {
        let prints = Evening {
            story: Story::Trophy,
            now: at(0, 21, 7),
            scene: Scene::Printing,
            is_new: false,
            guarded: true,
        };
        let clips = Evening {
            story: Story::Clips,
            now: at(0, 14, 27),
            scene: Scene::Parts,
            ..prints
        };
        let rests = |scene| Evening {
            now: at(0, 22, 7),
            scene,
            ..prints
        };
        let new = |is_new| Evening {
            story: Story::FirstDay,
            is_new,
            ..rests(Scene::Ready)
        };
        match self {
            Self::Question | Self::InAHurry | Self::Caught | Self::Speed | Self::Pause => {
                ("/", prints)
            }
            Self::Notice => ("/filament", prints),
            Self::Waiting | Self::Scale | Self::Held => ("/control", rests(Scene::Ready)),
            Self::Picture => ("/print/picture", prints),
            Self::Part => ("/print/parts", clips),
            Self::Tabs => ("/", rests(Scene::Ready)),
            Self::Files | Self::Start => ("/files", rests(Scene::Ready)),
            Self::Film => ("/files/timelapses", rests(Scene::Ready)),
            Self::Share => ("/", new(false)),
            Self::Load => ("/filament", rests(Scene::Ready)),
            Self::Asks => ("/filament/loading", rests(Scene::Asks)),
            Self::Stuck => ("/filament/loading", rests(Scene::Stuck)),
            Self::Connect => ("/", new(true)),
        }
    }
}

/// Plays everything. The answer says what went wrong, one line each.
pub async fn check(
    plan: &Plan,
    chrome: Arc<Chrome>,
    wanted: &Wanted,
) -> Result<Vec<String>, Trouble> {
    fs::create_dir_all(&wanted.out)?;
    let usual = ["small".to_owned(), "open".to_owned()];
    let names = if wanted.screens.is_empty() {
        &usual[..]
    } else {
        &wanted.screens
    };
    let screens = SCREENS
        .into_iter()
        .filter(|screen| names.iter().any(|name| name == screen.name));
    let plays: Vec<(Play, Screen)> = screens
        .flat_map(|screen| Play::ALL.map(|play| (play, screen)))
        .filter(|(play, _)| is_wanted(&wanted.only, play.name()))
        .collect();
    let (plan, wanted) = (plan.clone(), wanted.clone());
    share_out(plays, wanted.at_once, move |(play, screen)| {
        let (plan, chrome, wanted) = (plan.clone(), Arc::clone(&chrome), wanted.clone());
        async move {
            let played = hand(&plan, &chrome, play, screen, &wanted).await;
            let wrong = played.unwrap_or_else(|why| vec![why.to_string()]);
            let name = format!("{}.{}", play.name(), screen.name);
            wrong.iter().map(|what| format!("{name}: {what}")).collect()
        }
    })
    .await
}

async fn hand(
    plan: &Plan,
    chrome: &Chrome,
    play: Play,
    screen: Screen,
    wanted: &Wanted,
) -> Result<Vec<String>, Trouble> {
    let (route, evening) = play.begins();
    let house = House::start(plan, evening).await?;
    let tab = chrome.tab().await?;
    let result = async {
        begin(&tab, screen, &wanted.setup, &format!("{RULES}\n{SCRIPT}")).await?;
        tab.open(&format!("{}{route}", house.address())).await?;
        tab.until("window.look?.is_ready()").await?;
        // The other tabs are made in the time after that.
        sleep(Duration::from_secs(1)).await;
        let mut hand = Hand {
            tab: &tab,
            house: &house,
            pictures: wanted.out.join(format!("{}.{}", play.name(), screen.name)),
            rate: 1.0,
            wrong: Vec::new(),
        };
        // What was wrong before it could not go on explains why.
        if let Err(why) = hand.play(play).await {
            hand.dislikes(why.to_string()).await?;
        }
        for complaint in tab.complaints() {
            hand.dislikes(complaint).await?;
        }
        Ok(hand.wrong)
    }
    .await;
    let closed = tab.close().await;
    house.end().await?;
    // What went wrong first explains the rest.
    result.and_then(|wrong| closed.map(|()| wrong))
}

/// The hand of whoever uses the app, and what they did not like.
struct Hand<'a> {
    tab: &'a Tab,
    house: &'a House,
    /// Where pictures of what was wrong go, without their number.
    pictures: PathBuf,
    /// Everything moves at this part of its speed.
    rate: f64,
    wrong: Vec<String>,
}

/// A place so many pixels to the right of another one, and so many below it.
fn from(at: Point, right: f64, down: f64) -> Point {
    (at.0 + right, at.1 + down)
}

impl Hand<'_> {
    async fn play(&mut self, play: Play) -> Result<(), Trouble> {
        match play {
            Play::Question => self.question().await,
            Play::InAHurry => self.in_a_hurry().await,
            Play::Caught => self.caught().await,
            Play::Notice => self.notice().await,
            Play::Waiting => self.waiting().await,
            Play::Speed => self.speed().await,
            Play::Scale => self.scale().await,
            Play::Held => self.held().await,
            Play::Picture => self.picture().await,
            Play::Part => self.part().await,
            Play::Tabs => self.tabs().await,
            Play::Files => self.files().await,
            Play::Film => self.film().await,
            Play::Share => self.share().await,
            Play::Start => self.start().await,
            Play::Pause => self.pause().await,
            Play::Load => self.load().await,
            Play::Asks => self.asks().await,
            Play::Stuck => self.stuck().await,
            Play::Connect => self.connect().await,
        }
    }

    /// A question follows the finger, springs back when it was pulled only a little, and goes with a flick.
    async fn question(&mut self) -> Result<(), Trouble> {
        self.tap("Stop").await?;
        self.soon("the question comes", "touch.panel() === 0")
            .await?;
        let grip = self.point("touch.grip()").await?;
        self.down(grip).await?;
        self.draw(grip, from(grip, 0.0, 3.0), 1).await?;
        self.now(
            "a finger that trembles moves nothing",
            "touch.panel() === 0",
        )
        .await?;
        self.draw(grip, from(grip, 0.0, 80.0), 10).await?;
        self.now(
            "the panel is where the finger is",
            "Math.abs(touch.panel() - 80) < 8",
        )
        .await?;
        self.now("the page behind it gets lighter", "touch.shade() < 0.95")
            .await?;
        sleep(REST).await;
        self.up().await?;
        self.soon("it springs back", "touch.is_open() && touch.panel() === 0")
            .await?;
        self.down(grip).await?;
        self.draw(grip, from(grip, 0.0, -150.0), 10).await?;
        self.now(
            "above its place it gives way less and less",
            "touch.panel() < -10 && touch.panel() > -60",
        )
        .await?;
        sleep(REST).await;
        self.up().await?;
        self.soon("it comes down again", "touch.panel() === 0")
            .await?;
        self.flick(grip, 0.0, 150.0).await?;
        self.soon("a flick closes it", "!touch.is_open()").await?;
        // The browser must not take the flick for a scroll, because a tap would only stop that.
        self.tap("Stop").await?;
        self.soon("a tap right after the flick counts", "touch.is_open()")
            .await?;
        self.tap("Keep printing").await?;
        self.soon("the answer closes it", "!touch.is_open()")
            .await?;
        self.printing().await
    }

    /// Whoever knows the answer does not wait until the panel has arrived.
    async fn in_a_hurry(&mut self) -> Result<(), Trouble> {
        self.slower(SLOW).await?;
        for time in [100, 400, 900] {
            let time = Duration::from_millis(time);
            self.tap("Stop").await?;
            sleep(time).await;
            self.tap("Keep printing").await?;
            self.soon(
                &format!("`Keep printing` works {time:?} after `Stop`"),
                "!touch.is_open()",
            )
            .await?;
            self.tap("Stop").await?;
            sleep(time).await;
            self.tap_at((200.0, 60.0)).await?;
            self.soon(
                &format!("a tap beside the panel closes it {time:?} after `Stop`"),
                "!touch.is_open()",
            )
            .await?;
        }
        self.printing().await
    }

    /// A panel on its way out can be caught. The key that happens to lie under the finger is not meant.
    async fn caught(&mut self) -> Result<(), Trouble> {
        const LEAVING: &str = "touch.is_open() && touch.panel() > 70";
        self.tap("Stop").await?;
        self.soon("the question comes", "touch.panel() === 0")
            .await?;
        self.slower(SLOW).await?;
        // A busy browser can take a short flick for a slow pull. Start the same
        // closing animation with a tap. `question` checks the flick itself.
        self.tap("Keep printing").await?;
        // It goes on for a moment. The key is still on the screen then.
        self.soon("it is on its way out", LEAVING).await?;
        let on_key = self.point("touch.on('Stop the print')").await?;
        self.down(on_key).await?;
        sleep(TAP).await;
        let held = self.number("touch.panel()").await?;
        self.now(
            "no key is pressed",
            "!document.querySelector('dialog [data-down]')",
        )
        .await?;
        sleep(REST).await;
        self.now(
            "it stays under the finger that caught it",
            &format!("Math.abs(touch.panel() - {held}) < 1"),
        )
        .await?;
        self.draw(on_key, from(on_key, 0.0, -held), 12).await?;
        sleep(REST).await;
        self.up().await?;
        self.soon("it is back", "touch.is_open() && touch.panel() === 0")
            .await?;

        self.tap("Keep printing").await?;
        self.soon("it is on its way out again", LEAVING).await?;
        self.tap("Stop the print").await?;
        self.soon("a tap does not hold it up", "!touch.is_open()")
            .await?;
        self.printing().await
    }

    /// A notice that was pushed a little stays for its time, but not longer. It goes when it is pushed away.
    async fn notice(&mut self) -> Result<(), Trouble> {
        const SHOWN: &str = "touch.notice() && touch.pushed() === 0";
        self.tap("Unload").await?;
        self.soon("the notice says why the key is locked", SHOWN)
            .await?;
        let on = self.point("touch.on_notice()").await?;
        self.down(on).await?;
        self.draw(on, from(on, 0.0, 13.0), 4).await?;
        self.now(
            "it is where the finger is",
            "Math.abs(touch.pushed() - 13) < 7",
        )
        .await?;
        sleep(READ).await;
        self.now("it stays as long as it is held", "touch.notice()")
            .await?;
        self.up().await?;
        self.soon("it goes back to its place", SHOWN).await?;
        self.within("it goes by itself", "!touch.notice()", READ)
            .await?;

        self.tap("Unload").await?;
        self.soon("it comes again", SHOWN).await?;
        self.flick(on, 0.0, 75.0).await?;
        self.soon("a flick takes it away", "!touch.notice()")
            .await?;

        self.tap("Unload").await?;
        self.soon("it comes once more", SHOWN).await?;
        self.tap_at(on).await?;
        self.soon("a tap takes it away", "!touch.notice()").await
    }

    /// Something fails while a question is open. The notice must not lie on the panel, and nobody may miss it.
    async fn waiting(&mut self) -> Result<(), Trouble> {
        self.house.printer.habits(|habits| {
            habits.ignore.insert("set_bed_temp".to_owned());
        });
        self.tap("Bed, more").await?;
        let began = Instant::now();
        self.tap("Files").await?;
        self.tap("hinge-bracket").await?;
        self.tap("Delete this file").await?;
        self.soon("the question comes", "touch.panel() === 0")
            .await?;
        // The service waits five seconds for the bed.
        sleep(Duration::from_secs(7).saturating_sub(began.elapsed())).await;
        self.now(
            "the question stays, and the notice waits",
            "touch.is_open() && !touch.notice()",
        )
        .await?;
        self.tap("Keep it").await?;
        self.soon("the notice comes after the question", "touch.notice()")
            .await
    }

    /// The print speed: on a panel when the phone is folded, and next to the picture when it is open.
    async fn speed(&mut self) -> Result<(), Trouble> {
        let is_folded = self.tab.run("Boolean(look.find('Speed'))").await? == true;
        if is_folded {
            self.tap("Speed").await?;
            self.soon("the choice comes", "touch.panel() === 0").await?;
        }
        self.house.printer.forget();
        self.tap("Sport").await?;
        let shown = if is_folded {
            "!touch.is_open() && look.find('Speed').innerText.includes('Sport')"
        } else {
            "look.find('Sport').matches('[aria-pressed=true], [aria-checked=true], [aria-current]')"
        };
        self.soon("the page shows the new speed", shown).await?;
        self.sent(&["print_speed"]).await
    }

    /// The pointer of a scale follows the finger, and the printer hears only where it ended.
    async fn scale(&mut self) -> Result<(), Trouble> {
        const NAME: &str = "Left nozzle";
        self.house.printer.forget();
        let [begin, end] = [0.3, 0.6].map(|part| format!("touch.along({NAME:?}, {part})"));
        let (begin, end) = (self.point(&begin).await?, self.point(&end).await?);
        self.down(begin).await?;
        self.draw(begin, end, 15).await?;
        let set = format!("Math.abs(touch.value({NAME:?}) - 180) <= 5");
        self.now("the value follows the finger", &set).await?;
        sleep(REST).await;
        self.up().await?;
        self.sent(&["set_nozzle_temp"]).await?;
        self.now("the value stays", &set).await?;

        // This one wanted to scroll.
        self.down(begin).await?;
        self.draw(begin, from(begin, 6.0, -120.0), 8).await?;
        self.up().await?;
        self.tap_at(begin).await?;
        self.sent(&["set_nozzle_temp"]).await?;
        self.now("a finger that goes up or taps sets nothing", &set)
            .await?;

        self.flick(begin, 90.0, 0.0).await?;
        self.tap("Files").await?;
        self.soon("a tap right after it counts", "touch.tab() === 'Files'")
            .await
    }

    /// Plus goes on while it is held, and the printer hears only the last value.
    async fn held(&mut self) -> Result<(), Trouble> {
        const NAME: &str = "Bed";
        self.house.printer.forget();
        let plus = self.point(&format!("touch.on('{NAME}, more')")).await?;
        self.down(plus).await?;
        sleep(TAP).await;
        let first = self.number(&format!("touch.value({NAME:?})")).await?;
        self.now(
            "the first step is there at the touch",
            &format!("{first} > 0"),
        )
        .await?;
        sleep(Duration::from_millis(1300)).await;
        self.now(
            "it goes on while it is held",
            &format!("touch.value({NAME:?}) >= {first} + 25"),
        )
        .await?;
        self.up().await?;
        let last = self.number(&format!("touch.value({NAME:?})")).await?;
        self.sent(&["set_bed_temp"]).await?;
        self.now(
            "it stops where it was let go",
            &format!("touch.value({NAME:?}) === {last}"),
        )
        .await
    }

    /// Two taps and two fingers bring the picture closer, one finger moves it around.
    async fn picture(&mut self) -> Result<(), Trouble> {
        let middle = self.point("touch.on_picture()").await?;
        self.twice(middle).await?;
        self.soon(
            "two taps bring the picture closer",
            "Math.abs(touch.picture()[0] - 2.5) < 0.01",
        )
        .await?;
        let left = self.number("touch.picture()[1]").await?;
        self.down(middle).await?;
        self.draw(middle, from(middle, -60.0, 0.0), 8).await?;
        self.now(
            "it follows the finger",
            &format!("Math.abs(touch.picture()[1] - ({left} - 60)) < 10"),
        )
        .await?;
        sleep(REST).await;
        self.up().await?;
        self.twice(middle).await?;
        self.soon("two more taps show all of it", "touch.picture()[0] === 1")
            .await?;

        for (from_middle, to_middle, what, seen) in [
            (30.0, 90.0, "two fingers bring it closer", "> 2.5"),
            (110.0, 20.0, "two fingers show all of it", "=== 1"),
        ] {
            self.pinch(middle, from_middle, to_middle).await?;
            self.soon(what, &format!("touch.picture()[0] {seen}"))
                .await?;
        }

        self.twice(middle).await?;
        self.soon("two taps bring it closer again", "touch.picture()[0] > 2.4")
            .await?;
        self.flick(middle, -80.0, 0.0).await?;
        self.tap("Close the full picture").await?;
        self.soon(
            "a tap right after it was thrown closes it",
            "location.pathname === '/'",
        )
        .await
    }

    /// A finger next to a small part means that part. The key says its number before anything happens.
    async fn part(&mut self) -> Result<(), Trouble> {
        self.house.printer.forget();
        let number = self.point("touch.on('Part 4')").await?;
        self.tap_at(from(number, 16.0, 12.0)).await?;
        self.soon("the key says which part", "look.find('Skip part 4')")
            .await?;
        self.tap("Skip part 4").await?;
        self.soon(
            "the print is on the screen again",
            "location.pathname === '/'",
        )
        .await?;
        self.sent(&["skip_objects"]).await
    }

    /// Two quick taps on the tabs: the last one counts. A tap on the open tab leads back to its first page.
    async fn tabs(&mut self) -> Result<(), Trouble> {
        self.tap("Files").await?;
        self.tap("Filament").await?;
        self.soon("the last tab is open", "touch.tab() === 'Filament'")
            .await?;
        self.tap("Files").await?;
        self.soon("the tab is open", "touch.tab() === 'Files'")
            .await?;
        self.tap("Timelapses").await?;
        self.soon(
            "the other page of the tab is open",
            "location.pathname === '/files/timelapses'",
        )
        .await?;
        self.tap("Control").await?;
        self.tap("Files").await?;
        self.soon(
            "a tab opens the way it was left",
            "location.pathname === '/files/timelapses'",
        )
        .await?;
        self.tap("Files").await?;
        self.soon(
            "the open tab leads to its first page",
            "location.pathname === '/files'",
        )
        .await
    }

    /// Files are opened and closed while a picture is still flying. The page of the last one stays.
    async fn files(&mut self) -> Result<(), Trouble> {
        self.slower(SLOW).await?;
        for name in ["cable-clip", "spiral-vase", "globe-trophy"] {
            self.tap(name).await?;
            self.soon(
                &format!("the page of {name} is there"),
                &format!("touch.file() === {name:?}"),
            )
            .await?;
            if self.is("look.find('Back')").await? {
                self.now("its picture flies there", "look.moving().length > 0")
                    .await?;
                self.tap("Back").await?;
                self.soon("the list is there again", "location.pathname === '/files'")
                    .await?;
            }
        }
        self.tap("spiral-vase").await?;
        self.tap_at(self.point("touch.on_tile()").await?).await?;
        self.soon("in the end nothing moves", "look.moving().length === 0")
            .await?;
        self.now(
            "it is the page of the last one",
            "touch.file() === 'spiral-vase'",
        )
        .await?;
        self.now("nothing is left of the flight", "touch.lies()")
            .await
    }

    /// A video plays, waits, follows a finger on its scale, and gives way to the one that is chosen next.
    async fn film(&mut self) -> Result<(), Trouble> {
        const ALONG: &str = "touch.film().at / touch.film().long";
        self.tap("Play").await?;
        self.soon("it plays", "touch.film().runs && touch.film().at > 0.2")
            .await?;
        self.tap_at(self.point("touch.on_film()").await?).await?;
        self.soon("it waits", "!touch.film().runs").await?;

        let [begin, end] =
            [0.2, 0.7].map(|part| format!("touch.along('Place in the video', {part})"));
        let (begin, end) = (self.point(&begin).await?, self.point(&end).await?);
        self.down(begin).await?;
        self.draw(begin, end, 15).await?;
        self.soon(
            "the video follows the finger",
            &format!("Math.abs({ALONG} - 0.7) < 0.03"),
        )
        .await?;
        sleep(REST).await;
        self.up().await?;
        self.now("it still waits", "!touch.film().runs").await?;

        self.tap("Play").await?;
        self.soon("it plays again", "touch.film().runs").await?;
        self.down(end).await?;
        self.draw(end, begin, 15).await?;
        self.now("it waits for the finger", "!touch.film().runs")
            .await?;
        self.up().await?;
        self.soon(
            "it goes on from there",
            &format!("touch.film().runs && {ALONG} > 0.18 && {ALONG} < 0.4"),
        )
        .await?;

        self.tap("spiral-vase").await?;
        self.tap("knurled-knob").await?;
        self.soon(
            "the one that was tapped last plays from its beginning",
            "touch.film().name === 'knurled-knob' && touch.film().runs && touch.film().at < 3",
        )
        .await?;
        self.now("it is on the screen", "touch.film().is_seen")
            .await?;
        self.tap("Print").await?;
        self.soon(
            "it ends when its page is left",
            "[...document.querySelectorAll('.player video')].every((video) => video.paused)",
        )
        .await
    }

    /// Another app shares a file with this one, the way Android does it.
    async fn share(&mut self) -> Result<(), Trouble> {
        const NAME: &str = "knurled-knob.gcode.3mf";
        const SHARED: &str =
            "caches.open('shared').then((cache) => cache.match('/shared')).then(Boolean)";
        let Some(sample) = samples::all().into_iter().find(|one| one.name == NAME) else {
            return self.dislikes(format!("there is no {NAME}")).await;
        };
        // It takes the file, and it is on the phone from the first visit on.
        let ready = "navigator.serviceWorker.ready.then(() => true)";
        self.tab.run(ready).await?;
        self.tab.open("about:blank").await?;
        let content = STANDARD.encode(&sample.content);
        let address = format!("{}/files/add", self.house.address());
        self.tab
            .run(&format!("touch.share({address:?}, {NAME:?}, '{content}')"))
            .await?;
        let began = Instant::now();
        // The browser cannot answer in the middle of the change from one page to the other.
        while !self
            .is("touch.file() === 'knurled-knob'")
            .await
            .is_ok_and(|is| is)
        {
            if began.elapsed() > LATER {
                return self
                    .dislikes("this is not so: the page of the file opens".to_owned())
                    .await;
            }
            sleep(STEP).await;
        }
        if self.is(SHARED).await? {
            self.dislikes("the file is still in the phone's memory".to_owned())
                .await?;
        }
        self.now("it can be started", "look.find('Start print')")
            .await
    }

    /// From the list to a running print.
    async fn start(&mut self) -> Result<(), Trouble> {
        self.house.printer.forget();
        self.tap("hinge-bracket").await?;
        self.tap("Start print").await?;
        self.soon("the notice says why the key is locked", "touch.notice()")
            .await?;
        self.tap("The bed is clear").await?;
        self.soon(
            "the key is free",
            "look.find('Start print').ariaDisabled !== 'true'",
        )
        .await?;
        self.tap("Start print").await?;
        self.within(
            "the print is on the screen",
            "location.pathname === '/' && touch.state() === 'Getting ready'",
            LATER,
        )
        .await?;
        self.sent(&["project_file"]).await
    }

    /// A print that waits, goes on, and is stopped for good.
    async fn pause(&mut self) -> Result<(), Trouble> {
        self.house.printer.forget();
        self.tap("Pause").await?;
        self.within("it waits", "touch.state() === 'Paused'", LATER)
            .await?;
        self.tap("Resume").await?;
        self.within("it goes on", "touch.state() === 'Printing'", LATER)
            .await?;
        self.tap("Stop").await?;
        self.soon("the question comes", "touch.panel() === 0")
            .await?;
        self.tap("Stop the print").await?;
        self.within("it is over", "touch.state() === 'Stopped'", LATER)
            .await?;
        self.soon("the question is gone", "!touch.is_open()")
            .await?;
        self.sent(&["pause", "resume", "stop"]).await
    }

    /// Another filament goes into the nozzle, and nobody has to stay on its page meanwhile.
    async fn load(&mut self) -> Result<(), Trouble> {
        self.house.printer.forget();
        if !self.is("look.find('Load')").await? {
            self.tap("Slot 1").await?;
        }
        self.tap("Load").await?;
        self.within(
            "its page is open",
            "location.pathname === '/filament/loading'",
            LATER,
        )
        .await?;
        self.sent(&["ams_change_filament"]).await?;
        // Unfolded, the slots are on the other half all the time.
        if self.is("look.find('Back')").await? {
            self.tap("Back").await?;
            self.soon("its page can be left", "location.pathname === '/filament'")
                .await?;
        }
        self.soon(
            "the page says that it is on its way",
            "touch.says('Loading slot 1')",
        )
        .await
    }

    /// The printer asks whether filament comes out of the nozzle. It tries once more, and then goes on.
    async fn asks(&mut self) -> Result<(), Trouble> {
        self.house.printer.forget();
        self.tap("Try again").await?;
        self.answered(&["resume"]).await?;
        self.now("it tries", "!look.find('Try again')").await?;
        self.house.printer.go_to(Scene::Asks);
        self.tap("Yes, it came out").await?;
        self.answered(&["resume", "done"]).await?;
        self.now("it goes on", "!look.find('Yes, it came out')")
            .await?;
        self.within(
            "the filament is loaded, and its page is over",
            "location.pathname === '/filament' && touch.notice().includes('is loaded')",
            RINSED,
        )
        .await
    }

    /// The filament does not move. Somebody frees the spool, and the printer tries once more.
    async fn stuck(&mut self) -> Result<(), Trouble> {
        self.house.printer.forget();
        self.tap("Try again").await?;
        self.answered(&["resume"]).await?;
        self.now("it tries", "!look.find('Try again')").await
    }

    /// The two things that have to be typed when the printer is new, and what is there afterwards.
    async fn connect(&mut self) -> Result<(), Trouble> {
        let pretend::Options { code, serial, .. } = pretend::Options::default();
        self.tap("Finish").await?;
        self.soon("the notice says what is missing", "touch.notice()")
            .await?;
        self.tap("Show the Wi-Fi password").await?;
        self.soon("the password can be read", "look.find('Hide')")
            .await?;
        self.tap("Access code").await?;
        self.types(&code).await?;
        self.tap("Serial number").await?;
        self.types(&serial).await?;
        self.within(
            "every line gets green",
            "look.find('Finish').ariaDisabled !== 'true'",
            LATER,
        )
        .await?;
        self.tap("Finish").await?;
        self.within("the printer is there", "touch.state() === 'Ready'", LATER)
            .await
    }

    /// Nothing of all this has touched the print.
    async fn printing(&mut self) -> Result<(), Trouble> {
        sleep(REST).await;
        self.now("the print goes on", "touch.state() === 'Printing'")
            .await
    }

    /// The commands that the printer has got since `forget`, by their names.
    async fn sent(&mut self, wanted: &[&str]) -> Result<(), Trouble> {
        self.received(wanted, "command").await
    }

    /// The answers to its questions.
    async fn answered(&mut self, wanted: &[&str]) -> Result<(), Trouble> {
        self.received(wanted, "param").await
    }

    async fn received(&mut self, wanted: &[&str], part: &str) -> Result<(), Trouble> {
        /// A key waits a moment for more taps, and one command too many needs some time as well.
        const ALL: Duration = Duration::from_millis(900);
        sleep(ALL).await;
        let received = self.house.printer.received();
        let commands = received.iter().filter_map(|message| {
            let command = ["print", "system"].map(|group| message[group][part].as_str());
            command.into_iter().flatten().next()
        });
        let commands: Vec<&str> = commands.collect();
        if commands != wanted {
            self.dislikes(format!("the printer got {commands:?} and not {wanted:?}"))
                .await?;
        }
        Ok(())
    }

    async fn is(&self, script: &str) -> Result<bool, Trouble> {
        // What a promise brings counts, and not that there is one.
        let script = format!("Promise.resolve({script}).then(Boolean)");
        Ok(self.tab.run(&script).await? == true)
    }

    /// What has to be so now.
    async fn now(&mut self, what: &str, script: &str) -> Result<(), Trouble> {
        self.within(what, script, Duration::ZERO).await
    }

    /// What has to be so in a moment.
    async fn soon(&mut self, what: &str, script: &str) -> Result<(), Trouble> {
        self.within(what, script, SOON.div_f64(self.rate)).await
    }

    async fn within(&mut self, what: &str, script: &str, time: Duration) -> Result<(), Trouble> {
        let began = Instant::now();
        while !self.is(script).await? {
            if began.elapsed() >= time {
                return self.dislikes(format!("this is not so: {what}")).await;
            }
            sleep(STEP).await;
        }
        Ok(())
    }

    /// Keeps what was wrong, and what it looked like.
    async fn dislikes(&mut self, what: String) -> Result<(), Trouble> {
        self.wrong.push(what);
        let number = self.wrong.len();
        let picture = self.tab.picture().await?;
        fs::write(
            self.pictures.with_added_extension(format!("{number}.png")),
            picture,
        )?;
        Ok(())
    }

    async fn number(&self, script: &str) -> Result<f64, Trouble> {
        let number = self.tab.run(script).await?;
        number
            .as_f64()
            .ok_or_else(|| Trouble::Browser(format!("this is no number: {script}")))
    }

    async fn point(&self, script: &str) -> Result<Point, Trouble> {
        let point = self.tab.run(script).await?;
        let at = |axis: usize| point.get(axis).and_then(Value::as_f64);
        at(0)
            .zip(at(1))
            .ok_or_else(|| Trouble::Browser(format!("this is nowhere: {script}")))
    }

    async fn down(&self, at: Point) -> Result<(), Trouble> {
        self.tab.touch("touchStart", &[at]).await
    }

    async fn up(&self) -> Result<(), Trouble> {
        self.tab.touch("touchEnd", &[]).await
    }

    /// Moves a finger that lies on the glass from one place to another, and waits until the page shows it.
    async fn draw(&self, from: Point, to: Point, steps: u32) -> Result<(), Trouble> {
        const DRAWN: &str =
            "new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))";
        self.throw(from, to, steps).await?;
        self.tab.run(DRAWN).await?;
        Ok(())
    }

    async fn throw(&self, from: Point, to: Point, steps: u32) -> Result<(), Trouble> {
        for step in 1..=steps {
            let part = f64::from(step) / f64::from(steps);
            let at = (
                from.0 + (to.0 - from.0) * part,
                from.1 + (to.1 - from.1) * part,
            );
            self.tab.touch("touchMove", &[at]).await?;
            sleep(STEP).await;
        }
        Ok(())
    }

    /// Throws something so many pixels to the right and down, in only a few steps: each one takes its time
    /// here, and a finger is fast.
    async fn flick(&self, at: Point, right: f64, down: f64) -> Result<(), Trouble> {
        self.down(at).await?;
        self.throw(at, from(at, right, down), 3).await?;
        self.up().await
    }

    async fn pinch(&self, middle: Point, begin: f64, end: f64) -> Result<(), Trouble> {
        const STEPS: u32 = 12;
        let two = |apart: f64| [from(middle, -apart, 0.0), from(middle, apart, 0.0)];
        self.tab.touch("touchStart", &two(begin)).await?;
        for step in 1..=STEPS {
            let part = f64::from(step) / f64::from(STEPS);
            self.tab
                .touch("touchMove", &two(begin + (end - begin) * part))
                .await?;
            sleep(STEP).await;
        }
        sleep(REST).await;
        self.up().await
    }

    async fn tap(&self, name: &str) -> Result<(), Trouble> {
        let at = self.place(&format!("touch.on({name:?})")).await?;
        self.tap_at(at).await
    }

    /// Where this is, as soon as it is anywhere. While a page still moves, a second question could get another
    /// answer, and a finger does not ask twice either.
    async fn place(&self, script: &str) -> Result<Point, Trouble> {
        let began = Instant::now();
        loop {
            let place = self.point(script).await;
            if place.is_ok() || began.elapsed() >= PATIENCE {
                return place;
            }
            sleep(STEP).await;
        }
    }

    async fn tap_at(&self, at: Point) -> Result<(), Trouble> {
        self.down(at).await?;
        sleep(TAP).await;
        self.up().await
    }

    /// Types into the field that was tapped, one letter after the other.
    async fn types(&self, text: &str) -> Result<(), Trouble> {
        for letter in text.chars() {
            let letter = json!({"text": letter.to_string()});
            self.tab.call("Input.insertText", letter).await?;
        }
        Ok(())
    }

    async fn twice(&self, at: Point) -> Result<(), Trouble> {
        self.tap_at(at).await?;
        sleep(TAP).await;
        self.tap_at(at).await
    }

    /// Lets everything move at a part of its speed.
    async fn slower(&mut self, rate: f64) -> Result<(), Trouble> {
        self.tab.call("Animation.enable", json!({})).await?;
        let slower = json!({"playbackRate": rate});
        self.tab.call("Animation.setPlaybackRate", slower).await?;
        self.rate = rate;
        Ok(())
    }
}
