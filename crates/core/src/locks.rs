//! What may be pressed when. The app asks here to draw a key as locked, and the service asks here again
//! when a press arrives. So an old page on the phone cannot get around a lock.

use serde::{Deserialize, Serialize};

use crate::materials;
use crate::spools;
use crate::time::Timestamp;
use crate::view::{Do, Screen, Side, Sliced, Source, Spool, Stick, View};

/// A nozzle colder than this grinds its filament down instead of pushing it out.
pub const WARM_ENOUGH: u16 = 180;

/// The AMS 2 Pro cannot dry hotter or colder than this.
pub const DRYING: (u8, u8) = (40, 65);

/// What PLA bears, and nothing that is dried bears less.
const SOFTEST: u8 = 45;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    pub why: Why,
    pub until: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The press was meant for a print that is over.
    OldPage,
    NoAnswer,
    WifiIsOn,
    BedNotClear,
    StillPrinting {
        name: String,
    },
    /// The same, for the keys that move something by hand.
    Printing,
    /// The same, for the keys that move filament, warm the AMS or change what a spool is.
    Feeding,
    NothingPrints,
    NotPaused,
    AlreadyPaused,
    DoorOpen,
    NoStick,
    StickFaulty,
    StickReadOnly,
    Drying,
    NotDrying,
    Loading {
        from: Source,
    },
    NoSpoolFits {
        side: Side,
        kind: String,
    },
    OtherNozzle {
        side: Side,
        needs: u8,
        has: u8,
    },
    NotThere,
    ColdNozzle {
        side: Side,
    },
    SlotEmpty {
        slot: u8,
    },
    NotInNozzle,
    NothingAsked,
    FilamentInNozzle,
    EndsNotOut,
    HasChip,
    TooHot {
        most: u16,
    },
    TooCool {
        least: u16,
    },
    NoSuchStep,
    LastPart,
    AlreadySkipped,
}

impl From<Why> for Lock {
    fn from(why: Why) -> Self {
        Self { why, until: None }
    }
}

/// Why this cannot be done now, or `None` if it can. `file` is the file that a start is about.
pub fn check(view: &View, what: &Do, file: Option<&Sliced>) -> Option<Lock> {
    refuse(view, what, file).err()
}

type Allowed = Result<(), Lock>;

fn unless(fine: bool, why: Why) -> Allowed {
    if fine { Ok(()) } else { Err(why.into()) }
}

