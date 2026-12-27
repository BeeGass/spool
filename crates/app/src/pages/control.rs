//! The Control tab: heat, air and movement by hand.
//!
//! Folded, one of the three parts is shown at a time. Unfolded, heat is on the left half and the other two are
//! on the right one. It is the same page in both cases, so a scale keeps the finger that holds it when the
//! phone is opened.

use leptos::prelude::*;
use spool_core::locks::WARM_ENOUGH;
use spool_core::materials::{self, Material};
use spool_core::route::Route;
use spool_core::settings::Settings;
use spool_core::texts::{self, Text};
use spool_core::view::{AirPath, Axis, Do, Fan, Heater, Side, Speed, View, WarmUp};
use spool_core::words;

use crate::pages::print::{layers, speeds};
use crate::parts::{
    Segment, do_key, icon, key, page_segments, print_link, segment, segments, title_bar, when,
};
use crate::scale::{Adjust, Range};
use crate::signals::{RwSignal, Signal, memo};
use crate::state::App;

/// One press on plus or minus.
const DEGREES: i32 = 5;
const PERCENT: i32 = 10;

/// Less than this is no heat, in a warm room. A chamber has a lowest value of its own.
const WARM: i32 = 30;

/// What a nozzle and the bed are heated to when nobody knows what is in the printer.
const ANY_FILAMENT: u16 = 220;
const ANY_BED: u16 = 60;

const PATHS: [(AirPath, &str); 2] = [
    (AirPath::Cooling, "Cooling"),
    (AirPath::KeepWarm, "Keep warm"),
];

/// The speed that was asked for, or else the one the printer has.
pub fn speed_shown(app: App) -> Signal<Option<Speed>> {
    memo(move || {
        app.wants(|what| match what {
            Do::Speed { to } => Some(*to),
            _ => None,
        })
        .or_else(|| app.view.with(|view| view.speed))
    })
}

pub fn page(app: App) -> AnyView {
    let parts = vec![
        ("Heat", Route::Heat),
        ("Air", Route::Air),
        ("Move", Route::Move),
    ];
    // What was open last stays when another tab opens.
    let open = app.last_in(spool_core::route::Tab::Control);
    let part = move |route: Route, class: &'static str, inside: AnyView| {
        let is = memo(move || open.with(|open| *open == route));
        view! { <section class=format!("part {class}") data-open=is>{inside}</section> }.into_any()
    };
    view! {
        <div class="pane whole control">
            {title_bar("Control", print_link(app, ""))}
            <div class="body halves">
                <div class="folded">{page_segments("What to control", parts, app)}</div>
                <div class="half">{part(Route::Heat, "heat", heat(app))}</div>
                <div class="half">
                    {part(Route::Air, "air", air(app))}
                    {part(Route::Move, "move", moves(app))}
                </div>
            </div>
        </div>
    }
    .into_any()
}

/// What a press means for a heater. 0 is off.
fn asked(what: &Do, heater: Heater) -> Option<u16> {
    match what {
        Do::Heat { what, to } if *what == heater => Some(to.unwrap_or(0)),
        Do::WarmUp { material } => {
            let (nozzle, bed) = material.degrees();
            match heater {
                Heater::Left => Some(nozzle),
                Heater::Bed => Some(bed),
                Heater::Right | Heater::Chamber => None,
            }
        }
        _ => None,
    }
}

/// How hot it shall be: what was asked for, or else what the printer has.
fn target(app: App, heater: Heater) -> Signal<Option<u16>> {
    memo(move || {
        app.wants(|what| asked(what, heater))
            .or_else(|| app.view.with(|view| view.heat.of(heater).target))
    })
}

fn range(heater: Heater) -> Range {
    let lines = match heater {
        Heater::Left | Heater::Right => [10, 50, 100],
        Heater::Bed => [2, 10, 20],
        Heater::Chamber => [1, 5, 10],
    };
    Range::new(0, i32::from(heater.most()), lines)
}

