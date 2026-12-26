//! Signals that share one machinery.
//!
//! Leptos compiles everything around a signal and around a memo anew for every type of value, about 3.5 KB
//! of the program each time, and the app has dozens of types. Here all values lie in the same kind of box.
//! So the program has one signal and one memo, and a further type adds only its way into the box and out of
//! it.

use std::any::Any;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use leptos::prelude as machine;
use leptos::prelude::{
    Get, GetUntracked, GetValue, IntoAttributeValue, IntoRender, IsDisposed, LocalStorage, Set,
    TimeoutHandle, Track, on_cleanup, set_timeout_with_handle,
};
use leptos::tachys::html::element::ElementType;
use leptos::tachys::html::node_ref::NodeRefContainer;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

type Value = dyn Any + Send + Sync;

/// A value of any type, and how it is compared with another one of the same type.
#[derive(Clone)]
struct Content {
    value: Arc<Value>,
    same: fn(&Value, &Value) -> bool,
}

impl PartialEq for Content {
    fn eq(&self, other: &Self) -> bool {
        (self.same)(&*self.value, &*other.value)
    }
}

impl Content {
    /// Counts as another value every time.
    fn new<T: Send + Sync + 'static>(value: T) -> Self {
        Self {
            value: Arc::new(value),
            same: |_, _| false,
        }
    }

    fn compared<T: PartialEq + Send + Sync + 'static>(value: T) -> Self {
        Self {
            value: Arc::new(value),
            same: |one, other| one.downcast_ref::<T>() == other.downcast_ref::<T>(),
        }
    }

    fn open<T: 'static>(&self) -> &T {
        self.value
            .downcast_ref()
            .expect("a signal holds the type that it was made with")
    }
}

#[derive(Clone, Copy)]
enum Source {
    Fixed(machine::StoredValue<Content>),
    Set(machine::RwSignal<Content>),
    Made(machine::Memo<Content>),
}

impl Source {
    fn get(self) -> Content {
        match self {
            Self::Fixed(content) => content.get_value(),
            Self::Set(content) => content.get(),
            Self::Made(content) => content.get(),
        }
    }

    fn get_untracked(self) -> Content {
        match self {
            Self::Fixed(content) => content.get_value(),
            Self::Set(content) => content.get_untracked(),
            Self::Made(content) => content.get_untracked(),
        }
    }

    fn track(self) {
        match self {
            Self::Fixed(_) => {}
            Self::Set(content) => content.track(),
            // A memo that nobody has read yet doesn't know what it is made from, and would stay silent.
            Self::Made(content) => drop(content.get()),
        }
    }
}

/// Something that can be read. What reads it is done again when the value changes.
pub struct Signal<T> {
    source: Source,
    holds: PhantomData<fn() -> T>,
}

/// A signal that can also be set.
pub struct RwSignal<T> {
    content: machine::RwSignal<Content>,
    holds: PhantomData<fn() -> T>,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Signal<T> {}

impl<T> Clone for RwSignal<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for RwSignal<T> {}

impl<T> Signal<T> {
    fn from_source(source: Source) -> Self {
        Self {
            source,
            holds: PhantomData,
        }
    }
}

impl<T: 'static> Signal<T> {
    pub fn with<O>(self, look: impl FnOnce(&T) -> O) -> O {
        look(self.source.get().open())
    }

    /// Looks at the value once, without following it.
    pub fn with_untracked<O>(self, look: impl FnOnce(&T) -> O) -> O {
        look(self.source.get_untracked().open())
    }

    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.source.get().open::<T>().clone()
    }

    pub fn get_untracked(self) -> T
    where
        T: Clone,
    {
        self.source.get_untracked().open::<T>().clone()
    }

    /// Follows the value without looking at it.
    pub fn track(self) {
        self.source.track();
    }

    /// For the places in `view!` that take only a function: styles, classes and properties.
    pub fn live(self) -> Live<T>
    where
        T: Clone,
    {
        live(self.source, |content| content.open::<T>().clone())
    }
}

impl<T: Send + Sync + 'static> Signal<T> {
    /// A value that never changes.
    pub fn stored(value: T) -> Self {
        Self::from_source(Source::Fixed(machine::StoredValue::new(Content::new(
            value,
        ))))
    }
}

