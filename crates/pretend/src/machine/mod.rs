//! The printer itself: what it holds, what it does, and how that changes with time. It has no clock and no
//! network. Somebody else tells it how many seconds have passed and which command has arrived.

mod commands;
pub mod filament;
pub mod heat;
pub mod job;
mod scenes;

use spool_core::facts::Phase;
use spool_core::view::{Side, Sides, Source};

use crate::Habits;
pub use commands::Answer;
use filament::{Change, FilamentBox, Spool, Step};
use heat::{BED, CHAMBER, Heated, NOZZLE};
use job::{Job, Order, Plan, Until, stage};

/// It is as warm as this in the room.
const ROOM: f64 = 25.0;

/// How much of the bed's heat arrives in the chamber.
const FROM_THE_BED: f64 = 0.175;

/// The messages it can show, as `print_error`.
pub mod error {
    pub const NOTHING: u32 = 0;
    pub const PAUSED_BY_HAND: u32 = 0x0300_8001;
    pub const LOOSE_STRANDS: u32 = 0x0300_8003;
    pub const STOPPED: u32 = 0x0300_400C;
    pub const FILE_IS_MISSING: u32 = 0x0500_4002;
    pub const FILE_IS_BROKEN: u32 = 0x0500_4003;
    pub const STICK_FAILS: u32 = 0x0500_C010;
    pub const NO_WAY_IN: u32 = 0x0700_8006;
    pub const SLOT_RAN_OUT: u32 = 0x0700_8011;
    /// The spool outside on the left is empty, and the one on the right.
    pub const OUTSIDE_RAN_OUT: [u32; 2] = [0x07FE_8011, 0x07FF_8011];
    /// Whether filament comes out of the left nozzle, and of the right one.
    pub const DID_IT_COME_OUT: [u32; 2] = [0x07FE_8007, 0x07FF_8007];
}

#[derive(Clone, Debug)]
pub struct Machine {
    pub habits: Habits,
    pub nozzles: Sides<Nozzle>,
    pub bed: Heated,
    pub chamber: Heated,
    pub fans: Fans,
    /// The flaps keep the warm air inside.
    pub keeps_warm: bool,
    pub light: bool,
    /// 1 silent, 2 standard, 3 sport, 4 ludicrous.
    pub level: u8,
    pub homed: bool,
    pub phase: Phase,
    pub stage: i64,
    /// Of the print, or of the last one.
    pub name: String,
    pub job: Option<Job>,
    /// How many prints there have been.
    pub prints: u32,
    /// The message on its screen, as a number.
    pub error: u32,
    pub filament: FilamentBox,
    /// The spools that hang outside, one for each nozzle.
    pub outside: Sides<Option<Spool>>,
    pub change: Option<Change>,
    /// Seconds until the head has found its corner.
    homing: Option<f64>,
    /// Seconds until the air is clean and the print is over.
    ending: Option<f64>,
    /// Prints with a timelapse that has not become a video yet.
    pub videos: Vec<Plan>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nozzle {
    pub heat: Heated,
    /// The spool whose filament is in it.
    pub holds: Option<Source>,
    /// Which one it was before.
    pub before: Option<Source>,
}

/// In percent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fans {
    pub part: u8,
    pub left: u8,
    pub right: u8,
    pub exhaust: u8,
}

/// The changes that everybody hears of at once, however fast the time runs.
#[derive(PartialEq)]
struct Mark {
    phase: Phase,
    stage: i64,
    step: Option<Step>,
    error: u32,
    homed: bool,
}

/// No step in time is longer than this, in seconds.
const STEP: f64 = 1.0;

/// How long the print goes on after its last layer: the nozzle is wiped, the bed goes down, and the air is
/// sucked through the filter.
const ENDING: f64 = 40.0;

impl Fans {
    /// What a sliced file asks for from the second layer on.
    fn while_printing(kind: &str) -> Self {
        let [part, left, right, exhaust] = if kind.starts_with("PLA") {
            [100, 70, 70, 30]
        } else {
            [50, 30, 30, 20]
        };
        Self {
            part,
            left,
            right,
            exhaust,
        }
    }
}

impl Machine {
    /// The nozzle in use.
    pub fn active(&self) -> Side {
        match (&self.change, &self.job) {
            (Some(change), _) => change.side,
            (None, Some(job)) if self.phase.is_printing() => job.side_in_use(),
            _ => Side::Left,
        }
    }

    /// Minutes at the chosen speed, in percent of the usual one.
    pub fn pace(&self) -> u32 {
        match self.level {
            1 => 50,
            3 => 124,
            4 => 166,
            _ => 100,
        }
    }

    pub fn spool(&self, source: Source) -> Option<&Spool> {
        match source {
            Source::Slot(slot) => self.filament.slot(slot),
            Source::Outside(side) => self.outside.get(side).as_ref(),
        }
    }

