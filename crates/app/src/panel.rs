//! The panel that comes up from below with a question or a choice.
//!
//! While a finger is on it, it is where the finger is. When it is let go, a spring takes over at the speed
//! of the finger, and the next touch can catch it on its way.

use std::cell::RefCell;
use std::sync::Arc;

use leptos::ev;
use leptos::prelude::*;
use spool_core::route::Route;
use spool_core::texts::text;
use spool_core::view::{Do, Speed, View};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Animation, HtmlDialogElement, HtmlElement, PointerEvent};

use crate::borrowed::{self, fixed, within};
use crate::feel::{self, Trace};
use crate::fetch;
use crate::link::running;
use crate::parts::{do_key, icon, key, yes_or_no};
use crate::signals::{Node, RwSignal, Signal, effect, memo};
use crate::state::{App, Ask};

/// Pixels after which a touch counts as pulling, and not as pressing a key on the panel.
const BEGINS: f64 = 6.0;

struct Pull {
    finger: i32,
    /// Where the panel took hold of the finger, and how far down it was then.
    from: f64,
    began: f64,
    /// The panel goes with the finger: at once when it was caught on its way, else after a few pixels.
    follows: bool,
    /// This is no touch on a key any more.
    pulls: bool,
    trace: Trace,
}

#[derive(Default)]
struct Motion {
    pull: Option<Pull>,
    moves: Vec<Animation>,
    ends: Option<Closure<dyn FnMut()>>,
    /// It is on its way out, or was caught there and is still held.
    leaves: bool,
    /// The last touch has caught it on its way out.
    caught: bool,
    /// The app itself has closed the dialog, and the browser has not told so yet.
    closed: bool,
}

thread_local! {
    static MOTION: RefCell<Motion> = RefCell::default();
}

#[derive(Clone, Copy)]
struct Host {
    app: App,
    dialog: Node,
    panel: Node,
    shade: Node,
    /// What is on the panel. It stays there while the panel goes away.
    shown: RwSignal<Option<Ask>>,
}

impl Host {
    fn parts(self) -> Option<(HtmlElement, HtmlElement)> {
        Some((self.panel.get_untracked()?, self.shade.get_untracked()?))
    }

    fn dialog(self) -> Option<HtmlDialogElement> {
        self.dialog.get_untracked()?.dyn_into().ok()
    }

    /// How far down it has to go to be out of sight.
    fn way(panel: &HtmlElement) -> f64 {
        f64::from(panel.offset_height()) + 48.0
    }

    /// How far down it is at this moment, also in the middle of a movement.
    fn place(panel: &HtmlElement) -> f64 {
        let matrix = window()
            .get_computed_style(panel)
            .ok()
            .flatten()
            .and_then(|style| style.get_property_value("transform").ok())
            .unwrap_or_default();
        matrix
            .trim_end_matches(')')
            .rsplit(',')
            .next()
            .and_then(borrowed::number)
            .unwrap_or(0.0)
    }

    fn put(self, y: f64) {
        let Some((panel, shade)) = self.parts() else {
            return;
        };
        let dark = within(1.0 - y / Self::way(&panel), 0.0, 1.0);
        set(&panel, "transform", &feel::down_by(y));
        set(&shade, "opacity", &fixed(dark, 3));
    }

    /// Stops whatever moves, and leaves the panel where it is.
    fn catch(self) -> f64 {
        let Some((panel, _)) = self.parts() else {
            return 0.0;
        };
        let y = Self::place(&panel);
        self.put(y);
        let (moves, ends) = MOTION
            .with_borrow_mut(|motion| (std::mem::take(&mut motion.moves), motion.ends.take()));
        for movement in moves {
            movement.set_onfinish(None);
            movement.cancel();
        }
        drop(ends);
        y
    }

    /// Lets it move to its place or out of sight, and does the rest when it is there.
    fn release(self, to: f64, speed: f64, then: impl FnMut() + 'static) {
        let from = self.catch();
        let Some((panel, shade)) = self.parts() else {
            return;
        };
        let mut then = then;
        let Some(glide) = feel::glide(from, to, speed) else {
            self.put(to);
            then();
            return;
        };
        let way = Self::way(&panel);
        let dark = |y: f64| fixed(within(1.0 - y / way, 0.0, 1.0), 3);
        let moves = feel::animate(&panel, "transform", [from, to].map(feel::down_by), &glide);
        let fades = feel::animate(&shade, "opacity", [from, to].map(dark), &glide);
        let ends = Closure::new(move || {
            self.catch();
            self.put(to);
            then();
        });
        moves.set_onfinish(Some(ends.as_ref().unchecked_ref()));
        MOTION.with_borrow_mut(|motion| {
            motion.moves = vec![moves, fades];
            motion.ends = Some(ends);
        });
    }