impl<T: Send + Sync + 'static> RwSignal<T> {
    pub fn new(value: T) -> Self {
        Self {
            content: machine::RwSignal::new(Content::new(value)),
            holds: PhantomData,
        }
    }

    pub fn set(self, value: T) {
        self.content.set(Content::new(value));
    }

    pub fn update(self, change: impl FnOnce(&mut T))
    where
        T: Clone,
    {
        if !self.is_gone() {
            let mut value = self.get_untracked();
            change(&mut value);
            self.set(value);
        }
    }
}

impl<T: 'static> RwSignal<T> {
    pub fn read_only(self) -> Signal<T> {
        Signal::from_source(Source::Set(self.content))
    }

    pub fn with<O>(self, look: impl FnOnce(&T) -> O) -> O {
        self.read_only().with(look)
    }

    pub fn with_untracked<O>(self, look: impl FnOnce(&T) -> O) -> O {
        self.read_only().with_untracked(look)
    }

    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.read_only().get()
    }

    pub fn get_untracked(self) -> T
    where
        T: Clone,
    {
        self.read_only().get_untracked()
    }

    pub fn track(self) {
        self.content.track();
    }

    /// Whether the page that it belonged to is no longer there. A timer has to ask before it reads.
    pub fn is_gone(self) -> bool {
        self.content.is_disposed()
    }
}

impl<T: 'static> From<RwSignal<T>> for Signal<T> {
    fn from(signal: RwSignal<T>) -> Self {
        signal.read_only()
    }
}

impl<T: Send + Sync + 'static> From<T> for Signal<T> {
    fn from(value: T) -> Self {
        Self::stored(value)
    }
}

impl From<&str> for Signal<String> {
    fn from(words: &str) -> Self {
        Self::stored(words.to_owned())
    }
}

impl From<Signal<&'static str>> for Signal<String> {
    fn from(words: Signal<&'static str>) -> Self {
        memo(move || words.get().to_owned())
    }
}

/// A value that is worked out again when something it was made from changes. What reads it only hears of that
/// when the new value is another one.
pub fn memo<T>(from: impl Fn() -> T + Send + Sync + 'static) -> Signal<T>
where
    T: PartialEq + Send + Sync + 'static,
{
    fn boxed<T>(from: Box<dyn Fn() -> T + Send + Sync>) -> Signal<T>
    where
        T: PartialEq + Send + Sync + 'static,
    {
        made(Box::new(move |_| Content::compared(from())))
    }
    boxed(Box::new(from))
}

/// The same for a value that also depends on the one before it.
pub fn memo_after<T>(from: impl Fn(Option<&T>) -> T + Send + Sync + 'static) -> Signal<T>
where
    T: PartialEq + Send + Sync + 'static,
{
    made(Box::new(move |before| {
        Content::compared(from(before.map(Content::open)))
    }))
}

/// Works out a value, from the one before it if there is one.
type Work = Box<dyn Fn(Option<&Content>) -> Content + Send + Sync>;

fn made<T>(from: Work) -> Signal<T> {
    fn one(from: Work) -> Source {
        Source::Made(machine::Memo::new(from))
    }
    Signal::from_source(one(from))
}

/// Does something now, and again when something it has read changes.
pub fn effect(run: impl Fn() + 'static) {
    fn boxed(run: Box<dyn Fn()>) {
        machine::Effect::new(move |_| run());
    }
    boxed(Box::new(run));
}

/// What the page asks again when something behind it has changed.
pub type Live<T> = Arc<Mutex<dyn FnMut() -> T + Send>>;

fn live<T: 'static>(source: Source, take: fn(&Content) -> T) -> Live<T> {
    Arc::new(Mutex::new(move || take(&source.get())))
}

/// What can be written on a page.
pub trait Words {
    fn words(&self) -> String;
}

impl Words for String {
    fn words(&self) -> String {
        self.clone()
    }
}

impl Words for &'static str {
    fn words(&self) -> String {
        (*self).to_owned()
    }
}

