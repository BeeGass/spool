//! Spools, the filament box, and filament on its way into a nozzle and out of it.

use spool_core::materials::{self, Material};
use spool_core::view::{Side, Source};

use super::heat::{BOX, Heated};

/// A spool as the printer knows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Spool {
    /// `PLA`, `PETG`, `PLA-S`.
    pub kind: String,
    /// What its chip calls it. Empty without a chip.
    pub name: String,
    /// `161616FF`, as the printer writes colours.
    pub colour: String,
    /// The maker's code for the material.
    pub code: String,
    pub nozzle: [u16; 2],
    pub chip: bool,
    /// What is left on it. The printer tells this only for a spool with a chip.
    pub grams: f64,
}

/// A full spool, in grams.
pub const FULL: f64 = 1000.0;

impl Spool {
    /// One of the maker's own, with a chip.
    pub fn with_chip(kind: &str, name: &str, colour: &str, grams: f64) -> Self {
        Self {
            name: name.to_owned(),
            chip: true,
            grams,
            ..Self::plain(kind, colour)
        }
    }

    /// One of any other brand.
    pub fn plain(kind: &str, colour: &str) -> Self {
        let material = materials::find(kind);
        Self {
            kind: kind.to_owned(),
            name: String::new(),
            colour: format!("{}FF", colour.trim_start_matches('#').to_uppercase()),
            code: material.map_or("", |m| m.code).to_owned(),
            nozzle: material.map_or([190, 230], |m| m.nozzle),
            chip: false,
            grams: FULL,
        }
    }

    pub fn percent(&self) -> i64 {
        if self.chip {
            (self.grams * 100.0 / FULL).round().clamp(0.0, 100.0) as i64
        } else {
            -1
        }
    }

    pub fn material(&self) -> Option<&'static Material> {
        materials::find(&self.kind)
    }
}

/// The filament box, an AMS 2 Pro. It feeds the left nozzle.
#[derive(Clone, Debug, PartialEq)]
pub struct FilamentBox {
    /// The printer is sold without one, too.
    pub is_there: bool,
    pub slots: [Option<Spool>; 4],
    /// Percent.
    pub humidity: f64,
    pub warmth: Heated,
    pub drying: Option<Drying>,
    /// A slot whose chip is being read, and for how many more seconds.
    pub reading: Option<(u8, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drying {
    /// Seconds.
    pub left: f64,
    pub hours: u32,
    pub degrees: u16,
    pub kind: String,
}

/// The box dries down to this, in percent, and covers 63 % of the way in this many seconds.
const DRIEST: f64 = 10.0;
const DRYING_TAKES: f64 = 90.0 * 60.0;

/// It is that much warmer in the box than in the room.
const BOX_AT_REST: f64 = 29.0;

impl FilamentBox {
    pub fn slot(&self, slot: u8) -> Option<&Spool> {
        self.slots.get(usize::from(slot).checked_sub(1)?)?.as_ref()
    }

    pub fn slot_mut(&mut self, slot: u8) -> Option<&mut Option<Spool>> {
        self.slots.get_mut(usize::from(slot).checked_sub(1)?)
    }

    /// One bit for each slot with a spool in it.
    pub fn filled(&self) -> u32 {
        (0..4).fold(0, |bits, n| {
            bits | u32::from(self.slots[n].is_some()) << n as u32
        })
    }

    pub fn pass(&mut self, seconds: f64) {
        if let Some((_, left)) = &mut self.reading {
            *left -= seconds;
            if *left <= 0.0 {
                self.reading = None;
            }
        }
        if let Some(drying) = &mut self.drying {
            drying.left -= seconds;
            self.warmth.target = drying.degrees;
            self.humidity = DRIEST + (self.humidity - DRIEST) * (-seconds / DRYING_TAKES).exp();
            if drying.left <= 0.0 {
                self.drying = None;
            }
        }
        if self.drying.is_none() {
            self.warmth.target = 0;
        }
        self.warmth.pass(seconds, BOX, BOX_AT_REST);
    }
}

/// Filament that is on its way into a nozzle or out of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub side: Side,
    /// What sits in the nozzle until it is pulled back.
    pub old: Option<Source>,
    /// What comes in. Nothing if the filament is only taken out.
    pub new: Option<Source>,
    pub step: Step,
    /// Seconds until the next step.
    pub left: f64,
    /// It is part of a print, so the heat stays on and nobody is asked.
    pub for_print: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Heating,
    Cutting,
    PullingBack,
    GoingIn,
    Grabbing,
    /// The spool outside is pushed in by hand, so the printer asks whether it came out.
    Asking,
    /// It cannot be fed in.
    Stuck,
    Rinsing,
}

impl Step {
    /// The lower byte of `ams_status`.
    pub fn number(self) -> u32 {
        match self {
            Self::Heating => 2,
            Self::Cutting => 3,
            Self::PullingBack => 4,
            Self::GoingIn | Self::Asking | Self::Stuck => 5,
            Self::Grabbing => 6,
            Self::Rinsing => 7,
        }
    }

