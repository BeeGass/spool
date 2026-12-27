//! Spools, their weight, a filament on its way in or out, and drying.

use super::{Alert, Console, MINUTE, Moment, Order, Print, SECOND, Weight};
use crate::confirm::ASKS;
use crate::facts::Facts;
use crate::history::{Dried, What, Who};
use crate::texts;
use crate::time::Timestamp;
use crate::tint::Rgb;
use crate::view::{
    Ams, Do, Failure, Hitch, LoadStep, Loading, Minutes, Side, Sides, Source, Spool, Wish,
};

/// The AMS needs this long to notice that a spool has no chip.
const CHIP_IS_READ: u64 = 10 * SECOND;

/// If nobody has said until then what a spool is, the log gets it without its material.
const NOBODY_KNOWS: u64 = MINUTE;

/// Without a step for this long, a filament is stuck.
const STUCK_AFTER: u64 = 5 * MINUTE;

/// The printer says that it is done, but the nozzle does not hold what it should yet.
const ARRIVES_LATE: u64 = 15 * SECOND;

/// A filament on its way in or out.
#[derive(Clone, Debug)]
pub(super) struct Load {
    to: Option<Source>,
    from: Option<Source>,
    side: Side,
    step: LoadStep,
    /// When this step began.
    since: Moment,
    /// Since when the printer says that it is done.
    over: Option<Moment>,
    by: Who,
}

#[derive(Clone, Debug)]
pub(super) struct Dry {
    past: Dried,
    left: Option<Minutes>,
}

impl Dry {
    /// A drying that the log tells about after a restart.
    pub fn remembered(past: Dried) -> Self {
        Self { past, left: None }
    }

    /// What was left when it was last seen, or what the clock says after a restart.
    fn left(&self, now: Timestamp) -> Minutes {
        self.left.unwrap_or_else(|| {
            let whole = self.past.hours.map_or(0, |hours| Minutes::from(hours) * 60);
            whole.saturating_sub(now.minutes_since(self.past.started))
        })
    }
}

/// The four slots, each with its place.
fn slots() -> impl Iterator<Item = (usize, Source)> {
    (0..4).map(|n| (n, Source::Slot(n as u8 + 1)))
}

impl Console {
    pub(super) fn side_of(&self, source: Source) -> Side {
        match source {
            Source::Slot(_) => self.facts.ams.as_ref().map_or(Side::Left, |ams| ams.side),
            Source::Outside(side) => side,
        }
    }

    pub(super) fn spool(&self, source: Source) -> Option<Spool> {
        let spool = match source {
            Source::Slot(slot) => {
                let ams = self.facts.ams.as_ref()?;
                ams.slots.get(usize::from(slot).checked_sub(1)?)?
            }
            Source::Outside(side) => self.facts.outside.get(side),
        };
        Some(self.weighed(source, spool.clone()?))
    }

    /// Adds the weight that somebody typed in, as long as it is the same spool.
    fn weighed(&self, at: Source, mut spool: Spool) -> Spool {
        let same = |weight: &&Weight| {
            weight.at == at && weight.kind == spool.kind && weight.colour == spool.colour
        };
        if !spool.chip
            && let Some(weight) = self.weights.iter().find(same)
        {
            spool.grams = Some(weight.grams);
        }
        spool
    }

    /// The AMS as the app shows it.
    pub(super) fn ams(&self) -> Option<Ams> {
        let mut ams = self.facts.ams.clone()?;
        for (n, at) in slots() {
            ams.slots[n] = ams.slots[n].take().map(|spool| self.weighed(at, spool));
        }
        if let (Some(drying), Some(dry)) = (&mut ams.drying, &self.drying) {
            drying.started = Some(dry.past.started);
            drying.humidity_before = dry.past.humidity_before;
        }
        Some(ams)
    }

    pub(super) fn outside(&self) -> Sides<Option<Spool>> {
        Sides {
            left: self.spool(Source::Outside(Side::Left)),
            right: self.spool(Source::Outside(Side::Right)),
        }
    }

