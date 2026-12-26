//! One spool: what its chip says about it, or a form for what nobody but a person can say.

use leptos::prelude::*;
use spool_core::materials::{self, Material};
use spool_core::route::Route;
use spool_core::spools;
use spool_core::texts::{self, Text, text};
use spool_core::tint::Rgb;
use spool_core::view::{Do, Side, Sliced, Source, Spool, View};
use spool_core::words;
use web_sys::HtmlInputElement;

use crate::parts::{back_bar, do_key, each, fact, field, icon_as, print_link, steps, yes_or_no};
use crate::scale::{Range, Scale};
use crate::signals::{RwSignal, Signal, effect, memo};
use crate::state::{App, Link};

use super::filament::{Now, Shelf, load_key};
use super::slots::slots;

/// Who knows what is on the spool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Chip,
    ByHand,
    /// There is none in this slot.
    Empty,
}

fn kind_of(view: &View, source: Source) -> Kind {
    match (source, view.spool(source)) {
        (_, Some(spool)) if spool.chip => Kind::Chip,
        (Source::Slot(_), None) => Kind::Empty,
        (Source::Slot(_), Some(_)) | (Source::Outside(_), _) => Kind::ByHand,
    }
}

pub fn page(shelf: Shelf) -> AnyView {
    let (app, shown) = (shelf.app, shelf.shown);
    let about = memo(move || {
        let source = shown.get();
        (source, app.view.with(|view| kind_of(view, source)))
    });
    let title = memo(move || words::source(shown.get()));
    let outside = memo(move || matches!(shown.get(), Source::Outside(_)));
    let marked = memo(move || match shown.get() {
        Source::Slot(slot) => Some(slot),
        Source::Outside(_) => None,
    });
    let about = each(about, move |(source, kind)| match kind {
        Kind::Chip => chip(app, source),
        Kind::ByHand => Form::new(app, source).view(),
        Kind::Empty => empty(source),
    });
    view! {
        {back_bar(app, title, print_link(app, "unfolded"))}
        <div class="body spool">
            <div class="screen slots-only folded" hidden=outside>
                {slots(app, marked, Some(shelf.pick()))}
            </div>
            {about}
        </div>
    }
    .into_any()
}

/// What the line below its name says.
fn doing(view: &View, source: Source) -> String {
    let side = view.side_of(source).name();
    match Now::of(view, source) {
        Now::Feeds => format!("Feeding the {side} nozzle now"),
        Now::Needed => "This print needs it too".to_owned(),
        Now::Rests => "Not in use".to_owned(),
        Now::OnItsWay => format!("On its way to the {side} nozzle"),
        Now::GoesBack => "On its way back".to_owned(),
        Now::InNozzle => format!("Still in the {side} nozzle"),
        Now::Dries => "Drying".to_owned(),
        Now::Ready => "Ready in the AMS".to_owned(),
    }
}

/// What the present print still takes from it, or the newest file that has not been printed yet would.
fn needed(view: &View, source: Source, newest: Option<&Sliced>) -> Option<[String; 2]> {
    if view.is_printing() {
        let grams = view.job.as_ref()?.still_needs(source)?;
        return Some(["This print still needs".to_owned(), format!("{grams} g")]);
    }
    let file = newest?;
    let proposed = spools::propose_all(view, file);
    let tenths: u32 = file
        .filaments
        .iter()
        .zip(proposed)
        .filter(|(_, from)| *from == Some(source))
        .map(|(need, _)| u32::from(need.weight))
        .sum();
    (tenths > 0).then(|| {
        [
            format!("{} needs", file.name),
            format!("{} g", (tenths + 5) / 10),
        ]
    })
}

/// What follows from pressing the keys, or why they cannot be pressed.
fn hint(view: &View, source: Source) -> &'static str {
    match Now::of(view, source) {
        Now::Feeds => "Unload and Read again are locked while this spool is printing.",
        Now::Needed | Now::Rests => "Load and Read again are locked while it prints.",
        Now::OnItsWay | Now::GoesBack => "Read again is locked until the filament has arrived.",
        Now::Dries => "Load and Read again are locked while the filament dries.",
        Now::InNozzle => "Unloading takes about a minute.",
        Now::Ready => {
            let nozzle = view.nozzles.get(view.side_of(source));
            if nozzle.has_filament() {
                "Loading pulls the filament that is in the nozzle back first. It takes about 2 minutes."
            } else {
                "Loading takes about 2 minutes."
            }
        }
    }
}

