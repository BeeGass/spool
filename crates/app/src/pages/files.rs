//! The Files tab: what can be printed, what was filmed, and how more gets here.

use leptos::prelude::*;
use spool_core::route::{Route, Tab};
use spool_core::texts;
use spool_core::view::{FileId, Sliced};
use spool_core::words;

use crate::borrowed::lower;
use crate::parts::{
    blank, dab, detail_pane, each, icon, icon_as, key, lazy_picture, lines, page_segments, picture,
    title_bar, when,
};
use crate::signals::{Kept, Node, RwSignal, Signal, effect, memo, memo_after};
use crate::state::App;

use super::timelapses::{self, Reel};
use super::{add, start};

/// So many rows fit on any screen. Their pictures are there before the tab is opened, the others are loaded
/// when they come into sight.
const IN_SIGHT: usize = 8;

/// What the page of one thing is about. Unfolded it is the right half.
#[derive(Clone, Debug, PartialEq)]
enum Item {
    /// The list has not arrived yet.
    Nothing,
    FirstFile,
    File(FileId),
    Timelapse,
}

pub fn page(app: App) -> AnyView {
    let last = app.last_in(Tab::Files);
    let films =
        memo(move || last.with(|route| matches!(route, Route::Timelapses | Route::Timelapse(_))));
    let shown = shown(app, last);
    let reel = Reel::new(app, last);
    let adds = memo(move || last.with(|route| *route == Route::AddFile));
    view! {
        {list(app, last, films, shown, reel)}
        {detail(app, last, films, shown, reel)}
        {when(adds, move || add::page(app))}
    }
    .into_any()
}

/// The file on the right half, or on the page of its own. Unfolded that is the newest one until another is
/// chosen. It stays when a newer one arrives: the key that starts a print must not change its meaning just
/// when a finger comes down on it.
fn shown(app: App, last: Signal<Route>) -> Signal<Option<FileId>> {
    let on = app.is_on(Tab::Files);
    memo_after(move |before: Option<&Option<FileId>>| {
        if let Route::File(id) | Route::Spools(id) = last.get() {
            return Some(id);
        }
        let stays = on.get() && app.wide.get();
        app.files.with(|files| {
            let files = files.as_deref()?;
            let before = before
                .and_then(Option::as_ref)
                .filter(|id| stays && files.iter().any(|file| file.id == **id));
            before.or(files.first().map(|file| &file.id)).cloned()
        })
    })
}

fn list(
    app: App,
    last: Signal<Route>,
    films: Signal<bool>,
    shown: Signal<Option<FileId>>,
    reel: Reel,
) -> AnyView {
    let away = memo(move || {
        last.with(|route| matches!(route, Route::File(_) | Route::Spools(_) | Route::AddFile))
    });
    let none = memo(move || {
        app.files
            .with(|files| files.as_deref().is_some_and(Vec::is_empty))
    });
    let some = memo(move || !none.get());
    let add = when(some, move || {
        key(app, "Add")
            .sign("plus")
            .class("short")
            .to(Route::AddFile)
            .view()
    });
    let no_films = memo(move || !films.get());
    // Both lists are in the same pane, and each stays where it was scrolled to.
    let pane = Node::new();
    let tops = Kept::new([0, 0]);
    let scrolled = move || {
        if let Some(pane) = pane.get_untracked() {
            tops.with(|tops| tops[usize::from(films.get_untracked())] = pane.scroll_top());
        }
    };
    effect(move || {
        let top = tops.with(|tops| tops[usize::from(films.get())]);
        request_animation_frame(move || {
            if let Some(pane) = pane.get_untracked() {
                pane.set_scroll_top(top);
            }
        });
    });
    view! {
        <div class="pane list" data-away=away node_ref=pane on:scroll=move |_| scrolled()>
            {title_bar("Files", add)}
            <div class="body">
                {page_segments("Files", vec![("Prints", Route::Files), ("Timelapses", Route::Timelapses)], app)}
                <div class="fills" hidden=films>
                    {each(none, move |none| if none { first_day(app) } else { prints(app, shown) })}
                </div>
                <div class="fills" hidden=no_films>{timelapses::list(reel)}</div>
            </div>
        </div>
    }
    .into_any()
}

fn detail(
    app: App,
    last: Signal<Route>,
    films: Signal<bool>,
    shown: Signal<Option<FileId>>,
    reel: Reel,
) -> AnyView {
    let item = memo(move || {
        if films.get() {
            // The folded phone has the player above the list.
            return if app.wide.get() {
                Item::Timelapse
            } else {
                Item::Nothing
            };
        }
        match shown.get() {
            Some(id) => Item::File(id),
            None if app.files.with(Option::is_some) => Item::FirstFile,
            None => Item::Nothing,
        }
    });
    let spools = memo(move || last.with(|route| matches!(route, Route::Spools(_))));
    let away = memo(move || last.with(|route| !matches!(route, Route::File(_) | Route::Spools(_))));
    let another = move || {
        item.track();
        spools.track();
    };
    let page = each(item, move |item| match item {
        Item::Nothing => ().into_any(),
        Item::FirstFile => first_file(app),
        Item::File(id) => start::page(app, id, spools),
        Item::Timelapse => timelapses::detail(reel),
    });
    detail_pane(away, another, |_| (), page)
}

