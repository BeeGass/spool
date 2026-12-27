//! A print, from the press on Start to the bed that has cooled down.

use std::sync::Arc;

use super::{Alert, Console, Film, MINUTE, Moment, Order, Prepared, SECOND};
use crate::command::Start;
use crate::confirm;
use crate::cool::{self, Cooling};
use crate::facts::{Facts, Phase};
use crate::history::{Ended, Past, What, Who, usual_preparation};
use crate::locks::{self, Why};
use crate::time::{Now, Timestamp};
use crate::view::{
    Copied, Do, Failure, Filament, FileId, Minutes, Need, Side, Sides, Sliced, Source, Spool, Step,
    Wish,
};

/// What the printer says after somebody stopped or paused it by hand. That is no fault.
const STOPPED_BY_HAND: &str = "0300 400C";
const PAUSED_BY_HAND: &str = "0300 8001";

/// How long the page of a print that is over stays at least, also when the bed was cool all the time.
const STAYS: u64 = 10 * MINUTE;

/// A pause and the message about it can come in two reports.
const MESSAGE_FOLLOWS: u64 = 3 * SECOND;

/// The printer reports a new print first and its name a moment later.
const NAME_FOLLOWS: u64 = 5 * SECOND;

/// How long after the app has given up a start the printer may still begin with it. Later it was somebody
/// at the printer who has chosen the same file.
const MAY_BEGIN: u64 = 2 * MINUTE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// The file is on its way to the stick.
    Copying,
    /// The printer was told, and does not show it yet.
    Sent,
    Preparing,
    Printing,
    Over,
}

/// Why it is paused.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cause {
    ByHand,
    RanOut { from: Source, code: String },
    Message { code: String },
}

#[derive(Clone, Debug)]
pub(super) struct Pause {
    since: Moment,
    pub cause: Option<Cause>,
    /// It was paused already when the service came back, so the log knows about it.
    known: bool,
}

/// What somebody chose for a start.
pub(super) struct Choice {
    pub file: Arc<Sliced>,
    pub spools: Vec<Source>,
    pub level_bed: bool,
    pub flow_test: bool,
    pub timelapse: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Print {
    pub past: Past,
    pub file: Option<Arc<Sliced>>,
    pub stage: Stage,
    pub step: Step,
    pub copied: Option<Copied>,
    pub pause: Option<Pause>,
    /// The press that started it, until the printer shows it.
    press: Option<u64>,
    stop_wanted: bool,
    /// The service saw it begin, so the time until layer 2 can be measured.
    watched: bool,
    /// The numbers in the report belong to this print and no longer to the one before.
    fresh: bool,
    /// The printer has said what it is doing while getting ready.
    speaks: bool,
    name_settles: Option<Moment>,
    /// Which spool fed which nozzle when that was last known.
    holds: Sides<Option<Source>>,
    /// What was on the spools that this print has used so far. One that has run out is gone from the report.
    fed: Vec<(Source, Filament)>,
    pub feeding: Option<Source>,
    pub layer: Option<u32>,
    pub layers: Option<u32>,
    pub percent: Option<u8>,
    /// What the printer says is left, and since when it has said that.
    pub left: Option<(Minutes, Timestamp)>,
    pub skipped: Vec<u32>,
    over_since: Option<Moment>,
    pub cooling: Option<Cooling>,
    /// Its page is gone, and only one line still tells about it.
    pub gone: bool,
    /// What was there before, in case the start does not work out.
    before: Option<Box<Print>>,
}

/// A start that did not work in time. The printer was told, so it may work after all.
#[derive(Clone, Debug)]
pub(super) struct Late {
    what: Do,
    print: Print,
    until: Moment,
}

impl Print {
    fn new(past: Past, file: Option<Arc<Sliced>>) -> Self {
        Self {
            past,
            file,
            stage: Stage::Preparing,
            step: Step::Heating,
            copied: None,
            pause: None,
            press: None,
            stop_wanted: false,
            watched: false,
            fresh: true,
            speaks: false,
            name_settles: None,
            holds: Sides::default(),
            fed: Vec::new(),
            feeding: None,
            layer: None,
            layers: None,
            percent: None,
            left: None,
            skipped: Vec::new(),
            over_since: None,
            cooling: None,
            gone: false,
            before: None,
        }
    }

