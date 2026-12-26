//! The scale: engraved lines with an orange pointer. It always goes from the lowest to the highest possible
//! value, so a number can be judged without knowing it.
//!
//! Where a value can be set, the pointer follows the finger, and the value is sent once, when the finger is
//! lifted.

use std::rc::Rc;
use std::time::Duration;

use leptos::prelude::*;
use spool_core::texts::Text;
use web_sys::{Event, HtmlElement, KeyboardEvent, PointerEvent};

use crate::borrowed::{fixed, within};
use crate::feel;
use crate::parts::icon;
use crate::signals::{Kept, Later, Node, RwSignal, Signal, memo};
use crate::state::App;

/// Pixels to the side after which a touch counts as drawing, and not as the beginning of a scroll.
const BEGINS: f64 = 8.0;

/// A value is sent this long after the last tap on plus or minus.
const PAUSE: Duration = Duration::from_millis(350);

/// Where a scale begins and ends, and every how much it has a small, a middle and a long line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub from: i32,
    pub to: i32,
    pub lines: [i32; 3],
    /// So many of these make one of what the numbers below the lines count.
    per: i32,
}

impl Range {
    pub const fn new(from: i32, to: i32, lines: [i32; 3]) -> Self {
        Self {
            from,
            to,
            lines,
            per: 1,
        }
    }

    /// For a scale in quarters of an hour with the hours below it.
    pub const fn per(self, per: i32) -> Self {
        Self { per, ..self }
    }

    /// For any number of layers: at most about 50 lines, and at most six numbers.
    pub fn counting(to: u32) -> Self {
        let to = i32::try_from(to).unwrap_or(i32::MAX).max(1);
        let mut unit = 1;
        let small = loop {
            // 1, 2, 5, 10, 20, 50 and so on.
            let fits = [unit, unit * 2, unit * 5]
                .into_iter()
                .find(|step| to / step <= 50);
            match fits {
                Some(step) => break step,
                None => unit *= 10,
            }
        };
        // Best is a long line that also falls on the end: 30, 60, 90.
        let steps = [10, 15, 20, 25].map(|many| many * small);
        let even = |step: &i32| to % step == 0 && (2..=5).contains(&(to / step));
        let few = |step: &i32| to / step <= 5;
        let long = steps
            .into_iter()
            .find(even)
            .or_else(|| steps.into_iter().find(few))
            .unwrap_or(small * 50);
        Self::new(0, to, [small, small * 5, long])
    }

    /// 0 at the left end, 1 at the right one. A scale may also run downwards, as for a bed that cools.
    pub fn part(self, value: f64) -> f64 {
        let span = f64::from(self.to - self.from);
        within((value - f64::from(self.from)) / span, 0.0, 1.0)
    }

    pub fn value(self, part: f64) -> f64 {
        f64::from(self.from) + within(part, 0.0, 1.0) * f64::from(self.to - self.from)
    }

    /// The lines as one path, 1000 wide and 20 high.
    fn path(self) -> String {
        let [small, middle, long] = self.lines;
        let down = self.to < self.from;
        let count = (self.to - self.from).abs() / small;
        let mut path = String::new();
        for n in 0..=count {
            let at = if down {
                self.from - n * small
            } else {
                self.from + n * small
            };
            let high = if at % long == 0 {
                20
            } else if at % middle == 0 {
                15
            } else {
                9
            };
            let x = fixed(self.part(f64::from(at)) * 1000.0, 1);
            path += &format!("M{x} 0V{high}");
        }
        path
    }

    /// The numbers below the long lines, with their places. The two ends always have one.
    fn numbers(self) -> Vec<(i32, f64)> {
        let long = self.lines[2];
        let (low, high) = (self.from.min(self.to), self.from.max(self.to));
        let first = low.div_euclid(long) * long;
        let mut numbers: Vec<i32> = (0..=(high - first) / long)
            .map(|n| first + n * long)
            // Too close to an end, the two numbers would run into each other.
            .filter(|at| {
                let room = (high - low) / 10;
                *at > low + room && *at < high - room
            })
            .collect();
        numbers.insert(0, low);
        numbers.push(high);
        if self.to < self.from {
            numbers.reverse();
        }
        numbers
            .into_iter()
            .map(|at| (at / self.per, self.part(f64::from(at))))
            .collect()
    }
}

/// A part of the scale with a ground of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone {
    /// `cool` or `blocked`.
    pub is: &'static str,
    pub from: i32,
    pub to: i32,
}