    /// Whether it is on its way out. Until it comes back, no key on it can be touched: nobody aims at one
    /// that is just flying away.
    fn leaves(self, yes: bool) {
        MOTION.with_borrow_mut(|motion| motion.leaves = yes);
        if let Some(panel) = self.panel.get_untracked() {
            let done = panel.toggle_attribute_with_force("data-leaves", yes);
            debug_assert!(done.is_ok());
        }
    }

    fn open(self) {
        // The question may be over again before the next picture is drawn.
        if self.app.asks.with_untracked(Option::is_none) {
            return;
        }
        let Some(dialog) = self.dialog() else {
            return;
        };
        let leaves = MOTION.with_borrow(|motion| motion.leaves);
        if dialog.open() {
            if !leaves {
                return;
            }
        } else {
            let shown = dialog.show_modal();
            debug_assert!(shown.is_ok());
            if let Some((panel, _)) = self.parts() {
                self.put(Self::way(&panel));
            }
        }
        self.leaves(false);
        self.release(0.0, 0.0, || {});
    }

    /// Lets it go out of sight, and then takes away what is on it.
    fn close(self, speed: f64) {
        let is_open = self.dialog().is_some_and(|dialog| dialog.open());
        match self.parts() {
            Some((panel, _)) if is_open => {
                self.leaves(true);
                MOTION.with_borrow_mut(|motion| motion.pull = None);
                self.release(Self::way(&panel), speed, move || self.gone());
            }
            _ => self.gone(),
        }
    }

    fn gone(self) {
        self.leaves(false);
        self.shown.set(None);
        let dialog = self.dialog().filter(HtmlDialogElement::open);
        MOTION.with_borrow_mut(|motion| motion.closed = dialog.is_some());
        if let Some(dialog) = dialog {
            dialog.close();
        }
    }

    /// The dialog is closed. The browser can do that by itself, for example when somebody goes back twice.
    fn closed(self) {
        if !MOTION.with_borrow_mut(|motion| std::mem::take(&mut motion.closed)) {
            self.app.asks.set(None);
        }
    }

    fn down(self, event: &PointerEvent) {
        if !event.is_primary() || event.button() != 0 {
            return;
        }
        let began = self.catch();
        MOTION.with_borrow_mut(|motion| {
            motion.caught = motion.leaves;
            motion.pull = Some(Pull {
                finger: event.pointer_id(),
                from: f64::from(event.client_y()),
                began,
                follows: began.abs() > 1.0,
                pulls: false,
                trace: Trace::default(),
            });
        });
    }

    fn moves(self, event: &PointerEvent) {
        let y = MOTION.with_borrow_mut(|motion| {
            let pull = motion
                .pull
                .as_mut()
                .filter(|pull| pull.finger == event.pointer_id())?;
            let at = f64::from(event.client_y());
            pull.trace.add(running(), at);
            if !pull.pulls && (at - pull.from).abs() >= BEGINS {
                pull.pulls = true;
                if !pull.follows {
                    pull.follows = true;
                    // Else it would jump by the pixels that were waited for.
                    pull.from += BEGINS.copysign(at - pull.from);
                }
                feel::released();
                if let Some(panel) = self.panel.get_untracked() {
                    // Refused only when the finger is gone already.
                    let captured = panel.set_pointer_capture(pull.finger);
                    drop(captured);
                }
            }
            pull.follows
                .then(|| feel::stretch(pull.began + at - pull.from))
        });
        if let Some(y) = y {
            self.put(y);
        }
    }

