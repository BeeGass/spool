//! The settings. The alerts and the heat belong to the printer and are kept on the server, how the app looks
//! and feels belongs to this phone.

use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use spool_core::route::Route;
use spool_core::settings::Settings;
use spool_core::texts::text;
use spool_core::view::{Do, Side, View};
use spool_core::{wire, words};

use crate::look::{self, Look};
use crate::parts::{back_bar, do_key, each, fact, icon, segment, segments, switch};
use crate::press::{no_answer, unreachable};
use crate::scale::{Adjust, Range};
use crate::signals::{Kept, RwSignal, Signal, effect, memo};
use crate::state::{App, Link};
use crate::{feel, fetch};

use super::stopped;

/// Where a switch has its place in the settings.
type Place = fn(&mut Settings) -> &mut bool;

const ALERTS: [(&str, Place); 6] = [
    ("It needs a look", |settings| &mut settings.needs_look),
    ("Filament ran out", |settings| &mut settings.ran_out),
    ("Print finished", |settings| &mut settings.finished),
    ("Bed is cool", |settings| &mut settings.bed_cool),
    ("No answer for 5 minutes", |settings| {
        &mut settings.no_answer
    }),
    ("Picture in the alert", |settings| &mut settings.picture),
];

/// Changed settings on their way to the service. A switch moves at once, and moves back if the service
/// doesn't take it.
#[derive(Clone, Copy)]
pub struct Changes {
    app: App,
    /// What the page shows until the service has it.
    wanted: RwSignal<Option<Settings>>,
    /// One question at a time. The newest settings go out when the answer is there.
    sends: Kept<bool>,
    now: Signal<Settings>,
}

impl Changes {
    pub fn new(app: App) -> Self {
        let wanted = RwSignal::new(None::<Settings>);
        let now = memo(move || {
            wanted.get().unwrap_or_else(|| {
                app.facts
                    .with(|facts| facts.as_ref().map(|facts| facts.settings))
                    .unwrap_or_default()
            })
        });
        Self {
            app,
            wanted,
            sends: Kept::new(false),
            now,
        }
    }

    fn is(self, place: Place) -> Signal<bool> {
        memo(move || *place(&mut self.now.get()))
    }

    fn change(self, change: impl FnOnce(&mut Settings)) {
        let app = self.app;
        // What the settings are now is not known before the first answer.
        let known = app.facts.with_untracked(Option::is_some);
        if !known || matches!(app.link.get_untracked(), Link::Down { .. }) {
            app.say_why(unreachable());
            return;
        }
        let mut settings = self.now.get_untracked();
        change(&mut settings);
        self.wanted.set(Some(settings));
        if !self.sends.replace(true) {
            spawn_local(self.send());
        }
    }

    async fn send(self) {
        while let Some(wanted) = self.wanted.get_untracked() {
            let answer = fetch::send("PUT", "/app/settings", &wanted).await;
            let has = match answer {
                // It says how it has understood them.
                Ok(answer) => wire::read(&answer).unwrap_or(wanted),
                Err(why) => {
                    self.wanted.set(None);
                    self.app.say(no_answer(&why));
                    break;
                }
            };
            self.app.facts.update(|facts| {
                if let Some(facts) = facts {
                    Arc::make_mut(facts).settings = has;
                }
            });
            if self.wanted.get_untracked() == Some(wanted) {
                self.wanted.set(None);
            }
        }
        self.sends.set(false);
    }
}