fn degrees_or_off(value: Option<i32>) -> String {
    match value {
        Some(0) => "Off".to_owned(),
        Some(value) => format!("{value}°"),
        None => "–".to_owned(),
    }
}

fn heater(app: App, heater: Heater) -> AnyView {
    let target = target(app, heater);
    let has = memo(move || target.get().map(i32::from));
    let off = Do::Heat {
        what: heater,
        to: None,
    };
    let locked = memo(move || app.lock(&off, None));
    let first = app.see(move |view| {
        i32::from(match heater {
            Heater::Left => warm_to(view, Side::Left),
            Heater::Right => warm_to(view, Side::Right),
            Heater::Bed => bed_for(view),
            Heater::Chamber => heater.least(),
        })
    });
    let adjust = Adjust::new(app, range(heater), DEGREES, has, locked, move |to| {
        let to = u16::try_from(to).ok().filter(|to| *to > 0);
        app.press(Do::Heat { what: heater, to });
    })
    .least(i32::from(heater.least()).max(WARM))
    .first(first);
    let now = app.see(move |view| view.heat.of(heater).now);
    let small = memo(move || match now.get() {
        Some(now) => format!("{now}° now"),
        None => "not known".to_owned(),
    });
    let words = memo(move || degrees_or_off(adjust.shown()));
    let mark = memo(move || now.get().map(f64::from));
    adjust.setting(heater.name(), Some(small), words, Some(mark), None)
}

/// The one of the three that both targets belong to.
fn warm_for(left: Option<u16>, bed: Option<u16>) -> Option<usize> {
    WarmUp::ALL
        .iter()
        .position(|material| (left, bed) == both(material.degrees()))
}

fn both((nozzle, bed): (u16, u16)) -> (Option<u16>, Option<u16>) {
    (Some(nozzle), Some(bed))
}

fn warm_up(app: App) -> AnyView {
    let (left, bed) = (target(app, Heater::Left), target(app, Heater::Bed));
    let chosen = memo(move || warm_for(left.get(), bed.get()));
    let label = memo(move || match chosen.get() {
        Some(at) => format!("Warm for {}, tap it again for off", WarmUp::ALL[at].name()),
        None => "Warm up left nozzle and bed".to_owned(),
    });
    let material = WarmUp::Pla;
    let locked = memo(move || app.lock(&Do::WarmUp { material }, None));
    let choices = WarmUp::ALL.map(|material| {
        let (nozzle, bed) = material.degrees();
        Segment {
            words: material.name().to_owned(),
            small: Some(format!("{nozzle}° {bed}°")),
        }
    });
    let pick = move |at: usize| {
        if chosen.get_untracked() == Some(at) {
            for what in [Heater::Left, Heater::Bed] {
                app.press(Do::Heat { what, to: None });
            }
        } else {
            app.press(Do::WarmUp {
                material: WarmUp::ALL[at],
            });
        }
    };
    view! {
        <div class="stack g8">
            <span class="label">{label}</span>
            {segments(app, "Warm up left nozzle and bed", choices.into(), chosen, locked, pick)}
        </div>
    }
    .into_any()
}

/// When the heat goes off. `ends` is known while something is warm and nothing prints.
fn goes_off(ends: Option<&str>, minutes: u8) -> String {
    match ends {
        Some(at) => format!("The heat goes off by itself at {at}, unless a print starts."),
        None => format!(
            "Heat you set by hand goes off by itself after {minutes} minutes without a print."
        ),
    }
}

