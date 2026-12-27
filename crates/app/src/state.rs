//! What the app knows, shared by all pages.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use leptos::prelude::{TimeoutHandle, set_timeout, set_timeout_with_handle, window};
use serde::de::DeserializeOwned;
use spool_core::api::{Facts, Stopped, Upload};
use spool_core::history::Event;
use spool_core::route::{Route, Tab};
use spool_core::texts::Text;
use spool_core::time::Timestamp;
use spool_core::view::{Do, FileId, Screen, Sliced, Timelapse, View};
use spool_core::wire;
use wasm_bindgen_futures::spawn_local;

use crate::camera::Camera;
use crate::pages::add::Arriving;
use crate::press::Pressed;
use crate::signals::{Kept, RwSignal, Signal, effect, memo, memo_after};
use crate::{fetch, nav, phone, store, when};

/// A list that did not come is asked for again after this time, as long as the service can be reached.
const ONCE_MORE: Duration = Duration::from_secs(3);

thread_local! {
    /// When the short notice goes away by itself.
    static ENDS: Cell<Option<TimeoutHandle>> = const { Cell::new(None) };
}

/// The way to the service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// The app was just opened, and shows what it knew last.
    Starting,
    Up,
    Down {
        since: Timestamp,
    },
}

/// What the Print tab shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// The app has never heard from the service.
    Opening,
    Offline,
    Guard,
    NoAnswer,
    RanOut,
    Paused,
    Look,
    Preparing,
    Printing,
    Stopped,
    Finished,
    Ready,
}

impl Face {
    /// The colour of the dot next to the state.
    pub fn tone(self) -> &'static str {
        match self {
            Self::Printing | Self::Preparing => "accent",
            Self::Paused | Self::Look | Self::RanOut => "warning",
            Self::Ready | Self::Finished => "success",
            Self::Offline | Self::NoAnswer | Self::Guard => "error",
            Self::Stopped | Self::Opening => "none",
        }
    }
}

/// A question or a choice in a panel above the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Stop,
    Speed,
    DeleteFile(FileId),
    DeleteTimelapse(String),
    NewKey,
}

/// A short notice above the lowest keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: Text,
    pub icon: &'static str,
    pub shown: bool,
}

pub type List<T> = RwSignal<Option<Arc<T>>>;

#[derive(Clone, Copy)]
pub struct App {
    /// The last state that the service has sent, or that the phone has kept.
    pub view: RwSignal<View>,
    pub link: RwSignal<Link>,
    /// The phone itself has a network.
    pub network: RwSignal<bool>,
    /// Counts the connections. The lists are fetched again after each one.
    pub connected: RwSignal<u32>,
    /// The time of the server. Set every few seconds.
    pub now: RwSignal<Timestamp>,
    pub camera: Camera,

    pub route: RwSignal<Route>,
    /// The unfolded layout, with two halves.
    pub wide: RwSignal<bool>,
    /// The cover, turned on its side.
    pub sideways: RwSignal<bool>,
    /// The phone stands half open on a table.
    pub stands: RwSignal<bool>,
    pub asks: RwSignal<Option<Ask>>,
    pub notice: RwSignal<Notice>,
    /// What came while a question was open.
    waits: Kept<Option<(&'static str, Text)>>,

    /// Pressed keys that the service has not confirmed yet.
    pub presses: RwSignal<Vec<Pressed>>,

    pub files: List<Vec<Sliced>>,
    pub timelapses: List<Vec<Timelapse>>,
    pub log: List<Vec<Event>>,
    pub guard: List<Stopped>,
    pub facts: List<Facts>,

    /// The file that this phone is sending.
    pub arriving: RwSignal<Option<Arriving>>,
    /// What OrcaSlicer needs. It is not kept on the phone.
    pub upload: RwSignal<Option<Upload>>,
}

impl App {
    /// Everything as it was when the app was open last.
    pub fn new() -> Self {
        fn kept<T: DeserializeOwned + Send + Sync + 'static>(name: &str) -> List<T> {
            RwSignal::new(store::load(name).map(Arc::new))
        }
        let view: View = store::load("view").unwrap_or_default();
        Self {
            now: RwSignal::new(when::phone()),
            camera: Camera::new(),
            view: RwSignal::new(view),
            link: RwSignal::new(Link::Starting),
            network: RwSignal::new(window().navigator().on_line()),
            connected: RwSignal::new(0),
            route: RwSignal::new(nav::first()),
            wide: RwSignal::new(phone::is_wide()),
            sideways: RwSignal::new(phone::is_sideways()),
            stands: RwSignal::new(phone::stands()),
            asks: RwSignal::new(None),
            notice: RwSignal::new(Notice {
                text: Text {
                    title: String::new(),
                    detail: String::new(),
                },
                icon: "alert",
                shown: false,
            }),
            waits: Kept::new(None),
            presses: RwSignal::new(Vec::new()),
            files: kept("files"),
            timelapses: kept("timelapses"),
            log: kept("log"),
            guard: kept("guard"),
            facts: kept("settings"),
            arriving: RwSignal::new(None),
            upload: RwSignal::new(None),
        }
    }

