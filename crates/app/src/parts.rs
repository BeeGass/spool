//! The pieces that pages are made of.

use std::sync::Arc;

use leptos::prelude::*;
use serde::Serialize;
use spool_core::route::Route;
use spool_core::texts::{self, Text};
use spool_core::tint::Rgb;
use spool_core::view::{Do, Message, View};
use spool_core::wire;
use web_sys::HtmlInputElement;

use crate::borrowed::fixed;
use crate::signals::{Kept, Node, RwSignal, Signal, effect, memo, memo_after};
use crate::state::App;

/// One of the signs in the sprite of `index.html`.
pub fn icon(name: &'static str) -> AnyView {
    icon_as(name, "i")
}

/// The same in another size: `i i18`.
pub fn icon_as(name: &'static str, class: &'static str) -> AnyView {
    let sign = format!("#i-{name}");
    view! { <svg class=class aria-hidden="true"><use_ href=sign></use_></svg> }.into_any()
}

/// A sign that can turn into another one.
pub fn icon_of(name: Signal<&'static str>) -> AnyView {
    let sign = memo(move || format!("#i-{}", name.get()));
    view! { <svg class="i" aria-hidden="true"><use_ href=sign></use_></svg> }.into_any()
}

/// A small light. It always stands next to a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lamp {
    On,
    Off,
    /// Asked for, and not confirmed by the printer yet.
    Waiting,
}

impl Lamp {
    fn name(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::Waiting => "waiting",
        }
    }
}

type Press = Arc<dyn Fn() + Send + Sync>;

/// A key. It is a link when it only leads to another page.
pub struct Key {
    app: App,
    words: Signal<String>,
    sign: Option<AnyView>,
    class: &'static str,
    kind: Option<&'static str>,
    value: Option<(Signal<String>, bool)>,
    lamp: Option<Signal<Lamp>>,
    locked: Option<Signal<Option<Text>>>,
    name: Option<Signal<String>>,
    to: Option<Signal<String>>,
    press: Option<Press>,
}

pub fn key(app: App, words: impl Into<Signal<String>>) -> Key {
    Key {
        app,
        words: words.into(),
        sign: None,
        class: "",
        kind: None,
        value: None,
        lamp: None,
        locked: None,
        name: None,
        to: None,
        press: None,
    }
}

/// A key that asks the printer for something. From the press on it says what it is doing, and when the
/// press is not possible now, it is locked and says why.
///
/// Only its own press counts: Yes and Try again are both answers, and one of them was given.
pub fn do_key(
    app: App,
    words: impl Into<Signal<String>>,
    what: impl Fn(&View) -> Do + Send + Sync + 'static,
) -> Key {
    let words: Signal<String> = words.into();
    let what = app.see(what);
    let under_way =
        memo(move || what.with(|what| app.pending(|old| old == what).then(|| texts::doing(what))));
    let words = memo(move || match under_way.get() {
        Some(doing) => doing.to_owned(),
        None => words.get(),
    });
    key(app, words)
        .locked(memo(move || what.with(|what| app.lock(what, None))))
        .on(move || app.press(what.get_untracked()))
}

impl Key {
    pub fn sign(mut self, name: &'static str) -> Self {
        self.sign = Some(icon(name));
        self
    }

    pub fn signs(mut self, name: Signal<&'static str>) -> Self {
        self.sign = Some(icon_of(name));
        self
    }

    /// The most likely next step. There is only one of these on a page.
    pub fn main(mut self) -> Self {
        self.kind = Some("main");
        self
    }

    /// For what cannot be undone.
    pub fn danger(mut self) -> Self {
        self.kind = Some("danger");
        self
    }

    pub fn class(mut self, class: &'static str) -> Self {
        self.class = class;
        self
    }

    /// A smaller word at the end of the key.
    pub fn value(mut self, value: impl Into<Signal<String>>) -> Self {
        self.value = Some((value.into(), false));
        self
    }

    pub fn number(mut self, value: impl Into<Signal<String>>) -> Self {
        self.value = Some((value.into(), true));
        self
    }

    pub fn lamp(mut self, lamp: impl Into<Signal<Lamp>>) -> Self {
        self.lamp = Some(lamp.into());
        self
    }

    /// Why it cannot be pressed now. It can be touched all the same, and then says so.
    pub fn locked(mut self, why: impl Into<Signal<Option<Text>>>) -> Self {
        self.locked = Some(why.into());
        self
    }