    /// A print that the log tells about after a restart.
    pub fn remembered(past: Past) -> Self {
        let over = past.ended.is_some();
        let mut print = Self::new(past, None);
        if over {
            print.stage = Stage::Over;
            print.gone = true;
        }
        print
    }

    pub fn is_on(&self) -> bool {
        self.stage != Stage::Over
    }

    /// The filaments of the file, each with the spool that it comes from. If the print was started on the
    /// printer itself, only a nozzle with a single filament tells which spool it uses.
    fn filaments(&self) -> impl Iterator<Item = (Source, &Need)> {
        let all = self.file.as_ref().map_or(&[][..], |file| &file.filaments);
        all.iter().enumerate().filter_map(move |(n, need)| {
            let alone = || all.iter().filter(|other| other.side == need.side).count() == 1;
            let chosen = self.past.spools.get(n).copied();
            let source = chosen.or_else(|| self.holds.get(need.side).filter(|_| alone()))?;
            Some((source, need))
        })
    }

    /// What has to go in again where a spool has run out: what was there, or else what the file says.
    pub fn wants(&self, from: Source) -> Option<Filament> {
        let fed = self.fed.iter().find(|(at, _)| *at == from);
        let in_file = || {
            let (_, need) = self.filaments().find(|(at, _)| *at == from)?;
            Some(Filament {
                kind: need.kind.clone(),
                colour: Some(need.colour),
            })
        };
        fed.map(|(_, filament)| filament.clone()).or_else(in_file)
    }

    /// Grams of the whole print by spool.
    pub fn needs(&self) -> Vec<(Source, u16)> {
        let mut tenths: Vec<(Source, u32)> = Vec::new();
        for (source, need) in self.filaments() {
            match tenths.iter_mut().find(|(at, _)| *at == source) {
                Some((_, weight)) => *weight += u32::from(need.weight),
                None => tenths.push((source, u32::from(need.weight))),
            }
        }
        tenths
            .into_iter()
            .map(|(source, weight)| (source, ((weight + 5) / 10) as u16))
            .collect()
    }

    /// Minutes from the start to layer 2 as it usually is, and what of them is left.
    pub fn starts_in(&self, prepared: &[Prepared], now: Timestamp) -> Option<Minutes> {
        let usual = usual_preparation(prepared, self.past.level_bed, self.past.flow_test);
        let passed = now.minutes_since(self.past.started?);
        Some(usual.saturating_sub(passed).max(1))
    }

    /// When it will be done. While it is paused nobody can say.
    pub fn done_at(&self, prepared: &[Prepared], now: Timestamp) -> Option<Timestamp> {
        match self.stage {
            Stage::Over => None,
            Stage::Printing if self.pause.is_some() => None,
            Stage::Printing => {
                let (minutes, since) = self.left?;
                Some(since.plus_minutes(i64::from(minutes)))
            }
            Stage::Copying | Stage::Sent | Stage::Preparing => {
                let minutes = self.starts_in(prepared, now)? + self.file.as_ref()?.minutes;
                // On the minute, so that it does not change with every second.
                Some(
                    Timestamp(now.0 - now.0.rem_euclid(MINUTE as i64))
                        .plus_minutes(i64::from(minutes)),
                )
            }
        }
    }
}

/// Which line of Getting ready is active. The numbers are the printer's own, see docs/reference/printer-protocol.md.
/// While it heats up, it already does everything that does not need the last degree: it looks at the bed,
/// brings the filament in and cleans the nozzle. Then it measures the bed, and then it draws.
fn step(stage: i64, level_bed: bool) -> Option<Step> {
    match stage {
        2 | 4 | 7 | 8 | 11 | 13 | 14 | 19 | 22 | 24 | 29 | 49 | 54 | 58 | 63 | 73..=77 => {
            Some(Step::Heating)
        }
        1 | 3 | 39 | 40 | 47 | 48 if level_bed => Some(Step::Levelling),
        1 | 3 | 39 | 40 | 47 | 48 => Some(Step::Heating),
        10 | 51 => Some(Step::FirstLayer),
        _ => None,
    }
}

impl Console {
    /// Begins a start: first the file has to be on the stick.
    pub(super) fn begin_start(&mut self, press: u64, choice: Choice) {
        self.number += 1;
        let Choice {
            file,
            spools,
            level_bed,
            flow_test,
            timelapse,
        } = choice;
        let past = Past {
            number: self.number,
            name: file.name.clone(),
            file: Some(file.id.clone()),
            spools,
            level_bed,
            flow_test,
            timelapse: Some(timelapse && file.timelapse),
            started: Some(self.now.wall),
            ..Past::default()
        };
        self.orders.push(Order::Copy {
            number: self.number,
            file: file.id.clone(),
        });
        // The bed is clear, so its page does not come back either when this start does not work.
        let before = self.print.take().map(|before| Print {
            gone: true,
            ..before
        });
        self.wishes.retain(|wish| *wish != Wish::BedCool);
        let print = Print {
            stage: Stage::Copying,
            step: Step::Copying,
            copied: Some(Copied {
                done: 0,
                of: file.size,
            }),
            press: Some(press),
            watched: true,
            fresh: false,
            before: before.map(Box::new),
            ..Print::new(past, Some(file))
        };
        self.print = Some(print);
    }

