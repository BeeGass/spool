//! When a press counts as done: once the printer's report shows it, and never by the reply alone, except
//! for the few things that the printer reports nowhere else.

use crate::facts::{Facts, Phase};
use crate::time::{MINUTE, SECOND};
use crate::view::{Do, Heater, Source, WarmUp};

/// Codes with which the printer asks whether filament comes out of the nozzle.
pub const ASKS: [&str; 4] = ["07FF 8006", "07FF 8007", "07FE 8006", "07FE 8007"];

/// What has come back about a press so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// The printer has answered it with success.
    pub replied: bool,
    /// The printer was seen at it, or has answered and had the time to show that it is.
    pub began: bool,
}

/// How long the printer gets, in milliseconds. `None` for what the service answers by itself.
pub fn patience(what: &Do) -> Option<u64> {
    Some(match what {
        Do::Pause | Do::Resume => 20 * SECOND,
        Do::Stop | Do::Start { .. } | Do::WifiOn | Do::CameOut { .. } => 30 * SECOND,
        Do::Skip { .. }
        | Do::Move { .. }
        | Do::Push { .. }
        | Do::SetSpool { .. }
        | Do::TakeOff { .. } => 10 * SECOND,
        Do::Light { .. }
        | Do::Speed { .. }
        | Do::Heat { .. }
        | Do::WarmUp { .. }
        | Do::Air { .. }
        | Do::Fan { .. } => 5 * SECOND,
        Do::Home => 90 * SECOND,
        Do::Load { .. } | Do::Unload { .. } | Do::Dry { .. } | Do::StopDrying => 15 * SECOND,
        Do::ReadChip { .. } => MINUTE,
        Do::BedIsClear { .. } | Do::TellMe { .. } | Do::TestAlert | Do::TryNow => return None,
    })
}

/// Whether the printer is seen to be at it. Asked only about what looks the same before and after, so that
/// the state from before is not taken for the result.
pub fn is_under_way(what: &Do, now: &Facts) -> bool {
    match what {
        Do::Home => now.homed == Some(false),
        Do::ReadChip { slot } => !chip_is_read(now, *slot),
        _ => false,
    }
}

fn chip_is_read(now: &Facts, slot: u8) -> bool {
    now.chips_read >> slot.saturating_sub(1) & 1 == 1
}

/// Whether the printer's report shows that a press took effect.
pub fn is_done(what: &Do, now: &Facts, heard: Heard) -> bool {
    let target = |heater: Heater, to: u16| now.heat.of(heater).target == Some(to);
    let printing = now.phase.is_some_and(Phase::is_printing);
    let holds = |source: Source| {
        now.nozzles.left.holds == Some(source) || now.nozzles.right.holds == Some(source)
    };
    match what {
        Do::Pause => now.phase == Some(Phase::Paused),
        Do::Resume => matches!(now.phase, Some(Phase::Running | Phase::Preparing)),
        Do::Stop => now.phase.is_some() && !printing,
        Do::Skip { part } => now.skipped.contains(part),
        Do::Light { on } => now.light == Some(*on),
        Do::Speed { to } => now.speed == Some(*to),
        Do::Heat { what, to } => target(*what, to.unwrap_or(0)),
        Do::WarmUp { material } => {
            let (nozzle, bed) = WarmUp::degrees(*material);
            target(Heater::Left, nozzle) && target(Heater::Bed, bed)
        }
        Do::Air { path } => now.air.path == Some(*path),
        Do::Fan { which, percent } => now
            .air
            .fan(*which)
            .is_some_and(|now| now.abs_diff(*percent) <= 5),
        Do::Home => heard.began && now.homed != Some(false),
        // The printer does not report where its head is.
        Do::Move { .. } | Do::Push { .. } => heard.replied,
        // From here on the page about the loading follows it.
        Do::Load { from } => now.changing.is_some() || holds(*from),
        Do::Unload { from } => now.changing.is_some() || !holds(*from),
        Do::CameOut { .. } => {
            heard.replied
                && !now
                    .error
                    .as_deref()
                    .is_some_and(|code| ASKS.contains(&code))
        }
        Do::ReadChip { slot } => heard.began && chip_is_read(now, *slot),
        Do::SetSpool {
            at, kind, colour, ..
        } => {
            let spool = match at {
                Source::Slot(slot) => now
                    .ams
                    .as_ref()
                    .and_then(|ams| ams.slots.get(usize::from(*slot).checked_sub(1)?)?.as_ref()),
                Source::Outside(side) => now.outside.get(*side).as_ref(),
            };
            spool.is_some_and(|spool| spool.kind == *kind && spool.colour == Some(*colour))
        }
        Do::TakeOff { side } => now.outside.get(*side).is_none(),
        Do::Dry { .. } => now.ams.as_ref().is_some_and(|ams| ams.drying.is_some()),
        Do::StopDrying => now.ams.as_ref().is_some_and(|ams| ams.drying.is_none()),
        // The console itself knows about these.
        Do::Start { .. }
        | Do::BedIsClear { .. }
        | Do::TellMe { .. }
        | Do::WifiOn
        | Do::TestAlert
        | Do::TryNow => false,
    }
}

/// The place whose spool a press describes.
fn described(what: &Do) -> Option<Source> {
    match what {
        Do::SetSpool { at, .. } => Some(*at),
        Do::TakeOff { side } => Some(Source::Outside(*side)),
        _ => None,
    }
}

/// Whether a new press takes the place of one that still waits: the same key, or the same scale.
pub fn replaces(new: &Do, old: &Do) -> bool {
    match (new, old) {
        (Do::Heat { what: new, .. }, Do::Heat { what: old, .. }) => new == old,
        (Do::Fan { which: new, .. }, Do::Fan { which: old, .. }) => new == old,
        // Each step counts.
        (Do::Move { .. } | Do::Push { .. }, _) => false,
        _ if described(new).is_some() => described(new) == described(old),
        _ => std::mem::discriminant(new) == std::mem::discriminant(old),
    }
}

/// Whether pressing twice does the same as pressing once, so the second press is not sent.
pub fn once_is_enough(what: &Do) -> bool {
    !matches!(
        what,
        Do::Move { .. } | Do::Push { .. } | Do::Heat { .. } | Do::Fan { .. } | Do::Light { .. }
    )
}

/// Whether a press means nothing any more once the print is over.
pub fn is_about_a_print(what: &Do) -> bool {
    matches!(
        what,
        Do::Pause | Do::Resume | Do::Stop | Do::Skip { .. } | Do::Speed { .. }
    )
}
