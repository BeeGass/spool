//! Pressed keys: what is sent for them, and whether it worked.

use std::sync::Arc;

use super::prints::Choice;
use super::{Alert, Console, MINUTE, Moment, Order, SECOND};
use crate::command::Context;
use crate::confirm::{self, Heard};
use crate::history::{What, Who};
use crate::locks::{self, Lock, Why};
use crate::materials;
use crate::report::Reply;
use crate::time::Now;
use crate::view::{Do, Doing, Failure, Heater, Press, Sliced, Source};

/// A press that waits for the printer, or has failed.
#[derive(Clone, Debug)]
pub(super) struct Pending {
    pub doing: Doing,
    at: Moment,
    /// The numbers of the messages that were sent for it.
    lines: Vec<u64>,
    refused: usize,
    heard: Heard,
    deadline: Option<Moment>,
    /// A complete report was asked for, because the time was up.
    asked: bool,
    failed_at: Option<Moment>,
}

/// How long a press counts as the cause of what happens.
const CAUSE: u64 = 40 * SECOND;

/// How long the complete report may take that decides whether a press has failed.
const LAST_CHANCE: u64 = 5 * SECOND;

/// A report counts for a press once the printer has replied, or after this time. An earlier one may have
/// been on its way before the printer had heard of the press.
const HEARD_BY_NOW: u64 = SECOND;

/// A printer that has answered and is not seen at it by then does not report it.
const SETS_OFF: u64 = 5 * SECOND;

/// Nobody needs to read about a key any more that did not work so long ago.
const SHOWN: u64 = 10 * MINUTE;

impl Pending {
    fn new(id: u64, what: Do, now: Now) -> Self {
        Self {
            doing: Doing {
                id,
                what,
                since: now.wall,
                failed: None,
            },
            at: now.up,
            lines: Vec::new(),
            refused: 0,
            heard: Heard::default(),
            deadline: None,
            asked: false,
            failed_at: None,
        }
    }

    fn is_start(&self) -> bool {
        matches!(self.doing.what, Do::Start { .. })
    }

    fn fail(&mut self, failure: Failure, now: Now) {
        self.doing.failed = Some(failure);
        self.failed_at = Some(now.up);
    }
}

impl Console {
    /// One press from the phone. Answers with its number, or with the reason why nothing happens.
    pub fn press(&mut self, now: Now, press: Press) -> Result<u64, Lock> {
        self.now = now;
        if self.running().is_some_and(|number| number != press.job) {
            return Err(Why::OldPage.into());
        }
        let what = press.what;
        let file = match &what {
            Do::Start { file, .. } => self.file(file).cloned(),
            _ => None,
        };
        if let Some(lock) = locks::check(&self.view(), &what, file.as_deref()) {
            return Err(lock);
        }
        self.doing.retain(|press| press.doing.failed.is_none());
        let same = self.doing.iter().find(|press| press.doing.what == what);
        if let Some(same) = same.filter(|_| confirm::once_is_enough(&what)) {
            return Ok(same.doing.id);
        }
        self.doing
            .retain(|press| !confirm::replaces(&what, &press.doing.what));
        self.pressed.retain(|(_, at)| now.up.since(*at) < CAUSE);
        self.pressed.push((what.clone(), now.up));
        let id = self.new_press();
        self.carry_out(id, what, file);
        Ok(id)
    }

    fn new_press(&mut self) -> u64 {
        let id = self.next_press;
        self.next_press += 1;
        id
    }

    fn carry_out(&mut self, id: u64, what: Do, file: Option<Arc<Sliced>>) {
        match &what {
            Do::BedIsClear { yes } => return self.mark_bed(*yes),
            Do::TellMe { about, on } => return self.wish(*about, *on),
            Do::TryNow => return self.orders.push(Order::Reconnect),
            Do::Stop if self.stop_start() => return,
            Do::TestAlert => self.send_alert(Alert::test(), Some(id)),
            Do::WifiOn => self.orders.push(Order::WifiOn),
            Do::Heat { .. } | Do::WarmUp { .. } => self.heat_was_pressed(),
            Do::SetSpool {
                at,
                kind,
                colour,
                grams,
            } => {
                self.weigh(*at, kind, *colour, *grams);
                if confirm::is_done(&what, &self.facts, Heard::default()) {
                    // Only the weight is new, and the printer does not want to know that.
                    return;
                }
            }
            Do::TakeOff { side } => self.spool_is_empty(Source::Outside(*side)),
            Do::Start {
                spools,
                level_bed,
                flow_test,
                timelapse,
                ..
            } => {
                let Some(file) = file else { return };
                let choice = Choice {
                    file,
                    spools: spools.clone(),
                    level_bed: *level_bed,
                    flow_test: *flow_test,
                    timelapse: *timelapse,
                };
                self.begin_start(id, choice);
            }
            Do::Pause
            | Do::Resume
            | Do::Stop
            | Do::Skip { .. }
            | Do::Light { .. }
            | Do::Speed { .. }
            | Do::Air { .. }
            | Do::Fan { .. }
            | Do::Home
            | Do::Move { .. }
            | Do::Push { .. }
            | Do::Load { .. }
            | Do::Unload { .. }
            | Do::CameOut { .. }
            | Do::ReadChip { .. }
            | Do::Dry { .. }
            | Do::StopDrying => {}
        }
        let context = self.context(&what);
        let lines = self.counter.lines(&what, &context);
        let mut press = Pending::new(id, what, self.now);
        press.lines = lines.iter().map(|line| line.sequence).collect();
        // The time of a start begins when the file is on the stick.
        if !press.is_start() {
            let patience = confirm::patience(&press.doing.what);
            press.deadline = patience.map(|patience| self.now.up.plus(patience));
        }
        self.doing.push(press);
        for line in lines {
            self.say(line);
        }
    }

