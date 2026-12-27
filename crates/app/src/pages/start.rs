//! Starting a print: what it takes, which spools it uses, and first a look at the bed.

use leptos::prelude::*;
use spool_core::locks::{self, Why};
use spool_core::materials;
use spool_core::route::Route;
use spool_core::spools::{self, Fit};
use spool_core::texts::{self, Text, text};
use spool_core::view::{Do, FileId, Need, Screen, Sliced, Source, View};
use spool_core::words;

use crate::camera::{self, Place, Seen};
use crate::parts::{
    Lamp, back_bar, each, icon_as, key, known_picture, notice, swatch, tick, touch, when,
};
use crate::signals::{RwSignal, Signal, effect, memo};
use crate::state::{App, Ask, Link};

/// What was chosen for a file. It lasts for as long as the file is on the page.
#[derive(Clone, Copy)]
pub struct Plan {
    pub app: App,
    pub file: Signal<Option<Sliced>>,
    /// Chosen by hand, one for each filament. `None` leaves it to the app.
    pub chosen: RwSignal<Vec<Option<Source>>>,
    /// What each filament comes from.
    pub spools: Signal<Vec<Option<Source>>>,
    level_bed: RwSignal<bool>,
    flow_test: RwSignal<bool>,
    timelapse: RwSignal<bool>,
}

/// The chosen spool for each filament while it fits, or else the one that fits best.
fn pick(view: &View, file: &Sliced, chosen: &[Option<Source>]) -> Vec<Option<Source>> {
    file.filaments
        .iter()
        .enumerate()
        .map(|(at, need)| {
            let by_hand = chosen.get(at).copied().flatten();
            by_hand
                .filter(|&source| spools::fit(view, need, source).can_be_chosen())
                .or_else(|| spools::propose(view, need))
        })
        .collect()
}

impl Plan {
    fn new(app: App, id: FileId) -> Self {
        let file = memo(move || app.file(&id));
        let chosen = RwSignal::new(Vec::new());
        let spools = memo(move || {
            file.with(|file| {
                let file = file.as_ref()?;
                Some(chosen.with(|chosen| app.view.with(|view| pick(view, file, chosen))))
            })
            .unwrap_or_default()
        });
        Self {
            app,
            file,
            chosen,
            spools,
            level_bed: RwSignal::new(true),
            flow_test: RwSignal::new(false),
            timelapse: RwSignal::new(true),
        }
    }

    /// What the file says, or nothing in the moment in which it is deleted.
    fn see<T>(self, look: impl Fn(&Sliced) -> T + Send + Sync + 'static) -> Signal<T>
    where
        T: Default + PartialEq + Send + Sync + 'static,
    {
        memo(move || {
            self.file
                .with(|file| file.as_ref().map(&look).unwrap_or_default())
        })
    }

    fn what(self, file: &Sliced) -> Do {
        Do::Start {
            file: file.id.clone(),
            // Up to the first one without a spool. That one is what the lock is about.
            spools: self
                .spools
                .with(|spools| spools.iter().copied().map_while(|spool| spool).collect()),
            level_bed: self.level_bed.get(),
            flow_test: self.flow_test.get(),
            timelapse: self.timelapse.get() && file.timelapse,
        }
    }
}

pub fn page(app: App, id: FileId, spools: Signal<bool>) -> AnyView {
    let plan = Plan::new(app, id);
    let there = memo(move || {
        let loaded = app.files.with(Option::is_some);
        loaded.then(|| plan.file.with(Option::is_some))
    });
    let page = memo(move || (there.get(), spools.get()));
    each(page, move |page| match page {
        (Some(true), false) => start(plan),
        (Some(true), true) => super::spools::page(plan),
        (Some(false), _) => gone(app),
        (None, _) => ().into_any(),
    })
}

/// The address of a file that was deleted, for example from an old alert.
fn gone(app: App) -> AnyView {
    view! {
        {back_bar(app, "This file is gone", ().into_any())}
        <div class="body">
            <p class="p">"It was deleted. Send it again from the laptop if you still need it."</p>
            {key(app, "All files").sign("files").class("folded").to(Route::Files).view()}
        </div>
    }
    .into_any()
}

/// Why the print cannot start, apart from the bed, which has its own place on the page.
fn trouble(plan: Plan) -> Option<Text> {
    let app = plan.app;
    if matches!(app.link.get(), Link::Down { .. }) {
        return Some(crate::press::unreachable());
    }
    plan.file.with(|file| {
        let file = file.as_ref()?;
        let what = plan.what(file);
        let lock = app
            .view
            .with(|view| locks::check(view, &what, Some(file)))
            .filter(|lock| lock.why != Why::BedNotClear)?;
        Some(texts::lock(&lock, &|at| app.time(at)))
    })
}

/// `Slot 3 may run out`. It can still start.
fn warning(plan: Plan) -> Option<Text> {
    plan.file.with(|file| {
        let file = file.as_ref()?;
        let chosen: Vec<Source> = plan
            .spools
            .with(|spools| spools.iter().copied().flatten().collect());
        let short = plan
            .app
            .view
            .with(|view| spools::may_run_out(view, file, &chosen));
        let (source, needs, left) = short?;
        Some(text(
            format!("{} may run out", texts::place_of(source)),
            format!(
                "{} needs {needs} g, and about {left} g are left.",
                file.name
            ),
        ))
    })
}

fn start(plan: Plan) -> AnyView {
    let app = plan.app;
    let file = plan.file.get_untracked();
    let Some(file) = file else {
        return ().into_any();
    };
    let id = file.id.clone();
    let bin = touch("trash", "Delete this file", move || {
        app.asks.set(Some(Ask::DeleteFile(id.clone())));
    });
    let needs: Vec<AnyView> = file
        .filaments
        .iter()
        .enumerate()
        .map(|(at, need)| need_row(plan, &file.id, at, need))
        .collect();
    let trouble = memo(move || trouble(plan));
    let warns = memo(move || trouble.get().or_else(|| warning(plan)));
    let has_warning = memo(move || warns.with(Option::is_some));
    let said =
        move |pick: fn(Text) -> String| memo(move || warns.get().map(pick).unwrap_or_default());
    let quiet = app.see(|view| !view.is_printing());
    let number = |name: &'static str, value: String| {
        view! {
            <div><span class="label">{name}</span><span class="n">{value}</span></div>
        }
        .into_any()
    };
    let layer = file
        .layer_height
        .map_or_else(|| "–".to_owned(), words::layer_height);
    view! {
        {back_bar(app, plan.see(|file| file.name.clone()), bin)}
        <div class="body start">
            <div class="tile">{known_picture(super::files::plate(&file.id))}</div>
            <div class="numbers-three">
                {number("Time", words::hours(file.minutes))}
                {number("Weight", format!("{} g", file.grams()))}
                {number("Layer", layer)}
            </div>
            <div class="needs">{needs}</div>
            {switches(plan, file.timelapse)}
            {when(has_warning, move || {
                notice("alert".into(), said(|text| text.title), said(|text| text.detail))
            })}
            {when(quiet, move || bed(app))}
            {start_key(plan)}
        </div>
    }
    .into_any()
}