    /// The start that is being copied, if it is still this one.
    fn copying_print(&mut self, number: u64) -> Option<&mut Print> {
        self.print
            .as_mut()
            .filter(|print| print.stage == Stage::Copying && print.past.number == number)
    }

    /// So many bytes are on the stick.
    pub fn copying(&mut self, now: Now, number: u64, done: u64) {
        self.now = now;
        if let Some(copied) = self
            .copying_print(number)
            .and_then(|print| print.copied.as_mut())
        {
            copied.done = done.min(copied.of);
        }
    }

    /// Copying takes minutes, and much can happen meanwhile. What locks Start now, if anything does.
    fn locked_meanwhile(&mut self) -> Option<Why> {
        let print = self.print.take()?;
        let what = print.press.and_then(|press| self.what_was_pressed(press));
        let lock = what.and_then(|what| locks::check(&self.view(), what, print.file.as_deref()));
        self.print = Some(print);
        lock.map(|lock| lock.why)
    }

    /// The whole file is on the stick, so the printer can be told.
    pub fn copied(&mut self, now: Now, number: u64) {
        self.now = now;
        if self.copying_print(number).is_some()
            && let Some(why) = self.locked_meanwhile()
        {
            return self.start_failed(Failure::Locked { why });
        }
        let Some(print) = self.copying_print(number) else {
            return;
        };
        let Some(file) = print.file.clone() else {
            return;
        };
        print.stage = Stage::Sent;
        print.copied = Some(Copied {
            done: file.size,
            of: file.size,
        });
        let numbers = file.filaments.iter().map(|need| need.number).max();
        let of = numbers.unwrap_or(0).max(file.of_filaments);
        let mut spools = vec![None; usize::from(of)];
        for (need, source) in file.filaments.iter().zip(&print.past.spools) {
            if let Some(place) = usize::from(need.number)
                .checked_sub(1)
                .and_then(|n| spools.get_mut(n))
            {
                *place = Some(*source);
            }
        }
        let start = Start {
            stick_name: &file.on_stick,
            name: &file.name,
            plate: file.plate,
            spools: &spools,
            level_bed: print.past.level_bed,
            flow_test: print.past.flow_test,
            timelapse: print.past.timelapse == Some(true),
        };
        let press = print.press;
        let line = self.counter.start(&start);
        if let Some(press) = press {
            self.sent(press, line.sequence);
        }
        self.say(line);
    }

    /// The copy broke off after so many bytes. Nothing was started.
    pub fn copy_broke(&mut self, now: Now, number: u64, done: u64) {
        self.now = now;
        if let Some(print) = self.copying_print(number) {
            let of = print.file.as_ref().map_or(0, |file| file.size);
            self.start_failed(Failure::CopyingStopped { done, of });
        }
    }

