//! What happens when a key is pressed.
//!
//! The key says at once what it is doing, from the phone's own knowledge. The press goes to the service,
//! which checks it again and sends it to the printer. From then on the state says whether it worked.

use std::time::Duration;

use leptos::prelude::set_timeout;
use spool_core::api::Accepted;
use spool_core::locks::{self, Lock};
use spool_core::route::Route;
use spool_core::texts::{self, Text, text};
use spool_core::view::{Do, Screen, Sliced, View};
use spool_core::wire;
use wasm_bindgen_futures::spawn_local;

use crate::fetch::{self, Trouble};
use crate::state::{App, Link};

/// How long a press is shown as under way when the state never mentions it.
const PATIENCE: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq)]
pub struct Pressed {
    /// Which press it is, counted by the phone.
    pub count: u32,
    /// The service's number for it, once it has answered.
    pub id: Option<u64>,
    pub what: Do,
}

/// Whether the state shows already what this press wanted.
fn shows(view: &View, what: &Do) -> bool {
    match what {
        Do::Light { on } => view.light == Some(*on),
        Do::Speed { to } => view.speed == Some(*to),
        Do::Air { path } => view.air.path == Some(*path),
        Do::Fan { which, percent } => view.air.fan(*which) == Some(*percent),
        Do::Heat { what, to } => view.heat.of(*what).target == Some(to.unwrap_or(0)),
        Do::BedIsClear { yes } => view.bed_clear.is_some() == *yes,
        Do::TellMe { about, on } => view.wishes.contains(about) == *on,
        Do::Pause => view.is_paused(),
        Do::Resume => matches!(view.screen, Screen::Printing),
        Do::Stop => matches!(view.screen, Screen::Stopped { .. }),
        Do::StopDrying => view.drying().is_none(),
        Do::Dry { .. } => view.drying().is_some(),
        Do::Start { .. } => matches!(view.screen, Screen::GettingReady { .. }),
        Do::Skip { part } => view
            .job
            .as_ref()
            .is_some_and(|job| job.skipped.contains(part)),
        Do::TakeOff { side } => view.outside.get(*side).is_none(),
        Do::WifiOn => !matches!(view.screen, Screen::Guard { .. }),
        // These leave nothing in the state that would tell one from another.
        Do::WarmUp { .. }
        | Do::Home
        | Do::Move { .. }
        | Do::Push { .. }
        | Do::Load { .. }
        | Do::Unload { .. }
        | Do::CameOut { .. }
        | Do::ReadChip { .. }
        | Do::SetSpool { .. }
        | Do::TestAlert
        | Do::TryNow => false,
    }
}

/// Whether the newer press takes the place of the older one, because both set the same thing.
fn replaces(new: &Do, old: &Do) -> bool {
    match (new, old) {
        (Do::Heat { what: a, .. }, Do::Heat { what: b, .. }) => a == b,
        (Do::Fan { which: a, .. }, Do::Fan { which: b, .. }) => a == b,
        (Do::TellMe { about: a, .. }, Do::TellMe { about: b, .. }) => a == b,
        (Do::Light { .. }, Do::Light { .. })
        | (Do::Speed { .. }, Do::Speed { .. })
        | (Do::Air { .. }, Do::Air { .. })
        | (Do::BedIsClear { .. }, Do::BedIsClear { .. }) => true,
        _ => false,
    }
}

/// Whether a second press means a second time, and not an impatient finger.
fn adds_up(what: &Do) -> bool {
    matches!(what, Do::Move { .. } | Do::Push { .. })
}

/// The presses that are still open after a new state has arrived.
fn still_open(presses: &[Pressed], view: &View) -> Vec<Pressed> {
    let settled = |press: &Pressed| {
        press.id.is_some_and(|id| {
            view.doing.iter().any(|doing| doing.id == id) || shows(view, &press.what)
        })
    };
    presses
        .iter()
        .filter(|press| !settled(press))
        .cloned()
        .collect()
}

/// The service or the phone's network cannot be reached.
pub fn unreachable() -> Text {
    text(
        "Can’t reach your server",
        "The key had no effect. Try again in a moment.",
    )
}

/// The same, or the service itself has a problem.
pub fn no_answer(why: &Trouble) -> Text {
    match why {
        Trouble::Gone => unreachable(),
        Trouble::No(..) => text("Your server couldn’t do that", "Its log says why."),
    }
}