pub fn page(app: App, changes: Changes) -> AnyView {
    tell_when_sent(app);
    let alerts: Vec<AnyView> = ALERTS
        .into_iter()
        .map(|(words, place)| {
            switch(words, None, changes.is(place), move |on| {
                changes.change(|settings| *place(settings) = on);
            })
        })
        .collect();
    let nowhere = memo(move || {
        app.facts
            .with(|facts| facts.as_ref().is_some_and(|facts| facts.topic.is_none()))
    });
    let test = each(nowhere, move |nowhere| {
        if nowhere {
            view! {
                <p class="s">
                    "They have nowhere to go yet. The guide says how your server sends them to this phone."
                </p>
            }
            .into_any()
        } else {
            do_key(app, "Send a test alert", |_| Do::TestAlert)
                .sign("bell")
                .view()
        }
    });
    view! {
        <div class="pane whole">
            {back_bar(app, "Settings", ().into_any())}
            <div class="body halves log prefs">
                <div class="half">
                    <section class="alerts">
                        <h2 class="t2">"Alerts on this phone"</h2>
                        {alerts}
                    </section>
                    {test}
                </div>
                <div class="half">
                    {look_and_feel(app)}
                    {heat_by_hand(app, changes)}
                    {printer(app)}
                </div>
            </div>
        </div>
    }
    .into_any()
}

/// Says so once a test alert has left the server. Only the phone itself can show that it has arrived.
fn tell_when_sent(app: App) {
    let last = Kept::new(None::<u64>);
    effect(move || {
        let is = |what: &Do| *what == Do::TestAlert;
        let pressed = app.presses.with(|open| {
            let press = open.iter().find(|press| is(&press.what));
            press.map(|press| press.id)
        });
        let waits = app
            .view
            .with(|view| view.waits_for(is).map(|doing| doing.id));
        if let Some(id) = pressed.flatten().or(waits) {
            last.set(Some(id));
        }
        if pressed.is_some() || waits.is_some() {
            return;
        }
        // It is over. If it had failed, the state would still have it.
        if let Some(id) = last.take()
            && !app
                .view
                .with(|view| view.doing.iter().any(|doing| doing.id == id))
        {
            let topic = app.facts.with(|facts| {
                let topic = facts.as_ref().and_then(|facts| facts.topic.clone());
                topic.unwrap_or_else(|| "printer".to_owned())
            });
            app.say_with(
                "check",
                text(
                    "Sent",
                    format!("If nothing arrives, subscribe the phone to the topic {topic}."),
                ),
            );
        }
    });
}

fn look_and_feel(app: App) -> AnyView {
    let at = |look: Look| Look::ALL.iter().position(|one| *one == look);
    let chosen = RwSignal::new(at(look::chosen()));
    let looks = Look::ALL.map(|look| segment(look.words())).into();
    let felt = RwSignal::new(feel::is_felt());
    view! {
        <section class="looks">
            <h2 class="t2">"Look and feel"</h2>
            {segments(app, "Look", looks, chosen.into(), Signal::stored(None), move |at| {
                chosen.set(Some(at));
                look::choose(Look::ALL[at]);
            })}
            {switch("Keys can be felt", Some("a short vibration at each press"), felt.into(), move |on| {
                felt.set(on);
                feel::set_felt(on);
            })}
        </section>
    }
    .into_any()
}

/// After how many minutes heat goes off that somebody has set by hand and forgotten.
fn heat_by_hand(app: App, changes: Changes) -> AnyView {
    const RANGE: Range = Range::new(10, 120, [10, 10, 10]);
    let has = memo(move || Some(i32::from(changes.now.get().heat_minutes)));
    let locked = memo(move || match app.link.get() {
        Link::Down { .. } => Some(unreachable()),
        Link::Starting | Link::Up => None,
    });
    let adjust = Adjust::new(app, RANGE, 10, has, locked, move |minutes| {
        changes.change(|settings| settings.heat_minutes = u8::try_from(minutes).unwrap_or(30));
    });
    let words = memo(move || format!("{} min", adjust.shown().unwrap_or_default()));
    view! {
        <section class="by-hand">
            <h2 class="b">"Heat set by hand"</h2>
            <p class="s">"goes off without a print after"</p>
            {adjust.stepper(words, "Minutes")}
        </section>
    }
    .into_any()
}