    /// Goes back to what was there before the start, and hands that out.
    fn take_back_start(&mut self) -> Option<Print> {
        let mut print = self.print.take()?;
        self.print = print.before.take().map(|before| *before);
        Some(print)
    }

    pub(super) fn start_failed(&mut self, failure: Failure) {
        let Some(print) = self.take_back_start() else {
            return;
        };
        let Some(press) = print.press else {
            return;
        };
        let Some(what) = self.what_was_pressed(press).cloned() else {
            return;
        };
        if print.stop_wanted {
            // It was called off, so that it did not work is no news.
            self.forget(press);
        } else {
            self.alert(Alert::not_started(&print.past.name, &what, &failure));
            self.fail(press, failure);
        }
        if print.stage == Stage::Sent {
            self.late
                .retain(|late| late.print.past.name != print.past.name);
            self.late.push(Late {
                what,
                print,
                until: self.now.up.plus(MAY_BEGIN),
            });
        }
    }

    /// Stop was pressed. Says whether that is all there is to do.
    pub(super) fn stop_start(&mut self) -> bool {
        let Some(print) = &mut self.print else {
            return false;
        };
        match print.stage {
            Stage::Copying => {
                self.orders.push(Order::StopCopying);
                let start = self.take_back_start();
                if let Some(press) = start.and_then(|start| start.press) {
                    self.forget(press);
                }
                true
            }
            Stage::Sent => {
                // The printer may still be about to begin, and then it has to hear it again.
                print.stop_wanted = true;
                false
            }
            Stage::Preparing | Stage::Printing | Stage::Over => false,
        }
    }

    /// Whether the printer was told to start and does not show it yet.
    pub(super) fn start_is_open(&self) -> bool {
        self.print
            .as_ref()
            .is_some_and(|print| matches!(print.stage, Stage::Copying | Stage::Sent))
    }

    pub(super) fn follow_print(&mut self, old: &Facts, first: bool) {
        let Some(phase) = self.facts.phase else {
            return;
        };
        let on = phase.is_printing();
        let stage = self.print.as_ref().map(|print| print.stage);
        let same = self.print.as_ref().is_some_and(|print| {
            let name = self.facts.name.as_deref();
            name.is_none_or(|name| name == print.past.name)
        });
        match stage {
            None | Some(Stage::Over) if on => {
                self.forget_failed_starts();
                self.begin_elsewhere(old, first);
            }
            None => return,
            Some(Stage::Over) => {
                if first {
                    self.show_again(phase);
                }
                return;
            }
            Some(Stage::Copying) if !on => return,
            Some(Stage::Copying) => {
                // An earlier start works after all, or somebody was faster on the printer's own screen.
                self.orders.push(Order::StopCopying);
                if same && self.was_told_before() {
                    let start = self.take_back_start();
                    if let Some(press) = start.and_then(|start| start.press) {
                        self.forget(press);
                    }
                } else {
                    self.start_failed(Failure::OtherPrint);
                }
                self.begin_elsewhere(old, first);
            }
            Some(Stage::Sent) if on && same => self.start_worked(),
            Some(Stage::Sent) => {
                if let Some(code) = self.facts.error.clone()
                    && old.error.as_ref() != Some(&code)
                {
                    let reason = self.message(&code).text.or(Some(code));
                    self.start_failed(Failure::Refused { reason });
                }
                return;
            }
            Some(Stage::Preparing | Stage::Printing) if !on => return self.end(phase, first),
            Some(Stage::Preparing | Stage::Printing) if !same => self.rename(old, first),
            Some(Stage::Preparing | Stage::Printing) => {}
        }
        self.progress(old);
    }