pub struct Scale {
    pub range: Signal<Range>,
    /// Where the pointer stands.
    pub value: Signal<Option<f64>>,
    /// A small mark, for what is while the pointer says what shall be.
    pub mark: Option<Signal<Option<f64>>>,
    pub zone: Option<Signal<Option<Zone>>>,
    /// What a screen reader says.
    pub name: Signal<String>,
    pub unit: &'static str,
}

fn percent(part: f64) -> String {
    fixed(part * 100.0, 2) + "%"
}

fn moved(part: f64) -> String {
    format!("translateX({})", percent(part))
}

impl Scale {
    pub fn fixed(
        range: Range,
        value: impl Into<Signal<Option<f64>>>,
        name: impl Into<Signal<String>>,
    ) -> Self {
        Self {
            range: Signal::stored(range),
            value: value.into(),
            mark: None,
            zone: None,
            name: name.into(),
            unit: "",
        }
    }

    /// Everything inside the scale.
    fn inside(&self) -> AnyView {
        let (range, value, unit) = (self.range, self.value, self.unit);
        let part = memo(move || value.get().map(|value| range.get().part(value)));
        let path = memo(move || range.get().path());
        // The bright lines end at the pointer: their window moves one way, and the lines inside it the other.
        let window = memo(move || moved(part.get().unwrap_or(0.0) - 1.0));
        let lines = memo(move || moved(1.0 - part.get().unwrap_or(0.0)));
        let arm = memo(move || moved(part.get().unwrap_or(0.0)));
        let unknown = memo(move || part.get().is_none());
        let numbers = move || {
            range
                .get()
                .numbers()
                .into_iter()
                .map(|(at, part)| {
                    view! { <span style:left=percent(part)>{format!("{at}{unit}")}</span> }
                        .into_any()
                })
                .collect::<Vec<AnyView>>()
        };
        let zone = self.zone.map(|zone| {
            let is = memo(move || zone.get().map(|zone| zone.is));
            let edge = move |pick: fn(f64, f64) -> f64| {
                memo(move || {
                    let ends = zone.get().map(|zone| {
                        let range = range.get();
                        (
                            range.part(f64::from(zone.from)),
                            range.part(f64::from(zone.to)),
                        )
                    });
                    percent(ends.map_or(0.0, |(a, b)| pick(a.min(b), a.max(b))))
                })
            };
            let (left, width) = (edge(|low, _| low), edge(|low, high| high - low));
            view! {
                <span class="zone" data-is=is style:left=left.live() style:width=width.live()></span>
            }
            .into_any()
        });
        let mark = self.mark.map(|mark| {
            let gone = memo(move || mark.get().is_none());
            let place = memo(move || moved(mark.get().map_or(0.0, |at| range.get().part(at))));
            view! { <span class="mark" hidden=gone style:transform=place.live()></span> }.into_any()
        });
        view! {
            {zone}
            <svg class="dim" viewBox="0 0 1000 20" preserveAspectRatio="none"><path d=path></path></svg>
            <span class="window" hidden=unknown style:transform=window.live()>
                <span class="lines" style:transform=lines.live()>
                    <svg class="bright" viewBox="0 0 1000 20" preserveAspectRatio="none"><path d=path></path></svg>
                </span>
            </span>
            {mark}
            <span class="arm" hidden=unknown style:transform=arm.live()></span>
            <span class="numbers n">{numbers}</span>
        }
        .into_any()
    }

    /// A scale that only shows something.
    pub fn view(self) -> AnyView {
        let inside = self.inside();
        view! { <div class="scale" role="img" aria-label=self.name>{inside}</div> }.into_any()
    }

    /// A scale along which something is moved that is no value of the printer, such as the place in a video.
    /// While it `runs`, the pointer is put in its place for every frame, so it does not glide there as well.
    pub fn along(
        self,
        held: Signal<bool>,
        runs: Signal<bool>,
        said: Signal<String>,
        draw: Draw,
        step: impl Fn(i32) + 'static,
    ) -> AnyView {
        let inside = self.inside();
        let (range, value) = (self.range, self.value);
        let step: Box<dyn Fn(i32)> = Box::new(step);
        let place = Node::new();
        let most = memo(move || range.get().to.to_string());
        let now = memo(move || value.get().map(|value| (value.round() as i32).to_string()));
        view! {
            <div class="scale" role="slider" tabindex="0" node_ref=place
                aria-label=self.name aria-valuemin="0" aria-valuemax=most aria-valuenow=now
                aria-valuetext=said data-held=held data-runs=runs
                on:pointerdown=move |event| draw.down(&event)
                on:pointermove=move |event| draw.moves(&event, place)
                on:pointerup=move |event| draw.up(&event, place)
                on:pointercancel=move |event| draw.cancel(&event)
                on:touchmove=move |event| draw.keeps(&event)
                on:keydown=move |event| if let Some(by) = arrows(&event) { step(by) }
            >{inside}</div>
        }
        .into_any()
    }
}