    fn context(&self, what: &Do) -> Context {
        let kind = |source: Source| self.spool(source).map(|spool| spool.kind);
        let nozzle = |source: Source| self.facts.nozzles.get(self.side_of(source));
        let blank = Context {
            forms: self.facts.forms,
            ..Context::default()
        };
        match what {
            Do::Resume if self.has_paused_itself() => Context {
                error: self.facts.error.clone(),
                job_id: self.facts.job_id.clone(),
                ..blank
            },
            Do::Load { from } => Context {
                kind: kind(*from),
                old_kind: nozzle(*from).holds.and_then(kind),
                ..blank
            },
            Do::Unload { from } => Context {
                kind: kind(*from),
                ..blank
            },
            Do::SetSpool { at, .. } => Context {
                nozzle: nozzle(*at).size,
                ..blank
            },
            Do::Dry { .. } => Context {
                kind: self.softest_spool(),
                ..blank
            },
            _ => blank,
        }
    }

    /// The material in the AMS that bears the least heat.
    fn softest_spool(&self) -> Option<String> {
        let slots = &self.facts.ams.as_ref()?.slots;
        slots
            .iter()
            .flatten()
            .filter_map(|spool| materials::find(&spool.kind))
            .min_by_key(|material| material.dry.degrees)
            .map(|material| material.kind.to_owned())
    }

    fn mark_bed(&mut self, clear: bool) {
        self.bed_clear = clear.then_some(self.now.wall);
        if clear && !std::mem::replace(&mut self.bed_logged, true) {
            self.log(Who::You, What::BedClear);
        }
    }

    /// The bed is in use now, or may be. Somebody has to look at it before the next print.
    pub(super) fn unmark_bed(&mut self) {
        self.bed_clear = None;
        self.bed_logged = false;
    }

    /// Stop was pressed before the printer had begun, so it has to hear it once more.
    pub(super) fn stop_again(&mut self) {
        self.pressed.push((Do::Stop, self.now.up));
        let waits = |press: &Pending| press.doing.what == Do::Stop && press.doing.failed.is_none();
        if self.doing.iter().any(waits) {
            for line in self.counter.lines(&Do::Stop, &Context::default()) {
                self.say(line);
            }
        } else {
            let id = self.new_press();
            self.carry_out(id, Do::Stop, None);
        }
    }

    pub(super) fn what_was_pressed(&self, id: u64) -> Option<&Do> {
        let press = self.doing.iter().find(|press| press.doing.id == id)?;
        Some(&press.doing.what)
    }

    /// Something prints now, so nobody has to press Start again.
    pub(super) fn forget_failed_starts(&mut self) {
        self.doing
            .retain(|press| !press.is_start() || press.doing.failed.is_none());
    }

    /// The message for a start went out, so its time begins now.
    pub(super) fn sent(&mut self, id: u64, sequence: u64) {
        let now = self.now.up;
        if let Some(press) = self.doing.iter_mut().find(|press| press.doing.id == id) {
            press.lines = vec![sequence];
            press.at = now;
            press.deadline = confirm::patience(&press.doing.what).map(|time| now.plus(time));
        }
    }

    pub(super) fn replied(&mut self, reply: &Reply) {
        let Some(sequence) = reply.sequence else {
            return;
        };
        let press = self
            .doing
            .iter_mut()
            .find(|press| press.lines.contains(&sequence) && press.doing.failed.is_none());
        let Some(press) = press else {
            return;
        };
        if reply.worked {
            press.heard.replied = true;
            return;
        }
        // The printer has two lamps, and one of them may be missing.
        press.refused += 1;
        if press.refused < press.lines.len() {
            return;
        }
        let (id, is_start) = (press.doing.id, press.is_start());
        let failure = refusal(&press.doing.what, reply, self.facts.filament_at_outlet);
        self.has_not_worked(id, is_start, failure);
    }

    fn has_not_worked(&mut self, id: u64, is_start: bool, failure: Failure) {
        if is_start {
            self.start_failed(failure);
        } else {
            self.fail(id, failure);
        }
    }

