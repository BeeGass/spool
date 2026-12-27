//! One task owns the console, which knows what goes on. Everybody else tells it things or asks it, one
//! after the other. What it orders is carried out by the others, so it never waits for anything.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use spool_core::console::{Console, Order};
use spool_core::first::{Login, Reach};
use spool_core::history::{Event, What, Who};
use spool_core::time::{MINUTE, Moment, Now, SECOND};
use spool_core::view::{Stick as StickIs, View};
use tokio::select;
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

use crate::alerts::Alerts;
use crate::clock::Clock;
use crate::desk::Desk;
use crate::guard::Guard;
use crate::log::Log;
use crate::shelf::Shelf;
use crate::stick::Stick;
use crate::still::Still;
use crate::store::Film;

/// What the app shows at the moment.
#[derive(Clone, Debug)]
pub struct Shown {
    pub view: Arc<View>,
    /// Just after a start the phone knows more than the service does.
    pub settled: bool,
    /// Counts up when a pressed key begins to wait, works or fails. A finger waits for that.
    pub presses: u64,
}

/// A sender that needs the log and the view to be current can wait for a receipt.
type Word = Box<dyn FnOnce(&mut Console, Now, &Helpers) -> Option<oneshot::Sender<()>> + Send>;

/// How everybody else talks to the console.
#[derive(Clone, Debug)]
pub struct Keeper {
    words: mpsc::Sender<Word>,
    shown: watch::Receiver<Shown>,
}

/// Those who carry out what the console orders.
pub struct Helpers {
    pub commands: mpsc::UnboundedSender<String>,
    pub again: Arc<Notify>,
    pub stick: Stick,
    pub still: Arc<Still>,
    pub alerts: Alerts,
    pub guard: Arc<Guard>,
    pub log: Arc<Log>,
    pub shelf: Arc<Shelf>,
    pub desk: Arc<Desk>,
}

/// When somebody opened the page Connect the printer last, in milliseconds of `Moment`. 0 for never.
#[derive(Clone, Debug, Default)]
pub struct Looked(Arc<AtomicU64>);

pub struct Task {
    clock: Clock,
    console: Console,
    words: mpsc::Receiver<Word>,
    shown: watch::Sender<Shown>,
    looked: Looked,
    /// When the stick may be tried out again.
    next_test: Moment,
}

/// However fast the clock runs, the machine has other things to do as well.
const FASTEST_TICK: Duration = Duration::from_millis(20);

/// The lines of the page Connect the printer check themselves for this long after somebody looked at it.
const LOOKS: u64 = 10 * MINUTE;

const BETWEEN_TESTS: u64 = 20 * SECOND;

impl Looked {
    pub fn now(&self, now: Now) {
        self.0.store(now.up.0.max(1), Ordering::Relaxed);
    }

    fn lately(&self, now: Now) -> bool {
        match self.0.load(Ordering::Relaxed) {
            0 => false,
            at => now.up.since(Moment(at)) < LOOKS,
        }
    }
}

impl Keeper {
    pub fn new(console: Console, clock: Clock, looked: Looked) -> (Self, Task) {
        let (tell, words) = mpsc::channel(64);
        let (show, shown) = watch::channel(Shown {
            view: Arc::new(console.view()),
            settled: console.is_settled(),
            presses: 0,
        });
        let task = Task {
            clock,
            console,
            words,
            shown: show,
            looked,
            next_test: Moment::default(),
        };
        (Self { words: tell, shown }, task)
    }

    /// Tells the console something. Nobody listens any more once the service ends, and that is fine.
    pub async fn tell(&self, word: impl FnOnce(&mut Console, Now) + Send + 'static) {
        let change: Word = Box::new(move |console, now, _| {
            word(console, now);
            None
        });
        self.words.send(change).await.unwrap_or_default();
    }

    /// The next request after a file arrives or goes away may already ask for its log entry.
    pub async fn file_changed(&self, what: What) -> Option<()> {
        let (done, finished) = oneshot::channel();
        let change: Word = Box::new(move |console, now, helpers| {
            console.set_files(helpers.shelf.all());
            console.note(now, Who::You, what);
            Some(done)
        });
        self.words.send(change).await.ok()?;
        finished.await.ok()
    }