/// `41 g of black PLA`, `5 g of support material`.
pub fn what_it_needs(need: &Need) -> String {
    let kind = materials::said(&need.kind);
    if materials::is_support(&need.kind) {
        format!("{} g of {kind}", need.grams())
    } else {
        format!("{} g of {} {kind}", need.grams(), need.colour.name())
    }
}

/// One filament of the file, and the spool that it will come from.
fn need_row(plan: Plan, id: &FileId, at: usize, need: &Need) -> AnyView {
    let app = plan.app;
    let source = memo(move || plan.spools.with(|spools| spools.get(at).copied().flatten()));
    let colour = memo(move || {
        let source = source.get()?;
        app.view
            .with(|view| view.spool(source).and_then(|spool| spool.colour))
    });
    let name = memo(move || {
        source
            .get()
            .and_then(|source| {
                app.view
                    .with(|view| view.spool(source).map(texts::spool_name))
            })
            .unwrap_or_else(|| "No spool fits".to_owned())
    });
    let goes = {
        let need = need.clone();
        memo(move || {
            let side = need.side.name();
            let Some(source) = source.get() else {
                return format!("The {side} nozzle needs {}", what_it_needs(&need));
            };
            let from = match source {
                Source::Slot(slot) => format!("Slot {slot}"),
                Source::Outside(_) => "Outside spool".to_owned(),
            };
            match app.view.with(|view| spools::fit(view, &need, source)) {
                Fit::OtherColour => format!("{from}, another colour"),
                _ => format!("{from} to the {side} nozzle"),
            }
        })
    };
    let left = memo(move || {
        let Some(source) = source.get() else {
            return String::new();
        };
        let grams = app
            .view
            .with(|view| view.spool(source).and_then(|spool| spool.grams));
        grams.map_or_else(|| "not known".to_owned(), |grams| format!("{grams} g left"))
    });
    view! {
        <a class="list-line line" href=Route::Spools(id.clone()).path()>
            {swatch(colour, "swatch")}
            <span class="grow stack">
                <span class="b cut">{name}</span>
                <span class="s cut">{goes}</span>
            </span>
            <span class="amount">
                <span class="n b">{format!("{} g", need.grams())}</span>
                <span class="s">{left}</span>
            </span>
            {icon_as("next", "i i20")}
        </a>
    }
    .into_any()
}

fn switches(plan: Plan, can_be_filmed: bool) -> AnyView {
    let app = plan.app;
    let one = |words: &'static str, is: RwSignal<bool>| {
        let lamp = memo(move || if is.get() { Lamp::On } else { Lamp::Off });
        key(app, words)
            .lamp(lamp)
            .on(move || is.set(!is.get_untracked()))
    };
    let film = if can_be_filmed {
        one("Timelapse", plan.timelapse)
    } else {
        key(app, "Timelapse")
            .lamp(Signal::stored(Lamp::Off))
            .locked(Some(text(
                "This file has no timelapse",
                "OrcaSlicer switched it off when it sliced the file.",
            )))
    };
    view! {
        <div class="three-switches">
            {one("Level bed", plan.level_bed).view()}
            {one("Flow test", plan.flow_test).view()}
            {film.view()}
        </div>
    }
    .into_any()
}

