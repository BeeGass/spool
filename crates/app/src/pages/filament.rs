//! The Filament tab: what is in the AMS and what hangs outside, and the pages about one spool, about
//! filament on its way, and about drying.

use std::sync::Arc;

use leptos::prelude::*;
use spool_core::locks::DRYING;
use spool_core::route::{Route, Tab};
use spool_core::texts::{self, text};
use spool_core::time::Timestamp;
use spool_core::view::{Do, LoadStep, Screen, Side, Source, Spool, View};
use spool_core::words;

use crate::link;
use crate::parts::{
    Cell, blank, cells, detail_pane, do_key, each, icon_as, key, print_link, swatch, title_bar,
    when,
};
use crate::signals::{Kept, RwSignal, Signal, effect, memo, memo_after};
use crate::state::{App, Link};

use super::slots::{Pick, slots};
use super::{drying, loading, spool};

/// So many milliseconds after Load or Unload was pressed on this phone, the page about the way of the
/// filament opens by itself. When somebody loads at the printer, it does not.
const SOON: f64 = 20_000.0;

/// What the right half is about, or folded the page that opens from the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Spool,
    Loading,
    Drying,
}

fn item(route: &Route, view: &View) -> Item {
    match route {
        Route::Loading => Item::Loading,
        Route::Drying => Item::Drying,
        Route::Filament if view.loading.is_some() => Item::Loading,
        Route::Filament if view.drying().is_some() => Item::Drying,
        _ => Item::Spool,
    }
}

/// The first slot with something in it.
fn first_filled(view: &View) -> u8 {
    (1..=4)
        .find(|&slot| view.spool(Source::Slot(slot)).is_some())
        .unwrap_or(1)
}

/// The first spool that hangs outside.
fn first_outside(view: &View) -> Source {
    let [left, right] = Side::BOTH.map(Source::Outside);
    let only_right = view.spool(left).is_none() && view.spool(right).is_some();
    if only_right { right } else { left }
}

/// The spool that matters most now.
fn in_use(view: &View) -> Source {
    let feeding = view
        .job
        .as_ref()
        .filter(|_| view.is_printing())
        .and_then(|job| job.feeding);
    let held = || {
        Side::BOTH
            .iter()
            .find_map(|&side| view.nozzles.get(side).holds)
    };
    feeding
        .or_else(held)
        .unwrap_or_else(|| match Known::of(view) {
            Known::Slots | Known::Nothing => Source::Slot(first_filled(view)),
            Known::None => first_outside(view),
        })
}

/// What the pages of this tab share.
#[derive(Clone, Copy)]
pub struct Shelf {
    pub app: App,
    /// The page of this tab that was open last.
    last: Signal<Route>,
    item: Signal<Item>,
    /// The spool that is shown: on the right half, on the page of its own, or below the slots.
    pub shown: Signal<Source>,
    /// The slot that was chosen with a finger on the folded phone.
    touched: RwSignal<Option<u8>>,
}

impl Shelf {
    fn new(app: App) -> Self {
        let last = app.last_in(Tab::Filament);
        let on = app.is_on(Tab::Filament);
        let used = app.see(in_use);
        let touched = RwSignal::new(None);
        effect(move || {
            // A choice counts until the printer goes on with another spool while nobody looks.
            used.track();
            if !on.get_untracked() {
                touched.set(None);
            }
        });
        effect(move || {
            if let Route::Spool(Source::Slot(slot)) = last.get() {
                touched.set(Some(slot));
            }
        });
        // Without a box there are no slots, also if one of them was chosen before.
        let no_slots = app.see(|view| Known::of(view) == Known::None);
        let there = move |source: &Source| matches!(source, Source::Outside(_)) || !no_slots.get();
        // The second part says whether the printer's present state was known when it was chosen.
        let choice = memo_after(move |before: Option<&(Source, bool)>| {
            let up = app.is_up();
            if let Route::Spool(source) = last.get()
                && there(&source)
            {
                return (source, up);
            }
            if let Some(source) = touched.get().map(Source::Slot).filter(there) {
                return (source, up);
            }
            // A key must not change its meaning just when a finger comes down on it.
            match before {
                Some((before, true)) if up && on.get() && there(before) => (*before, true),
                _ => (used.get(), up),
            }
        });
        let shown = memo(move || choice.get().0);
        let item = memo(move || last.with(|route| app.view.with(|view| item(route, view))));
        Self {
            app,
            last,
            item,
            shown,
            touched,
        }
    }