    fn start_worked(&mut self) {
        self.unmark_bed();
        self.late.clear();
        let Some(print) = &mut self.print else {
            return;
        };
        print.stage = Stage::Preparing;
        print.step = print.step.max(Step::Heating);
        print.before = None;
        let press = print.press.take();
        let stop = std::mem::take(&mut print.stop_wanted);
        let past = &print.past;
        let started = What::Started {
            number: past.number,
            name: past.name.clone(),
            file: past.file.clone(),
            level_bed: past.level_bed,
            flow_test: past.flow_test,
            timelapse: past.timelapse,
            spools: past.spools.clone(),
        };
        let at = past.started.unwrap_or(self.now.wall);
        self.log_at(at, Who::You, started);
        if let Some(press) = press {
            self.forget(press);
        }
        if stop {
            self.stop_again();
        }
    }

    /// A print that was not started here. `first` means that it may have been running for hours.
    fn begin_elsewhere(&mut self, old: &Facts, first: bool) {
        self.number += 1;
        self.unmark_bed();
        let name = self
            .facts
            .name
            .clone()
            .unwrap_or_else(|| "A print".to_owned());
        let past = Past {
            number: self.number,
            name,
            level_bed: true,
            started: (!first).then_some(self.now.wall),
            ..Past::default()
        };
        self.print = Some(Print {
            watched: !first,
            fresh: first,
            name_settles: Some(self.now.up.plus(NAME_FOLLOWS)),
            ..Print::new(past, None)
        });
        // Until it changes, it may be the name of the print before.
        if self.facts.name != old.name {
            self.know_late_start();
        }
        self.find_file();
    }

    /// Whether the printer has been told before to do what this start asks for.
    fn was_told_before(&self) -> bool {
        let press = self.print.as_ref().and_then(|print| print.press);
        let what = press.and_then(|press| self.what_was_pressed(press));
        self.late.iter().any(|late| Some(&late.what) == what)
    }

    /// Once the name of a new print is certain: it may be a start that did not work in time. Then it is
    /// ours, with everything that was chosen for it, and it ends at once if it was called off.
    fn know_late_start(&mut self) {
        let now = self.now.up;
        // The printer does one thing at a time, so none of the others will begin any more.
        let late = std::mem::take(&mut self.late);
        let Some(print) = &mut self.print else {
            return;
        };
        let name = &print.past.name;
        let Some(late) = late
            .into_iter()
            .find(|late| late.print.past.name == *name && now < late.until)
        else {
            return;
        };
        let Past {
            file,
            spools,
            level_bed,
            flow_test,
            timelapse,
            ..
        } = late.print.past;
        print.past = Past {
            file,
            spools,
            level_bed,
            flow_test,
            timelapse,
            ..std::mem::take(&mut print.past)
        };
        print.file = late.print.file;
        print.stop_wanted = late.print.stop_wanted;
        print.name_settles = None;
        self.doing.retain(|press| press.doing.what != late.what);
        self.start_worked();
    }

    /// Another name than expected: the right one of a print that has just begun, or another print.
    fn rename(&mut self, old: &Facts, first: bool) {
        let settles = self
            .print
            .as_ref()
            .is_some_and(|print| print.name_settles.is_some());
        if settles {
            if let (Some(print), Some(name)) = (&mut self.print, &self.facts.name) {
                print.past.name.clone_from(name);
                print.past.file = None;
                print.file = None;
            }
            self.know_late_start();
            self.find_file();
        } else {
            self.lose();
            self.begin_elsewhere(old, first);
        }
    }

    /// Looks up the file of the present print among those on the server.
    pub(super) fn find_file(&mut self) {
        let Some(print) = self.print.as_mut().filter(|print| print.file.is_none()) else {
            return;
        };
        let file = match &print.past.file {
            Some(id) => self.files.iter().find(|file| file.id == *id),
            None => self.files.iter().find(|file| file.name == print.past.name),
        };
        if let Some(file) = file {
            print.past.file = Some(file.id.clone());
            print.file = Some(Arc::clone(file));
        }
    }

    /// Writes a print that was started elsewhere into the log, once its name is certain.
    pub(super) fn announce_print(&mut self) {
        let now = self.now.up;
        let print = self.print.as_ref();
        if print.is_some_and(|print| print.name_settles.is_some_and(|at| now >= at)) {
            self.know_late_start();
            self.announce_print_now();
        }
    }