    fn seconds(self) -> f64 {
        match self {
            // It ends when the nozzle is hot.
            Self::Heating => 0.0,
            Self::Cutting => 6.0,
            Self::PullingBack => 22.0,
            Self::GoingIn => 24.0,
            Self::Grabbing => 8.0,
            Self::Rinsing => 25.0,
            Self::Asking | Self::Stuck => f64::INFINITY,
        }
    }
}

impl Change {
    pub fn new(side: Side, old: Option<Source>, new: Option<Source>, for_print: bool) -> Self {
        Self {
            side,
            old,
            new,
            step: Step::Heating,
            left: 0.0,
            for_print,
        }
    }

    pub fn go_to(&mut self, step: Step) {
        self.step = step;
        self.left = step.seconds();
    }

    /// Lets time pass. Answers with true when everything is done.
    pub fn pass(&mut self, seconds: f64, hot: bool) -> bool {
        self.left -= seconds;
        if self.left > 0.0 || (self.step == Step::Heating && !hot) {
            return false;
        }
        let next = match self.step {
            Step::Heating if self.old.is_some() => Step::Cutting,
            Step::Cutting => Step::PullingBack,
            Step::Heating | Step::PullingBack => {
                if self.new.is_none() {
                    return true;
                }
                Step::GoingIn
            }
            Step::GoingIn if matches!(self.new, Some(Source::Outside(_))) && !self.for_print => {
                Step::Asking
            }
            Step::GoingIn => Step::Grabbing,
            Step::Grabbing => Step::Rinsing,
            Step::Rinsing => return true,
            Step::Asking | Step::Stuck => return false,
        };
        self.go_to(next);
        false
    }

    /// The old filament is out of the nozzle.
    pub fn is_empty(&self) -> bool {
        !matches!(self.step, Step::Heating | Step::Cutting | Step::PullingBack)
            || self.old.is_none()
    }
}

/// How the printer names a place for a spool: the unit in the upper byte and the slot in the lower one.
pub fn packed(source: Option<Source>) -> u32 {
    match source {
        Some(Source::Slot(slot)) => u32::from(slot.saturating_sub(1)),
        Some(Source::Outside(Side::Left)) => 254 << 8,
        Some(Source::Outside(Side::Right)) => 255 << 8,
        None => 0xFFFF,
    }
}

/// The place behind a unit and a slot in a command.
pub fn place(unit: i64, slot: i64) -> Option<Source> {
    match (unit, slot) {
        (0, 0..=3) => Some(Source::Slot(slot as u8 + 1)),
        (254, _) => Some(Source::Outside(Side::Left)),
        (255, _) => Some(Source::Outside(Side::Right)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_is_loaded_in_about_two_minutes() {
        let mut change = Change::new(
            Side::Left,
            Some(Source::Slot(2)),
            Some(Source::Slot(1)),
            false,
        );
        let mut steps = vec![change.step];
        let taken = (1..1000)
            .find(|&second| {
                let done = change.pass(1.0, second > 30);
                if steps.last() != Some(&change.step) {
                    steps.push(change.step);
                }
                done
            })
            .expect("it ends");
        assert_eq!(
            steps.iter().map(|step| step.number()).collect::<Vec<_>>(),
            [2, 3, 4, 5, 6, 7]
        );
        assert!((100..130).contains(&taken), "{taken} s");
    }

    #[test]
    fn a_spool_outside_waits_for_an_answer() {
        let mut change = Change::new(Side::Right, None, Some(Source::Outside(Side::Right)), false);
        for _ in 0..500 {
            assert!(!change.pass(1.0, true));
        }
        assert_eq!(change.step, Step::Asking);
    }

    #[test]
    fn drying_brings_the_humidity_from_24_to_19_in_40_minutes() {
        let mut filament = FilamentBox {
            is_there: true,
            slots: [None, None, None, None],
            humidity: 24.0,
            warmth: Heated::at(29, 0),
            drying: Some(Drying {
                left: 12.0 * 3600.0,
                hours: 12,
                degrees: 45,
                kind: "PLA".into(),
            }),
            reading: None,
        };
        filament.pass(40.0 * 60.0);
        assert_eq!(filament.humidity.round(), 19.0);
        assert_eq!(filament.warmth.degrees(), 45);
        filament.pass(12.0 * 3600.0);
        assert_eq!(filament.drying, None);
    }

    #[test]
    fn places_have_numbers() {
        assert_eq!(packed(Some(Source::Slot(2))), 1);
        assert_eq!(packed(Some(Source::Outside(Side::Right))), 0xFF00);
        assert_eq!(packed(None), 0xFFFF);
        assert_eq!(place(0, 3), Some(Source::Slot(4)));
        assert_eq!(place(255, 0), Some(Source::Outside(Side::Right)));
        assert_eq!(place(3, 0), None);
    }
}