    /// Takes away the presses that the printer's report confirms, and the failed ones that have worked after
    /// all.
    pub(super) fn confirm(&mut self) {
        let now = self.now.up;
        let start_is_open = self.start_is_open();
        let facts = &self.facts;
        let mut skipped = Vec::new();
        self.doing.retain_mut(|press| {
            let what = &press.doing.what;
            let passed = now.since(press.at);
            press.heard.began |=
                confirm::is_under_way(what, facts) || (press.heard.replied && passed >= SETS_OFF);
            let counts = press.heard.replied || passed >= HEARD_BY_NOW;
            let too_early = start_is_open && matches!(what, Do::Stop);
            let done = counts && !too_early && confirm::is_done(what, facts, press.heard);
            if done && let Do::Skip { part } = what {
                skipped.push(*part);
            }
            !done
        });
        for part in skipped {
            self.log_skipped(part);
        }
    }

    fn log_skipped(&mut self, id: u32) {
        let Some(print) = &self.print else {
            return;
        };
        let parts = print.file.as_ref().map(|file| &file.parts);
        let at = parts.and_then(|parts| parts.iter().position(|part| *part == id));
        let number = print.past.number;
        if let Some(part) = at.and_then(|at| u8::try_from(at + 1).ok()) {
            self.log(Who::You, What::Skipped { number, part });
        }
    }

    /// The complete report that was asked for is there. What it does not confirm has failed.
    pub(super) fn decide(&mut self) {
        let now = self.now.up;
        let waiting = self.doing.iter_mut().filter(|press| press.asked);
        for press in waiting {
            press.deadline = Some(now);
        }
        self.run_out_of_patience();
    }

    pub(super) fn run_out_of_patience(&mut self) {
        let now = self.now.up;
        let mut ask = false;
        let mut failed = Vec::new();
        for press in &mut self.doing {
            if press.doing.failed.is_some() || press.deadline.is_none_or(|at| now < at) {
                continue;
            }
            if self.link.up && !press.asked {
                press.asked = true;
                press.deadline = Some(now.plus(LAST_CHANCE));
                ask = true;
                continue;
            }
            let failure = match press.doing.what {
                Do::Dry { .. } if self.facts.filament_at_outlet => Failure::FilamentAtOutlet,
                _ => Failure::NoEffect,
            };
            failed.push((press.doing.id, press.is_start(), failure));
        }
        if ask {
            self.ask_for_everything();
        }
        for (id, is_start, failure) in failed {
            self.has_not_worked(id, is_start, failure);
        }
        self.doing
            .retain(|press| press.failed_at.is_none_or(|at| now.since(at) < SHOWN));
    }

    pub(super) fn fail(&mut self, id: u64, failure: Failure) {
        let now = self.now;
        if let Some(press) = self.doing.iter_mut().find(|press| press.doing.id == id) {
            press.fail(failure, now);
        }
    }

    /// Something has not worked in the end that had looked fine at first.
    pub(super) fn has_failed(&mut self, what: Do, failure: Failure) {
        let mut press = Pending::new(self.new_press(), what, self.now);
        press.fail(failure, self.now);
        self.doing.push(press);
    }

    pub(super) fn forget(&mut self, id: u64) {
        self.doing.retain(|press| press.doing.id != id);
    }

    /// Whether the alert that a press asked for could be sent.
    pub fn alert_was_sent(&mut self, now: Now, press: u64, worked: bool) {
        self.now = now;
        if worked {
            self.forget(press);
        } else {
            self.fail(press, Failure::AlertNotSent);
        }
    }

    /// Whether somebody pressed this a moment ago, so that it is the cause of what happens now.
    pub(super) fn pressed_lately(&self, asked: impl Fn(&Do) -> bool) -> bool {
        self.last_pressed(|what| asked(what).then_some(()))
            .is_some()
    }

    pub(super) fn last_pressed<T>(&self, asked: impl Fn(&Do) -> Option<T>) -> Option<T> {
        let now = self.now.up;
        self.pressed
            .iter()
            .rev()
            .filter(|(_, at)| now.since(*at) < CAUSE)
            .find_map(|(what, _)| asked(what))
    }
}

fn refusal(what: &Do, reply: &Reply, filament_at_outlet: bool) -> Failure {
    let chamber = matches!(
        what,
        Do::Heat {
            what: Heater::Chamber,
            ..
        }
    );
    match (what, reply.errno) {
        (Do::Load { .. }, Some(-2)) => Failure::ChamberTooWarm,
        (Do::Load { .. }, Some(-4)) => Failure::AmsTooWarm,
        (_, Some(-2)) if chamber => Failure::ChamberStaysOff,
        (Do::Dry { .. }, _) if filament_at_outlet => Failure::FilamentAtOutlet,
        _ => Failure::Refused {
            reason: reply.reason.clone(),
        },
    }
}