/// How many steps an arrow on a keyboard means.
fn arrows(event: &KeyboardEvent) -> Option<i32> {
    let by = match event.key().as_str() {
        "ArrowRight" | "ArrowUp" => 1,
        "ArrowLeft" | "ArrowDown" => -1,
        "PageUp" => 5,
        "PageDown" => -5,
        _ => return None,
    };
    event.prevent_default();
    Some(by)
}

/// The values that something can be set to.
#[derive(Clone, Copy)]
struct Steps {
    range: Range,
    step: i32,
    /// The lowest value that is not off. Between off and this there is nothing.
    least: i32,
    /// The highest value that is allowed now, on a scale that goes further.
    most: i32,
    /// Where plus leads to from off.
    first: i32,
}

impl Steps {
    /// The nearest value that can be set.
    fn nearest(self, exact: f64) -> i32 {
        let off = self.range.from;
        let steps = ((exact - f64::from(off)) / f64::from(self.step)).round() as i32;
        let value = off + steps * self.step;
        if value >= self.least {
            value.clamp(off, self.most)
        } else if exact * 2.0 < f64::from(self.least + off) {
            // Half way between off and the lowest value.
            off
        } else {
            self.least
        }
    }

    /// The value `by` steps further. From an odd value the first step leads to a round one.
    fn next(self, from: i32, by: i32) -> i32 {
        let off = self.range.from;
        if from == off && by > 0 && self.least > off {
            return self.first.clamp(self.least, self.most);
        }
        let over = (from - off).rem_euclid(self.step);
        let round = match (by > 0, over) {
            (true, _) => from - over,
            (false, 0) => from,
            (false, _) => from - over + self.step,
        };
        let to = (round + by * self.step).clamp(off, self.most);
        if to < self.least { off } else { to }
    }
}

/// A value that can be set: with the pointer of its scale, and with plus and minus.
#[derive(Clone, Copy)]
pub struct Adjust {
    app: App,
    pub range: Range,
    step: i32,
    least: i32,
    most: Signal<i32>,
    first: Signal<i32>,
    /// What the printer has, or was asked for.
    has: Signal<Option<i32>>,
    /// What the finger has chosen and what is not sent yet.
    held: RwSignal<Option<i32>>,
    /// Where exactly the finger is on the scale.
    finger: RwSignal<Option<f64>>,
    locked: Signal<Option<Text>>,
    send: Kept<Rc<dyn Fn(i32)>>,
    next: Later,
}

impl Adjust {
    pub fn new(
        app: App,
        range: Range,
        step: i32,
        has: Signal<Option<i32>>,
        locked: Signal<Option<Text>>,
        send: impl Fn(i32) + 'static,
    ) -> Self {
        Self {
            app,
            range,
            step,
            least: range.from,
            most: Signal::stored(range.to),
            first: Signal::stored(range.from),
            has,
            held: RwSignal::new(None),
            finger: RwSignal::new(None),
            locked,
            send: Kept::new(Rc::new(send)),
            next: Later::new(),
        }
    }

    /// Below this there is only off, at the beginning of the range: a chamber has nothing between off and
    /// 40 degrees.
    pub fn least(self, least: i32) -> Self {
        Self { least, ..self }
    }

    pub fn most(self, most: Signal<i32>) -> Self {
        Self { most, ..self }
    }

    /// Where plus leads to from off, because a nozzle of 5 degrees is of no use to anybody.
    pub fn first(self, first: Signal<i32>) -> Self {
        Self { first, ..self }
    }

    /// The values that can be set now.
    fn steps(self) -> Steps {
        Steps {
            range: self.range,
            step: self.step,
            least: self.least,
            most: self.most.get_untracked(),
            first: self.first.get_untracked(),
        }
    }

    /// What the page shows: the finger's choice, or what the printer has.
    pub fn shown(self) -> Option<i32> {
        self.held.get().or_else(|| self.has.get())
    }

    /// Where the pointer stands. Something that is off has none.
    fn pointer(self) -> Option<f64> {
        self.finger.get().or_else(|| {
            let shown = self.shown()?;
            let is_off = self.least > self.range.from && shown == self.range.from;
            (!is_off).then(|| f64::from(shown))
        })
    }