    fn up(self, event: &PointerEvent) {
        let (pull, caught) = MOTION.with_borrow_mut(|motion| {
            let pull = &mut motion.pull;
            let pull = pull.take_if(|pull| pull.finger == event.pointer_id());
            (pull, motion.caught)
        });
        let Some(pull) = pull else {
            return;
        };
        let Some((panel, _)) = self.parts() else {
            return;
        };
        // After a mere touch it goes on to where it was going.
        let (speed, goes) = if pull.pulls {
            let speed = pull.trace.speed(running());
            let goes = feel::goes(Self::place(&panel), Self::way(&panel), speed);
            (speed, goes)
        } else {
            (0.0, caught)
        };
        if goes {
            self.close(speed);
            self.app.asks.set(None);
        } else {
            self.leaves(false);
            self.release(0.0, speed, || {});
            if caught {
                self.app.asks.set(self.shown.get_untracked());
            }
        }
    }
}

fn set(part: &HtmlElement, name: &str, value: &str) {
    let done = part.style().set_property(name, value);
    debug_assert!(done.is_ok());
}

/// The one place for all panels, above every page.
pub fn panel(app: App) -> AnyView {
    let host = Host {
        app,
        dialog: Node::new(),
        panel: Node::new(),
        shade: Node::new(),
        shown: RwSignal::new(None),
    };
    let shown = host.shown;
    effect(move || match app.asks.get() {
        Some(ask) => {
            // When it was caught on its way out, it is the same one, and the finger still lies on it.
            if shown.with_untracked(|shown| shown.as_ref() != Some(&ask)) {
                shown.set(Some(ask));
            }
            // The panel is as high as what is on it, so that has to be there first.
            request_animation_frame(move || host.open());
        }
        None => {
            let leaves = MOTION.with_borrow(|motion| motion.leaves);
            if !leaves && shown.with_untracked(Option::is_some) {
                host.close(0.0);
            }
        }
    });
    let content = move || shown.get().map(|ask| content(app, ask));
    let close = move || app.asks.set(None);
    view! {
        <dialog
            node_ref=host.dialog
            aria-labelledby="asked"
            on:cancel=move |event: ev::Event| {
                event.prevent_default();
                close();
            }
            on:close=move |_| host.closed()
        >
            <button class="shade" type="button" tabindex="-1" aria-label="Close" node_ref=host.shade
                on:click=move |_| close()></button>
            <div class="panel" tabindex="-1" autofocus=true node_ref=host.panel
                on:click:capture=move |event| {
                    // The finger wanted the panel back, and not the key that lies under it now.
                    // A click without a finger, from a keyboard or a screen reader, counts always.
                    if event.detail() > 0 && MOTION.with_borrow(|motion| motion.caught) {
                        event.stop_propagation();
                    }
                }
                on:pointerdown=move |event| host.down(&event)
                on:pointermove=move |event| host.moves(&event)
                on:pointerup=move |event| host.up(&event)
                on:pointercancel=move |event| host.up(&event)
                on:touchmove=move |event| feel::no_scroll(&event)
            >
                <div class="grip" aria-hidden="true"></div>
                {content}
            </div>
        </dialog>
    }
    .into_any()
}

fn question(
    title: impl Into<Signal<String>>,
    text: impl Into<Signal<String>>,
    keys: AnyView,
) -> AnyView {
    let (title, text): (Signal<String>, Signal<String>) = (title.into(), text.into());
    view! {
        <h2 class="t1" id="asked">{title}</h2>
        <p class="p">{text}</p>
        <div class="stack g14">{keys}</div>
    }
    .into_any()
}