    /// What a touch on a slot does. Unfolded its page opens on the right half. Folded its lines show up below
    /// the slots, and from the page of another spool one gets straight to it.
    pub fn pick(self) -> Pick {
        Arc::new(move |slot| {
            let app = self.app;
            let list = self.last.with_untracked(|route| *route == Route::Filament);
            if list && !app.wide.get_untracked() {
                self.touched.set(Some(slot));
            } else {
                app.go(Route::Spool(Source::Slot(slot)));
            }
        })
    }

    /// The page about filament on its way opens once it is on its way, and closes when it has arrived.
    fn follow_loading(self) {
        let app = self.app;
        let asked = Kept::new(f64::NEG_INFINITY);
        effect(move || {
            let pressed = app.presses.with(|open| {
                open.iter()
                    .any(|press| matches!(press.what, Do::Load { .. } | Do::Unload { .. }))
            });
            if pressed {
                asked.set(link::running());
            }
        });
        let moves = app.see(|view| view.loading.is_some());
        effect(move || {
            // The page about drying follows it by itself.
            let leaves = app
                .route
                .with_untracked(|route| matches!(route, Route::Filament | Route::Spool(_)));
            if moves.get() && leaves && link::running() - asked.get() < SOON {
                app.go(Route::Loading);
            }
        });
        let over = memo(move || {
            app.link.get() == Link::Up
                && !moves.get()
                && app.route.with(|route| *route == Route::Loading)
        });
        effect(move || {
            if over.get() {
                app.go(Route::Filament);
            }
        });
    }

    fn follow_drying(self) {
        let app = self.app;
        let dries = app.see(|view| view.drying().is_some());
        let before = Kept::new(false);
        effect(move || {
            let dries = dries.get();
            let ended = before.replace(dries) && !dries;
            if ended && app.route.with_untracked(|route| *route == Route::Drying) {
                app.go(Route::Filament);
            }
        });
    }
}

pub fn page(app: App) -> AnyView {
    let shelf = Shelf::new(app);
    shelf.follow_loading();
    shelf.follow_drying();
    view! { {list(shelf)} {detail(shelf)} }.into_any()
}

/// What is known about the box with the four slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Known {
    Slots,
    /// The printer has none.
    None,
    /// The printer has not said anything since the service was started.
    Nothing,
}

impl Known {
    fn of(view: &View) -> Self {
        match &view.ams {
            Some(_) => Self::Slots,
            None if view.answers() && view.at != Timestamp::default() => Self::None,
            None => Self::Nothing,
        }
    }
}

fn list(shelf: Shelf) -> AnyView {
    let app = shelf.app;
    let away = memo(move || shelf.last.with(|route| *route != Route::Filament));
    let known = app.see(Known::of);
    let there = memo(move || known.get() == Known::Slots);
    let shelves = each(known, move |known| match known {
        Known::Slots => ams(shelf),
        Known::None => blank(
            "filament",
            "No filament box",
            "Connect the AMS to see its slots here.",
        ),
        Known::Nothing => blank(
            "filament",
            "The slots aren’t known yet",
            "They show up here when the printer answers.",
        ),
    });
    view! {
        <div class="pane list" data-away=away>
            {title_bar("Filament", print_link(app, "folded"))}
            <div class="body">
                {shelves}
                {outside(shelf)}
                {when(there, move || dry_key(app))}
            </div>
        </div>
    }
    .into_any()
}

fn ams(shelf: Shelf) -> AnyView {
    let app = shelf.app;
    // Below the slots there is always one of them, also while the page of a spool outside is open.
    let slot = memo_after(move |before: Option<&u8>| match shelf.shown.get() {
        Source::Slot(slot) => slot,
        Source::Outside(_) => before
            .copied()
            .unwrap_or_else(|| app.view.with_untracked(first_filled)),
    });
    let marked = memo(move || {
        if !app.wide.get() {
            return Some(slot.get());
        }
        match shelf.item.get() {
            Item::Spool => match shelf.shown.get() {
                Source::Slot(slot) => Some(slot),
                Source::Outside(_) => None,
            },
            Item::Loading => app
                .view
                .with(|view| loading::slot_on_its_way(view.loading.as_ref()?)),
            Item::Drying => None,
        }
    });
    view! {
        <div class="screen slots-screen shelf">
            {slots(app, marked, Some(shelf.pick()))}
            {air(app)}
        </div>
        {chosen(app, slot)}
    }
    .into_any()
}