    fn announce_print_now(&mut self) {
        let Some(print) = &mut self.print else {
            return;
        };
        if print.name_settles.take().is_none() {
            return;
        }
        let past = &print.past;
        let (number, name) = (past.number, past.name.clone());
        match past.started {
            Some(at) => {
                let started = What::Started {
                    number,
                    name,
                    file: past.file.clone(),
                    level_bed: past.level_bed,
                    flow_test: false,
                    timelapse: None,
                    spools: Vec::new(),
                };
                self.log_at(at, Who::Printer, started);
            }
            None => self.log(Who::Printer, What::Found { number, name }),
        }
    }

    /// Takes the numbers of a report into the present print.
    fn progress(&mut self, old: &Facts) {
        let now = self.now;
        let facts = &self.facts;
        let feeding = facts.feeding();
        let holds = Side::BOTH.map(|side| {
            let source = facts.nozzles.get(side).holds?;
            Some((side, source, self.spool(source)))
        });
        let Some(print) = &mut self.print else {
            return;
        };
        print.fresh |= facts.layer.is_none_or(|layer| layer < 2) || facts.layer != old.layer;
        if print.fresh {
            print.layer = facts.layer;
            print.layers = facts.layers.or(print.layers);
            print.percent = facts.percent;
            print.skipped.clone_from(&facts.skipped);
            if let Some(left) = facts.left
                && print.left.is_none_or(|(minutes, _)| minutes != left)
            {
                print.left = Some((left, now.wall));
            }
        }
        for (side, source, spool) in holds.into_iter().flatten() {
            *print.holds.get_mut(side) = Some(source);
            // In a pause somebody may put in another one.
            let used = spool.filter(|spool| !spool.kind.is_empty() && print.pause.is_none());
            if let Some(Spool { kind, colour, .. }) = used {
                print.fed.retain(|(at, _)| *at != source);
                print.fed.push((source, Filament { kind, colour }));
            }
        }
        print.feeding = feeding.or(print.feeding);

        let running = facts.phase == Some(Phase::Running);
        if print.stage == Stage::Preparing {
            let said = facts
                .stage
                .and_then(|stage| step(stage, print.past.level_bed));
            print.speaks |= said.is_some();
            // 0 means printing, and 255 nothing special, for example when all is measured and it only waits
            // for the last degree. Right at the beginning both only mean that nothing was said yet.
            let draws = matches!(facts.stage, Some(0 | 255)) && running;
            let began = print.speaks || (print.fresh && print.layer.is_some_and(|layer| layer > 0));
            let drawing = (draws && began).then_some(Step::FirstLayer);
            if let Some(step) = said.max(drawing) {
                print.step = print.step.max(step);
            }
            let enough = print.layers.unwrap_or(2).min(2);
            if running && print.fresh && print.layer.is_some_and(|layer| layer >= enough) {
                print.stage = Stage::Printing;
                if let Some(started) = print.past.started.filter(|_| print.watched) {
                    let after = now.wall.minutes_since(started);
                    let number = print.past.number;
                    self.prepared.push(Prepared {
                        level_bed: print.past.level_bed,
                        flow_test: print.past.flow_test,
                        minutes: after,
                    });
                    self.log(Who::Printer, What::Printing { number, after });
                }
            }
        }
        if self.facts.phase == Some(Phase::Paused) {
            self.pause();
        } else {
            self.go_on();
        }
    }

    fn pause(&mut self) {
        let now = self.now;
        if let Some(print) = &mut self.print
            && print.pause.is_none()
        {
            print.pause = Some(Pause {
                since: now.up,
                cause: None,
                known: print.past.paused_since.is_some(),
            });
            print.past.paused_since.get_or_insert(now.wall);
        }
        self.settle_pause();
    }