fn heat(app: App) -> AnyView {
    let printing = app.see(View::is_printing);
    let waits = memo(move || !printing.get());
    let minutes = memo(move || {
        app.facts.with(|facts| {
            facts
                .as_ref()
                .map_or_else(Settings::default, |facts| facts.settings)
                .heat_minutes
        })
    });
    let ends = app.see(|view| view.heat_ends);
    let note = memo(move || {
        let ends = ends.get().map(|at| app.time(at));
        goes_off(ends.as_deref(), minutes.get())
    });
    view! {
        <div class="settings heat">{Heater::ALL.map(|what| heater(app, what))}</div>
        {when(printing, move || view! {
            <div class="stack g8"><span class="label">"Speed"</span>{speeds(app)}</div>
        }.into_any())}
        {when(waits, move || warm_up(app))}
        <p class="s">{note}</p>
    }
    .into_any()
}

fn fan(app: App, which: Fan) -> AnyView {
    let has = memo(move || {
        app.wants(|what| match what {
            Do::Fan {
                which: other,
                percent,
            } if *other == which => Some(*percent),
            _ => None,
        })
        .or_else(|| app.view.with(|view| view.air.fan(which)))
        .map(i32::from)
    });
    let locked = memo(move || app.lock(&Do::Fan { which, percent: 0 }, None));
    let range = Range::new(0, 100, [5, 10, 50]);
    let adjust = Adjust::new(app, range, PERCENT, has, locked, move |percent| {
        if let Ok(percent) = u8::try_from(percent) {
            app.press(Do::Fan { which, percent });
        }
    });
    let words = memo(move || match adjust.shown() {
        Some(percent) => format!("{percent}%"),
        None => "–".to_owned(),
    });
    adjust.setting(which.name(), None, words, None, None)
}

fn air(app: App) -> AnyView {
    let path = memo(move || {
        app.wants(|what| match what {
            Do::Air { path } => Some(*path),
            _ => None,
        })
        .or_else(|| app.view.with(|view| view.air.path))
    });
    let chosen = memo(move || {
        let path = path.get()?;
        PATHS.iter().position(|(one, _)| *one == path)
    });
    let locked = memo(move || {
        let path = AirPath::Cooling;
        app.lock(&Do::Air { path }, None)
    });
    let choices = PATHS.map(|(_, words)| segment(words));
    let note = app.see(|view| {
        if view.is_printing() {
            "The print sets its own fans, so a change here lasts until the print changes them again."
        } else {
            "A print sets its own fans, so these change by themselves when one starts."
        }
    });
    view! {
        <div class="stack g8">
            <h2 class="t2">"Air through the chamber"</h2>
            {segments(app, "Air through the chamber", choices.into(), chosen, locked, move |at| {
                app.press(Do::Air { path: PATHS[at].0 });
            })}
        </div>
        <div class="settings air">{Fan::ALL.map(|which| fan(app, which))}</div>
        <p class="s folded">{note}</p>
    }
    .into_any()
}

/// One key of the pad: its place, its sign, what it is called, and where it leads.
struct Arrow {
    class: &'static str,
    sign: &'static str,
    name: &'static str,
    axis: Axis,
    way: i8,
}

const fn arrow(
    class: &'static str,
    sign: &'static str,
    name: &'static str,
    axis: Axis,
    way: i8,
) -> Arrow {
    Arrow {
        class,
        sign,
        name,
        axis,
        way,
    }
}

/// The bed comes up to the nozzle, and the printer counts the way between the two. So up is less.
const ARROWS: [Arrow; 6] = [
    arrow("up", "up", "Back", Axis::Y, 1),
    arrow("left", "left", "Left", Axis::X, -1),
    arrow("right", "right", "Right", Axis::X, 1),
    arrow("down", "down", "Forward", Axis::Y, -1),
    arrow("bed-up", "up", "Bed up", Axis::Z, -1),
    arrow("bed-down", "down", "Bed down", Axis::Z, 1),
];

/// Why nothing can be moved, in one sentence for a card.
fn in_one(why: &Text) -> String {
    let Text { title, detail } = why;
    match detail.strip_prefix("Until") {
        Some(rest) => format!("{title}, until{rest}"),
        None => format!("{title}. {detail}"),
    }
}