    fn begin(self) -> Option<i32> {
        if let Some(why) = self.locked.get_untracked() {
            self.app.say_why(why);
            return None;
        }
        Some(
            self.held
                .get_untracked()
                .or_else(|| self.has.get_untracked())
                .unwrap_or(self.range.from),
        )
    }

    /// One step up or down.
    fn change(self, by: i32) {
        if let Some(from) = self.begin() {
            self.next.stop();
            self.held.set(Some(self.steps().next(from, by)));
        }
    }

    /// Sends the value once no other change has followed for a moment.
    fn send_soon(self) {
        self.next.start(PAUSE, move || self.send_now());
    }

    fn send_now(self) {
        self.finger.set(None);
        let Some(value) = self.held.get_untracked() else {
            return;
        };
        if self.has.get_untracked() != Some(value) {
            let send = self.send.get();
            send(value);
        }
        self.held.set(None);
    }

    /// Plus and minus. They change the value at the touch, go on when they are held, and get faster.
    pub fn stepper(self, words: impl Into<Signal<String>>, name: &'static str) -> AnyView {
        let words: Signal<String> = words.into();
        let at_end = move |up: bool| {
            memo(move || {
                let end = if up { self.most.get() } else { self.range.from };
                (self.shown() == Some(end) || self.locked.with(Option::is_some)).then_some("true")
            })
        };
        let button = move |by: i32, sign: &'static str, name: String| {
            let end = at_end(by > 0);
            view! {
                <button type="button" aria-label=name aria-disabled=end
                    on:pointerdown=move |event| {
                        if event.is_primary() && event.button() == 0 {
                            self.change(by);
                            self.go_on(by, 0);
                        }
                    }
                    on:pointerup=move |_| self.let_go()
                    on:pointerleave=move |_| self.let_go()
                    on:pointercancel=move |_| {
                        self.next.stop();
                        self.held.set(None);
                    }
                    on:touchmove=move |event| feel::no_scroll(&event)
                    on:click=move |event| {
                        // From a keyboard. A finger has done it already.
                        if event.detail() == 0 {
                            self.change(by);
                            self.send_soon();
                        }
                    }
                    on:contextmenu=move |event| event.prevent_default()
                >{icon(sign)}</button>
            }
            .into_any()
        };
        view! {
            <div class="stepper" role="group" aria-label=name>
                {button(-1, "minus", format!("{name}, less"))}
                <output class="n">{words}</output>
                {button(1, "plus", format!("{name}, more"))}
            </div>
        }
        .into_any()
    }

    fn go_on(self, by: i32, times: u32) {
        if self.held.get_untracked().is_none() {
            return;
        }
        let wait = match times {
            0 => 420,
            1..=5 => 130,
            _ => 65,
        };
        self.next.start(Duration::from_millis(wait), move || {
            self.change(by);
            feel::step();
            self.go_on(by, times + 1);
        });
    }

    fn let_go(self) {
        if self.held.get_untracked().is_some() {
            self.send_soon();
        }
    }

    /// Everything about one value, the way it stands on a page: what it is, plus and minus, and the scale.
    pub fn setting(
        self,
        name: &'static str,
        small: Option<Signal<String>>,
        words: Signal<String>,
        mark: Option<Signal<Option<f64>>>,
        zone: Option<Signal<Option<Zone>>>,
    ) -> AnyView {
        let stepper = self.stepper(words, name);
        let scale = self.scale(mark, zone, name, words);
        view! {
            <div class="setting">
                <div class="apart">
                    <div class="stack">
                        <h2 class="b">{name}</h2>
                        {small.map(|small| view! { <span class="s">{small}</span> }.into_any())}
                    </div>
                    {stepper}
                </div>
                {scale}
            </div>
        }
        .into_any()
    }

    /// The scale with a pointer that follows the finger.
    pub fn scale(
        self,
        mark: Option<Signal<Option<f64>>>,
        zone: Option<Signal<Option<Zone>>>,
        name: &'static str,
        said: impl Into<Signal<String>>,
    ) -> AnyView {
        let said: Signal<String> = said.into();
        let range = self.range;
        let value = memo(move || self.pointer());
        let inside = Scale {
            range: Signal::stored(range),
            value,
            mark,
            zone,
            name: "".into(),
            unit: "",
        }
        .inside();
        let place = Node::new();
        let draw = Draw::new(move |drawn| match drawn {
            Drawn::To(part) => {
                let steps = self.steps();
                let exact = range.value(part).min(f64::from(steps.most));
                let value = steps.nearest(exact);
                if self.held.get_untracked() != Some(value) {
                    if self.held.get_untracked().is_some() {
                        feel::step();
                    }
                    self.held.set(Some(value));
                }
                self.finger.set(Some(exact));
            }
            // Too easily that was a finger that wanted to scroll.
            Drawn::Tapped(_) => {}
            Drawn::Done => self.send_now(),
            Drawn::Dropped => {
                self.finger.set(None);
                self.held.set(None);
            }
        });
        let held = memo(move || self.finger.get().is_some());
        let now = memo(move || self.shown().map(|value| value.to_string()));
        let is_locked = memo(move || self.locked.with(Option::is_some).then_some("true"));
        view! {
            <div class="scale" role="slider" tabindex="0" node_ref=place
                aria-label=name aria-valuemin=range.from.to_string() aria-valuemax=range.to.to_string()
                aria-valuenow=now aria-valuetext=said aria-disabled=is_locked data-held=held
                on:pointerdown=move |event| {
                    if self.locked.with_untracked(Option::is_none) {
                        self.next.stop();
                        draw.down(&event);
                    }
                }
                on:pointermove=move |event| draw.moves(&event, place)
                on:pointerup=move |event| draw.up(&event, place)
                on:pointercancel=move |event| draw.cancel(&event)
                on:touchmove=move |event| draw.keeps(&event)
                on:keydown=move |event| self.typed(&event)
            >{inside}</div>
        }
        .into_any()
    }

    fn typed(self, event: &KeyboardEvent) {
        if let Some(by) = arrows(event) {
            self.change(by);
            self.send_soon();
        }
    }
}