/// How damp and how warm it is in the box.
pub fn air(app: App) -> AnyView {
    let cell = |label: &'static str, look: fn(&View) -> Option<[String; 2]>| {
        let said = app.see(move |view| look(view).unwrap_or_else(|| ["–".into(), String::new()]));
        Cell {
            label: label.into(),
            number: memo(move || said.with(|[number, _]| number.clone())),
            note: memo(move || said.with(|[_, note]| note.clone())),
            dim: Signal::stored(false),
        }
    };
    cells(vec![
        cell("Humidity", |view| {
            let ams = view.ams.as_ref()?;
            let percent = ams.humidity?;
            let before = ams.drying.as_ref().and_then(|dry| dry.humidity_before);
            let note = match before {
                Some(before) => format!("was {before}%"),
                None => texts::humidity(percent).0.to_owned(),
            };
            Some([format!("{percent}%"), note])
        }),
        cell("Inside", |view| {
            let ams = view.ams.as_ref()?;
            let note = match ams.drying.as_ref().map(|dry| dry.degrees) {
                Some(Some(degrees)) => format!("set {degrees}"),
                Some(None) => "drying".to_owned(),
                None => "not drying".to_owned(),
            };
            Some([words::degrees(ams.warmth), note])
        }),
    ])
}

/// What is going on with a spool, as far as it matters for its keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Now {
    /// The print takes its filament from here.
    Feeds,
    /// This print needs it too, but not at the moment.
    Needed,
    /// Something prints, and has nothing to do with it.
    Rests,
    /// To the nozzle.
    OnItsWay,
    GoesBack,
    /// It was loaded, and nothing prints.
    InNozzle,
    Dries,
    Ready,
}

impl Now {
    pub fn of(view: &View, source: Source) -> Self {
        if let Some(loading) = &view.loading {
            if loading.to == Some(source) {
                return Self::OnItsWay;
            }
            if loading.from == Some(source) && loading.step <= LoadStep::PullingBack {
                return Self::GoesBack;
            }
        }
        if let Some(job) = view.job.as_ref().filter(|_| view.is_printing()) {
            return if job.feeding == Some(source) {
                Self::Feeds
            } else if job.still_needs(source).is_some_and(|grams| grams > 0) {
                Self::Needed
            } else {
                Self::Rests
            };
        }
        if view.nozzles.get(view.side_of(source)).holds == Some(source) {
            Self::InNozzle
        } else if view.drying().is_some() && matches!(source, Source::Slot(_)) {
            Self::Dries
        } else {
            Self::Ready
        }
    }

    fn is_in_nozzle(self) -> bool {
        matches!(self, Self::Feeds | Self::InNozzle)
    }
}

/// The three lines about a slot: what is in it, what it does, and how much is left.
fn about(view: &View, slot: u8) -> [String; 3] {
    let source = Source::Slot(slot);
    let Some(spool) = view.spool(source) else {
        let ran_out = matches!(view.screen, Screen::RanOut { from, .. } if from == source);
        return if ran_out {
            [
                format!("Slot {slot} ran out"),
                "The print waits for new filament".to_owned(),
                "Push its end in until the AMS pulls it".to_owned(),
            ]
        } else {
            [
                format!("Slot {slot} is empty"),
                "Push a filament end in until the AMS pulls it".to_owned(),
                "Spools with a chip fill in their own details".to_owned(),
            ]
        };
    };
    let side = view.side_of(source).name();
    let place = match Now::of(view, source) {
        Now::Feeds => format!("Slot {slot}, feeding the {side} nozzle now"),
        Now::Needed => format!("Slot {slot}, needed by this print"),
        Now::Rests if spool.chip => format!("Slot {slot}. Load is locked while it prints"),
        Now::Rests => format!("Slot {slot}, no chip. Load is locked while it prints"),
        Now::OnItsWay => format!("Slot {slot}, on its way to the {side} nozzle"),
        Now::GoesBack => format!("Slot {slot}, on its way back"),
        Now::InNozzle => format!("Slot {slot}, still in the {side} nozzle"),
        Now::Dries => format!("Slot {slot}, drying"),
        Now::Ready if spool.chip => format!("Slot {slot}, ready"),
        Now::Ready => format!("Slot {slot}, ready. This spool has no chip"),
    };
    [texts::spool_name(spool), place, amount(spool)]
}