/// `left 0.4 mm, right 0.4 mm`.
fn nozzles(view: &View) -> String {
    let sizes: Vec<String> = Side::BOTH
        .into_iter()
        .filter_map(|side| {
            let size = view.nozzles.get(side).size?;
            Some(format!("{} {} mm", side.name(), words::nozzle(size)))
        })
        .collect();
    if sizes.is_empty() {
        "not known yet".to_owned()
    } else {
        sizes.join(", ")
    }
}

/// `AMS 2 Pro, on the left nozzle`.
fn filament_box(view: &View, name: Option<&str>) -> String {
    match &view.ams {
        Some(ams) => format!(
            "{}, on the {} nozzle",
            name.unwrap_or("AMS"),
            ams.side.name()
        ),
        None => "none".to_owned(),
    }
}

fn printer(app: App) -> AnyView {
    let name = memo(move || {
        app.facts.with(|facts| {
            let name = facts.as_ref().and_then(|facts| facts.printer.clone());
            name.unwrap_or_else(|| "not known yet".to_owned())
        })
    });
    let filament = memo(move || {
        app.facts.with(|facts| {
            let name = facts.as_ref().and_then(|facts| facts.ams.as_deref());
            app.view.with(|view| filament_box(view, name))
        })
    });
    let tried = stopped::today(app);
    let past = app.see(|view| {
        view.guard
            .off
            .map_or(view.guard.got_past, |off| off.packets)
    });
    let tried = memo(move || {
        let tries = tried.with(|tried| tried.total());
        let tries = match tries {
            1 => "1 try today".to_owned(),
            _ => format!("{tries} tries today"),
        };
        match past.get() {
            0 => format!("{tries}, none got out"),
            past => format!("{tries}, {past} got past the first wall"),
        }
    });
    let alone = app.see(|view| view.guard.absent);
    view! {
        <section>
            <h2 class="t2">"Printer"</h2>
            <div class="facts">
                <div class="stack unfolded">
                    {fact("Name", name)}
                    {fact("Nozzles", app.see(nozzles))}
                    {fact("Filament box", filament)}
                </div>
                {way(
                    Route::FirstStart,
                    "Access code and serial number",
                    "Change them if the printer made a new code".into(),
                )}
                {each(alone, move |alone| {
                    if alone { ().into_any() } else { way(Route::Stopped, "What was stopped", tried) }
                })}
            </div>
        </section>
    }
    .into_any()
}

/// A line that leads to another page.
fn way(to: Route, title: &'static str, says: Signal<String>) -> AnyView {
    view! {
        <a class="list-line line" href=to.path()>
            <span class="grow stack">
                <span class="b">{title}</span>
                <span class="s">{says}</span>
            </span>
            {icon("next")}
        </a>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use spool_core::view::{Ams, Nozzle};

    use super::*;

    #[test]
    fn every_switch_has_a_place_of_its_own() {
        let mut settings = Settings::default();
        for (_, place) in ALERTS {
            *place(&mut settings) = false;
        }
        let none = Settings {
            needs_look: false,
            ran_out: false,
            finished: false,
            bed_cool: false,
            no_answer: false,
            picture: false,
            ..Settings::default()
        };
        assert_eq!(settings, none);
    }

    #[test]
    fn the_facts_say_only_what_the_printer_has_told() {
        let mut view = View::default();
        assert_eq!(nozzles(&view), "not known yet");
        assert_eq!(filament_box(&view, None), "none");
        let nozzle = |size| Nozzle {
            size: Some(size),
            ..Nozzle::default()
        };
        view.nozzles.left = nozzle(4);
        assert_eq!(nozzles(&view), "left 0.4 mm");
        view.nozzles.right = nozzle(6);
        assert_eq!(nozzles(&view), "left 0.4 mm, right 0.6 mm");
        view.ams = Some(Ams {
            side: Side::Left,
            slots: [None, None, None, None],
            humidity: None,
            warmth: None,
            drying: None,
        });
        assert_eq!(
            filament_box(&view, Some("AMS 2 Pro")),
            "AMS 2 Pro, on the left nozzle"
        );
        assert_eq!(filament_box(&view, None), "AMS, on the left nozzle");
    }
}