    /// Asks the console something. `None` when the service ends.
    pub async fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&mut Console, Now) -> T + Send + 'static,
    ) -> Option<T> {
        let (answer, answered) = oneshot::channel();
        self.tell(move |console, now| {
            // Whoever has asked may have gone away since.
            drop(answer.send(question(console, now)));
        })
        .await;
        answered.await.ok()
    }

    pub fn view(&self) -> Arc<View> {
        Arc::clone(&self.shown.borrow().view)
    }

    pub fn shown(&self) -> watch::Receiver<Shown> {
        self.shown.clone()
    }

    /// Waits until this is so.
    pub async fn until(&self, fits: impl Fn(&View) -> bool) {
        let mut shown = self.shown();
        if shown.wait_for(|shown| fits(&shown.view)).await.is_err() {
            // The service ends, and with it whoever waits here.
            std::future::pending().await
        }
    }
}

impl Task {
    pub async fn run(mut self, helpers: Helpers, stop: CancellationToken) {
        let mut tick = tokio::time::interval(self.clock.takes(SECOND).max(FASTEST_TICK));
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let receipt = select! {
                () = stop.cancelled() => return,
                word = self.words.recv() => match word {
                    Some(word) => word(&mut self.console, self.clock.now(), &helpers),
                    None => return,
                },
                _ = tick.tick() => {
                    let now = self.clock.now();
                    self.console.tick(now);
                    self.check_the_way(&helpers, now);
                    None
                }
            };
            self.carry_out(&helpers);
            self.show();
            if let Some(done) = receipt {
                // The phone may have closed the page in the meantime.
                done.send(()).unwrap_or_default();
            }
        }
    }

    fn carry_out(&mut self, helpers: &Helpers) {
        for order in self.console.orders() {
            match order {
                // Nobody takes it while there is no connection. The console notices that by itself.
                Order::Say(line) => helpers.commands.send(line.text).unwrap_or_default(),
                Order::Reconnect => helpers.again.notify_one(),
                Order::Copy { number, file } => helpers.stick.copy(number, file),
                Order::StopCopying => helpers.stick.stop_copying(),
                Order::Log(event) => self.log(helpers, event),
                Order::Alert { alert, press } => helpers.alerts.send(alert, press),
                Order::Keep(weights) => helpers
                    .desk
                    .write("the spools", move |store| store.keep_spools(&weights)),
                Order::WifiOn => helpers.guard.ask(spool_core::guard::Ask::On),
                Order::Timelapse(film) => helpers.stick.film(Film {
                    title: film.title,
                    file: film.file,
                    started: film.started,
                    ended: film.ended,
                    layers: film.layers,
                }),
            }
        }
    }

    fn log(&mut self, helpers: &Helpers, event: Event) {
        if let What::Started {
            file: Some(file), ..
        } = &event.what
            && helpers.shelf.was_started(file)
        {
            self.console.set_files(helpers.shelf.all());
        }
        helpers.log.add(event.clone());
        helpers
            .desk
            .write("the log", move |store| store.add_event(&event));
        // The card is being written to anyway.
        helpers.guard.keep();
    }

    fn show(&mut self) {
        let mut view = self.console.view();
        let settled = self.console.is_settled();
        self.shown.send_if_modified(|shown| {
            let old = &*shown.view;
            let pressed = old.doing != view.doing;
            // That time passes is no news.
            let now = std::mem::replace(&mut view.at, old.at);
            if view == *old && shown.settled == settled {
                return false;
            }
            view.at = now;
            shown.view = Arc::new(view);
            shown.settled = settled;
            shown.presses += u64::from(pressed);
            true
        });
    }

    /// Two lines of the page Connect the printer turn green only after the service has tried something out:
    /// a picture from the camera, and a file on the stick.
    fn check_the_way(&mut self, helpers: &Helpers, now: Now) {
        let view = self.shown.borrow().view.clone();
        let Reach {
            set_up,
            login,
            liveview,
            picture,
            stores_files,
            stick_works,
            ..
        } = view.reach;
        let writable = view.stick == StickIs::Good && stores_files == Some(true);
        if !writable && stick_works.is_some() {
            self.console.reach().stick_works = None;
        }
        let looks = !set_up || self.looked.lately(now);
        if !looks || login != Some(Login::Works) || !view.answers() {
            return;
        }
        if liveview == Some(true) && !picture {
            helpers.still.want();
        }
        let idle = !view.is_printing() && now.up >= self.next_test;
        if writable && stick_works != Some(true) && idle {
            self.next_test = now.up.plus(BETWEEN_TESTS);
            helpers.stick.test();
        }
    }
}