/// How much is left on a spool, and who says so.
fn amount(spool: &Spool) -> String {
    match spool.grams {
        Some(grams) if spool.chip => format!("About {grams} g left, read from the spool"),
        Some(grams) => format!("About {grams} g left, counted by the app"),
        None if spool.chip => "The chip doesn’t say how much is left".to_owned(),
        None if spool.kind.is_empty() => "Tell the app what it is".to_owned(),
        None => "Set its weight and the app counts what is left".to_owned(),
    }
}

/// Folded: the slot that was touched, right below the slots.
fn chosen(app: App, slot: Signal<u8>) -> AnyView {
    let lines = memo(move || {
        let slot = slot.get();
        app.view.with(|view| about(view, slot))
    });
    let line = move |at: usize| memo(move || lines.with(|lines| lines[at].clone()));
    let source = memo(move || Source::Slot(slot.get()));
    let empty = memo(move || {
        let source = source.get();
        app.view.with(|view| view.spool(source).is_none())
    });
    let words = memo(move || {
        let source = source.get();
        let weighed = app.view.with(|view| {
            view.spool(source)
                .is_none_or(|spool| spool.chip || spool.grams.is_some())
        });
        if weighed { "Details" } else { "Set the weight" }
    });
    let details = memo(move || Route::Spool(source.get()).path());
    let keys = each(empty, move |empty| {
        if empty {
            let locked = memo(move || {
                Some(text(
                    format!("Slot {} is empty", slot.get()),
                    "Push a filament end in until the AMS pulls it.",
                ))
            });
            return key(app, "Set by hand").class("quiet").locked(locked).view();
        }
        view! {
            {load_key(app, source, false)}
            {key(app, words).class("quiet").leads(details).view()}
        }
        .into_any()
    });
    view! {
        <div class="chosen folded">
            <div class="stack">
                <h2 class="t1 cut">{line(0)}</h2>
                <p class="p cut">{line(1)}</p>
                <p class="p cut">{line(2)}</p>
            </div>
            <div class="keys">{keys}</div>
        </div>
    }
    .into_any()
}

/// What the first key about a spool does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum First {
    Load,
    Unload,
    /// Filament is on its way already. The key leads to the page about that, and is called like it.
    Follow(String),
}

/// Loads a spool, or pulls it back when it is in the nozzle.
pub fn load_key(app: App, source: Signal<Source>, main: bool) -> AnyView {
    let first = memo(move || {
        let source = source.get();
        app.view.with(|view| match &view.loading {
            Some(loading) => First::Follow(loading::title(loading)),
            None if Now::of(view, source).is_in_nozzle() => First::Unload,
            None => First::Load,
        })
    });
    each(first, move |first| match first {
        First::Follow(words) => key(app, words).class("quiet").to(Route::Loading).view(),
        First::Unload => do_key(app, "Unload", move |_| Do::Unload { from: source.get() })
            .class("quiet")
            .view(),
        First::Load => {
            let locked = memo(move || {
                let from = source.get();
                let known = app
                    .view
                    .with(|view| view.spool(from).is_some_and(|spool| !spool.kind.is_empty()));
                app.lock(&Do::Load { from }, None).or_else(|| {
                    (!known).then(|| {
                        text(
                            "Say what it is first",
                            "The nozzle is heated to suit the material.",
                        )
                    })
                })
            });
            let load = do_key(app, "Load", move |_| Do::Load { from: source.get() })
                .class("quiet")
                .locked(locked);
            if main { load.main() } else { load }.view()
        }
    })
}

fn outside(shelf: Shelf) -> AnyView {
    let rows: Vec<AnyView> = Side::BOTH
        .into_iter()
        .map(|side| outside_row(shelf, side))
        .collect();
    view! { <div class="stack outside"><h2 class="label">"Spools outside"</h2>{rows}</div> }
        .into_any()
}