/// What a finger does on a scale.
pub enum Drawn {
    /// It is at this part of the width, from 0 to 1.
    To(f64),
    /// It touched the scale here, and did not draw.
    Tapped(f64),
    Done,
    /// The browser took the touch away, for example for a gesture of its own.
    Dropped,
}

/// The finger that draws.
#[derive(Clone, Copy)]
struct Finger {
    id: i32,
    /// Where it came down.
    x: f64,
    y: f64,
    /// It has gone far enough to the side.
    draws: bool,
}

/// Follows one finger sideways.
#[derive(Clone, Copy)]
pub struct Draw {
    finger: Kept<Option<Finger>>,
    tell: Kept<Rc<dyn Fn(Drawn)>>,
}

/// Where a finger is on the scale, from 0 to 1.
fn along(scale: &HtmlElement, event: &PointerEvent) -> f64 {
    let place = scale.get_bounding_client_rect();
    let way = f64::from(event.client_x()) - place.left();
    within(way / place.width().max(1.0), 0.0, 1.0)
}

impl Draw {
    pub fn new(tell: impl Fn(Drawn) + 'static) -> Self {
        Self {
            finger: Kept::new(None),
            tell: Kept::new(Rc::new(tell)),
        }
    }

    fn tell(self, drawn: Drawn) {
        let tell = self.tell.get();
        tell(drawn);
    }

    pub fn down(self, event: &PointerEvent) {
        if event.is_primary() && event.button() == 0 {
            self.finger.set(Some(Finger {
                id: event.pointer_id(),
                x: f64::from(event.client_x()),
                y: f64::from(event.client_y()),
                draws: false,
            }));
        }
    }

    pub fn moves(self, event: &PointerEvent, scale: Node) {
        let Some(finger) = self.finger.get() else {
            return;
        };
        if finger.id != event.pointer_id() {
            return;
        }
        let Some(scale) = scale.get_untracked() else {
            return;
        };
        let (x, y) = (f64::from(event.client_x()), f64::from(event.client_y()));
        if !finger.draws {
            let (aside, along) = ((x - finger.x).abs(), (y - finger.y).abs());
            if aside < BEGINS || aside < along {
                return;
            }
            self.finger.set(Some(Finger {
                draws: true,
                ..finger
            }));
            feel::released();
            // Refused only when the finger is gone already.
            let captured = scale.set_pointer_capture(finger.id);
            drop(captured);
        }
        self.tell(Drawn::To(along(&scale, event)));
    }

    /// A finger that draws scrolls nothing. One that goes up or down does.
    pub fn keeps(self, event: &Event) {
        if self.finger.get().is_some_and(|finger| finger.draws) {
            feel::no_scroll(event);
        }
    }