    /// Finds out why it is paused, and tells about it.
    pub(super) fn settle_pause(&mut self) {
        let by_you = self.pressed_lately(|what| matches!(what, Do::Pause));
        let code = self.pause_code();
        let ran_out = code.as_deref().and_then(|code| self.ran_out(code));
        let now = self.now.up;
        let Some(print) = &mut self.print else {
            return;
        };
        let Some(pause) = &mut print.pause else {
            return;
        };
        let cause = match (code, ran_out) {
            (Some(code), _) if code == PAUSED_BY_HAND => Cause::ByHand,
            (Some(code), Some(from)) => Cause::RanOut { from, code },
            (Some(code), None) => Cause::Message { code },
            (None, _) if by_you || now.since(pause.since) >= MESSAGE_FOLLOWS => Cause::ByHand,
            (None, _) => return,
        };
        // A message that goes away does not turn the pause into one by hand.
        let settled = pause.cause.is_some() && cause == Cause::ByHand;
        if settled || pause.cause.as_ref() == Some(&cause) {
            return;
        }
        pause.cause = Some(cause.clone());
        if std::mem::take(&mut pause.known) {
            return;
        }
        let (number, layer, layers) = (print.past.number, print.layer, print.layers);
        let name = print.past.name.clone();
        match cause {
            Cause::ByHand => {
                let by = if by_you { Who::You } else { Who::Printer };
                let paused = What::Paused {
                    number,
                    code: None,
                    layer,
                };
                self.log(by, paused);
            }
            Cause::RanOut { from, .. } => {
                self.log(
                    Who::Printer,
                    What::RanOut {
                        number,
                        from,
                        layer,
                    },
                );
                self.spool_is_empty(from);
                self.alert(Alert::ran_out(from, &name, layer, layers));
            }
            Cause::Message { code } => {
                let alert = Alert::paused(&code, &name, layer, layers);
                let paused = What::Paused {
                    number,
                    code: Some(code),
                    layer,
                };
                self.log(Who::Printer, paused);
                self.alert(alert);
            }
        }
    }

    /// The message that belongs to this pause.
    fn pause_code(&self) -> Option<String> {
        let since = self.print.as_ref()?.pause.as_ref()?.since;
        let error = self.facts.error.clone();
        error.or_else(|| self.warned_about(since))
    }

    /// Which spool is empty, if that is what the message says.
    fn ran_out(&self, code: &str) -> Option<Source> {
        use crate::view::Side;
        let feeding = self.print.as_ref()?.feeding;
        match code {
            "0700 8011" => feeding.filter(|from| matches!(from, Source::Slot(_))),
            "07FE 8011" => Some(Source::Outside(Side::Left)),
            "07FF 8011" => Some(Source::Outside(Side::Right)),
            "0300 8004" => feeding,
            _ => None,
        }
    }

    fn go_on(&mut self) {
        let now = self.now;
        let Some(print) = &mut self.print else {
            return;
        };
        if print.pause.take().is_none() && print.past.paused_since.is_none() {
            return;
        }
        print.past.go_on(now.wall);
        print.left = print.left.map(|(minutes, _)| (minutes, now.wall));
        let number = print.past.number;
        let by = if self.pressed_lately(|what| matches!(what, Do::Resume)) {
            Who::You
        } else {
            Who::Printer
        };
        self.log(by, What::Resumed { number });
    }

