//! Watching over the connection, the heat, the printer's warnings and the guard.

use super::prints::Cause;
use super::{Alert, Console, MINUTE, Moment, Order, SECOND, SILENT_AFTER};
use crate::command::Context;
use crate::facts::Phase;
use crate::guard::{Guard, Reading};
use crate::history::{What, Who};
use crate::texts;
use crate::time::{Now, Timestamp};
use crate::view::{Do, Failure, Heater, Minutes};

/// Without a message for this long, the service asks whether the printer still listens.
const ASK_AFTER: u64 = 10 * SECOND;

/// A complete report comes at least this often, in case a part of one was lost.
const EVERYTHING_EVERY: u64 = 5 * MINUTE;

/// The alert that the printer does not answer comes after this long.
const MISSED_AFTER: u64 = 5 * MINUTE;

/// A warning waits this long, because the printer may pause itself a moment later. Then the pause tells it.
const PAUSE_FOLLOWS: u64 = 10 * SECOND;

/// The watcher writes every 10 seconds. If it has said nothing for this long, nobody knows any more.
const GUARD_SPEAKS: u64 = 40 * SECOND;

/// A printer that is gone for less than this has only lost its Wi-Fi for a moment.
const GONE_AFTER: Minutes = 2;

/// If the printer has not switched the heat off, it hears it again after this time.
const HEAT_AGAIN: u64 = MINUTE;

/// The connection to the printer.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Link {
    pub up: bool,
    since: Moment,
    pub heard: Option<Now>,
    asked: bool,
    gave_up: bool,
    /// When this computer has last looked, and how long it has waited in vain by then. The time in which it was
    /// asleep itself is not in it, because that says nothing about the printer.
    looked: Moment,
    waited: u64,
    missed: bool,
    everything_at: Moment,
}

/// One of the printer's present warnings.
#[derive(Clone, Debug)]
pub(super) struct Warned {
    code: String,
    severity: u8,
    /// Empty if it was there already when the service began.
    at: Option<Moment>,
    told: bool,
}

/// Heat that is on while nothing prints.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hot {
    since: Moment,
    /// When the printer was last told to switch it off.
    told: Option<Moment>,
}

impl Console {
    /// The connection stands, and the printer's reports will come in.
    pub fn connected(&mut self, now: Now) {
        self.now = now;
        self.link.up = true;
        self.link.since = now.up;
        self.link.asked = false;
        self.link.gave_up = false;
        self.report.clear();
        self.ask_for_everything();
        let line = self.counter.version();
        self.say(line);
    }

    pub fn lost(&mut self, now: Now) {
        self.now = now;
        self.link.up = false;
    }

    pub(super) fn heard(&mut self) {
        self.link.heard = Some(self.now);
        self.link.asked = false;
        self.link.gave_up = false;
        self.link.waited = 0;
        self.link.missed = false;
    }

    /// Whether the printer has said something lately.
    pub(super) fn answers(&self) -> bool {
        let heard = self.link.heard;
        heard.is_some_and(|heard| self.now.up.since(heard.up) < SILENT_AFTER)
    }

    /// While the printer is silent, something may be printed and end, and nobody sees it. So whoever has
    /// looked at the bed before has to look again.
    pub(super) fn doubt_the_bed(&mut self) {
        if !self.answers() {
            self.unmark_bed();
        }
    }

    pub(super) fn silent_since(&self) -> Now {
        self.link.heard.unwrap_or(self.began)
    }

    pub(super) fn ask_for_everything(&mut self) {
        self.link.everything_at = self.now.up;
        let line = self.counter.complete_report();
        self.say(line);
    }

    pub(super) fn keep_listening(&mut self) {
        if !self.link.up {
            return;
        }
        let now = self.now.up;
        let heard = self.link.heard.map_or(Moment(0), |heard| heard.up);
        let silence = now.since(heard.max(self.link.since));
        if silence >= SILENT_AFTER && !self.link.gave_up {
            self.link.gave_up = true;
            self.orders.push(Order::Reconnect);
        } else if silence >= ASK_AFTER && !self.link.asked {
            self.link.asked = true;
            let line = self.counter.version();
            self.say(line);
        }
        if now.since(self.link.everything_at) >= EVERYTHING_EVERY {
            self.ask_for_everything();
        }
    }