fn refuse(view: &View, what: &Do, file: Option<&Sliced>) -> Allowed {
    match what {
        Do::WifiOn => {
            return unless(matches!(view.screen, Screen::Guard { .. }), Why::WifiIsOn);
        }
        Do::TellMe { .. } | Do::TestAlert | Do::TryNow => return Ok(()),
        _ => unless(view.answers(), Why::NoAnswer)?,
    }
    match what {
        Do::Start { spools, .. } => start(view, spools, file),
        Do::Pause => {
            unless(view.is_printing(), Why::NothingPrints)?;
            unless(!view.is_paused(), Why::AlreadyPaused)
        }
        Do::Resume => {
            unless(view.is_printing(), Why::NothingPrints)?;
            unless(view.is_paused(), Why::NotPaused)?;
            match view.screen {
                Screen::RanOut { from, .. } => filled(view, from),
                _ => Ok(()),
            }
        }
        Do::Stop | Do::Speed { .. } => unless(view.is_printing(), Why::NothingPrints),
        Do::Skip { part } => {
            let job = view.job.as_ref().filter(|_| view.is_printing());
            let job = job.ok_or(Why::NothingPrints)?;
            unless(!job.skipped.contains(part), Why::AlreadySkipped)?;
            unless(job.skipped.len() + 1 < job.parts.len(), Why::LastPart)?;
            unless(job.parts.contains(part), Why::NoSuchStep)
        }
        Do::Light { .. } | Do::Air { .. } => Ok(()),
        Do::Heat { what, to } => match to {
            None => Ok(()),
            Some(to) => degrees(*to, what.least(), what.most()),
        },
        Do::WarmUp { .. } => at_rest(view),
        Do::Fan { percent, .. } => unless(
            *percent <= 100 && percent.is_multiple_of(10),
            Why::NoSuchStep,
        ),
        Do::Home => at_rest(view).and_then(|()| not_loading(view)),
        Do::Move { mm, .. } => {
            unless(matches!(mm.abs(), 1 | 10), Why::NoSuchStep)?;
            at_rest(view)?;
            not_loading(view)
        }
        Do::Push { nozzle, mm } => {
            unless(mm.abs() == 10, Why::NoSuchStep)?;
            at_rest(view)?;
            not_loading(view)?;
            warm_enough(view, *nozzle)
        }
        Do::Load { from } => {
            free_for_filament(view)?;
            match from {
                Source::Slot(_) => filled(view, *from),
                // The printer notices by itself when a spool is pushed in by hand.
                Source::Outside(_) => Ok(()),
            }
        }
        Do::Unload { from } => {
            free_for_filament(view)?;
            let holds = view.nozzles.get(view.side_of(*from)).holds;
            unless(holds == Some(*from), Why::NotInNozzle)
        }
        Do::ReadChip { slot } => {
            free_for_filament(view)?;
            filled(view, Source::Slot(*slot))
        }
        Do::CameOut { yes } => {
            let waits = view.loading.as_ref().filter(|it| it.hitch.is_some());
            let loading = waits.ok_or(Why::NothingAsked)?;
            if *yes || loading.asks_for_filament() {
                return Ok(());
            }
            // The heat goes off when nobody answers for long, and now the printer pushes again.
            warm_enough(view, loading.side)
        }
        Do::SetSpool {
            at, kind, colour, ..
        } => {
            let there = view.spool(*at);
            // A spool can be weighed even when nobody can choose its material here.
            let same =
                there.is_some_and(|spool| spool.kind == *kind && spool.colour == Some(*colour));
            let can_be_chosen = materials::ALL.iter().any(|m| m.kind == kind);
            unless(same || can_be_chosen, Why::NoSuchStep)?;
            if matches!(at, Source::Slot(_)) {
                filled(view, *at)?;
            }
            unless(!there.is_some_and(|spool| spool.chip), Why::HasChip)?;
            let feeding = view.job.as_ref().and_then(|job| job.feeding);
            if feeding == Some(*at) {
                no_print(view, Why::Feeding)?;
            }
            Ok(())
        }
        Do::TakeOff { side } => {
            let at = Source::Outside(*side);
            let printed_with = view.job.as_ref().is_some_and(|job| {
                job.feeding == Some(at) || job.needs.iter().any(|(from, _)| *from == at)
            });
            if printed_with {
                no_print(view, Why::Feeding)?;
            }
            match &view.loading {
                Some(loading) if [loading.to, loading.from].contains(&Some(at)) => {
                    not_loading(view)
                }
                _ => Ok(()),
            }
        }
        Do::Dry {
            degrees: to,
            hours,
            ends_are_out,
        } => {
            unless((1..=24).contains(hours), Why::NoSuchStep)?;
            degrees(
                u16::from(*to),
                u16::from(DRYING.0),
                u16::from(hottest_drying(view)),
            )?;
            free_for_filament(view)?;
            let empty = Side::BOTH
                .iter()
                .all(|&side| !view.nozzles.get(side).has_filament());
            unless(empty, Why::FilamentInNozzle)?;
            unless(*ends_are_out, Why::EndsNotOut)
        }
        Do::StopDrying => unless(view.drying().is_some(), Why::NotDrying),
        Do::BedIsClear { .. } => at_rest(view),
        Do::TellMe { .. } | Do::WifiOn | Do::TestAlert | Do::TryNow => Ok(()),
    }
}