fn moves(app: App) -> AnyView {
    // 10 mm, or 1 mm.
    let far = RwSignal::new(true);
    let printing = app.see(View::is_printing);
    let locked = memo(move || app.lock(&Do::Home, None));
    let is_locked = memo(move || locked.with(Option::is_some));
    let is_free = memo(move || !is_locked.get());
    let why = memo(move || locked.with(|why| why.as_ref().map(in_one).unwrap_or_default()));
    let title = memo(move || {
        if printing.get() {
            "Move, locked while it prints"
        } else {
            "Move"
        }
    });
    let arrows: Vec<AnyView> = ARROWS
        .into_iter()
        .map(|arrow| {
            key(app, "")
                .class(arrow.class)
                .sign(arrow.sign)
                .name(arrow.name)
                .locked(locked)
                .on(move || {
                    let mm = arrow.way * if far.get_untracked() { 10 } else { 1 };
                    app.press(Do::Move {
                        axis: arrow.axis,
                        mm,
                    });
                })
                .view()
        })
        .collect();
    let home = key(app, "")
        .class("home")
        .sign("home")
        .name("Home")
        .locked(locked)
        .on(move || app.press(Do::Home));
    let homing = memo(move || app.pending(|what| *what == Do::Home));
    let note = memo(move || {
        if homing.get() {
            "The print head goes home. That takes about a minute."
        } else {
            "Press Home first if the printer was just switched on."
        }
    });
    let step = memo(move || Some(usize::from(far.get())));
    view! {
        {when(is_locked, move || view! {
            <p class="locked-card folded">{icon("lock")}<span class="grow">{why}</span></p>
        }.into_any())}
        {when(printing, move || view! { <div class="folded">{layers(app, false)}</div> }.into_any())}
        <div class="stack g10" data-locked=is_locked>
            <div class="apart head">
                <h2 class="t2 folded">"Print head and bed"</h2>
                <h2 class="t2 unfolded">{title}</h2>
                {when(is_free, move || view! {
                    <div class="narrow">
                        {segments(
                            app,
                            "How far",
                            vec![segment("1 mm"), segment("10 mm")],
                            step,
                            Signal::stored(None),
                            move |at| far.set(at == 1),
                        )}
                    </div>
                }.into_any())}
            </div>
            <div class="pad" role="group" aria-label="Print head and bed">
                {arrows}
                {home.view()}
                <span class="bed-word" aria-hidden="true">"Bed"</span>
            </div>
            {when(is_free, move || view! { <p class="s">{note}</p> }.into_any())}
        </div>
        {push(app, locked)}
    }
    .into_any()
}

/// Whether filament can be moved through a nozzle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Melts {
    Not,
    /// It gets hotter, and is not there yet.
    Soon,
    Yes,
}

fn melts(now: Option<u16>, target: Option<u16>) -> Melts {
    if now.unwrap_or(0) >= WARM_ENOUGH {
        Melts::Yes
    } else if target.unwrap_or(0) >= WARM_ENOUGH {
        Melts::Soon
    } else {
        Melts::Not
    }
}

/// What is in this nozzle, if the app knows such a filament.
fn material_in(view: &View, side: Side) -> Option<&'static Material> {
    let holds = view.nozzles.get(side).holds?;
    materials::find(&view.spool(holds)?.kind)
}

/// How hot the nozzle has to be for the filament that is in it.
fn warm_to(view: &View, side: Side) -> u16 {
    material_in(view, side).map_or(ANY_FILAMENT, |material| material.load)
}

/// How hot the bed has to be for what is in the nozzles: the middle of what the maker names.
fn bed_for(view: &View) -> u16 {
    let material = Side::BOTH.iter().find_map(|side| material_in(view, *side));
    material.map_or(
        ANY_BED,
        |Material {
             bed: [least, most], ..
         }| { (least + most) / 2 / 5 * 5 },
    )
}