    pub fn up(self, event: &PointerEvent, scale: Node) {
        let Some(finger) = self.ends(event) else {
            return;
        };
        if finger.draws {
            self.tell(Drawn::Done);
        } else if let Some(scale) = scale.get_untracked() {
            self.tell(Drawn::Tapped(along(&scale, event)));
        }
    }

    pub fn cancel(self, event: &PointerEvent) {
        if self.ends(event).is_some_and(|finger| finger.draws) {
            self.tell(Drawn::Dropped);
        }
    }

    fn ends(self, event: &PointerEvent) -> Option<Finger> {
        self.finger
            .with(|finger| finger.take_if(|finger| finger.id == event.pointer_id()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAMBER: Range = Range::new(0, 65, [1, 5, 10]);
    const NOZZLE: Range = Range::new(0, 300, [10, 50, 100]);

    fn steps(range: Range, least: i32, most: i32, first: i32) -> Steps {
        Steps {
            range,
            step: 5,
            least,
            most,
            first,
        }
    }

    #[test]
    fn a_scale_for_layers_has_about_fifty_lines_and_a_few_numbers() {
        assert_eq!(Range::counting(500).lines, [10, 50, 100]);
        assert_eq!(Range::counting(90).lines, [2, 10, 30]);
        for layers in [1, 7, 12, 61, 437, 999, 1250, 6400] {
            let range = Range::counting(layers);
            assert!(range.to / range.lines[0] <= 50, "{layers}: {range:?}");
            let numbers = range.numbers();
            assert!((2..=7).contains(&numbers.len()), "{layers}: {numbers:?}");
            assert_eq!(numbers[numbers.len() - 1], (range.to, 1.0));
        }
    }

    #[test]
    fn two_numbers_never_run_into_each_other() {
        let numbers = Range::counting(410).numbers();
        let places: Vec<i32> = numbers.iter().map(|(at, _)| *at).collect();
        assert_eq!(places, [0, 100, 200, 300, 410], "400 would touch 410");
    }

    #[test]
    fn a_bed_that_cools_runs_from_left_to_right() {
        let bed = Range::new(60, 20, [1, 5, 10]);
        assert_eq!(
            (bed.part(60.0), bed.part(20.0), bed.part(40.0)),
            (0.0, 1.0, 0.5)
        );
        assert_eq!(
            bed.part(75.0),
            0.0,
            "hotter than the scale is its beginning"
        );
        let places: Vec<i32> = bed.numbers().iter().map(|(at, _)| *at).collect();
        assert_eq!(places, [60, 50, 40, 30, 20]);
    }

    #[test]
    fn a_scale_in_quarters_of_an_hour_has_hours_below_it() {
        let range = Range::new(0, 16, [1, 4, 4]).per(4);
        let hours: Vec<i32> = range.numbers().iter().map(|(at, _)| *at).collect();
        assert_eq!(hours, [0, 1, 2, 3, 4]);
        assert_eq!(range.part(8.0), 0.5);
    }

    #[test]
    fn plus_and_minus_lead_to_round_values() {
        let step = |from, by| steps(NOZZLE, 30, 300, 220).next(from, by);
        assert_eq!((step(220, 1), step(220, -1)), (225, 215));
        assert_eq!((step(218, 1), step(218, -1)), (220, 215));
        assert_eq!((step(300, 1), step(0, -1)), (300, 0));
    }

    #[test]
    fn from_off_the_first_step_leads_to_a_useful_heat() {
        let nozzle = steps(NOZZLE, 30, 300, 250);
        assert_eq!((nozzle.next(0, 1), nozzle.next(250, -1)), (250, 245));
        assert_eq!((nozzle.next(35, -1), nozzle.next(30, -1)), (30, 0));
    }

    #[test]
    fn the_chamber_is_off_or_at_least_forty_degrees() {
        let chamber = steps(CHAMBER, 40, 65, 0);
        let step = |from, by| chamber.next(from, by);
        assert_eq!((step(0, 1), step(40, -1), step(40, 1)), (40, 0, 45));
        let at = |exact| chamber.nearest(exact);
        assert_eq!((at(12.0), at(24.0), at(43.0), at(70.0)), (0, 40, 45, 65));
    }

    #[test]
    fn a_value_never_gets_past_what_is_allowed_now() {
        let drying = steps(Range::new(40, 65, [1, 5, 5]), 40, 45, 40);
        assert_eq!(drying.nearest(60.0), 45);
        assert_eq!(drying.next(45, 1), 45);
    }
}