/// The same with the colour of what is in the way: `Loading pulls the white filament back first.`
fn hint_for(view: &View, source: Source) -> String {
    let hint = hint(view, source);
    let held = view.nozzles.get(view.side_of(source)).holds;
    let colour = held
        .filter(|_| Now::of(view, source) == Now::Ready)
        .and_then(|held| view.spool(held)?.colour);
    match colour {
        Some(colour) => format!(
            "Loading pulls the {} filament back first. It takes about 2 minutes.",
            colour.name()
        ),
        None => hint.to_owned(),
    }
}

/// `190 to 230°`.
fn range([from, to]: [u16; 2]) -> String {
    format!("{from} to {to}°")
}

fn chip(app: App, source: Source) -> AnyView {
    let spool = app.see(move |view| view.spool(source).cloned());
    let look = move |look: fn(&Spool) -> String| {
        memo(move || spool.with(|spool| spool.as_ref().map(look).unwrap_or_default()))
    };
    let colour = memo(move || spool.with(|spool| spool.as_ref()?.colour));
    let needs = memo(move || {
        app.view
            .with(|view| needed(view, source, view.newest.as_ref()))
    });
    let hint = app.see(move |view| hint_for(view, source));
    let slot = match source {
        Source::Slot(slot) => slot,
        // Nothing reads a chip out there.
        Source::Outside(_) => 0,
    };
    view! {
        <div class="row g14">
            {crate::parts::swatch(colour, "swatch large")}
            <div class="stack grow">
                <h2 class="t2 cut">{look(texts::spool_name)}</h2>
                <span class="s cut">{app.see(move |view| doing(view, source))}</span>
            </div>
        </div>
        {left(spool)}
        <div class="facts">
            {fact("Read from", "the chip in the spool")}
            {fact("Nozzle", look(|spool| spool.nozzle.map_or_else(|| "–".to_owned(), range)))}
            {fact("Bed", look(|spool| {
                materials::find(&spool.kind).map_or_else(|| "–".to_owned(), |known| range(known.bed))
            }))}
            {fact("Drying", look(|spool| {
                let dry = spool.dry.or_else(|| materials::find(&spool.kind).map(|known| known.dry));
                dry.map_or_else(|| "–".to_owned(), |dry| {
                    format!("{} hours at {}°", dry.hours, dry.degrees)
                })
            }))}
            {each(needs, |needs| match needs {
                Some([what, grams]) => fact(what, grams),
                None => ().into_any(),
            })}
        </div>
        <div class="stack g12">
            <p class="s">{hint}</p>
            <div class="keys">
                {load_key(app, Signal::stored(source), true)}
                {do_key(app, "Read again", move |_| Do::ReadChip { slot }).class("quiet").view()}
            </div>
        </div>
    }
    .into_any()
}

/// How much is left, on a scale as long as a full spool.
fn left(spool: Signal<Option<Spool>>) -> AnyView {
    let grams = memo(move || spool.with(|spool| spool.as_ref()?.grams));
    let range = memo(move || {
        let full = spool.with(|spool| spool.as_ref().and_then(|spool| spool.full));
        Range::counting(u32::from(full.unwrap_or(1000)))
    });
    let said = memo(move || {
        grams
            .get()
            .map_or_else(|| "not known".to_owned(), |grams| format!("{grams} g"))
    });
    let scale = Scale {
        range,
        value: memo(move || grams.get().map(f64::from)),
        mark: None,
        zone: None,
        name: memo(move || format!("Left on the spool, {}", said.get())),
        unit: "",
    };
    view! {
        <div class="gauge">
            <div class="apart base">
                <span class="label">"Left on the spool"</span>
                <span class="n">{said}</span>
            </div>
            {scale.view()}
        </div>
    }
    .into_any()
}

/// What to do so that there is something in it.
fn empty(source: Source) -> AnyView {
    let lines = [
        "Open the AMS and set the spool into the slot.",
        "Push the end of the filament in until the AMS pulls it.",
        "A chip in the spool fills in the rest. Without one, this page asks what it is.",
    ];
    view! {
        <div class="stack g14 fresh">
            <h2 class="t1">{format!("{} is empty", texts::place_of(source))}</h2>
            {steps(lines.into_iter().map(Signal::from).collect())}
        </div>
    }
    .into_any()
}