fn content(app: App, ask: Ask) -> AnyView {
    let close = move || app.asks.set(None);
    match ask {
        Ask::Stop => {
            let title = app.see(|view| match &view.job {
                Some(job) => format!("Stop {}?", job.name),
                None => "Stop the print?".to_owned(),
            });
            let text = app.see(|view| {
                let done = view
                    .job
                    .as_ref()
                    .and_then(|job| Some((job.layer?, job.layers?)));
                let once = "Once it is stopped, this print can’t be continued.";
                match done {
                    Some((layer, layers)) => format!("{layer} of {layers} layers are done. {once}"),
                    None => once.to_owned(),
                }
            });
            // The print may end by itself while the question is asked.
            let over = app.see(|view| !view.is_printing());
            effect(move || {
                if over.get() {
                    close();
                }
            });
            let keys = view! {
                {do_key(app, "Stop the print", |_| Do::Stop).sign("stop").danger().on(move || {
                    app.press(Do::Stop);
                    close();
                }).view()}
                {key(app, "Keep printing").on(close).view()}
            };
            question(title, text, keys.into_any())
        }
        Ask::Speed => speed(app, close),
        Ask::DeleteFile(id) => {
            let name = {
                let file = app.file(&id);
                file.map_or_else(|| "this file".to_owned(), |file| file.name)
            };
            let delete = move || {
                close();
                remove(app, Route::File(id.clone()), format!("/app/files/{}", id.0));
            };
            question(
                format!("Delete {name}?"),
                "It goes from your server and from the printer’s USB stick. The file on your laptop stays.",
                delete_keys(app, "Delete the file", delete, close),
            )
        }
        Ask::DeleteTimelapse(name) => {
            let named = app.timelapses.with_untracked(|all| {
                all.as_ref()
                    .and_then(|all| all.iter().find(|one| one.name == name))
                    .map(|one| one.title.clone())
            });
            let title = match named {
                Some(named) => format!("Delete the timelapse of {named}?"),
                None => "Delete this timelapse?".to_owned(),
            };
            let delete = move || {
                close();
                let address = crate::pages::timelapses::address(&name);
                remove(app, Route::Timelapse(name.clone()), address);
            };
            question(
                title,
                "It goes from your server and from the printer’s USB stick. What you saved to the phone stays.",
                delete_keys(app, "Delete the timelapse", delete, close),
            )
        }
        Ask::NewKey => {
            let keys = view! {
                {key(app, "Make a new key").sign("retry").danger().on(move || {
                    close();
                    crate::pages::add::renew_key(app);
                }).view()}
                {key(app, "Keep the old one").on(close).view()}
            };
            question(
                "Make a new key?",
                "The old one stops working at once. Paste the new one into OrcaSlicer afterwards.",
                keys.into_any(),
            )
        }
    }
}

fn delete_keys(
    app: App,
    words: &'static str,
    delete: impl Fn() + Send + Sync + 'static,
    close: impl Fn() + Send + Sync + 'static,
) -> AnyView {
    view! {
        {key(app, words).sign("trash").danger().on(delete).view()}
        {key(app, "Keep it").on(close).view()}
    }
    .into_any()
}

/// Deletes a file or a video, and leaves its page.
fn remove(app: App, page: Route, address: String) {
    fn without<T: Clone>(list: &mut Option<Arc<Vec<T>>>, keep: impl Fn(&T) -> bool) {
        if let Some(list) = list {
            Arc::make_mut(list).retain(keep);
        }
    }
    leptos::task::spawn_local(async move {
        match fetch::tell("DELETE", &address).await {
            // The list comes from the service a moment later, and says the same.
            Ok(_) | Err(fetch::Trouble::No(404, _)) => {
                match &page {
                    Route::File(id) => app.files.update(|all| without(all, |one| one.id != *id)),
                    Route::Timelapse(name) => app
                        .timelapses
                        .update(|all| without(all, |one| one.name != *name)),
                    _ => {}
                }
                let open = app.route.get_untracked();
                if (open == page || open.parent().as_ref() == Some(&page))
                    && let Some(list) = page.parent()
                {
                    app.go(list);
                }
                if !app.view.with_untracked(View::answers) {
                    app.say_with(
                        "usb",
                        text(
                            "A copy on the stick goes later",
                            "The printer can’t be reached now. It is deleted when the printer is back.",
                        ),
                    );
                }
            }
            Err(_) => app.say(text(
                "It could not be deleted",
                "Your server didn’t do it. Try again in a moment.",
            )),
        }
    });
}

fn speed(app: App, close: impl Fn() + Copy + Send + Sync + 'static) -> AnyView {
    let shown = crate::pages::control::speed_shown(app);
    let rows: Vec<AnyView> = Speed::ALL
        .into_iter()
        .map(|speed| {
            let is = yes_or_no(memo(move || shown.get() == Some(speed)));
            view! {
                <button class="pick line" type="button" aria-pressed=is on:click=move |_| {
                    app.press(Do::Speed { to: speed });
                    close();
                }>
                    <span class="grow">{speed.name()}</span>
                    <span class="n">{format!("{}%", speed.percent())}</span>
                    {icon("check")}
                </button>
            }
            .into_any()
        })
        .collect();
    view! {
        <h2 class="t1" id="asked">"Print speed"</h2>
        {rows}
        <p class="s">"Faster means louder, and a rougher surface."</p>
    }
    .into_any()
}