    fn end(&mut self, phase: Phase, first: bool) {
        self.announce_print_now();
        let now = self.now;
        let by_you = self.pressed_lately(|what| matches!(what, Do::Stop));
        let bed = self.facts.heat.bed.now;
        let code = self.facts.error.clone();
        let code = code.filter(|code| code != STOPPED_BY_HAND);
        let finished = phase == Phase::Finished;
        // The printer forgets a print when it was switched off meanwhile.
        if !finished && phase != Phase::Failed && !by_you {
            return self.lose();
        }
        let Some(print) = &mut self.print else {
            return;
        };
        print.past.go_on(now.wall);
        print.pause = None;
        print.stage = Stage::Over;
        print.over_since = (!first).then_some(now.up);
        print.cooling = bed.map(|bed| Cooling::new(now.up, bed));
        let share = if finished {
            print.layer = print.layers.or(print.layer);
            print.percent = Some(100);
            100
        } else {
            print.percent.unwrap_or(0)
        };
        let ended = Ended {
            at: now.wall,
            finished,
            code: code.clone().filter(|_| !finished),
        };
        print.past.ended = Some(ended);
        let (number, name) = (print.past.number, print.past.name.clone());
        let (layer, layers) = (print.layer, print.layers);
        // After a restart nobody knows how long ago it ended.
        let started = print.past.started.filter(|_| !first);
        let took = started.map(|started| now.wall.minutes_since(started));
        let grams = print.file.as_ref().map(|file| file.grams());
        // A print that was started on the printer itself may have made one, too.
        if print.past.timelapse != Some(false) {
            self.orders.push(Order::Timelapse(Film {
                title: name.clone(),
                file: print.past.file.clone(),
                started: print.past.started,
                ended: now.wall,
                layers,
            }));
        }
        self.use_up(share);
        self.doing
            .retain(|press| !confirm::is_about_a_print(&press.doing.what));
        if finished {
            let done = What::Finished {
                number,
                name: name.clone(),
                took,
                grams,
            };
            self.log(Who::Printer, done);
            self.alert(Alert::finished(&name, took, grams, bed));
            if self.settings.bed_cool && !self.wishes.contains(&Wish::BedCool) {
                self.wishes.push(Wish::BedCool);
            }
        } else {
            let by = if by_you { Who::You } else { Who::Printer };
            if let Some(code) = code.as_deref().filter(|_| !by_you) {
                self.alert(Alert::stopped(code, &name, layer, layers));
            }
            let stopped = What::Stopped {
                number,
                name,
                code: code.filter(|_| !by_you),
                layer,
            };
            self.log(by, stopped);
        }
    }

    /// The print is over, and nobody saw how.
    fn lose(&mut self) {
        self.announce_print_now();
        let Some(print) = &mut self.print else {
            return;
        };
        print.past.go_on(self.now.wall);
        print.pause = None;
        print.stage = Stage::Over;
        print.gone = true;
        print.past.ended = Some(Ended {
            at: self.now.wall,
            finished: false,
            code: None,
        });
        let lost = What::Lost {
            number: print.past.number,
            name: print.past.name.clone(),
        };
        self.doing
            .retain(|press| !confirm::is_about_a_print(&press.doing.what));
        self.log(Who::Printer, lost);
    }

    /// After a restart, the page of the last print comes back as long as its bed is warm.
    fn show_again(&mut self, phase: Phase) {
        let (bed, chamber) = (self.facts.heat.bed.now, self.facts.heat.chamber.now);
        let ended = matches!(phase, Phase::Finished | Phase::Failed);
        let now = self.now.up;
        if let Some(print) = &mut self.print
            && let Some(bed) = bed.filter(|&bed| ended && !cool::is_cool(bed, chamber))
        {
            print.gone = false;
            print.cooling = Some(Cooling::new(now, bed));
        }
    }

    /// Follows the bed after a print, and takes the page away once the part comes off.
    pub(super) fn cool_down(&mut self) {
        let now = self.now.up;
        let (bed, chamber) = (self.facts.heat.bed.now, self.facts.heat.chamber.now);
        if !self.answers() {
            return;
        }
        let Some(print) = self
            .print
            .as_mut()
            .filter(|print| !print.is_on() && !print.gone)
        else {
            return;
        };
        let Some(bed) = bed else {
            return;
        };
        if let Some(cooling) = &mut print.cooling {
            cooling.read(now, bed);
        }
        if !cool::is_cool(bed, chamber) {
            return;
        }
        if print
            .over_since
            .is_none_or(|since| now.since(since) >= STAYS)
        {
            print.gone = true;
        }
        if self.wishes.contains(&Wish::BedCool) {
            let name = print.past.name.clone();
            self.wishes.retain(|wish| *wish != Wish::BedCool);
            self.alert(Alert::bed_cool(&name));
        }
    }

    /// The number of the print that is under way, which every press has to know.
    pub(super) fn running(&self) -> Option<u64> {
        let print = self.print.as_ref().filter(|print| print.is_on())?;
        Some(print.past.number)
    }

    pub(super) fn file(&self, id: &FileId) -> Option<&Arc<Sliced>> {
        self.files.iter().find(|file| file.id == *id)
    }
}