    fn spool_mut(&mut self, source: Source) -> Option<&mut Option<Spool>> {
        match source {
            Source::Slot(slot) => self.filament.slot_mut(slot),
            Source::Outside(side) => Some(self.outside.get_mut(side)),
        }
    }

    /// A spool is hung up or put into a slot.
    pub fn put_in(&mut self, at: Source, spool: Spool) {
        if let Some(place) = self.spool_mut(at) {
            *place = Some(spool);
        }
    }

    pub fn take_out(&mut self, at: Source) {
        if let Some(place) = self.spool_mut(at) {
            *place = None;
        }
    }

    /// The printer as it is sold without a filament box. What was in slot 1 hangs outside.
    pub fn without_box(&mut self) {
        let left = Source::Outside(Side::Left);
        self.filament.is_there = false;
        let mut slots = std::mem::take(&mut self.filament.slots);
        if let Some(spool) = slots[0].take() {
            // Nobody reads its chip there.
            let spool = Spool {
                chip: false,
                name: String::new(),
                ..spool
            };
            self.put_in(left, spool);
        }
        for side in Side::BOTH {
            let nozzle = self.nozzles.get_mut(side);
            if matches!(nozzle.holds, Some(Source::Slot(_))) {
                nozzle.holds = Some(left);
            }
        }
    }

    /// Whether filament from the box sticks out of it. Then it refuses to dry.
    pub fn is_box_in_use(&self) -> bool {
        Side::BOTH
            .into_iter()
            .any(|side| matches!(self.nozzles.get(side).holds, Some(Source::Slot(_))))
    }

    /// Lets time pass, but only until something happens that everybody should hear of. Answers with the
    /// seconds that are left over.
    pub fn pass(&mut self, mut seconds: f64) -> f64 {
        let before = self.mark();
        while seconds > 0.0 && self.mark() == before {
            let step = seconds.min(STEP);
            self.step(step);
            seconds -= step;
        }
        seconds
    }

    fn mark(&self) -> Mark {
        Mark {
            phase: self.phase,
            stage: self.stage,
            step: self.change.as_ref().map(|change| change.step),
            error: self.error,
            homed: self.homed,
        }
    }

    fn step(&mut self, seconds: f64) {
        self.warm(seconds);
        self.filament.pass(seconds);
        self.find_the_corner(seconds);
        self.move_filament(seconds);
        match self.phase {
            Phase::Preparing | Phase::Running => self.print(seconds),
            Phase::Idle | Phase::Paused | Phase::Finished | Phase::Failed => {}
        }
    }

    fn warm(&mut self, seconds: f64) {
        let bed = self.bed.now;
        self.chamber
            .pass(seconds, CHAMBER, ROOM + FROM_THE_BED * (bed - ROOM));
        self.bed.pass(seconds, BED, self.chamber.now);
        for side in Side::BOTH {
            // The other nozzle and the warm air keep an unheated one a little above the chamber.
            let rest = if self.nozzles.get(other(side)).heat.target > 0 {
                self.chamber.now + 7.0
            } else {
                self.chamber.now
            };
            self.nozzles.get_mut(side).heat.pass(seconds, NOZZLE, rest);
        }
    }

    fn find_the_corner(&mut self, seconds: f64) {
        if let Some(left) = &mut self.homing {
            *left -= seconds;
            if *left <= 0.0 {
                self.homing = None;
                self.homed = true;
                if !self.phase.is_printing() {
                    self.stage = stage::IDLE;
                }
            }
        }
    }

    fn move_filament(&mut self, seconds: f64) {
        let Some(mut change) = self.change.take() else {
            return;
        };
        // During a pause everything stays where it is.
        if self.phase == Phase::Paused && change.for_print {
            self.change = Some(change);
            return;
        }
        let nozzle = self.nozzles.get_mut(change.side);
        let was_empty = change.is_empty();
        let hot = nozzle.heat.target > 0 && nozzle.heat.is_reached();
        let done = change.pass(seconds, hot);
        if change.is_empty() && !was_empty {
            nozzle.before = nozzle.holds.take();
        }
        match change.step {
            Step::Asking if self.error == error::NOTHING => {
                self.error = error::DID_IT_COME_OUT[usize::from(change.side == Side::Right)];
            }
            _ => {}
        }
        if done {
            self.finish_change(&change);
        } else {
            self.change = Some(change);
        }
    }

    fn finish_change(&mut self, change: &Change) {
        let nozzle = self.nozzles.get_mut(change.side);
        if nozzle.holds != change.new {
            nozzle.before = nozzle.holds;
            nozzle.holds = change.new;
        }
        if !change.for_print {
            nozzle.heat.target = 0;
        }
    }