/// The colours to choose from, with their names. The nearest one is good enough: it is only there to tell the
/// spools apart, and to find the one that fits a file.
const COLOURS: [(&str, Rgb); 10] = [
    ("White", Rgb([0xEB, 0xE8, 0xDD])),
    ("Black", Rgb([0x3B, 0x3D, 0x3F])),
    ("Grey", Rgb([0x8B, 0x8F, 0x8D])),
    ("Blue", Rgb([0x34, 0x68, 0xB2])),
    ("Green", Rgb([0x3F, 0x7A, 0x4A])),
    ("Yellow", Rgb([0xE2, 0xB9, 0x3B])),
    ("Orange", Rgb([0xE2, 0x70, 0x3A])),
    ("Red", Rgb([0xB8, 0x38, 0x2F])),
    ("Purple", Rgb([0x6B, 0x4F, 0xA0])),
    ("Clear", Rgb([0xCF, 0xD6, 0xD4])),
];

/// Which of them looks most like this one.
fn nearest(colour: Rgb) -> usize {
    let distance = |at: &usize| colour.distance(COLOURS[*at].1);
    (0..COLOURS.len())
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(0)
}

/// What a new spool holds. It stands in the field until somebody says something else.
const FULL: u16 = 1000;

/// The most that the field takes. There are spools of five kilograms, but none that fits here.
const MOST: usize = 4;

/// What a finger has changed in the form. Everything else follows the printer, also while the page is open.
#[derive(Clone, Debug, Default, PartialEq)]
struct Touched {
    kind: Option<String>,
    colour: Option<Rgb>,
    grams: Option<String>,
}

/// What stands in the form.
#[derive(Clone, Debug, PartialEq)]
struct Says {
    /// Empty for no spool at all, or as long as nothing is chosen.
    kind: String,
    colour: Option<Rgb>,
    grams: String,
}

impl Touched {
    fn over(&self, spool: Option<&Spool>) -> Says {
        let known = spool.map_or("", |spool| &spool.kind);
        let kind = self.kind.as_deref().unwrap_or(known);
        // Another material is another spool, and that one is probably new.
        let left = spool
            .filter(|_| kind == known)
            .and_then(|spool| spool.grams);
        Says {
            kind: kind.to_owned(),
            colour: self.colour.or_else(|| spool?.colour),
            grams: self
                .grams
                .clone()
                .unwrap_or_else(|| left.unwrap_or(FULL).to_string()),
        }
    }
}

impl Says {
    fn save(&self, at: Source) -> Do {
        match at {
            Source::Outside(side) if self.kind.is_empty() => Do::TakeOff { side },
            at => Do::SetSpool {
                at,
                kind: self.kind.clone(),
                colour: self.colour.unwrap_or(COLOURS[0].1),
                grams: self.grams.parse().ok(),
            },
        }
    }

    /// What is still missing.
    fn lacks(&self, at: Source) -> Option<Text> {
        if self.kind.is_empty() {
            return matches!(at, Source::Slot(_)).then(|| {
                text(
                    "No material is chosen",
                    "Tap the field and pick the one that is on the spool.",
                )
            });
        }
        self.colour
            .is_none()
            .then(|| text("No colour is chosen", "Tap the one that is nearest."))
    }
}

/// A material that is not in the list, because somebody has set it on the laptop: the printer's word for it,
/// and what it is called.
fn own_material(spool: &Spool) -> Option<(String, String)> {
    let known = materials::ALL.iter().any(|known| known.kind == spool.kind);
    if known || spool.kind.is_empty() {
        return None;
    }
    let name = spool.name.clone().unwrap_or_else(|| spool.kind.clone());
    Some((spool.kind.clone(), name))
}

/// What somebody says about a spool that cannot say it itself.
#[derive(Clone, Copy)]
struct Form {
    app: App,
    source: Source,
    touched: RwSignal<Touched>,
    says: Signal<Says>,
    /// Save was pressed, and the printer has not taken it over yet.
    saves: RwSignal<Option<Do>>,
}

impl Form {
    fn new(app: App, source: Source) -> Self {
        let touched = RwSignal::new(Touched::default());
        let says = memo(move || {
            app.view
                .with(|view| touched.with(|touched| touched.over(view.spool(source))))
        });
        Self {
            app,
            source,
            touched,
            says,
            saves: RwSignal::new(None),
        }
    }

