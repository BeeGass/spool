//! The frame around all pages: the five tabs, what lies above them, and what goes on by itself while the
//! app is open.

use std::time::Duration;

use leptos::prelude::*;
use spool_core::route::{Route, Tab};
use spool_core::texts;
use spool_core::time::Timestamp;
use wasm_bindgen_futures::spawn_local;

use crate::parts::{icon, when};
use crate::signals::{RwSignal, Signal, effect, memo, memo_after};
use crate::state::{App, Face};
use crate::{camera, feel, link, look, nav, pages, panel, phone, toast};

pub fn app() -> AnyView {
    let app = App::new();
    // Another app has shared a file with this one. The address says so until the next line puts it right.
    if window()
        .location()
        .search()
        .is_ok_and(|asked| asked.contains("shared"))
    {
        spawn_local(pages::add::take_shared(app));
    }
    nav::listen(app);
    feel::listen();
    if crate::when::is_long()
        && let Some(root) = feel::root()
    {
        let done = root.set_attribute("data-clock", "long");
        debug_assert!(done.is_ok());
    }
    phone::watch_shape(app);
    look::follow(app);
    app.keep_lists();
    camera::start(app);
    link::start(app);
    stand(app);

    let full = memo(move || is_full(app));
    let bare = memo(move || is_bare(app));
    view! {
        <div class="app" data-full=full data-bare=bare>
            <main class="pages">{tabs(app)}</main>
            {bar(app)}
        </div>
        {toast::toast(app)}
        {panel::panel(app)}
        {aloud(app)}
    }
    .into_any()
}

/// Folded, these pages take the whole screen: they are about one thing and have an arrow back.
fn is_full(app: App) -> bool {
    app.route.with(|route| match route {
        Route::Picture
        | Route::Parts
        | Route::File(_)
        | Route::Spools(_)
        | Route::AddFile
        | Route::Spool(_)
        | Route::FirstStart => true,
        Route::Drying => app.view.with(|view| view.drying().is_none()),
        Route::Print => is_bare(app),
        Route::Files
        | Route::Timelapses
        | Route::Timelapse(_)
        | Route::Filament
        | Route::Loading
        | Route::Heat
        | Route::Air
        | Route::Move
        | Route::Log
        | Route::Stopped
        | Route::Settings => false,
    })
}

/// Until a printer was connected once there is nothing else to see, so there are no tabs either.
fn is_bare(app: App) -> bool {
    app.route.with(|route| match route.tab() {
        Tab::Print => app
            .view
            .with(|view| view.at != Timestamp::default() && !view.reach.set_up),
        _ => *route == Route::FirstStart,
    })
}

/// The pages of all five tabs. They stay where they are when another tab opens, so changing the tab is
/// nothing more than showing something that is there already.
fn tabs(app: App) -> Vec<AnyView> {
    let ready = RwSignal::new(0);
    // The open tab first. The others follow one by one, whenever the phone has nothing else to do.
    request_animation_frame(move || one_more(ready));
    Tab::ALL
        .into_iter()
        .enumerate()
        .map(|(at, tab)| {
            let on = app.is_on(tab);
            let made = memo_after(move |before: Option<&bool>| {
                before == Some(&true) || on.get() || ready.get() > at
            });
            match tab {
                Tab::Print => print(app, on, made),
                Tab::Files => section(app, tab, on, made, pages::files::page),
                Tab::Filament => section(app, tab, on, made, pages::filament::page),
                Tab::Control => section(app, tab, on, made, pages::control::page),
                Tab::Log => section(app, tab, on, made, pages::log::page),
            }
        })
        .collect()
}

fn one_more(ready: RwSignal<usize>) {
    request_idle_callback(move || {
        ready.update(|ready| *ready += 1);
        if ready.get_untracked() <= Tab::ALL.len() {
            set_timeout(move || one_more(ready), Duration::from_millis(30));
        } else {
            feel::rehearse();
        }
    });
}

fn section(
    app: App,
    tab: Tab,
    on: Signal<bool>,
    made: Signal<bool>,
    page: fn(App) -> AnyView,
) -> AnyView {
    let last = app.last_in(tab);
    let whole = memo(move || {
        last.with(|route| matches!(route, Route::AddFile | Route::Settings | Route::FirstStart))
    });
    let page = when(made, move || page(app));
    view! {
        <section class="tab" aria-label=tab.name() data-on=on data-whole=whole>{page}</section>
    }
    .into_any()
}

/// The styles have to know more about this one.
fn print(app: App, on: Signal<bool>, made: Signal<bool>) -> AnyView {
    let print = memo(move || !app.needs_setup());
    let marks = pages::print::Marks::new(app);
    let page = when(made, move || pages::print::page(app, marks));
    view! {
        <section
            class="tab"
            class:print=print.live()
            aria-label=Tab::Print.name()
            data-on=on
            data-face=marks.face
            data-open=marks.open
            data-counts=marks.counts
            data-names=marks.names
        >
            {page}
        </section>
    }
    .into_any()
}

fn sign(tab: Tab) -> &'static str {
    match tab {
        Tab::Print => "print",
        Tab::Files => "files",
        Tab::Filament => "filament",
        Tab::Control => "control",
        Tab::Log => "log",
    }
}

fn bar(app: App) -> AnyView {
    let tabs: Vec<AnyView> = Tab::ALL
        .into_iter()
        .map(|tab| {
            let on = app.is_on(tab);
            let last = app.last_in(tab);
            let address = memo(move || nav::tab_address(app, tab, last.get()));
            let current = memo(move || on.get().then_some("page"));
            view! {
                <a href=address aria-current=current>
                    <span class="bay">{icon(sign(tab))}</span>
                    {tab.name()}
                </a>
            }
            .into_any()
        })
        .collect();
    view! { <nav class="tabs" aria-label="Pages">{tabs}</nav> }.into_any()
}

/// Read out once when the state changes, for somebody who does not see the page.
fn aloud(app: App) -> AnyView {
    let word = memo(move || word(app));
    view! { <p class="read-only-aloud" role="status">{word}</p> }.into_any()
}

/// The state in one word.
pub fn word(app: App) -> String {
    match app.face() {
        Face::Offline => "No connection".to_owned(),
        Face::Opening => "Connecting".to_owned(),
        _ => app.view.with(|view| texts::state(&view.screen).to_owned()),
    }
}

/// Half open on a table: only Print has a layout for that. There, and with the full picture, the screen
/// stays on.
fn stand(app: App) {
    let table = memo(move || {
        app.stands.get()
            && !app.needs_setup()
            && app
                .route
                .with(|route| matches!(route, Route::Print | Route::Picture))
    });
    effect(move || {
        let table = table.get();
        if let Some(root) = feel::root() {
            let done = if table {
                root.set_attribute("data-fold", "table")
            } else {
                root.remove_attribute("data-fold")
            };
            debug_assert!(done.is_ok());
        }
        phone::awake(table || app.route.with(|route| *route == Route::Picture));
    });
    // On the cover the full picture lies on its side, as wide as the phone is high.
    let turned = memo(move || !app.wide.get() && app.route.with(|route| *route == Route::Picture));
    effect(move || phone::turn(turned.get()));
    phone::watch_turn(move || app.go(Route::Print));
}