/// What an attribute can have as its value. With `None` it is not there.
pub trait Said {
    fn said(&self) -> Option<String>;
}

impl<T: Words> Said for T {
    fn said(&self) -> Option<String> {
        Some(self.words())
    }
}

impl<T: Words> Said for Option<T> {
    fn said(&self) -> Option<String> {
        self.as_ref().map(T::words)
    }
}

/// There or not, as in `hidden`.
impl Said for bool {
    fn said(&self) -> Option<String> {
        self.then(String::new)
    }
}

impl<T: Words + 'static> IntoRender for Signal<T> {
    type Output = Live<String>;

    fn into_render(self) -> Self::Output {
        live(self.source, |content| content.open::<T>().words())
    }
}

impl<T: Said + 'static> IntoAttributeValue for Signal<T> {
    type Output = Live<Option<String>>;

    fn into_attribute_value(self) -> Self::Output {
        live(self.source, |content| content.open::<T>().said())
    }
}

/// Something that belongs to a page and is not drawn, such as where a finger came down. It goes away with the
/// page.
pub struct Kept<T> {
    cell: machine::StoredValue<Rc<dyn Any>, LocalStorage>,
    holds: PhantomData<fn() -> T>,
}

impl<T> Clone for Kept<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Kept<T> {}

impl<T: 'static> Kept<T> {
    pub fn new(value: T) -> Self {
        let cell: Rc<dyn Any> = Rc::new(RefCell::new(value));
        Self {
            cell: machine::StoredValue::new_local(cell),
            holds: PhantomData,
        }
    }

    /// Looks at the value or changes it. Whoever does that must not ask for the same one again meanwhile.
    pub fn with<O>(self, look: impl FnOnce(&mut T) -> O) -> O {
        let cell = self.cell.get_value();
        let cell: &RefCell<T> = cell
            .downcast_ref()
            .expect("it holds the type that it was made with");
        look(&mut cell.borrow_mut())
    }

    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.with(|value| value.clone())
    }

    /// Puts another value in its place, and gives back the one before.
    pub fn replace(self, value: T) -> T {
        self.with(|old| std::mem::replace(old, value))
    }

    pub fn set(self, value: T) {
        drop(self.replace(value));
    }

    pub fn take(self) -> T
    where
        T: Default,
    {
        self.replace(T::default())
    }
}

/// Something that is done a little later, unless it is put off again or its page goes away before.
#[derive(Clone, Copy)]
pub struct Later {
    timer: Kept<Option<TimeoutHandle>>,
}

impl Later {
    pub fn new() -> Self {
        let later = Self {
            timer: Kept::new(None),
        };
        on_cleanup(move || later.stop());
        later
    }

    pub fn start(self, wait: Duration, run: impl FnOnce() + 'static) {
        self.stop();
        self.timer.set(set_timeout_with_handle(run, wait).ok());
    }

    pub fn stop(self) {
        if let Some(timer) = self.timer.take() {
            timer.clear();
        }
    }
}

/// A part of a page, from the moment it is there.
#[derive(Clone, Copy)]
pub struct Node {
    part: Kept<Option<HtmlElement>>,
    arrived: RwSignal<()>,
}

impl Node {
    pub fn new() -> Self {
        Self {
            part: Kept::new(None),
            arrived: RwSignal::new(()),
        }
    }

    pub fn get(self) -> Option<HtmlElement> {
        self.arrived.track();
        self.part.get()
    }

    pub fn get_untracked(self) -> Option<HtmlElement> {
        self.part.get()
    }
}