    fn view(self) -> AnyView {
        let (app, source, says) = (self.app, self.source, self.says);
        let intro = match source {
            Source::Slot(_) => "This spool has no chip, so tell the app what it is.",
            Source::Outside(_) => {
                "The printer can’t see what hangs outside, so tell the app what it is."
            }
        };
        let own = app.see(move |view| own_material(view.spool(source)?));
        let none = memo(move || says.with(|says| says.kind.is_empty()));
        // Its colour belongs to such a material. With another one it would be another material.
        let fixed = memo(move || {
            none.get()
                || own.with(|own| {
                    own.as_ref()
                        .is_some_and(|(kind, _)| says.with(|says| says.kind == *kind))
                })
        });
        let what = memo(move || says.with(|says| says.save(source)));
        let locked = memo(move || {
            says.with(|says| says.lacks(source))
                .or_else(|| what.with(|what| app.lock(what, None)))
        });
        let save = do_key(app, "Save", move |_| what.get())
            .main()
            .class("big")
            .locked(locked)
            .on(move || {
                let what = what.get_untracked();
                self.saves.set(Some(what.clone()));
                app.press(what);
            });
        self.follow();
        view! {
            <p class="p">{intro}</p>
            {field("Material", self.materials(own))}
            <div class="stack g8" hidden=fixed>
                <span class="field">"Colour"</span>
                {self.colours()}
            </div>
            <div class="stack g8" hidden=none>
                {field("Filament on the spool, in grams", self.weight())}
                <p class="s">
                    "The app subtracts what each print uses, and warns you before a print that needs more than is left."
                </p>
            </div>
            <div class="keys">
                {load_key(app, Signal::stored(source), false)}
                {save.view()}
            </div>
        }
        .into_any()
    }

    /// The phone's own list, because it is the fastest one there is for a thumb.
    fn materials(self, own: Signal<Option<(String, String)>>) -> AnyView {
        let says = self.says;
        let option = move |value: String, words: String| {
            let kind = value.clone();
            let is = memo(move || says.with(|says| says.kind == kind));
            view! { <option value=value prop:selected=is.live()>{words}</option> }.into_any()
        };
        let nothing = match self.source {
            Source::Outside(_) => option(String::new(), "No spool".to_owned()),
            Source::Slot(_) => {
                let none = memo(move || says.with(|says| says.kind.is_empty()));
                view! {
                    <option value="" disabled hidden prop:selected=none.live()>"Choose what it is"</option>
                }
                .into_any()
            }
        };
        let own = each(own, move |own| match own {
            Some((kind, name)) => option(kind, name),
            None => ().into_any(),
        });
        let known: Vec<AnyView> = materials::ALL
            .iter()
            .map(|Material { kind, .. }| option((*kind).to_owned(), (*kind).to_owned()))
            .collect();
        view! {
            <span class="choose-from">
                <select class="input" on:change=move |event| {
                    let kind = event_target_value(&event);
                    self.touched.update(|touched| touched.kind = Some(kind));
                }>
                    {nothing}
                    {own}
                    {known}
                </select>
                {icon_as("next", "i i20")}
            </span>
        }
        .into_any()
    }

    fn colours(self) -> AnyView {
        let says = self.says;
        let pressed = memo(move || says.with(|says| says.colour.map(nearest)));
        let colours: Vec<AnyView> = COLOURS
            .into_iter()
            .enumerate()
            .map(|(at, (name, colour))| {
                let is = yes_or_no(memo(move || pressed.get() == Some(at)));
                view! {
                    <button type="button" aria-label=name aria-pressed=is
                        style:background-color=colour.to_string()
                        on:click=move |_| {
                            self.touched.update(|touched| touched.colour = Some(colour));
                        }></button>
                }
                .into_any()
            })
            .collect();
        view! { <div class="colours" role="group" aria-label="Colour">{colours}</div> }.into_any()
    }