fn outside_row(shelf: Shelf, side: Side) -> AnyView {
    let app = shelf.app;
    let source = Source::Outside(side);
    let colour = app.see(move |view| view.spool(source).and_then(|spool| spool.colour));
    let name = app.see(move |view| {
        view.spool(source)
            .map_or_else(|| "None".to_owned(), texts::spool_name)
    });
    let is = memo(move || {
        let is = app.wide.get() && shelf.item.get() == Item::Spool && shelf.shown.get() == source;
        is.then_some("true")
    });
    view! {
        <a class="list-line line" href=Route::Spool(source).path() aria-current=is>
            {swatch(colour, "swatch")}
            <span class="b">{format!("{} nozzle", words::sentence(side.name()))}</span>
            <span class="s cut">{name}</span>
            {icon_as("next", "i i20")}
        </a>
    }
    .into_any()
}

/// Whether the filament can be dried, or is being dried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dry {
    AfterThePrint,
    Can,
    /// So many minutes are left.
    Runs(u32),
}

fn dry_key(app: App) -> AnyView {
    let dry = app.see(|view| match view.drying() {
        Some(drying) => Dry::Runs(drying.left),
        None if view.is_printing() => Dry::AfterThePrint,
        None => Dry::Can,
    });
    let runs = memo(move || matches!(dry.get(), Dry::Runs(_)));
    let after = memo(move || dry.get() == Dry::AfterThePrint);
    let words = memo(move || match dry.get() {
        Dry::AfterThePrint => "Drying can start after the print".to_owned(),
        Dry::Can => "Dry the filament".to_owned(),
        Dry::Runs(left) => format!("Drying, {} left", drying::for_so_long(left)),
    });
    each(after, move |after| {
        let dry = key(app, words).sign("dry").class("quiet");
        if !after {
            return dry
                .to(Route::Drying)
                .name(memo(move || {
                    if runs.get() {
                        format!("{}. Open the page about it.", words.get())
                    } else {
                        words.get()
                    }
                }))
                .view();
        }
        let what = Do::Dry {
            degrees: DRYING.0,
            hours: 12,
            ends_are_out: true,
        };
        dry.locked(memo(move || app.lock(&what, None))).view()
    })
}

fn detail(shelf: Shelf) -> AnyView {
    let app = shelf.app;
    let away = memo(move || shelf.last.with(|route| *route == Route::Filament));
    let another = move || {
        shelf.item.track();
        shelf.shown.track();
    };
    let page = each(shelf.item, move |item| match item {
        Item::Spool => spool::page(shelf),
        Item::Loading => loading::page(app),
        Item::Drying => drying::page(app),
    });
    detail_pane(away, another, |_| (), page)
}

#[cfg(test)]
mod tests {
    use spool_core::tint::Rgb;
    use spool_core::view::{Ams, Drying, Job, Loading};

    use super::*;

    fn spool(kind: &str, name: &str, colour: &str, grams: Option<u16>) -> Spool {
        Spool {
            kind: kind.into(),
            name: (!name.is_empty()).then(|| name.into()),
            colour: Rgb::parse(colour),
            chip: !name.is_empty(),
            grams,
            ..Spool::default()
        }
    }

    /// Black, white, blue without a chip, and an empty slot.
    fn ready() -> View {
        View {
            ams: Some(Ams {
                side: Side::Left,
                slots: [
                    Some(spool("PLA", "PLA Basic", "#161616", Some(820))),
                    Some(spool("PLA", "PLA Matte", "#F5F4F0", Some(460))),
                    Some(spool("PETG", "", "#3468B2", None)),
                    None,
                ],
                humidity: Some(24),
                warmth: Some(29),
                drying: None,
            }),
            ..View::default()
        }
    }

    fn printing(feeding: u8) -> View {
        View {
            screen: Screen::Printing,
            job: Some(Job {
                feeding: Some(Source::Slot(feeding)),
                percent: Some(50),
                ..Job::default()
            }),
            ..ready()
        }
    }

    #[test]
    fn a_slot_says_what_it_does_and_how_much_is_left() {
        let [name, place, left] = about(&printing(2), 2);
        assert_eq!(name, "PLA Matte white");
        assert_eq!(place, "Slot 2, feeding the left nozzle now");
        assert_eq!(left, "About 460 g left, read from the spool");
        assert_eq!(
            about(&printing(2), 1)[1],
            "Slot 1. Load is locked while it prints"
        );
        assert_eq!(about(&ready(), 1)[1], "Slot 1, ready");
    }