    fn print(&mut self, seconds: f64) {
        let Some(mut job) = self.job.take() else {
            return;
        };
        match job.tasks.front_mut() {
            Some(task) => {
                self.stage = task.stage;
                let done = match &mut task.until {
                    Until::Seconds(left) => {
                        *left -= seconds;
                        *left <= 0.0
                    }
                    Until::BedIsHot => self.bed.is_reached(),
                    Until::Loaded => self.is_loaded(&job),
                };
                if done {
                    job.tasks.pop_front();
                    // The next stage shows at once, without a moment of the last one.
                    self.stage = job.tasks.front().map_or(stage::PRINTING, |task| task.stage);
                }
            }
            None => self.lay_down(&mut job, seconds),
        }
        self.job = Some(job);
    }

    /// Whether every spool of the print is in its nozzle. If not, it starts to bring the next one in.
    fn is_loaded(&mut self, job: &Job) -> bool {
        if self.change.is_some() {
            return false;
        }
        for side in Side::BOTH {
            let wanted = job
                .plan
                .filaments
                .iter()
                .position(|filament| filament.side == side)
                .and_then(|filament| job.spool(filament));
            let held = self.nozzles.get(side).holds;
            if wanted.is_some() && held != wanted {
                self.nozzles.get_mut(side).heat.target = job.nozzle_heat(side);
                self.change = Some(Change::new(side, held, wanted, true));
                return false;
            }
        }
        true
    }

    /// One moment of printing.
    fn lay_down(&mut self, job: &mut Job, seconds: f64) {
        if let Some(left) = &mut self.ending {
            *left -= seconds;
            if *left <= 0.0 {
                self.finish(job);
            }
            return;
        }
        let whole = job.plan.course.seconds();
        let seconds = (seconds * f64::from(self.pace()) / 100.0).min(whole - job.done);
        let feeding = job.feeding();
        let layer = job.layer();
        job.done += seconds;
        if let Some(source) = job.spool(feeding) {
            let used = job.thirst() * seconds;
            if let Some(spool) = self.spool_mut(source).and_then(Option::as_mut) {
                spool.grams -= used;
                if spool.grams <= 0.0 {
                    self.run_out(source);
                    return;
                }
            }
        }
        if layer < 2 && job.layer() >= 2 {
            let kind = job.plan.filaments.first().map_or("", |f| f.kind.as_str());
            self.fans = Fans::while_printing(kind);
        }
        if job.done >= whole {
            for side in Side::BOTH {
                self.nozzles.get_mut(side).heat.target = 0;
            }
            self.bed.target = 0;
            self.chamber.target = 0;
            self.fans = Fans {
                exhaust: 100,
                ..Fans::default()
            };
            self.stage = stage::CLEANING_THE_AIR;
            self.ending = Some(ENDING);
        }
    }

    fn finish(&mut self, job: &Job) {
        self.ending = None;
        self.fans = Fans::default();
        self.phase = Phase::Finished;
        self.stage = stage::IDLE;
        if job.order.timelapse {
            self.videos.push(job.plan.clone());
        }
    }

    /// A spool is empty in the middle of a print. Its end stays in the nozzle until there is a new one.
    pub fn run_out(&mut self, source: Source) {
        self.take_out(source);
        self.phase = Phase::Paused;
        self.stage = stage::CHANGING_FILAMENT;
        self.error = match source {
            Source::Slot(_) => error::SLOT_RAN_OUT,
            Source::Outside(side) => error::OUTSIDE_RAN_OUT[usize::from(side == Side::Right)],
        };
    }

    /// Pauses with one of the printer's own messages, such as the one about loose strands.
    pub fn pause_with(&mut self, message: u32) {
        if matches!(self.phase, Phase::Preparing | Phase::Running) {
            self.phase = Phase::Paused;
            self.stage = stage::PAUSED;
            self.error = message;
        }
    }

    /// A print was started, and nobody has stopped it before its file was read.
    pub fn waits_for_a_file(&self) -> bool {
        self.phase == Phase::Preparing && self.job.is_none()
    }

    /// Begins with a print whose file has been read.
    pub fn begin(&mut self, order: Order, plan: Plan) {
        let job = Job::new(order, plan);
        for side in Side::BOTH {
            self.nozzles.get_mut(side).heat.target = job.nozzle_heat(side);
        }
        self.bed.target = job.bed_heat();
        self.error = error::NOTHING;
        self.ending = None;
        self.phase = Phase::Running;
        self.stage = job.tasks.front().map_or(stage::PRINTING, |task| task.stage);
        self.job = Some(job);
    }

    /// The file could not be printed.
    pub fn fail(&mut self, message: u32) {
        self.phase = Phase::Failed;
        self.stage = stage::IDLE;
        self.error = message;
    }

    fn all_off(&mut self) {
        for side in Side::BOTH {
            self.nozzles.get_mut(side).heat.target = 0;
        }
        self.bed.target = 0;
        self.chamber.target = 0;
        self.fans = Fans::default();
    }
}

pub fn other(side: Side) -> Side {
    match side {
        Side::Left => Side::Right,
        Side::Right => Side::Left,
    }
}
