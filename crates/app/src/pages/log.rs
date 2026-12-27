//! The Log tab: whether anything got out, what was stopped, and what has happened. The settings belong to it
//! too.

use leptos::prelude::*;
use spool_core::route::{Route, Tab};

use crate::parts::{detail_pane, each, icon, print_link, title_bar, when};
use crate::signals::{Node, Signal, memo};
use crate::state::App;

use super::diary::Diary;
use super::settings::Changes;
use super::{alarm, first_start, settings, stopped};

/// More digits than these don't fit beside the words, and nobody counts them any more.
const MOST: u64 = 9999;

/// What the right half shows. The folded phone has only the first two, as a page of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Right {
    Nothing,
    Stopped,
    Today,
    Alarm,
}

pub fn page(app: App) -> AnyView {
    let last = app.last_in(Tab::Log);
    let alone = unguarded(app);
    // Where nothing is stopped, there is no page about it.
    let last = memo(move || match last.get() {
        Route::Stopped if alone.get() => Route::Log,
        route => route,
    });
    let off = app.see(|view| view.guard.off.is_some());
    let diary = Diary::new(app);
    let changes = Changes::new(app);
    let settings = memo(move || last.with(|route| *route == Route::Settings));
    // Only while it is really open: the service then lets a device into the printer's Wi-Fi.
    let first = app.on(|route| *route == Route::FirstStart);
    view! {
        {list(app, last, off, diary)}
        {detail(app, last, off, diary)}
        {when(settings, move || settings::page(app, changes))}
        {when(first, move || first_start::page(app, true))}
    }
    .into_any()
}

fn list(app: App, last: Signal<Route>, off: Signal<bool>, diary: Diary) -> AnyView {
    let away = memo(move || last.with(|route| *route != Route::Log));
    let pane = Node::new();
    let layout = memo(move || (app.wide.get(), off.get()));
    let page = each(layout, move |layout| match layout {
        (false, false) => view! { {today(diary)} }.into_any(),
        (false, true) => view! { {alarm::page(app)}{today(diary)} }.into_any(),
        (true, false) => who_can(app),
        (true, true) => view! { {alarm::going(app)}{today(diary)} }.into_any(),
    });
    view! {
        <div class="pane list" data-away=away node_ref=pane on:scroll=move |_| diary.scrolled(pane)>
            {title_bar("Log", end(app, off))}
            <div class="body log">{zero(app)}{page}</div>
        </div>
    }
    .into_any()
}

/// Whether there is no guard on the computer that the service runs on.
fn unguarded(app: App) -> Signal<bool> {
    app.see(|view| view.guard.absent)
}

/// The end of the top line: how the print is doing, or that the Wi-Fi is off, and the way to the settings.
fn end(app: App, off: Signal<bool>) -> AnyView {
    let word = each(off, move |off| {
        if off {
            view! { <span class="folded">{alarm::state()}</span> }.into_any()
        } else {
            print_link(app, "folded")
        }
    });
    view! {
        <span class="row end">
            {word}
            <a class="touch" href=Route::Settings.path() aria-label="Settings">{icon("gear")}</a>
        </span>
    }
    .into_any()
}

/// The large number. Folded, the way to what was stopped is below it.
fn zero(app: App) -> AnyView {
    let zero = app.see(|view| alarm::zero(&view.guard));
    let number = memo(move || match zero.get().past {
        None if !zero.get().bad => "–".to_owned(),
        None => "?".to_owned(),
        Some(past) if past > MOST => format!("{MOST}+"),
        Some(past) => past.to_string(),
    });
    let wide = memo(move || number.with(|number| number.len() > 2));
    let bad = memo(move || zero.get().bad);
    let title = memo(move || zero.get().title);
    let says = memo(move || zero.get().says);
    let tried = stopped::today(app);
    let off = app.see(|view| view.guard.off);
    let link = memo(move || match off.get() {
        Some(_) => "See what it tried".to_owned(),
        None => stopped::said(tried.with(|tried| tried.total())),
    });
    let kinds = memo(move || match off.get() {
        Some(off) => alarm::whereto(&off),
        None => tried.with(stopped::kinds),
    });
    let alone = unguarded(app);
    let guarded = memo(move || !alone.get());
    let tried = when(guarded, move || {
        view! {
            <a class="list-line line folded" href=Route::Stopped.path()>
                <span class="grow stack">
                    <span class="b">{link}</span>
                    <span class="s cut">{kinds}</span>
                </span>
                {icon("next")}
            </a>
        }
        .into_any()
    });
    view! {
        <div class="screen zero-screen">
            <div class="zero" data-bad=bad data-wide=wide>
                <span class="n">{number}</span>
                <span class="grow stack g4">
                    <span class="b">{title}</span>
                    <span class="s">{says}</span>
                </span>
            </div>
            {tried}
        </div>
    }
    .into_any()
}

fn today(diary: Diary) -> AnyView {
    view! { <section><h2 class="t2">"Today"</h2>{diary.view()}</section> }.into_any()
}

/// The left half on a quiet day.
fn who_can(app: App) -> AnyView {
    each(unguarded(app), move |alone| {
        let stopped = (!alone).then(|| {
            view! {
                <section>
                    <h2 class="t2">"Stopped today"</h2>
                    {stopped::by_kind(stopped::today(app))}
                    {stopped::more()}
                </section>
            }
            .into_any()
        });
        let who = if alone {
            "Every device in its network. This app talks to it directly, without an account and without a cloud, but it can’t see or stop anything else that the printer does."
        } else {
            "Only this app: for commands, files and the picture. The printer can answer it, but can’t start a conversation with anything."
        };
        view! {
            {stopped}
            <section class="stack g4 who">
                <h2 class="t2">"Who can reach the printer"</h2>
                <p>{who}</p>
            </section>
        }
        .into_any()
    })
}

fn detail(app: App, last: Signal<Route>, off: Signal<bool>, diary: Diary) -> AnyView {
    let shown = memo(move || {
        if last.with(|route| *route == Route::Stopped) {
            Right::Stopped
        } else if !app.wide.get() {
            Right::Nothing
        } else if off.get() {
            Right::Alarm
        } else {
            Right::Today
        }
    });
    let away = memo(move || shown.get() != Right::Stopped);
    let page = each(shown, move |shown| match shown {
        Right::Nothing => ().into_any(),
        Right::Stopped => stopped::page(app),
        Right::Today => view! {
            <header class="bar"><h2 class="t2">"Today"</h2>{print_link(app, "")}</header>
            <div class="body log">{diary.view()}</div>
        }
        .into_any(),
        Right::Alarm => view! {
            <header class="bar"><span></span>{alarm::state()}</header>
            <div class="body log">{alarm::page(app)}</div>
        }
        .into_any(),
    });
    detail_pane(
        away,
        move || shown.track(),
        move |pane| diary.scrolled(pane),
        page,
    )
}