/// The hottest the AMS may dry with the spools that are in it, so that the softest one bears it.
pub fn hottest_drying(view: &View) -> u8 {
    view.ams
        .iter()
        .flat_map(|ams| ams.slots.iter().flatten())
        .map(bears)
        .min()
        .unwrap_or(DRYING.1)
        .clamp(DRYING.0, DRYING.1)
}

/// How warm this spool may get while it dries: what its chip says, or what its material bears. One that
/// nobody knows anything about counts as the softest there is.
pub fn bears(spool: &Spool) -> u8 {
    spool
        .dry
        .or_else(|| materials::find(&spool.kind).map(|known| known.dry))
        .map_or(SOFTEST, |dry| dry.degrees)
}

fn degrees(to: u16, least: u16, most: u16) -> Allowed {
    unless(to <= most, Why::TooHot { most })?;
    unless(to >= least, Why::TooCool { least })
}

fn warm_enough(view: &View, side: Side) -> Allowed {
    let warm = view.heat.nozzle(side).now.unwrap_or(0) >= WARM_ENOUGH;
    unless(warm, Why::ColdNozzle { side })
}

fn no_print(view: &View, why: Why) -> Allowed {
    if view.is_printing() {
        return Err(Lock {
            why,
            until: view.job.as_ref().and_then(|job| job.done_at),
        });
    }
    Ok(())
}

fn at_rest(view: &View) -> Allowed {
    no_print(view, Why::Printing)
}

fn not_drying(view: &View) -> Allowed {
    match view.drying() {
        Some(drying) => Err(Lock {
            why: Why::Drying,
            until: Some(view.at.plus_minutes(i64::from(drying.left))),
        }),
        None => Ok(()),
    }
}

fn not_loading(view: &View) -> Allowed {
    match &view.loading {
        Some(loading) => Err(Why::Loading {
            from: loading
                .to
                .or(loading.from)
                .unwrap_or(Source::Outside(loading.side)),
        }
        .into()),
        None => Ok(()),
    }
}

fn free_for_filament(view: &View) -> Allowed {
    no_print(view, Why::Feeding)?;
    not_drying(view)?;
    not_loading(view)
}

fn filled(view: &View, source: Source) -> Allowed {
    let there = view.spool(source).is_some();
    match source {
        Source::Slot(slot) => unless(there, Why::SlotEmpty { slot }),
        Source::Outside(_) => Ok(()),
    }
}

/// The order decides which reason is shown first: what takes longest to change comes first.
fn start(view: &View, spools: &[Source], file: Option<&Sliced>) -> Allowed {
    let file = file.ok_or(Why::NotThere)?;
    if view.is_printing() {
        let job = view.job.as_ref();
        return Err(Lock {
            why: Why::StillPrinting {
                name: job.map(|job| job.name.clone()).unwrap_or_default(),
            },
            until: job.and_then(|job| job.done_at),
        });
    }
    not_drying(view)?;
    not_loading(view)?;
    for side in Side::BOTH {
        if let (true, Some(needs), Some(has)) = (
            file.uses(side),
            *file.nozzles.get(side),
            view.nozzles.get(side).size,
        ) {
            unless(needs == has, Why::OtherNozzle { side, needs, has })?;
        }
    }
    for (n, need) in file.filaments.iter().enumerate() {
        let fits = spools
            .get(n)
            .is_some_and(|&from| spools::fit(view, need, from).can_be_chosen());
        let why = Why::NoSpoolFits {
            side: need.side,
            kind: need.kind.clone(),
        };
        unless(fits, why)?;
    }
    match view.stick {
        Stick::Good => {}
        Stick::Unknown | Stick::None => return Err(Why::NoStick.into()),
        Stick::Faulty => return Err(Why::StickFaulty.into()),
        Stick::ReadOnly => return Err(Why::StickReadOnly.into()),
    }
    let closed = view.door_open != Some(true) && view.cover_open != Some(true);
    unless(closed, Why::DoorOpen)?;
    unless(view.bed_clear.is_some(), Why::BedNotClear)
}