impl App {
    /// Why this cannot be done now.
    pub fn lock(self, what: &Do, file: Option<&Sliced>) -> Option<Text> {
        if matches!(self.link.get(), Link::Down { .. }) {
            return Some(unreachable());
        }
        let lock = self.view.with(|view| locks::check(view, what, file))?;
        Some(self.explain(&lock))
    }

    fn explain(self, lock: &Lock) -> Text {
        texts::lock(lock, &|at| self.time(at))
    }

    /// Presses a key. `file` is the one that a start is about.
    pub fn press_with(self, what: Do, file: Option<&Sliced>) {
        if let Some(why) = self.lock(&what, file) {
            self.say_why(why);
            return;
        }
        let waits = |old: &Do| *old == what;
        if !adds_up(&what) && self.pending(waits) {
            return;
        }
        self.hush();
        let press = self.view.with_untracked(|view| view.press(what.clone()));
        let count = {
            thread_local! {
                static COUNT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
            }
            COUNT.set(COUNT.get() + 1);
            COUNT.get()
        };
        self.presses.update(|presses| {
            presses.retain(|old| !replaces(&what, &old.what));
            presses.push(Pressed {
                count,
                id: None,
                what,
            });
        });
        spawn_local(async move {
            let answer = fetch::send("POST", "/app/do", &press).await;
            match answer {
                Ok(answer) => {
                    let id = wire::read(&answer).ok().map(|Accepted { id }| id);
                    self.presses.update(|presses| {
                        for press in presses.iter_mut().filter(|press| press.count == count) {
                            press.id = id;
                        }
                    });
                    self.settle_presses();
                    set_timeout(move || self.drop_press(count), PATIENCE);
                }
                Err(Trouble::No(409, lock)) => {
                    self.drop_press(count);
                    if let Ok(lock) = wire::read::<Lock>(&lock) {
                        self.say_with("lock", self.explain(&lock));
                    }
                }
                Err(why) => {
                    self.drop_press(count);
                    self.say(no_answer(&why));
                }
            }
        });
    }

    pub fn press(self, what: Do) {
        self.press_with(what, None);
    }

    fn drop_press(self, count: u32) {
        if self
            .presses
            .with_untracked(|open| open.iter().any(|press| press.count == count))
        {
            self.presses
                .update(|open| open.retain(|press| press.count != count));
        }
    }

    /// Called after every new state: what it shows or waits for itself is no longer ours to show.
    pub fn settle_presses(self) {
        let open = self.presses.get_untracked();
        if open.is_empty() {
            return;
        }
        let left = self.view.with_untracked(|view| still_open(&open, view));
        if left.len() != open.len() {
            self.presses.update(|open| *open = left);
        }
    }

    /// What a pressed key wants that the printer does not have yet, the latest press first.
    pub fn wants<T>(self, pick: impl Fn(&Do) -> Option<T>) -> Option<T> {
        self.presses
            .with(|open| open.iter().rev().find_map(|press| pick(&press.what)))
            .or_else(|| {
                self.view.with(|view| {
                    view.doing
                        .iter()
                        .rev()
                        .filter(|doing| doing.failed.is_none())
                        .find_map(|doing| pick(&doing.what))
                })
            })
    }

    /// What there is to say about a press that has just failed, unless the page that is open has a place for
    /// it.
    pub fn failed_since(self, before: &View, now: &View) -> Option<Text> {
        let new = now.doing.iter().find(|doing| {
            doing.failed.is_some()
                && !before
                    .doing
                    .iter()
                    .any(|old| old.id == doing.id && old.failed.is_some())
        })?;
        let failure = new.failed.as_ref()?;
        // On its side, the cover shows only the picture and two keys.
        let stands_there = !self.sideways.get_untracked()
            && self.route.with_untracked(|route| {
                *route == Route::Print && has_a_place(&now.screen, &new.what)
            });
        (!stands_there).then(|| texts::failure(&new.what, failure))
    }
}

/// Whether the page Print says itself that this key did not work.
fn has_a_place(screen: &Screen, what: &Do) -> bool {
    match screen {
        Screen::Printing
        | Screen::Paused { .. }
        | Screen::NeedsLook { .. }
        | Screen::RanOut { .. }
        | Screen::Stopped { .. } => is_about_the_print(what),
        Screen::Nothing => is_start(what),
        Screen::GettingReady { .. }
        | Screen::Finished { .. }
        | Screen::Guard { .. }
        | Screen::NoAnswer { .. } => false,
    }
}