    /// An alert, if the printer has been silent for long although something is going on.
    pub(super) fn miss_the_printer(&mut self) {
        // Somebody who is awake looks every second.
        let passed = self.now.up.since(self.link.looked);
        self.link.looked = self.now.up;
        if passed < SILENT_AFTER {
            self.link.waited += passed;
        }
        if self.link.waited < MISSED_AFTER || self.link.missed || self.guard.off.is_some() {
            return;
        }
        let print = self.print.as_ref().filter(|print| print.is_on());
        if print.is_none() && !self.facts.heat.is_on() {
            return;
        }
        let (layer, layers) = print.map_or((None, None), |print| (print.layer, print.layers));
        self.link.missed = true;
        self.alert(Alert::no_answer(layer, layers));
    }

    /// Each press on a heat key starts the time anew.
    pub(super) fn heat_was_pressed(&mut self) {
        self.hot = Some(Hot {
            since: self.now.up,
            told: None,
        });
    }

    pub(super) fn follow_heat(&mut self) {
        let pressed = |what: &Do| matches!(what, Do::Heat { .. } | Do::WarmUp { .. });
        if self.is_busy() {
            self.hot = None;
        } else if self.facts.heat.is_on() {
            self.hot.get_or_insert(Hot {
                since: self.now.up,
                told: None,
            });
        } else if !self.pressed_lately(pressed) {
            self.hot = None;
        }
    }

    fn heat_time(&self) -> u64 {
        u64::from(self.settings.heat_minutes) * MINUTE
    }

    /// When the heat goes off by itself.
    pub(super) fn heat_ends(&self) -> Option<Timestamp> {
        let hot = self.hot.filter(|_| self.facts.heat.is_on())?;
        Some(self.now.wall_at(hot.since.plus(self.heat_time())))
    }

    pub(super) fn heat_off(&mut self) {
        let now = self.now.up;
        let Some(hot) = self.hot else {
            return;
        };
        let over = now.since(hot.since) >= self.heat_time();
        let again = hot.told.is_none_or(|told| now.since(told) >= HEAT_AGAIN);
        // Filament on its way needs the heat. If it is stuck or waits for an answer, that can last for ever.
        let moves = self.loading.is_some() && self.hitch().is_none();
        if !(over && again && self.answers() && self.facts.heat.is_on()) || moves {
            return;
        }
        let context = Context {
            forms: self.facts.forms,
            ..Context::default()
        };
        for what in Heater::ALL {
            let target = self.facts.heat.of(what).target;
            if target.is_some_and(|target| target > 0) {
                for line in self.counter.lines(&Do::Heat { what, to: None }, &context) {
                    self.say(line);
                }
            }
        }
        if hot.told.is_none() {
            let minutes = self.settings.heat_minutes;
            self.log(Who::App, What::HeatOff { minutes });
        }
        self.hot = Some(Hot {
            told: Some(now),
            ..hot
        });
    }

    /// Keeps the list of the printer's present warnings.
    pub(super) fn follow_warnings(&mut self, first: bool) {
        let facts = &self.facts;
        let mut present: Vec<(&str, u8)> = facts
            .warnings
            .iter()
            .map(|warning| (warning.code.as_str(), warning.severity))
            .collect();
        // During a pause this message is what the pause is about.
        if facts.phase == Some(Phase::Running)
            && let Some(error) = &facts.error
        {
            present.push((error.as_str(), 2));
        }
        self.warnings
            .retain(|warned| present.iter().any(|(code, _)| *code == warned.code));
        for (code, severity) in present {
            if self.warnings.iter().all(|warned| warned.code != code) {
                self.warnings.push(Warned {
                    code: code.to_owned(),
                    severity,
                    at: (!first).then_some(self.now.up),
                    told: first,
                });
            }
        }
    }

    /// The warning that came shortly before a pause, or since. One that the app has words for comes first.
    pub(super) fn warned_about(&self, pause: Moment) -> Option<String> {
        self.warnings
            .iter()
            .filter(|warned| warned.severity <= 3)
            .filter(|warned| warned.at.is_some_and(|at| pause.since(at) < PAUSE_FOLLOWS))
            .min_by_key(|warned| (!texts::is_known(&warned.code), warned.severity))
            .map(|warned| warned.code.clone())
    }