/// What stands above the two keys, in full and in short.
fn about_heat(melts: Melts, side: Side, now: Option<u16>) -> [String; 2] {
    let nozzle = format!("The {} nozzle", side.name());
    let now = words::degrees(now);
    match melts {
        Melts::Not => [
            format!(
                "{nozzle} is cold. Heat it to {WARM_ENOUGH}° first, or the filament is ground down."
            ),
            format!("{nozzle} is cold: heat it to {WARM_ENOUGH}° first"),
        ],
        Melts::Soon => [
            format!(
                "{nozzle} is at {now} and gets hotter. From {WARM_ENOUGH}° on the filament can be moved."
            ),
            format!("{nozzle} is at {now}, it needs {WARM_ENOUGH}°"),
        ],
        Melts::Yes => [
            format!("{nozzle} is hot enough to move the filament."),
            format!("{nozzle} is hot enough"),
        ],
    }
}

/// Pushes filament out of a nozzle, or pulls it back.
fn push(app: App, locked: Signal<Option<Text>>) -> AnyView {
    let side = RwSignal::new(Side::Left);
    let is_locked = memo(move || locked.with(Option::is_some));
    let is_free = memo(move || !is_locked.get());
    // While nothing can be moved, no nozzle is chosen for it.
    let chosen = memo(move || {
        let at = Side::BOTH.iter().position(|one| *one == side.get());
        at.filter(|_| is_free.get())
    });
    let targets = Side::BOTH.map(|side| target(app, texts::heater(side)));
    let goal = memo(move || match side.get() {
        Side::Left => targets[0].get(),
        Side::Right => targets[1].get(),
    });
    let now = memo(move || app.view.with(|view| view.heat.nozzle(side.get()).now));
    let melts = memo(move || melts(now.get(), goal.get()));
    let said = memo(move || about_heat(melts.get(), side.get(), now.get()));
    let [long, short] = [0, 1].map(|at| memo(move || said.with(|said| said[at].clone())));
    let moved = move |class: &'static str, unfolded: &'static str, folded: &'static str, mm: i8| {
        let words = memo(move || if app.wide.get() { unfolded } else { folded });
        do_key(app, words, move |_| Do::Push {
            nozzle: side.get(),
            mm,
        })
        .class(class)
        .view()
    };
    let is_on = memo(move || goal.get().unwrap_or(0) >= WARM_ENOUGH);
    let warm = memo(move || app.view.with(|view| warm_to(view, side.get())));
    let words = memo(move || {
        let name = side.get().name();
        if is_on.get() {
            format!("Switch the {name} nozzle off")
        } else {
            format!("Heat the {name} nozzle to {}°", warm.get())
        }
    });
    let heat = move || Do::Heat {
        what: texts::heater(side.get()),
        to: (!is_on.get()).then(|| warm.get()),
    };
    let heat = key(app, words)
        .class("folded")
        .sign("thermo")
        .locked(memo(move || app.lock(&heat(), None)))
        .on(move || app.press(heat()));
    view! {
        <div class="push" data-locked=is_locked>
            <h2 class="t2">"Filament"</h2>
            {when(is_free, move || view! { <p class="s unfolded">{short}</p> }.into_any())}
            <div class="narrow">
                {segments(
                    app,
                    "Nozzle",
                    vec![segment("Left"), segment("Right")],
                    chosen,
                    locked,
                    move |at| side.set(Side::BOTH[at]),
                )}
            </div>
            {moved("quiet out", "Push 10 mm", "Push out 10 mm", 10)}
            {moved("quiet back", "Pull 10 mm", "Pull back 10 mm", -10)}
            {when(is_free, move || view! { <p class="s folded">{long}</p> }.into_any())}
            {heat.view()}
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use spool_core::view::{Source, Spool};

    use super::*;

    #[test]
    fn warming_up_shows_on_both_scales_at_once() {
        let what = Do::WarmUp {
            material: WarmUp::Petg,
        };
        let asked = Heater::ALL.map(|heater| asked(&what, heater));
        assert_eq!(asked, [Some(250), None, Some(70), None]);
    }

    #[test]
    fn switching_one_heater_off_says_nothing_about_the_others() {
        let what = Do::Heat {
            what: Heater::Bed,
            to: None,
        };
        let asked = Heater::ALL.map(|heater| asked(&what, heater));
        assert_eq!(asked, [None, None, Some(0), None]);
        assert_eq!(super::asked(&Do::Home, Heater::Bed), None);
    }

    #[test]
    fn a_material_is_marked_only_when_both_targets_are_its_own() {
        assert_eq!(warm_for(Some(220), Some(60)), Some(0));
        assert_eq!(warm_for(Some(270), Some(100)), Some(2));
        assert_eq!(warm_for(Some(220), Some(70)), None);
        assert_eq!(warm_for(Some(0), Some(0)), None);
        assert_eq!(warm_for(None, None), None);
    }

    #[test]
    fn the_note_names_the_time_once_something_is_warm() {
        assert_eq!(
            goes_off(None, 30),
            "Heat you set by hand goes off by itself after 30 minutes without a print."
        );
        assert_eq!(
            goes_off(Some("22:37"), 30),
            "The heat goes off by itself at 22:37, unless a print starts."
        );
    }

    #[test]
    fn a_nozzle_that_gets_hot_is_not_called_cold() {
        assert_eq!(melts(Some(27), Some(0)), Melts::Not);
        assert_eq!(melts(Some(27), Some(220)), Melts::Soon);
        assert_eq!(melts(Some(180), Some(220)), Melts::Yes);
        assert_eq!(
            melts(Some(190), Some(0)),
            Melts::Yes,
            "it was just switched off"
        );
        assert_eq!(
            melts(Some(150), Some(120)),
            Melts::Not,
            "it never gets there"
        );
        assert_eq!(melts(None, None), Melts::Not);
        let [_, short] = about_heat(Melts::Soon, Side::Right, Some(142));
        assert_eq!(short, "The right nozzle is at 142°, it needs 180°");
    }

    #[test]
    fn a_nozzle_is_heated_to_suit_what_is_in_it() {
        let mut view = View::default();
        assert_eq!(warm_to(&view, Side::Left), 220);
        assert_eq!(bed_for(&view), 60);
        view.outside.left = Some(Spool {
            kind: "PETG".into(),
            ..Spool::default()
        });
        view.nozzles.left.holds = Some(Source::Outside(Side::Left));
        assert_eq!(warm_to(&view, Side::Left), 250);
        assert_eq!(warm_to(&view, Side::Right), 220);
        assert_eq!(bed_for(&view), 70);
    }

    #[test]
    fn a_card_says_in_one_go_why_nothing_moves() {
        let text = |title: &str, detail: &str| {
            in_one(&Text {
                title: title.into(),
                detail: detail.into(),
            })
        };
        assert_eq!(
            text(
                "Locked while it prints",
                "Until about 21:34. Moving parts by hand would ruin the layer."
            ),
            "Locked while it prints, until about 21:34. Moving parts by hand would ruin the layer."
        );
        assert_eq!(
            text(
                "Slot 1 is being loaded",
                "This can start when that is done."
            ),
            "Slot 1 is being loaded. This can start when that is done."
        );
    }

    #[test]
    fn the_bed_key_that_points_up_brings_the_bed_up() {
        let way = |name: &str| {
            let arrow = ARROWS.iter().find(|arrow| arrow.name == name);
            arrow.map(|arrow| (arrow.axis, arrow.way))
        };
        // The printer counts the distance between nozzle and bed.
        assert_eq!(way("Bed up"), Some((Axis::Z, -1)));
        assert_eq!(way("Back"), Some((Axis::Y, 1)));
        assert_eq!(way("Left"), Some((Axis::X, -1)));
    }
}