/// The last part may still lie there, and the nozzle would drive into it.
fn bed(app: App) -> AnyView {
    let blind = memo(move || app.camera.seen.get() == Seen::Nothing);
    let title = memo(move || {
        if blind.get() {
            "No picture of the bed"
        } else {
            "Look first: is the last part still on the bed?"
        }
    });
    let is = memo(move || {
        app.wants(|what| match what {
            Do::BedIsClear { yes } => Some(*yes),
            _ => None,
        })
        .unwrap_or_else(|| app.view.with(|view| view.bed_clear.is_some()))
    });
    let seen = memo(move || !blind.get());
    view! {
        <div class="bed-check">
            {camera::lens(app, Place::Bed, "small", ().into_any())}
            <div class="grow stack">
                <p class="s">{title}</p>
                <p class="s" hidden=seen>"Look at the printer itself, then tick the box."</p>
                {tick("The bed is clear", is, move |yes| app.press(Do::BedIsClear { yes }))}
            </div>
        </div>
    }
    .into_any()
}

fn start_key(plan: Plan) -> AnyView {
    let app = plan.app;
    let is_start = |what: &Do| matches!(what, Do::Start { .. });
    let starts = memo(move || app.pending(is_start));
    let words = memo(move || {
        if starts.get() {
            "Starting"
        } else {
            "Start print"
        }
    });
    let locked = memo(move || {
        plan.file.with(|file| {
            let file = file.as_ref()?;
            app.lock(&plan.what(file), Some(file))
        })
    });
    // As soon as the printer has begun, the page about that is the one to look at.
    let begun = app.see(|view| matches!(view.screen, Screen::GettingReady { .. }));
    let pressed = RwSignal::new(false);
    effect(move || {
        if begun.get() && pressed.get_untracked() {
            pressed.set(false);
            app.go(Route::Print);
        }
    });
    key(app, words)
        .sign("play")
        .main()
        .class("big")
        .locked(locked)
        .on(move || {
            let Some(file) = plan.file.get_untracked() else {
                return;
            };
            pressed.set(true);
            app.press_with(plan.what(&file), Some(&file));
        })
        .view()
}

#[cfg(test)]
mod tests {
    use spool_core::time::Timestamp;
    use spool_core::tint::Rgb;
    use spool_core::view::{Ams, Origin, Side, Sides, Spool};

    use super::*;

    fn need(kind: &str, colour: &str) -> Need {
        Need {
            number: 1,
            kind: kind.into(),
            colour: Rgb::parse(colour).expect("a colour"),
            side: Side::Left,
            weight: 410,
        }
    }

    fn file(filaments: Vec<Need>) -> Sliced {
        Sliced {
            id: FileId("ab-1".into()),
            name: "hinge-bracket".into(),
            on_stick: String::new(),
            plate: 1,
            minutes: 112,
            filaments,
            of_filaments: 1,
            nozzles: Sides::default(),
            layer_height: None,
            parts: Vec::new(),
            size: 0,
            arrived: Timestamp(0),
            from: Origin::Laptop,
            fresh: true,
            timelapse: true,
        }
    }

    fn with(spools: [Option<&str>; 4]) -> View {
        View {
            ams: Some(Ams {
                side: Side::Left,
                slots: spools.map(|colour| {
                    colour.map(|colour| Spool {
                        kind: "PLA".into(),
                        colour: Rgb::parse(colour),
                        ..Spool::default()
                    })
                }),
                humidity: None,
                warmth: None,
                drying: None,
            }),
            ..View::default()
        }
    }

    #[test]
    fn a_spool_that_was_chosen_stays_until_it_is_taken_out() {
        let file = file(vec![need("PLA", "#101010")]);
        let both = with([Some("#101010"), Some("#F0F0F0"), None, None]);
        let by_hand = [Some(Source::Slot(2))];
        assert_eq!(pick(&both, &file, &[]), [Some(Source::Slot(1))]);
        assert_eq!(pick(&both, &file, &by_hand), [Some(Source::Slot(2))]);
        let one = with([Some("#101010"), None, None, None]);
        assert_eq!(pick(&one, &file, &by_hand), [Some(Source::Slot(1))]);
    }

    #[test]
    fn a_filament_that_no_spool_has_is_left_open() {
        let file = file(vec![need("PETG", "#101010")]);
        let view = with([Some("#101010"), None, None, None]);
        assert_eq!(pick(&view, &file, &[]), [None]);
    }

    #[test]
    fn what_a_file_needs_is_said_in_grams_colour_and_material() {
        assert_eq!(what_it_needs(&need("PLA", "#101010")), "41 g of black PLA");
        assert_eq!(
            what_it_needs(&need("PLA-S", "#F0F0F0")),
            "41 g of support material"
        );
    }
}