/// Whether a name has every word that was typed, in any order.
fn finds(name: &str, typed: &str) -> bool {
    let name = lower(name);
    lower(typed)
        .split_whitespace()
        .all(|word| name.contains(word))
}

fn prints(app: App, shown: Signal<Option<FileId>>) -> AnyView {
    let typed = RwSignal::new(String::new());
    let on = app.is_on(Tab::Files);
    effect(move || {
        // A search is over when somebody goes to do something else.
        if !on.get() && typed.with_untracked(|typed| !typed.is_empty()) {
            typed.set(String::new());
        }
    });
    let files = memo(move || {
        app.files
            .with(|files| files.as_deref().cloned().unwrap_or_default())
    });
    let nothing = memo(move || {
        typed.with(|typed| {
            let found = files.with(|files| files.iter().any(|file| finds(&file.name, typed)));
            (!found && !typed.is_empty()).then(|| format!("No file is called “{}”", typed.trim()))
        })
    });
    let found = memo(move || nothing.with(Option::is_none));
    let nothing = memo(move || nothing.get().unwrap_or_default());
    view! {
        <div class="stack g12">
            {search(typed)}
            <div class="files">
                {lines(files, move |file, at| row(app, &file, at, shown, typed))}
            </div>
            <p class="p" hidden=found>{nothing}</p>
        </div>
        <p class="hint s">
            {icon("laptop")}
            <span>"In OrcaSlicer on the laptop, press Upload. The file shows up here."</span>
        </p>
    }
    .into_any()
}

fn search(typed: RwSignal<String>) -> AnyView {
    let empty = memo(move || typed.with(String::is_empty));
    let place = Node::new();
    view! {
        <label class="search">
            {icon_as("search", "i i20")}
            <input
                type="search"
                node_ref=place
                aria-label="Search by name"
                placeholder="Search"
                enterkeyhint="search"
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                prop:value=typed.read_only().live()
                on:input=move |event| typed.set(event_target_value(&event))
                on:keydown=move |event| {
                    // The results are there already. What is left to do is to put the keyboard away.
                    if event.key() == "Enter" && let Some(place) = place.get_untracked() {
                        let gone = place.blur();
                        debug_assert!(gone.is_ok());
                    }
                }
            />
            <button class="touch" type="button" aria-label="Clear the search" hidden=empty
                on:click=move |_| typed.set(String::new())>{icon_as("close", "i i20")}</button>
        </label>
    }
    .into_any()
}

fn row(
    app: App,
    file: &Sliced,
    at: usize,
    shown: Signal<Option<FileId>>,
    typed: RwSignal<String>,
) -> AnyView {
    let id = file.id.clone();
    // Folded, the page of a file takes the place of the list.
    let is = memo(move || {
        let is = app.wide.get() && shown.with(|shown| shown.as_ref() == Some(&id));
        is.then_some("true")
    });
    let name = file.name.clone();
    let out = memo(move || !typed.with(|typed| finds(&name, typed)));
    let (fresh, arrived) = (file.fresh, file.arrived);
    let day = memo(move || {
        if fresh {
            "New".to_owned()
        } else {
            crate::when::short_day(arrived, app.now.get())
        }
    });
    let costs = format!("{}, {} g", words::duration(file.minutes), file.grams());
    let colours: Vec<AnyView> = file
        .filaments
        .iter()
        .take(4)
        .map(|need| dab(need.colour))
        .collect();
    let plate = plate(&file.id);
    let plate = if at < IN_SIGHT {
        picture(plate, "")
    } else {
        lazy_picture(plate)
    };
    view! {
        <a class="file line" href=Route::File(file.id.clone()).path() data-id=file.id.0.clone()
            aria-current=is hidden=out>
            <span class="tile">{plate}</span>
            <span class="grow stack">
                <span class="apart base">
                    <span class="name cut">{file.name.clone()}</span>
                    <span class="when" data-new=fresh>{day}</span>
                </span>
                <span class="s cut">{costs}</span>
                <span class="of">{colours}<span class="cut">{texts::filaments(file)}</span></span>
            </span>
        </a>
    }
    .into_any()
}

/// The slicer's picture of a file.
pub fn plate(id: &FileId) -> String {
    format!("/app/files/{}/plate.png", id.0)
}

/// Nothing was ever sent here, so the page says how to.
fn first_day(app: App) -> AnyView {
    view! {
        <div class="stack g6">
            <h2 class="t1">"No files yet"</h2>
            <p class="p">"What you send to the printer shows up here, newest first."</p>
        </div>
        <div class="stack g14">{add::choose_key(app)}{add::sharing()}</div>
        <div class="folded">{add::laptop(app)}</div>
    }
    .into_any()
}

/// The right half on the same day.
fn first_file(app: App) -> AnyView {
    view! {
        {title_bar("Your first file", ().into_any())}
        <div class="body">
            {blank("files", "Nothing here yet", "The newest file shows here, with its picture")}
            {add::laptop(app)}
            {add::waits()}
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_finds_every_word_in_any_order() {
        assert!(finds("hinge-bracket", "Brack"));
        assert!(finds("hinge-bracket", "bracket hinge"));
        assert!(!finds("hinge-bracket", "hinge vase"));
        assert!(finds("cable-clip ×6", "  "), "nothing was typed yet");
    }
}