    #[test]
    fn a_spool_without_a_chip_asks_for_what_only_a_person_knows() {
        let mut view = ready();
        assert_eq!(
            about(&view, 3),
            [
                "Blue PETG",
                "Slot 3, ready. This spool has no chip",
                "Set its weight and the app counts what is left"
            ]
        );
        view.ams.as_mut().expect("a box").slots[2] = Some(spool("PETG", "", "#3468B2", Some(640)));
        assert_eq!(about(&view, 3)[2], "About 640 g left, counted by the app");
        view.ams.as_mut().expect("a box").slots[2] = Some(spool("", "", "", None));
        assert_eq!(about(&view, 3)[2], "Tell the app what it is");
        assert_eq!(about(&view, 4)[0], "Slot 4 is empty");
    }

    #[test]
    fn a_print_with_two_spools_needs_both() {
        let mut view = printing(2);
        view.job.as_mut().expect("a print").needs =
            vec![(Source::Slot(2), 41), (Source::Slot(1), 5)];
        assert_eq!(Now::of(&view, Source::Slot(1)), Now::Needed);
        view.job.as_mut().expect("a print").percent = Some(100);
        assert_eq!(
            Now::of(&view, Source::Slot(1)),
            Now::Rests,
            "it has given everything"
        );
    }

    #[test]
    fn filament_on_its_way_is_neither_here_nor_there() {
        let mut view = ready();
        view.nozzles.left.holds = Some(Source::Slot(2));
        assert_eq!(Now::of(&view, Source::Slot(2)), Now::InNozzle);
        view.loading = Some(Loading {
            to: Some(Source::Slot(1)),
            from: Some(Source::Slot(2)),
            side: Side::Left,
            step: LoadStep::PullingBack,
            hitch: None,
            message: None,
        });
        let now = |view: &View| [1, 2, 3].map(|slot| Now::of(view, Source::Slot(slot)));
        assert_eq!(now(&view), [Now::OnItsWay, Now::GoesBack, Now::Ready]);
        view.loading.as_mut().expect("on its way").step = LoadStep::GoingIn;
        view.nozzles.left.holds = None;
        assert_eq!(now(&view), [Now::OnItsWay, Now::Ready, Now::Ready]);
    }

    #[test]
    fn the_spool_that_matters_most_comes_first() {
        let mut view = ready();
        view.ams.as_mut().expect("a box").slots[0] = None;
        assert_eq!(
            in_use(&view),
            Source::Slot(2),
            "the first one that is there"
        );
        view.nozzles.left.holds = Some(Source::Slot(3));
        assert_eq!(in_use(&view), Source::Slot(3));
        view.screen = Screen::Printing;
        view.job = Some(Job {
            feeding: Some(Source::Outside(Side::Right)),
            ..Job::default()
        });
        assert_eq!(in_use(&view), Source::Outside(Side::Right));
    }

    #[test]
    fn without_a_box_there_is_no_slot_to_show() {
        let mut view = View {
            ams: None,
            ..ready()
        };
        assert_eq!(in_use(&view), Source::Slot(1), "nobody knows yet");
        view.at = Timestamp(1);
        assert_eq!(in_use(&view), Source::Outside(Side::Left));
        view.outside.right = Some(spool("PLA-S", "", "#FFFFFF", None));
        assert_eq!(in_use(&view), Source::Outside(Side::Right));
        view.outside.left = view.outside.right.clone();
        assert_eq!(in_use(&view), Source::Outside(Side::Left));
    }

    #[test]
    fn the_right_half_shows_what_is_under_way() {
        let mut view = ready();
        assert_eq!(item(&Route::Filament, &view), Item::Spool);
        view.ams.as_mut().expect("a box").drying = Some(Drying {
            left: 680,
            of: Some(720),
            degrees: Some(45),
            started: None,
            humidity_before: None,
        });
        assert_eq!(item(&Route::Filament, &view), Item::Drying);
        let slot = Route::Spool(Source::Slot(1));
        assert_eq!(item(&slot, &view), Item::Spool, "it was asked for");
    }
}
