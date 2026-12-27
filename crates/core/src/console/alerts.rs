//! What is told to the phone when nobody has the app open.

use super::{Console, MINUTE, Moment, Order};
use crate::guard::Off;
use crate::route::Route;
use crate::texts;
use crate::view::{Do, Failure, Minutes, Source, Wish};

/// One message for the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub kind: Kind,
    pub title: String,
    pub text: String,
    /// 1 to 5, as the message server counts. 5 makes the loudest sound.
    pub priority: u8,
    /// The page that a tap opens.
    pub opens: Route,
    /// The print that its Pause key is about. Without one it has no such key.
    pub pause: Option<u64>,
    /// Whether it brings the present picture.
    pub picture: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NotStarted,
    Paused,
    Look,
    RanOut,
    Finished,
    BedCool,
    Dry,
    NoAnswer,
    Guard,
    Test,
}

/// When this kind was last sent.
#[derive(Clone, Copy, Debug)]
pub(super) struct Told {
    kind: Kind,
    at: Moment,
}

/// The same kind comes at most this often.
const PAUSE_BETWEEN: u64 = 10 * MINUTE;

impl Alert {
    fn new(kind: Kind, words: texts::Text, priority: u8, opens: Route) -> Self {
        Self {
            kind,
            title: words.title,
            text: words.detail,
            priority,
            opens,
            pause: None,
            picture: false,
        }
    }

    fn with_picture(self) -> Self {
        Self {
            picture: true,
            ..self
        }
    }

    pub(super) fn not_started(name: &str, what: &Do, why: &Failure) -> Self {
        let words = texts::alert_not_started(name, what, why);
        Self::new(Kind::NotStarted, words, 4, Route::Print)
    }

    pub(super) fn paused(code: &str, name: &str, layer: Option<u32>, layers: Option<u32>) -> Self {
        let words = texts::alert_paused(code, name, layer, layers);
        Self::new(Kind::Paused, words, 4, Route::Print).with_picture()
    }

    pub(super) fn stopped(code: &str, name: &str, layer: Option<u32>, layers: Option<u32>) -> Self {
        let words = texts::alert_stopped(code, name, layer, layers);
        Self::new(Kind::Paused, words, 4, Route::Print).with_picture()
    }

    pub(super) fn look(code: &str, print: Option<(u64, &str, Option<u32>, Option<u32>)>) -> Self {
        let words = texts::alert_look(code, print.map(|(_, name, layer, of)| (name, layer, of)));
        Self {
            pause: print.map(|(number, ..)| number),
            ..Self::new(Kind::Look, words, 3, Route::Print).with_picture()
        }
    }

    pub(super) fn ran_out(
        from: Source,
        name: &str,
        layer: Option<u32>,
        layers: Option<u32>,
    ) -> Self {
        let words = texts::alert_ran_out(from, name, layer, layers);
        Self::new(Kind::RanOut, words, 4, Route::Print)
    }

    pub(super) fn finished(
        name: &str,
        took: Option<Minutes>,
        grams: Option<u16>,
        bed: Option<u16>,
    ) -> Self {
        let words = texts::alert_finished(name, took, grams, bed);
        Self::new(Kind::Finished, words, 3, Route::Print).with_picture()
    }

    pub(super) fn bed_cool(name: &str) -> Self {
        Self::new(Kind::BedCool, texts::alert_bed_cool(name), 3, Route::Print)
    }

    pub(super) fn dry(hours: Option<u8>, degrees: Option<u8>) -> Self {
        let words = texts::alert_dry(hours, degrees);
        Self::new(Kind::Dry, words, 3, Route::Filament)
    }

    pub(super) fn no_answer(layer: Option<u32>, layers: Option<u32>) -> Self {
        let words = texts::alert_no_answer(layer, layers);
        Self::new(Kind::NoAnswer, words, 4, Route::Print)
    }

    pub(super) fn guard(off: &Off) -> Self {
        Self::new(Kind::Guard, texts::alert_guard(off.packets), 5, Route::Log)
    }

    pub(super) fn test() -> Self {
        Self::new(Kind::Test, texts::alert_test(), 3, Route::Settings).with_picture()
    }
}

impl Console {
    /// Sends an alert, unless the owner does not want this kind or has just had one.
    pub(super) fn alert(&mut self, alert: Alert) {
        let settings = &self.settings;
        let wanted = match alert.kind {
            Kind::NotStarted | Kind::Paused | Kind::Look => settings.needs_look,
            Kind::RanOut => settings.ran_out,
            Kind::Finished => settings.finished,
            Kind::NoAnswer => settings.no_answer,
            // Asked for on their own pages, or too important for a switch.
            Kind::BedCool | Kind::Dry | Kind::Guard | Kind::Test => true,
        };
        let now = self.now.up;
        self.told.retain(|told| now.since(told.at) < PAUSE_BETWEEN);
        if !wanted || self.told.iter().any(|told| told.kind == alert.kind) {
            return;
        }
        self.told.push(Told {
            kind: alert.kind,
            at: now,
        });
        self.send_alert(alert, None);
    }

    pub(super) fn send_alert(&mut self, mut alert: Alert, press: Option<u64>) {
        alert.picture &= self.settings.picture;
        self.orders.push(Order::Alert { alert, press });
    }

    pub(super) fn wish(&mut self, about: Wish, on: bool) {
        self.wishes.retain(|wish| *wish != about);
        if on {
            self.wishes.push(about);
        }
    }
}