    pub(super) fn weigh(&mut self, at: Source, kind: &str, colour: Rgb, grams: Option<u16>) {
        self.weights.retain(|weight| weight.at != at);
        if let Some(grams) = grams {
            self.weights.push(Weight {
                at,
                kind: kind.to_owned(),
                colour: Some(colour),
                grams,
            });
        }
        self.orders.push(Order::Keep(self.weights.clone()));
    }

    pub(super) fn spool_is_empty(&mut self, at: Source) {
        let before = self.weights.len();
        self.weights.retain(|weight| weight.at != at);
        if self.weights.len() != before {
            self.orders.push(Order::Keep(self.weights.clone()));
        }
    }

    /// Takes off what a print has used, or the share of it that was printed.
    pub(super) fn use_up(&mut self, percent: u8) {
        let needs = self.print.as_ref().map(Print::needs).unwrap_or_default();
        let mut changed = false;
        for weight in &mut self.weights {
            let used = needs.iter().find(|(source, _)| *source == weight.at);
            if let Some((_, grams)) = used {
                let used = (u32::from(*grams) * u32::from(percent) + 50) / 100;
                weight.grams = weight.grams.saturating_sub(used as u16);
                changed = true;
            }
        }
        if changed {
            self.orders.push(Order::Keep(self.weights.clone()));
        }
    }

    pub(super) fn follow_spools(&mut self, old: &Facts, first: bool) {
        if first {
            return;
        }
        let (Some(before), Some(ams)) = (&old.ams, &self.facts.ams) else {
            return;
        };
        for (n, _) in slots() {
            match (&before.slots[n], &ams.slots[n]) {
                (None, Some(_)) => self.put_in[n] = Some(self.now.up),
                (_, None) => self.put_in[n] = None,
                (Some(_), Some(_)) => {}
            }
        }
        self.announce_spools();
    }

    /// Writes a new spool into the log, once it is certain what it is.
    pub(super) fn announce_spools(&mut self) {
        for (n, at) in slots() {
            let (Some(since), Some(spool)) = (self.put_in[n], self.spool(at)) else {
                continue;
            };
            let waited = self.now.up.since(since);
            let certain = spool.chip
                || waited >= NOBODY_KNOWS
                || (waited >= CHIP_IS_READ && !spool.kind.is_empty());
            if certain {
                self.put_in[n] = None;
                let put = What::SpoolPut {
                    at,
                    kind: spool.kind,
                    colour: spool.colour,
                    chip: spool.chip,
                };
                self.log(Who::You, put);
            }
        }
    }

    pub(super) fn follow_loading(&mut self, old: &Facts) {
        if self.is_busy() {
            // A print changes its filament by itself.
            self.loading = None;
            return;
        }
        let now = self.now.up;
        let Some(step) = self.facts.changing else {
            self.finish_loading();
            return;
        };
        if let Some(load) = &mut self.loading {
            load.over = None;
            if step > load.step {
                load.step = step;
                load.since = now;
            }
            return;
        }
        let pressed = self.last_pressed(|what| match what {
            Do::Load { from } => Some((Some(*from), *from)),
            Do::Unload { from } => Some((None, *from)),
            _ => None,
        });
        let (to, side) = match pressed {
            Some((to, at)) => (to, self.side_of(at)),
            None => {
                let to = self.facts.changing_to;
                let active = self.facts.active.unwrap_or(Side::Left);
                (to, to.map_or(active, |to| self.side_of(to)))
            }
        };
        self.loading = Some(Load {
            to,
            from: old.nozzles.get(side).holds,
            side,
            step,
            since: now,
            over: None,
            by: if pressed.is_some() {
                Who::You
            } else {
                Who::Printer
            },
        });
    }