    fn weight(self) -> AnyView {
        let says = self.says;
        let grams = memo(move || says.with(|says| says.grams.clone()));
        view! {
            <input
                class="input n"
                type="text"
                inputmode="numeric"
                enterkeyhint="done"
                autocomplete="off"
                maxlength=MOST.to_string()
                prop:value=grams.live()
                on:input=move |event| {
                    let typed = event_target_value(&event);
                    let digits: String = typed.chars().filter(char::is_ascii_digit).take(MOST).collect();
                    if digits != typed {
                        let input: HtmlInputElement = event_target(&event);
                        input.set_value(&digits);
                    }
                    self.touched.update(|touched| touched.grams = Some(digits));
                }
                on:click=move |event| {
                    // The number that stands there is mostly replaced as a whole.
                    let input: HtmlInputElement = event_target(&event);
                    input.select();
                }
                on:keydown=move |event| {
                    if event.key() == "Enter" {
                        let input: HtmlInputElement = event_target(&event);
                        let gone = input.blur();
                        debug_assert!(gone.is_ok());
                    }
                }
            />
        }
        .into_any()
    }

    /// Says so once the printer has taken it over, and folded goes back to the slots.
    fn follow(self) {
        let app = self.app;
        effect(move || {
            let Some(saves) = self.saves.get() else {
                return;
            };
            let there = app
                .view
                .with(|view| shows(view, &saves).then(|| said(view, self.source)));
            if let Some(said) = there {
                self.saves.set(None);
                self.touched.set(Touched::default());
                if !app.wide.get_untracked() {
                    app.go(Route::Filament);
                }
                // Only now, because a notice goes away with its page.
                app.say_with("check", said);
            } else if !app.pending(|what| *what == saves) || app.link.get() != Link::Up {
                // It has not worked, and that was said already.
                self.saves.set(None);
            }
        });
    }
}

/// Whether the state shows what was saved.
fn shows(view: &View, saved: &Do) -> bool {
    match saved {
        Do::SetSpool {
            at,
            kind,
            colour,
            grams,
        } => view.spool(*at).is_some_and(|spool| {
            spool.kind == *kind && spool.colour == Some(*colour) && spool.grams == *grams
        }),
        Do::TakeOff { side } => view.outside.get(*side).is_none(),
        _ => false,
    }
}