    /// What a screen reader says, where the words alone are too short.
    pub fn name(mut self, name: impl Into<Signal<String>>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn to(mut self, route: Route) -> Self {
        self.to = Some(Signal::stored(route.path()));
        self
    }

    pub fn leads(mut self, path: impl Into<Signal<String>>) -> Self {
        self.to = Some(path.into());
        self
    }

    pub fn on(mut self, press: impl Fn() + Send + Sync + 'static) -> Self {
        self.press = Some(Arc::new(press));
        self
    }

    pub fn view(self) -> AnyView {
        let app = self.app;
        let grows = if self.lamp.is_some() || self.value.is_some() {
            "grow cut"
        } else {
            "cut"
        };
        let words = self.words;
        let inside = view! {
            {self.sign}
            <span class=grows>{words}</span>
            {self.value.map(|(value, number)| {
                view! { <span class=if number { "n value" } else { "value" }>{value}</span> }.into_any()
            })}
            {self.lamp.map(|lamp| lamp_of(memo(move || lamp.get().name())))}
        }
        .into_any();
        let class = format!("key {}", self.class);
        let name = self.name.map(IntoAttributeValue::into_attribute_value);
        if let Some(to) = self.to {
            return view! {
                <a class=class href=to data-kind=self.kind aria-label=name>{inside}</a>
            }
            .into_any();
        }
        let locked = self.locked.unwrap_or_else(|| Signal::stored(None));
        let is_locked = memo(move || locked.with(Option::is_some).then_some("true"));
        let pressed = self.lamp.map(|lamp| {
            memo(move || match lamp.get() {
                Lamp::On => "true",
                Lamp::Off => "false",
                Lamp::Waiting => "mixed",
            })
            .into_attribute_value()
        });
        let press = self.press;
        view! {
            <button
                class=class
                type="button"
                data-kind=self.kind
                aria-disabled=is_locked
                aria-pressed=pressed
                aria-label=name
                on:click=move |_| match (locked.get_untracked(), &press) {
                    (Some(why), _) => app.say_why(why),
                    (None, Some(press)) => press(),
                    (None, None) => {}
                }
            >
                {inside}
            </button>
        }
        .into_any()
    }
}

pub fn lamp_of(is: Signal<&'static str>) -> AnyView {
    view! { <span class="lamp" data-is=is aria-hidden="true"></span> }.into_any()
}

/// The lamp of something that can be switched: what was asked for, or else what the printer says.
pub fn lamp(
    app: App,
    asked: impl Fn(&Do) -> Option<bool> + Send + Sync + 'static,
    is: Signal<bool>,
) -> Signal<Lamp> {
    memo(move || match app.wants(&asked) {
        Some(true) if !is.get() => Lamp::Waiting,
        Some(true) => Lamp::On,
        Some(false) => Lamp::Off,
        None if is.get() => Lamp::On,
        None => Lamp::Off,
    })
}

/// The key for the light in the printer. It appears on almost every page.
pub fn light_key(app: App) -> Key {
    let is = app.see(|view| view.light == Some(true));
    let shown = lamp(
        app,
        |what| match what {
            Do::Light { on } => Some(*on),
            _ => None,
        },
        is,
    );
    key(app, "Light")
        .sign("bulb")
        .class("light quiet spread")
        .lamp(shown)
        .locked(memo(move || app.lock(&Do::Light { on: true }, None)))
        .on(move || {
            app.press(Do::Light {
                on: shown.get_untracked() == Lamp::Off,
            });
        })
}

/// A key with a sign, a line, and a smaller line that says what follows from it.
pub fn option_key(key: Key, sign: &'static str, small: impl Into<Signal<String>>) -> AnyView {
    let app = key.app;
    let locked = key.locked.unwrap_or_else(|| Signal::stored(None));
    let is_locked = memo(move || locked.with(Option::is_some).then_some("true"));
    let (words, small, press) = (key.words, small.into(), key.press);
    let inside = view! {
        {icon_as(sign, "i i28")}
        <span class="stack">
            <span class="cut">{words}</span>
            <span class="s cut">{small}</span>
        </span>
    }
    .into_any();
    if let Some(to) = key.to {
        return view! { <a class="key option" href=to data-kind=key.kind>{inside}</a> }.into_any();
    }
    view! {
        <button
            class="key option"
            type="button"
            data-kind=key.kind
            aria-disabled=is_locked
            on:click=move |_| match (locked.get_untracked(), &press) {
                (Some(why), _) => app.say_why(why),
                (None, Some(press)) => press(),
                (None, None) => {}
            }
        >
            {inside}
        </button>
    }
    .into_any()
}

/// A sign alone, for the top of a page.
pub fn touch(sign: &'static str, name: &'static str, press: impl Fn() + 'static) -> AnyView {
    let press: Box<dyn Fn()> = Box::new(press);
    view! {
        <button class="touch" type="button" aria-label=name on:click=move |_| press()>{icon(sign)}</button>
    }
    .into_any()
}

/// A part of a page that is made anew whenever something it has read changes.
fn changing(make: Box<dyn Fn() -> AnyView + Send>) -> AnyView {
    (move || make()).into_any()
}

/// A part of a page that is there only at times.
pub fn when(is: Signal<bool>, then: impl Fn() -> AnyView + Send + 'static) -> AnyView {
    fn boxed(is: Signal<bool>, then: Box<dyn Fn() -> AnyView + Send>) -> AnyView {
        changing(Box::new(
            move || {
                if is.get() { then() } else { ().into_any() }
            },
        ))
    }
    boxed(is, Box::new(then))
}

/// Makes a part of a page anew when what it is made from changes.
pub fn each<T>(from: Signal<T>, make: impl Fn(T) -> AnyView + Send + 'static) -> AnyView
where
    T: Clone + 'static,
{
    fn boxed<T>(from: Signal<T>, make: Box<dyn Fn(T) -> AnyView + Send>) -> AnyView
    where
        T: Clone + 'static,
    {
        changing(Box::new(move || make(from.get())))
    }
    boxed(from, Box::new(make))
}

/// One line of a list, and what it is recognised by.
struct Line {
    key: Vec<u8>,
    make: Arc<dyn Fn() -> AnyView + Send + Sync>,
}

/// A list. When it changes, the lines that are the same as before stay what they are on the page, with their
/// pictures and under the finger that touches them.
pub fn lines<T>(
    from: Signal<Vec<T>>,
    make: impl Fn(T, usize) -> AnyView + Send + Sync + 'static,
) -> AnyView
where
    T: Clone + Serialize + Send + Sync + 'static,
{
    fn keyed(lines: Box<dyn Fn() -> Vec<Line> + Send>) -> AnyView {
        view! { <For each=lines key=|line| line.key.clone() children=|line| (line.make)()/> }
            .into_any()
    }
    let make = Arc::new(make);
    keyed(Box::new(move || {
        from.with(|items| {
            let mut lines: Vec<Line> = Vec::with_capacity(items.len());
            for (at, item) in items.iter().enumerate() {
                let mut key = wire::write(item).unwrap_or_default();
                // The same thing can happen twice in one second.
                while lines.iter().any(|line| line.key == key) {
                    key.push(0);
                }
                let (make, item) = (Arc::clone(&make), item.clone());
                lines.push(Line {
                    key,
                    make: Arc::new(move || make(item.clone(), at)),
                });
            }
            lines
        })
    }))
}

/// A colour as a small square.
pub fn dab(colour: Rgb) -> AnyView {
    view! { <span class="swatch tiny" style:background=colour.to_string() aria-hidden="true"></span> }.into_any()
}

/// The colour of a filament. `None` is an empty place.
pub fn swatch(colour: Signal<Option<Rgb>>, class: &'static str) -> AnyView {
    let none = memo(move || colour.get().is_none());
    let colour = memo(move || {
        colour
            .get()
            .map_or_else(String::new, |colour| colour.to_string())
    });
    view! {
        <span class=class data-none=none style:background=colour.live() aria-hidden="true"></span>
    }
    .into_any()
}

/// The state in one word, with its dot.
pub fn state_word(tone: Signal<&'static str>, word: Signal<String>) -> AnyView {
    view! {
        <span class="state" data-tone=tone>
            <span class="dot" aria-hidden="true"></span>
            {word}
        </span>
    }
    .into_any()
}

/// A label, a large number, and what is said about it.
pub struct Cell {
    pub label: Signal<String>,
    pub number: Signal<String>,
    pub note: Signal<String>,
    /// Shown with less light.
    pub dim: Signal<bool>,
}

pub fn cells(cells: Vec<Cell>) -> AnyView {
    let cells: Vec<AnyView> = cells
        .into_iter()
        .map(|cell| {
            view! {
                <div class="cell" data-dim=cell.dim>
                    <span class="label">{cell.label}</span>
                    <span class="n">{cell.number}</span>
                    <span class="note">{cell.note}</span>
                </div>
            }
            .into_any()
        })
        .collect();
    view! { <div class="cells">{cells}</div> }.into_any()
}

/// One line of a list that is worked through: done, under way, wrong, or still to come.
pub fn check(
    is: impl Into<Signal<&'static str>>,
    title: impl Into<Signal<String>>,
    small: impl Into<Signal<String>>,
) -> AnyView {
    let (is, title, small): (Signal<&'static str>, Signal<String>, Signal<String>) =
        (is.into(), title.into(), small.into());
    let said = memo(move || match is.get() {
        "done" => "Done. ",
        "now" => "Under way. ",
        "wrong" => "Needs you. ",
        _ => "Still to come. ",
    });
    let none = memo(move || small.with(String::is_empty));
    view! {
        <div class="check" role="listitem" data-is=is data-tight=none>
            <span class="ring" aria-hidden="true">
                {icon_as("check", "i yes")}
                {icon_as("close", "i no")}
            </span>
            <span class="grow">
                <span class="read-only-aloud">{said}</span>
                <span class="title">{title}</span>
                <span class="s" hidden=none>{small}</span>
            </span>
        </div>
    }
    .into_any()
}

/// A line and a smaller one in a frame, about something that did not work.
pub fn notice(
    sign: Signal<&'static str>,
    title: Signal<String>,
    detail: Signal<String>,
) -> AnyView {
    view! {
        <div class="notice" role="alert">
            {icon_of(sign)}
            <span class="grow stack">
                <span class="b">{title}</span>
                <span class="s">{detail}</span>
            </span>
        </div>
    }
    .into_any()
}

/// For the attributes about which a screen reader wants to hear either way, such as `aria-pressed`.
pub fn yes_or_no(is: Signal<bool>) -> Signal<&'static str> {
    memo(move || if is.get() { "true" } else { "false" })
}

/// The printer's own words, with their number. A tap shows all of them.
pub fn message(message: Signal<Option<Message>>) -> AnyView {
    let open = RwSignal::new(false);
    let code =
        memo(move || message.with(|m| m.as_ref().map(|m| m.code.clone()).unwrap_or_default()));
    let text = memo(move || {
        message.with(|m| {
            m.as_ref()
                .and_then(|m| m.text.clone())
                .unwrap_or_else(|| "The printer gives only this number.".to_owned())
        })
    });
    let none = memo(move || message.with(Option::is_none));
    let is_open = yes_or_no(open.into());
    view! {
        <button class="message" type="button" aria-expanded=is_open hidden=none
            on:click=move |_| open.update(|open| *open = !*open)>
            <span class="apart base">
                <span class="label">"Printer’s message"</span>
                <span class="n s">{code}</span>
            </span>
            <span class="says">{text}</span>
        </button>
    }
    .into_any()
}

pub fn steps(lines: Vec<Signal<String>>) -> AnyView {
    let lines: Vec<AnyView> = lines
        .into_iter()
        .map(|line| view! { <li><span>{line}</span></li> }.into_any())
        .collect();
    view! { <ol class="steps">{lines}</ol> }.into_any()
}

/// What something is called, and what it is.
pub fn fact(name: impl Into<Signal<String>>, value: impl Into<Signal<String>>) -> AnyView {
    fn line(name: Signal<String>, value: Signal<String>) -> AnyView {
        view! { <div class="fact"><span>{name}</span><span>{value}</span></div> }.into_any()
    }
    line(name.into(), value.into())
}

/// One of a few. The filled part slides to the one that was touched.
pub struct Segment {
    pub words: String,
    /// A smaller line, `124%`.
    pub small: Option<String>,
}

pub fn segment(words: &str) -> Segment {
    Segment {
        words: words.to_owned(),
        small: None,
    }
}

fn thumb(count: usize, chosen: Signal<Option<usize>>) -> AnyView {
    let none = memo(move || chosen.get().is_none());
    let place = memo_after(move |before: Option<&String>| match chosen.get() {
        Some(at) => format!("translateX({}%)", at * 100),
        None => before.cloned().unwrap_or_default(),
    });
    let width = fixed(100.0 / count as f64, 3) + "%";
    view! {
        <span class="thumb" data-none=none style:width=width style:transform=place.live() aria-hidden="true"></span>
    }
    .into_any()
}

pub fn segments(
    app: App,
    name: &'static str,
    choices: Vec<Segment>,
    chosen: Signal<Option<usize>>,
    locked: Signal<Option<Text>>,
    pick: impl Fn(usize) + Send + Sync + 'static,
) -> AnyView {
    let pick: Arc<dyn Fn(usize) + Send + Sync> = Arc::new(pick);
    let count = choices.len();
    let is_locked = memo(move || locked.with(Option::is_some).then_some("true"));
    let choices: Vec<AnyView> = choices
        .into_iter()
        .enumerate()
        .map(|(at, choice)| {
            let pick = Arc::clone(&pick);
            let is = yes_or_no(memo(move || chosen.get() == Some(at)));
            view! {
                <button type="button" aria-pressed=is on:click=move |_| match locked.get_untracked() {
                    Some(why) => app.say_why(why),
                    None => pick(at),
                }>
                    <span>{choice.words}</span>
                    {choice.small.map(|small| view! { <span class="n">{small}</span> }.into_any())}
                </button>
            }
            .into_any()
        })
        .collect();
    view! {
        <div class="segments" role="group" aria-label=name aria-disabled=is_locked>
            {thumb(count, chosen)}
            {choices}
        </div>
    }
    .into_any()
}

/// Which of these pages a route belongs to: to itself, or to the one that its arrow leads back to.
fn page_of(route: &Route, pages: &[Route]) -> Option<usize> {
    pages
        .iter()
        .position(|page| page == route)
        .or_else(|| page_of(&route.parent()?, pages))
}

/// The same for pages next to each other.
pub fn page_segments(name: &'static str, pages: Vec<(&'static str, Route)>, app: App) -> AnyView {
    let count = pages.len();
    let routes: Vec<Route> = pages.iter().map(|(_, route)| route.clone()).collect();
    let tab = routes[0].tab();
    // The part stays where it was while another tab is open.
    let chosen = memo_after(move |before: Option<&Option<usize>>| {
        let before = before.map_or(Some(0), |before| *before);
        app.route.with(|route| {
            let here = if route.tab() == tab {
                page_of(route, &routes)
            } else {
                None
            };
            here.or(before)
        })
    });
    let pages: Vec<AnyView> = pages
        .into_iter()
        .enumerate()
        .map(|(at, (words, route))| {
            let is = memo(move || (chosen.get() == Some(at)).then_some("page"));
            view! { <a href=route.path() aria-current=is>{words}</a> }.into_any()
        })
        .collect();
    view! {
        <nav class="segments" data-size="large" aria-label=name>
            {thumb(count, chosen)}
            {pages}
        </nav>
    }
    .into_any()
}

/// On or off, with what it is about in front.
pub fn switch(
    words: &'static str,
    small: Option<&'static str>,
    is: Signal<bool>,
    turn: impl Fn(bool) + 'static,
) -> AnyView {
    let turn: Box<dyn Fn(bool)> = Box::new(turn);
    let checked = yes_or_no(is);
    view! {
        <button class="switch" type="button" role="switch" aria-checked=checked
            on:click=move |_| turn(!is.get_untracked())>
            <span class="grow stack">
                <span class="b">{words}</span>
                {small.map(|small| view! { <span class="s">{small}</span> }.into_any())}
            </span>
            <span class="way" aria-hidden="true"><span class="knob"></span></span>
        </button>
    }
    .into_any()
}

/// A box that has to be ticked.
pub fn tick(words: &'static str, is: Signal<bool>, turn: impl Fn(bool) + 'static) -> AnyView {
    let turn: Box<dyn Fn(bool)> = Box::new(turn);
    view! {
        <label class="tick">
            <input type="checkbox" prop:checked=is.live() on:change=move |event| {
                turn(event_target_checked(&event));
                // It can be locked. The box shows what is, and not what was asked for.
                let input: HtmlInputElement = event_target(&event);
                input.set_checked(is.get_untracked());
            }/>
            <span class="grow">{words}</span>
        </label>
    }
    .into_any()
}

/// Something to type into or to choose from, with its name above it.
pub fn field(name: &'static str, input: AnyView) -> AnyView {
    view! { <label class="field"><span>{name}</span>{input}</label> }.into_any()
}

/// The small link at the top right of every page but Print: how the print is doing. `folded` or `unfolded`
/// says which layout has it there.
pub fn print_link(app: App, class: &'static str) -> AnyView {
    let words = memo(move || {
        use crate::state::Face;
        app.view.with(|view| {
            let left = view.job.as_ref().and_then(|job| job.left);
            match (app.face(), left) {
                (Face::Printing, left @ Some(_)) => crate::when::left(left).join(" "),
                (Face::Offline, _) => "No connection".to_owned(),
                (Face::Opening, _) => "Connecting".to_owned(),
                _ => texts::state(&view.screen).to_owned(),
            }
        })
    });
    let tone = memo(move || app.face().tone());
    view! {
        <a class=format!("go end {class}") href="/" data-tone=tone>
            <span class="dot" aria-hidden="true"></span>
            {words}
            {icon_as("next", "i i18")}
        </a>
    }
    .into_any()
}

/// The top of a page that a tab opens.
pub fn title_bar(title: &'static str, end: AnyView) -> AnyView {
    view! { <header class="bar"><h1 class="t1 cut">{title}</h1>{end}</header> }.into_any()
}

/// The pane with the page of one thing, which is the right half when the phone is unfolded. `another` follows
/// whatever makes it another page, and that one begins at its top.
pub fn detail_pane(
    away: Signal<bool>,
    another: impl Fn() + Send + Sync + 'static,
    scrolled: impl Fn(Node) + Send + Sync + 'static,
    page: AnyView,
) -> AnyView {
    let pane = Node::new();
    // Asking the browser where it is would make it lay out the page once more than it has to.
    let is_deeper = Kept::new(false);
    effect(move || {
        another();
        if is_deeper.take()
            && let Some(pane) = pane.get_untracked()
        {
            pane.set_scroll_top(0);
        }
    });
    let moved = move || {
        is_deeper.set(true);
        scrolled(pane);
    };
    view! {
        <div class="pane detail" data-away=away node_ref=pane on:scroll=move |_| moved()>{page}</div>
    }
    .into_any()
}

/// The top of a page that belongs to another one.
pub fn back_bar(app: App, title: impl Into<Signal<String>>, end: AnyView) -> AnyView {
    let title: Signal<String> = title.into();
    view! {
        <header class="bar with-back">
            <button class="touch back" type="button" aria-label="Back" on:click=move |_| crate::nav::back(app)>
                {icon("back")}
            </button>
            <h1 class="t1 cut grow">{title}</h1>
            {end}
        </header>
    }
    .into_any()
}

/// A picture. Until it has arrived, its place shows its ground.
pub fn picture(address: impl Into<Signal<String>>, alt: impl Into<Signal<String>>) -> AnyView {
    let (address, alt): (Signal<String>, Signal<String>) = (address.into(), alt.into());
    view! { <img src=address alt=alt decoding="async" draggable="false"/> }.into_any()
}

/// The same for a list that can be long: it is loaded when it comes into sight.
pub fn lazy_picture(address: String) -> AnyView {
    view! { <img loading="lazy" src=address alt="" decoding="async" draggable="false"/> }.into_any()
}

/// The same for one that was on the screen a moment ago somewhere else. It is there from the first frame on,
/// even if that has to wait for it.
pub fn known_picture(address: String) -> AnyView {
    view! { <img src=address alt="" decoding="sync" draggable="false"/> }.into_any()
}

/// The place of something that is not there yet.
pub fn blank(sign: &'static str, title: &'static str, small: &'static str) -> AnyView {
    view! {
        <div class="screen blank">
            {icon(sign)}
            <span class="b">{title}</span>
            <span class="s">{small}</span>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use spool_core::view::FileId;

    use super::*;

    #[test]
    fn a_page_counts_as_part_of_the_one_it_leads_back_to() {
        let pages = [Route::Files, Route::Timelapses];
        let part = |route| page_of(&route, &pages);
        assert_eq!(part(Route::Files), Some(0));
        assert_eq!(part(Route::Spools(FileId("ab-1".into()))), Some(0));
        assert_eq!(part(Route::Timelapse("a.mp4".into())), Some(1));
        assert_eq!(part(Route::Log), None);
    }
}