    /// Something that follows from the state.
    pub fn see<T>(self, look: impl Fn(&View) -> T + Send + Sync + 'static) -> Signal<T>
    where
        T: PartialEq + Send + Sync + 'static,
    {
        fn boxed<T>(app: App, look: Box<dyn Fn(&View) -> T + Send + Sync>) -> Signal<T>
        where
            T: PartialEq + Send + Sync + 'static,
        {
            memo(move || app.view.with(&look))
        }
        boxed(self, Box::new(look))
    }

    /// Something that follows from the open page.
    pub fn on<T>(self, look: impl Fn(&Route) -> T + Send + Sync + 'static) -> Signal<T>
    where
        T: PartialEq + Send + Sync + 'static,
    {
        fn boxed<T>(app: App, look: Box<dyn Fn(&Route) -> T + Send + Sync>) -> Signal<T>
        where
            T: PartialEq + Send + Sync + 'static,
        {
            memo(move || app.route.with(&look))
        }
        boxed(self, Box::new(look))
    }

    pub fn is_on(self, tab: Tab) -> Signal<bool> {
        self.on(move |route| route.tab() == tab)
    }

    /// The page that was open last in a tab, whether or not the tab is open now.
    pub fn last_in(self, tab: Tab) -> Signal<Route> {
        memo_after(move |before: Option<&Route>| {
            let route = self.route.get();
            if route.tab() == tab {
                route
            } else {
                before.cloned().unwrap_or_else(|| tab.first_page())
            }
        })
    }

    pub fn go(self, route: Route) {
        nav::go(self, route);
    }

    pub fn is_up(self) -> bool {
        self.link.get() == Link::Up
    }

    /// Whether the printer still has to be connected, which takes the place of every page about it.
    pub fn needs_setup(self) -> bool {
        self.view
            .with(|view| view.at != Timestamp::default() && view.reach.needs_setup())
    }

    pub fn face(self) -> Face {
        if matches!(self.link.get(), Link::Down { .. }) {
            return Face::Offline;
        }
        self.view.with(|view| {
            if view.at == Timestamp::default() {
                return Face::Opening;
            }
            match view.screen {
                Screen::Guard { .. } => Face::Guard,
                Screen::NoAnswer { .. } => Face::NoAnswer,
                Screen::RanOut { .. } => Face::RanOut,
                Screen::Paused { .. } => Face::Paused,
                Screen::NeedsLook { .. } => Face::Look,
                Screen::GettingReady { .. } => Face::Preparing,
                Screen::Printing => Face::Printing,
                Screen::Stopped { .. } => Face::Stopped,
                Screen::Finished { .. } => Face::Finished,
                Screen::Nothing => Face::Ready,
            }
        })
    }

    /// The time of day the way it is written in the middle of a sentence.
    pub fn time(self, at: Timestamp) -> String {
        when::around(at, self.now.get())
    }

    /// Shows a short notice for as long as it takes to read it.
    pub fn say(self, text: Text) {
        self.say_with("alert", text);
    }

    /// Why the key that was touched is locked. It may be a key on a panel, and that would lie above the
    /// notice.
    pub fn say_why(self, why: Text) {
        self.asks.set(None);
        self.say_with("lock", why);
    }

    /// What came while a question was open.
    pub fn say_what_waited(self) {
        if let Some((icon, text)) = self.waits.take() {
            self.say_with(icon, text);
        }
    }

    /// While a question is open the notice waits: it must not take the panel away from under a finger
    /// that is about to press Stop.
    pub fn say_with(self, icon: &'static str, text: Text) {
        if self.asks.with_untracked(Option::is_some) {
            self.waits.set(Some((icon, text)));
            return;
        }
        // Long enough to read it: about four words in a second, and a moment to notice it.
        let words = text.title.split(' ').count() + text.detail.split(' ').count();
        let shown = Duration::from_millis(2200 + 240 * words as u64);
        self.notice.set(Notice {
            text,
            icon,
            shown: true,
        });
        self.hush_after(shown);
    }

    /// The notice stays until somebody says something else.
    pub fn keep_notice(self) {
        if let Some(ends) = ENDS.take() {
            ends.clear();
        }
    }

    /// The notice goes after this time.
    pub fn hush_after(self, time: Duration) {
        self.keep_notice();
        ENDS.set(set_timeout_with_handle(move || self.hush(), time).ok());
    }

    pub fn hush(self) {
        if self.notice.with_untracked(|notice| notice.shown) {
            self.notice.update(|notice| notice.shown = false);
        }
    }

    /// Fetches the lists after every connection, and each one again when the service says it has changed.
    pub fn keep_lists(self) {
        fn show<T>(list: List<T>, bytes: &[u8])
        where
            T: DeserializeOwned + Send + Sync + 'static,
        {
            if let Ok(new) = wire::read(bytes) {
                list.set(Some(Arc::new(new)));
            }
        }
        self.keep(
            "files",
            |view| view.revisions.files,
            |app, bytes| show(app.files, bytes),
        );
        self.keep(
            "timelapses",
            |view| view.revisions.timelapses,
            |app, bytes| show(app.timelapses, bytes),
        );
        self.keep(
            "log",
            |view| view.revisions.log,
            |app, bytes| show(app.log, bytes),
        );
        self.keep(
            "guard",
            |view| view.revisions.guard,
            |app, bytes| show(app.guard, bytes),
        );
        self.keep(
            "settings",
            |view| view.revisions.settings,
            |app, bytes| show(app.facts, bytes),
        );
    }

    /// The phone keeps a list under the same name that the service has for it.
    fn keep(self, name: &'static str, revision: fn(&View) -> u32, show: fn(Self, &[u8])) {
        let revision = self.see(revision);
        let latest = Rc::new(Cell::new(0_u32));
        let again = RwSignal::new(0_u32);
        // What this window shows. The phone may have kept a newer one, because another window has got it.
        let shown = Rc::new(RefCell::new(store::kept(name)));
        effect(move || {
            let connection = self.connected.get();
            revision.track();
            again.track();
            if connection == 0 {
                return;
            }
            let question = latest.get() + 1;
            latest.set(question);
            let (latest, shown) = (Rc::clone(&latest), Rc::clone(&shown));
            spawn_local(async move {
                let answer = fetch::get_bytes(&format!("/app/{name}")).await;
                // It can come after the answer to a later question.
                if latest.get() != question {
                    return;
                }
                let Ok(bytes) = answer else {
                    // The old list stays until then. After a new connection it is asked for anyway.
                    let ask = move || {
                        if latest.get() == question && self.link.get_untracked() == Link::Up {
                            again.update(|times| *times += 1);
                        }
                    };
                    return set_timeout(ask, ONCE_MORE);
                };
                store::keep(name, &bytes);
                // The same list once more must not draw its page anew.
                if shown.borrow().as_ref() != Some(&bytes) {
                    show(self, &bytes);
                    shown.replace(Some(bytes));
                }
            });
        });
    }

    pub fn file(self, id: &FileId) -> Option<Sliced> {
        let files = self.files.get()?;
        files.iter().find(|file| file.id == *id).cloned()
    }

    /// Whether a press like this one is under way.
    pub fn pending(self, what: impl Fn(&Do) -> bool) -> bool {
        self.presses
            .with(|presses| presses.iter().any(|press| what(&press.what)))
            || self.view.with(|view| view.waits_for(&what).is_some())
    }
}