    /// Tells about warnings that did not lead to a pause.
    pub(super) fn announce_warnings(&mut self) {
        let now = self.now.up;
        let print = self.print.as_ref().filter(|print| print.is_on());
        let paused = print.is_some_and(|print| print.pause.is_some());
        let mut worth = Vec::new();
        for warned in &mut self.warnings {
            let waited = warned.at.is_some_and(|at| now.since(at) >= PAUSE_FOLLOWS);
            if warned.told || !waited {
                continue;
            }
            warned.told = true;
            // While nothing prints, only what is really broken is worth a message.
            let most = if print.is_some() { 2 } else { 1 };
            let about_the_print = print.is_some() && texts::is_known(&warned.code);
            if !paused && (warned.severity <= most || about_the_print) {
                worth.push(warned.code.clone());
            }
        }
        let about = print.map(|print| {
            let (number, name) = (print.past.number, print.past.name.clone());
            (number, name, print.layer, print.layers)
        });
        for code in worth {
            let print = about
                .as_ref()
                .map(|(number, name, layer, layers)| (*number, name.as_str(), *layer, *layers));
            let layer = print.and_then(|(_, _, layer, _)| layer);
            self.alert(Alert::look(&code, print));
            self.log(Who::Printer, What::Warned { code, layer });
        }
    }

    /// Whether the printer paused the print, and not somebody.
    pub(super) fn has_paused_itself(&self) -> bool {
        let pause = self.print.as_ref().and_then(|print| print.pause.as_ref());
        match pause.and_then(|pause| pause.cause.as_ref()) {
            Some(Cause::RanOut { .. } | Cause::Message { .. }) => true,
            Some(Cause::ByHand) | None => false,
        }
    }

    /// The printer is in some network that nobody here watches.
    pub fn unguarded(&mut self) {
        self.guard.absent = true;
    }

    /// What the watcher on the server has written.
    pub fn guard(&mut self, now: Now, reading: &Reading) {
        self.now = now;
        self.guard_heard = Some(now.up);
        let since = match (self.guard.joined, self.joined) {
            (Some(before), _) if before == reading.joined => self.guard.since,
            // After a restart the log knows since when.
            (None, Some((before, at))) if before == reading.joined => Some(at),
            _ => Some(reading.at),
        };
        self.guard = Guard {
            absent: false,
            wifi: Some(reading.wifi),
            joined: Some(reading.joined),
            since,
            got_past: reading.got_past,
            off: reading.off,
        };
        match (reading.off, self.wifi_off) {
            (Some(off), known) if known != Some(off.at) => {
                self.wifi_off = Some(off.at);
                let packets = off.packets;
                self.log_at(off.at, Who::Guard, What::WifiOff { packets });
                self.alert(Alert::guard(&off));
            }
            (None, Some(_)) if reading.wifi => {
                self.wifi_off = None;
                self.log(Who::You, What::WifiOn);
            }
            _ => {}
        }
        let press = self
            .doing
            .iter()
            .map(|press| &press.doing)
            .find(|doing| doing.what == Do::WifiOn && doing.failed.is_none());
        let Some((press, since)) = press.map(|doing| (doing.id, doing.since)) else {
            return;
        };
        if reading.wifi && reading.off.is_none() {
            self.forget(press);
        } else if !reading.rules && reading.at > since {
            self.fail(press, Failure::RulesMissing);
        }
    }

    /// The counts of the guard have changed, so the phone fetches them again.
    pub fn guard_counted(&mut self) {
        self.revisions.guard += 1;
    }

    /// Writes into the log that the printer came into its Wi-Fi, or left it for more than a moment.
    pub(super) fn announce_joined(&mut self) {
        let (Some(joined), Some(since)) = (self.guard.joined, self.guard.since) else {
            return;
        };
        let known = self.joined.map(|(known, _)| known);
        let certain = joined || self.now.wall.minutes_since(since) >= GONE_AFTER;
        if known == Some(joined) || !certain {
            return;
        }
        self.joined = Some((joined, since));
        match (joined, known) {
            (true, _) => self.log_at(since, Who::Printer, What::Joined),
            (false, Some(_)) => self.log_at(since, Who::Printer, What::Left),
            // It was never there, so it has not left either.
            (false, None) => {}
        }
    }

    /// What the app shows about the guard.
    pub(super) fn guard_now(&self) -> Guard {
        let heard = self.guard_heard;
        if heard.is_some_and(|at| self.now.up.since(at) < GUARD_SPEAKS) {
            return self.guard;
        }
        Guard {
            wifi: None,
            joined: None,
            ..self.guard
        }
    }
}
