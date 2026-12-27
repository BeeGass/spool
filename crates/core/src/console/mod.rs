//! What goes on between the printer's reports and the pages of the app.
//!
//! The console is told what arrives and what is pressed. It answers with orders for the service, and with
//! the `View` for the phone. It has no network and no clock of its own, so a whole evening can be played
//! through in a test.

mod alerts;
mod filament;
mod page;
mod presses;
mod prints;
mod watch;

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::command::{Counter, Line};
use crate::facts::Facts;
use crate::first::Reach;
use crate::guard::Guard;
use crate::history::{Event, Memory, Prepared, What, Who};
use crate::messages::Messages;
use crate::report::{Names, Report, Said};
use crate::settings::Settings;
use crate::time::{MINUTE, Moment, Now, SECOND, Timestamp};
use crate::tint::Rgb;
use crate::view::{Do, FileId, Message, Revisions, Sliced, Source, Wish};

use alerts::Told;
pub use alerts::{Alert, Kind};
use filament::{Dry, Load};
use presses::Pending;
use prints::{Late, Print};
use watch::{Hot, Link, Warned};

/// Without a message for this long, the printer does not answer.
pub const SILENT_AFTER: u64 = 30 * SECOND;

/// Something for the service to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Send this to the printer.
    Say(Line),
    /// Give up this connection and make a new one now.
    Reconnect,
    /// Put this file on the stick, and then call `copied` or `copy_broke`.
    Copy {
        number: u64,
        file: FileId,
    },
    StopCopying,
    /// Add this line to the log.
    Log(Event),
    /// Send this to the phone. `press` is the press that asked for it, if one did.
    Alert {
        alert: Alert,
        press: Option<u64>,
    },
    /// Keep the weights of the spools without a chip.
    Keep(Vec<Weight>),
    /// Ask the guard to switch the Wi-Fi on.
    WifiOn,
    /// This print has made a video.
    Timelapse(Film),
}

/// What is left on a spool without a chip: what somebody typed in, less what was printed since.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Weight {
    pub at: Source,
    pub kind: String,
    pub colour: Option<Rgb>,
    pub grams: u16,
}

/// A print that has made a video, for finding it on the stick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Film {
    pub title: String,
    pub file: Option<FileId>,
    pub started: Option<Timestamp>,
    pub ended: Timestamp,
    pub layers: Option<u32>,
}

#[derive(Debug)]
pub struct Console {
    now: Now,
    began: Now,
    settings: Settings,
    messages: Arc<Messages>,
    report: Report,
    facts: Facts,
    /// A complete report has arrived since the start.
    knows: bool,
    counter: Counter,
    link: Link,
    reach: Reach,

    /// The number of the last print.
    number: u64,
    prepared: Vec<Prepared>,
    print: Option<Print>,
    /// Starts that did not work in time.
    late: Vec<Late>,
    files: Vec<Arc<Sliced>>,
    bed_clear: Option<Timestamp>,
    /// The bed was marked as clear since the last print, so the log has it already.
    bed_logged: bool,

    weights: Vec<Weight>,
    /// Slots that were filled a moment ago, until it is known with what.
    put_in: [Option<Moment>; 4],
    loading: Option<Load>,
    drying: Option<Dry>,
    hot: Option<Hot>,

    guard: Guard,
    guard_heard: Option<Moment>,
    /// What the log says about the printer in its Wi-Fi, and since when.
    joined: Option<(bool, Timestamp)>,
    /// The alarm that the log knows about.
    wifi_off: Option<Timestamp>,
    warnings: Vec<Warned>,
    wishes: Vec<Wish>,
    told: Vec<Told>,
    still: Option<Timestamp>,

    doing: Vec<Pending>,
    pressed: Vec<(Do, Moment)>,
    next_press: u64,
    revisions: Revisions,
    orders: Vec<Order>,
}