pub fn is_start(what: &Do) -> bool {
    matches!(what, Do::Start { .. })
}

/// While there is a print, a failure of one of these keys stands on Print in place of the spool in use.
pub fn is_about_the_print(what: &Do) -> bool {
    match what {
        Do::Start { .. }
        | Do::Pause
        | Do::Resume
        | Do::Stop
        | Do::Skip { .. }
        | Do::Light { .. }
        | Do::Speed { .. } => true,
        Do::Heat { .. }
        | Do::WarmUp { .. }
        | Do::Air { .. }
        | Do::Fan { .. }
        | Do::Home
        | Do::Move { .. }
        | Do::Push { .. }
        | Do::Load { .. }
        | Do::Unload { .. }
        | Do::CameOut { .. }
        | Do::ReadChip { .. }
        | Do::SetSpool { .. }
        | Do::TakeOff { .. }
        | Do::Dry { .. }
        | Do::StopDrying
        | Do::BedIsClear { .. }
        | Do::TellMe { .. }
        | Do::WifiOn
        | Do::TestAlert
        | Do::TryNow => false,
    }
}

#[cfg(test)]
mod tests {
    use spool_core::time::Timestamp;
    use spool_core::view::{Doing, FileId, Heater, Step, Warmth};

    use super::*;

    fn press(count: u32, id: Option<u64>, what: Do) -> Pressed {
        Pressed { count, id, what }
    }

    /// Everything else has to be said in a notice, or nobody hears of it.
    #[test]
    fn print_has_a_place_for_what_belongs_to_what_it_shows() {
        let start = Do::Start {
            file: FileId("hinge-bracket".into()),
            spools: Vec::new(),
            level_bed: true,
            flow_test: false,
            timelapse: false,
        };
        let light = Do::Light { on: true };
        let getting_ready = Screen::GettingReady {
            step: Step::Heating,
            copied: None,
            starts_in: None,
            since: Timestamp(0),
        };
        for (screen, what, place) in [
            (&Screen::Nothing, &start, true),
            (&Screen::Nothing, &light, false),
            (&Screen::Printing, &light, true),
            (&getting_ready, &Do::Stop, false),
        ] {
            assert_eq!(has_a_place(screen, what), place, "{screen:?} {what:?}");
        }
    }

    #[test]
    fn a_press_is_open_until_the_state_takes_it_over() {
        let mut view = View::default();
        let light = press(1, Some(7), Do::Light { on: true });
        assert_eq!(still_open(std::slice::from_ref(&light), &view).len(), 1);
        view.doing.push(Doing {
            id: 7,
            what: Do::Light { on: true },
            since: Timestamp(0),
            failed: None,
        });
        assert_eq!(
            still_open(&[light], &view),
            [],
            "the state waits for it itself"
        );
    }

    #[test]
    fn a_press_that_worked_at_once_is_over_too() {
        let view = View {
            light: Some(true),
            ..View::default()
        };
        assert_eq!(
            still_open(&[press(1, Some(7), Do::Light { on: true })], &view),
            []
        );
        // As long as the service has not answered, the state may be older than the press.
        let unanswered = press(1, None, Do::Light { on: true });
        assert_eq!(still_open(&[unanswered], &view).len(), 1);
    }

    #[test]
    fn a_heater_that_is_off_already_is_what_off_wanted() {
        let mut view = View::default();
        let off = Do::Heat {
            what: Heater::Bed,
            to: None,
        };
        assert!(!shows(&view, &off), "nobody knows yet");
        view.heat.bed = Warmth {
            now: Some(41),
            target: Some(0),
        };
        assert!(shows(&view, &off));
    }

    #[test]
    fn a_second_value_replaces_the_first_only_for_the_same_thing() {
        let heat = |what, to| Do::Heat { what, to: Some(to) };
        assert!(replaces(&heat(Heater::Bed, 65), &heat(Heater::Bed, 60)));
        assert!(!replaces(&heat(Heater::Left, 220), &heat(Heater::Bed, 60)));
        assert!(!replaces(&Do::Resume, &Do::Pause));
    }
}