    fn finish_loading(&mut self) {
        if self.hitch().is_some() {
            return;
        }
        let now = self.now.up;
        let Some(load) = &mut self.loading else {
            return;
        };
        let nozzle = self.facts.nozzles.get(load.side);
        let (there, what) = match (load.to, load.from) {
            (Some(to), _) => (nozzle.holds == Some(to), Some(What::Loaded { from: to })),
            (None, Some(from)) => (!nozzle.has_filament(), Some(What::Unloaded { from })),
            (None, None) => (true, None),
        };
        if !there {
            load.over.get_or_insert(now);
            return;
        }
        let by = load.by;
        self.loading = None;
        if let Some(what) = what {
            self.log(by, what);
        }
    }

    /// What keeps the filament from going on, and the printer's message about it.
    pub(super) fn hitch(&self) -> Option<(Hitch, Option<&str>)> {
        let load = self.loading.as_ref()?;
        let code = self.facts.error.as_deref();
        match code {
            Some(asks) if ASKS.contains(&asks) => Some((Hitch::Asks, code)),
            Some(stuck) if texts::is_stuck(stuck) => Some((Hitch::Stuck, code)),
            _ if self.now.up.since(load.since) >= STUCK_AFTER => Some((Hitch::Stuck, None)),
            _ => None,
        }
    }

    pub(super) fn watch_loading(&mut self) {
        let now = self.now.up;
        let is_late = |load: &mut Load| {
            load.over
                .is_some_and(|over| now.since(over) >= ARRIVES_LATE)
        };
        let Some(load) = self.loading.take_if(is_late) else {
            return;
        };
        let what = match (load.to, load.from) {
            (Some(from), _) => Do::Load { from },
            (None, Some(from)) => Do::Unload { from },
            (None, None) => return,
        };
        self.has_failed(what, Failure::NoEffect);
    }

    pub(super) fn loading(&self) -> Option<Loading> {
        let load = self.loading.as_ref()?;
        let hitch = self.hitch();
        Some(Loading {
            to: load.to,
            from: load.from,
            side: load.side,
            step: load.step,
            hitch: hitch.map(|(hitch, _)| hitch),
            message: hitch
                .and_then(|(_, code)| code)
                .map(|code| self.message(code)),
        })
    }

    pub(super) fn follow_drying(&mut self, first: bool) {
        let ams = self.facts.ams.as_ref();
        let humidity = ams.and_then(|ams| ams.humidity);
        let drying = ams.and_then(|ams| ams.drying.clone());
        let now = self.now.wall;
        match (&mut self.drying, drying) {
            (Some(dry), Some(drying)) => dry.left = Some(drying.left),
            (None, Some(drying)) => {
                // On the first report it may have been running for hours.
                let passed = drying.of.map_or(0, |of| of.saturating_sub(drying.left));
                let past = Dried {
                    started: if first {
                        now.plus_minutes(-i64::from(passed))
                    } else {
                        now
                    },
                    degrees: drying.degrees,
                    hours: drying.of.and_then(|of| u8::try_from(of / 60).ok()),
                    humidity_before: humidity.filter(|_| !first),
                };
                self.drying = Some(Dry {
                    past,
                    left: Some(drying.left),
                });
                let by = if self.pressed_lately(|what| matches!(what, Do::Dry { .. })) {
                    Who::You
                } else {
                    Who::Printer
                };
                let began = What::Drying {
                    degrees: past.degrees,
                    hours: past.hours,
                    humidity: past.humidity_before,
                };
                self.log_at(past.started, by, began);
            }
            // When the AMS is gone from the report, nobody knows what it does.
            (Some(_), None) if self.facts.ams.is_some() => self.end_drying(),
            (_, None) => {}
        }
    }

    fn end_drying(&mut self) {
        let Some(dry) = self.drying.take() else {
            return;
        };
        let stopped = self.pressed_lately(|what| matches!(what, Do::StopDrying));
        let done = !stopped && dry.left(self.now.wall) <= 2;
        let by = if stopped { Who::You } else { Who::Printer };
        self.log(by, What::DryingEnded { done });
        if done && self.wishes.contains(&Wish::DryingDone) {
            let past = dry.past;
            self.alert(Alert::dry(past.hours, past.degrees));
        }
        self.wish(Wish::DryingDone, false);
    }
}