impl Console {
    pub fn new(
        memory: Memory,
        settings: Settings,
        weights: Vec<Weight>,
        messages: Arc<Messages>,
        now: Now,
    ) -> Self {
        Self {
            now,
            began: now,
            settings: settings.sound(),
            messages,
            report: Report::default(),
            facts: Facts::default(),
            knows: false,
            // Different after each start, so that a late reply to an older message means nothing.
            counter: Counter::new(now.wall.seconds().rem_euclid(100_000) as u64 * 1000 + 1),
            link: Link::default(),
            reach: Reach::default(),
            number: memory.number,
            prepared: memory.prepared,
            print: memory.print.map(Print::remembered),
            late: Vec::new(),
            files: Vec::new(),
            bed_clear: None,
            bed_logged: false,
            weights,
            put_in: [None; 4],
            loading: None,
            drying: memory.drying.map(Dry::remembered),
            hot: None,
            guard: Guard::default(),
            guard_heard: None,
            joined: memory.joined,
            wifi_off: memory.wifi_off,
            warnings: Vec::new(),
            wishes: Vec::new(),
            told: Vec::new(),
            still: None,
            doing: Vec::new(),
            pressed: Vec::new(),
            next_press: 1,
            revisions: Revisions::default(),
            orders: Vec::new(),
        }
    }

    /// Everything that has to be done now, in this order.
    pub fn orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.orders)
    }

    /// Whether the state is worth showing. Just after a start the phone knows more than the service, until
    /// the printer has answered or has had the time to.
    pub fn is_settled(&self) -> bool {
        self.knows || self.now.up.since(self.began.up) >= 5 * SECOND
    }

    /// Takes in one message of the printer.
    pub fn report(&mut self, now: Now, message: &str) -> Result<(), serde_json::Error> {
        self.now = now;
        let said = self.report.merge(message)?;
        self.doubt_the_bed();
        self.heard();
        if let Said::Reply(reply) = &said {
            self.replied(reply);
        }
        let facts = self.report.facts();
        // Just after connecting, a part may arrive before the whole. It would look like an empty printer.
        if facts.phase.is_some() {
            let old = std::mem::replace(&mut self.facts, facts);
            let first = !std::mem::replace(&mut self.knows, true);
            // A pause looks at the warnings, so they come first.
            self.follow_warnings(first);
            self.follow_print(&old, first);
            self.follow_spools(&old, first);
            self.follow_drying(first);
            self.follow_loading(&old);
            self.follow_heat();
            // With the next `tick` the page would say for a moment that the bed is cool, and still wait for it.
            self.cool_down();
        }
        self.confirm();
        if said == Said::Everything {
            self.decide();
        }
        Ok(())
    }

    /// Has to be called about once a second.
    pub fn tick(&mut self, now: Now) {
        self.now = now;
        self.keep_listening();
        self.doubt_the_bed();
        self.settle_pause();
        self.announce_print();
        self.announce_spools();
        self.announce_warnings();
        self.announce_joined();
        self.watch_loading();
        self.heat_off();
        self.cool_down();
        self.miss_the_printer();
        // A printer that does nothing reports nothing, so this cannot wait for the next report.
        self.confirm();
        self.run_out_of_patience();
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings.sound();
        self.revisions.settings += 1;
    }

    /// The files on the server, the newest first.
    pub fn set_files(&mut self, files: Vec<Arc<Sliced>>) {
        self.files = files;
        self.revisions.files += 1;
        self.find_file();
    }

    pub fn timelapses_changed(&mut self) {
        self.revisions.timelapses += 1;
    }

    pub fn took_picture(&mut self, at: Timestamp) {
        self.still = Some(at);
        self.reach.picture = true;
    }

    /// How far the way to the printer works, as far as the service finds out by itself.
    pub fn reach(&mut self) -> &mut Reach {
        &mut self.reach
    }

    /// What the printer and its filament box call themselves.
    pub fn names(&self) -> &Names {
        self.report.names()
    }

    /// Adds a line to the log about something that the service did.
    pub fn note(&mut self, now: Now, by: Who, what: What) {
        self.now = now;
        self.log(by, what);
    }

    fn log(&mut self, by: Who, what: What) {
        self.log_at(self.now.wall, by, what);
    }

    fn log_at(&mut self, at: Timestamp, by: Who, what: What) {
        self.revisions.log += 1;
        self.orders.push(Order::Log(Event { at, by, what }));
    }

    fn say(&mut self, line: Line) {
        self.orders.push(Order::Say(line));
    }

    fn message(&self, code: &str) -> Message {
        Message {
            code: code.to_owned(),
            text: self.messages.find(code).map(str::to_owned),
        }
    }

    /// Whether a print is under way or about to be.
    fn is_busy(&self) -> bool {
        self.print.as_ref().is_some_and(Print::is_on)
    }
}