impl<E: ElementType> NodeRefContainer<E> for Node {
    fn load(self, part: &Element) {
        // Every part of these pages is one of HTML.
        self.part
            .set(Some(part.unchecked_ref::<HtmlElement>().clone()));
        self.arrived.set(());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use leptos::prelude::Owner;

    use super::*;

    fn value<T>(live: &Live<T>) -> T {
        let mut live = live.lock().expect("nothing else holds it");
        live()
    }

    #[test]
    fn what_reads_a_memo_hears_only_of_other_values() {
        Owner::new().with(|| {
            let number = RwSignal::new(1);
            let is_even = memo(move || number.get() % 2 == 0);
            let times = Arc::new(AtomicU32::new(0));
            let counted = Arc::clone(&times);
            let words = memo(move || {
                counted.fetch_add(1, Ordering::Relaxed);
                if is_even.get() { "even" } else { "odd" }
            });
            assert_eq!(words.get_untracked(), "odd");
            number.set(3);
            assert_eq!(words.get_untracked(), "odd");
            assert_eq!(times.load(Ordering::Relaxed), 1, "3 is as odd as 1");
            number.set(4);
            assert_eq!(words.get_untracked(), "even");
            assert_eq!(times.load(Ordering::Relaxed), 2);
        });
    }

    #[test]
    fn a_signal_counts_as_new_even_with_the_same_value() {
        Owner::new().with(|| {
            let pressed = RwSignal::new(());
            let times = AtomicU32::new(0);
            let count = memo(move || {
                pressed.track();
                times.fetch_add(1, Ordering::Relaxed)
            });
            assert_eq!(count.get_untracked(), 0);
            pressed.set(());
            assert_eq!(count.get_untracked(), 1);
        });
    }

    #[test]
    fn following_a_memo_is_enough_to_hear_of_it() {
        Owner::new().with(|| {
            let number = RwSignal::new(1);
            let is_even = memo(move || number.get() % 2 == 0);
            let times = AtomicU32::new(0);
            let count = memo(move || {
                is_even.track();
                times.fetch_add(1, Ordering::Relaxed)
            });
            assert_eq!(count.get_untracked(), 0);
            number.set(2);
            assert_eq!(count.get_untracked(), 1, "nobody else has read it");
        });
    }

    #[test]
    fn a_memo_can_go_by_its_value_before() {
        Owner::new().with(|| {
            let at = RwSignal::new(Some(2));
            let last = memo_after(move |before: Option<&u32>| {
                at.get().or(before.copied()).unwrap_or_default()
            });
            assert_eq!(last.get_untracked(), 2);
            at.set(None);
            assert_eq!(last.get_untracked(), 2, "it stays where it was");
            at.set(Some(5));
            assert_eq!(last.get_untracked(), 5);
        });
    }

    #[test]
    fn a_part_is_changed_and_the_rest_stays() {
        Owner::new().with(|| {
            let both = RwSignal::new((1, "one".to_owned()));
            both.update(|(number, _)| *number = 2);
            assert_eq!(both.get_untracked(), (2, "one".to_owned()));
            assert_eq!(both.with_untracked(|(_, words)| words.len()), 3);
        });
    }

    #[test]
    fn words_become_signals_of_words() {
        Owner::new().with(|| {
            let fixed: Signal<String> = "Pause".into();
            assert_eq!(fixed.get_untracked(), "Pause");
            let sign = RwSignal::new("pause");
            let words: Signal<String> = sign.read_only().into();
            sign.set("play");
            assert_eq!(words.get_untracked(), "play");
        });
    }

    #[test]
    fn an_attribute_is_there_or_not() {
        Owner::new().with(|| {
            let is = RwSignal::new(false);
            let attribute = is.read_only().into_attribute_value();
            assert_eq!(value(&attribute), None);
            is.set(true);
            assert_eq!(value(&attribute), Some(String::new()));
            let words = Signal::stored(Some("true")).into_attribute_value();
            assert_eq!(value(&words), Some("true".to_owned()));
        });
    }

    #[test]
    fn a_timer_can_find_out_that_its_page_is_gone() {
        let owner = Owner::new();
        let held = owner.with(|| RwSignal::new(Some(3)));
        assert!(!held.is_gone());
        owner.cleanup();
        assert!(held.is_gone());
        held.update(|held| *held = None);
        held.set(None);
    }

    #[test]
    fn what_a_page_keeps_is_changed_in_place() {
        Owner::new().with(|| {
            let fingers = Kept::new(vec![1, 2]);
            fingers.with(|fingers| fingers.push(3));
            assert_eq!(fingers.get(), [1, 2, 3]);
            assert_eq!(fingers.replace(vec![4]), [1, 2, 3]);
            assert_eq!(fingers.take(), [4]);
            assert!(fingers.get().is_empty());
        });
    }
}