fn said(view: &View, source: Source) -> Text {
    let place = |side: Side| format!("outside at the {} nozzle", side.name());
    let title = match source {
        Source::Slot(slot) => format!("Slot {slot} is saved"),
        Source::Outside(_) => "The spool outside is saved".to_owned(),
    };
    match (source, view.spool(source)) {
        (Source::Outside(side), None) => text("Saved", format!("Nothing hangs {}.", place(side))),
        (_, None) => text(title, ""),
        (_, Some(spool)) => {
            let name = texts::spool_name(spool);
            match spool.grams {
                Some(grams) => text(title, format!("{name}, about {grams} g.")),
                None => text(title, format!("{name}.")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use spool_core::time::Timestamp;
    use spool_core::view::{Ams, FileId, Job, Need, Origin, Screen, Sides};

    use super::*;

    fn spool(kind: &str, colour: &str, chip: bool) -> Spool {
        Spool {
            kind: kind.into(),
            colour: Rgb::parse(colour),
            chip,
            grams: Some(820),
            ..Spool::default()
        }
    }

    fn view() -> View {
        View {
            ams: Some(Ams {
                side: Side::Left,
                slots: [
                    Some(spool("PLA", "#161616", true)),
                    Some(spool("PLA", "#F5F4F0", true)),
                    Some(spool("PETG", "#3468B2", false)),
                    None,
                ],
                humidity: None,
                warmth: None,
                drying: None,
            }),
            ..View::default()
        }
    }

    #[test]
    fn who_knows_what_is_on_a_spool() {
        let view = view();
        let kinds = [1, 3, 4].map(|slot| kind_of(&view, Source::Slot(slot)));
        assert_eq!(kinds, [Kind::Chip, Kind::ByHand, Kind::Empty]);
        assert_eq!(
            kind_of(&view, Source::Outside(Side::Left)),
            Kind::ByHand,
            "only a person knows whether something hangs there"
        );
    }

    #[test]
    fn the_form_follows_the_printer_until_somebody_changes_it() {
        let blue = Spool {
            grams: Some(640),
            ..spool("PETG", "#3468B2", false)
        };
        let mut touched = Touched::default();
        assert_eq!(
            touched.over(None),
            Says {
                kind: String::new(),
                colour: None,
                grams: "1000".into(),
            }
        );
        assert_eq!(
            touched.over(Some(&blue)),
            Says {
                kind: "PETG".into(),
                colour: Rgb::parse("#3468B2"),
                grams: "640".into(),
            }
        );
        touched.kind = Some("ABS".into());
        assert_eq!(
            touched.over(Some(&blue)).grams,
            "1000",
            "another spool hangs there now"
        );
        touched.grams = Some("250".into());
        assert_eq!(touched.over(Some(&blue)).grams, "250");
    }

    #[test]
    fn a_spool_is_saved_when_everything_is_said() {
        let (slot, outside) = (Source::Slot(3), Source::Outside(Side::Right));
        let nothing = Touched::default().over(None);
        assert_eq!(
            nothing.lacks(slot).map(|text| text.title),
            Some("No material is chosen".to_owned())
        );
        assert_eq!(nothing.lacks(outside), None, "nothing hangs there");
        assert_eq!(nothing.save(outside), Do::TakeOff { side: Side::Right });
        let touched = Touched {
            kind: Some("PLA".into()),
            ..Touched::default()
        };
        assert_eq!(
            touched.over(None).lacks(outside).map(|text| text.title),
            Some("No colour is chosen".to_owned())
        );
    }

    #[test]
    fn every_colour_to_choose_from_is_nearest_to_itself() {
        for (at, (name, colour)) in COLOURS.into_iter().enumerate() {
            assert_eq!(nearest(colour), at, "{name}");
        }
        let name = |colour| COLOURS[nearest(Rgb::parse(colour).expect("a colour"))].0;
        assert_eq!(name("#161616"), "Black");
        assert_eq!(name("#F2781E"), "Orange");
        assert_eq!(name("#FFFFFF"), "White");
    }

    #[test]
    fn loading_names_the_filament_that_is_in_the_way() {
        let mut view = view();
        let hint = |view: &View| hint_for(view, Source::Slot(1));
        assert_eq!(hint(&view), "Loading takes about 2 minutes.");
        view.nozzles.left.holds = Some(Source::Slot(2));
        assert_eq!(
            hint(&view),
            "Loading pulls the white filament back first. It takes about 2 minutes."
        );
        view.screen = Screen::Printing;
        view.job = Some(Job {
            feeding: Some(Source::Slot(2)),
            ..Job::default()
        });
        assert_eq!(
            hint(&view),
            "Load and Read again are locked while it prints."
        );
    }

    #[test]
    fn a_spool_says_what_is_going_to_be_taken_from_it() {
        let mut view = view();
        let file = Sliced {
            id: FileId("ab-1".into()),
            name: "hinge-bracket".into(),
            on_stick: String::new(),
            plate: 1,
            minutes: 112,
            filaments: vec![Need {
                number: 1,
                kind: "PLA".into(),
                colour: Rgb([0x16; 3]),
                side: Side::Left,
                weight: 412,
            }],
            of_filaments: 1,
            nozzles: Sides::default(),
            layer_height: None,
            parts: Vec::new(),
            size: 0,
            arrived: Timestamp(0),
            from: Origin::Laptop,
            fresh: true,
            timelapse: true,
        };
        let line = |view: &View, slot| needed(view, Source::Slot(slot), Some(&file));
        assert_eq!(
            line(&view, 1),
            Some(["hinge-bracket needs".to_owned(), "41 g".to_owned()])
        );
        assert_eq!(line(&view, 2), None, "the black one fits better");
        view.screen = Screen::Printing;
        view.job = Some(Job {
            needs: vec![(Source::Slot(2), 68)],
            percent: Some(87),
            ..Job::default()
        });
        assert_eq!(
            line(&view, 2),
            Some(["This print still needs".to_owned(), "9 g".to_owned()])
        );
        assert_eq!(line(&view, 1), None);
    }

    #[test]
    fn what_was_saved_is_there_only_with_everything() {
        let mut view = view();
        let blue = Rgb([0x34, 0x68, 0xB2]);
        let saved = |grams| Do::SetSpool {
            at: Source::Slot(3),
            kind: "PETG".into(),
            colour: blue,
            grams,
        };
        assert!(shows(&view, &saved(Some(820))));
        assert!(!shows(&view, &saved(Some(640))));
        let off = Do::TakeOff { side: Side::Right };
        assert!(shows(&view, &off));
        view.outside.right = Some(spool("PLA-S", "#FFFFFF", false));
        assert!(!shows(&view, &off));
    }
}
