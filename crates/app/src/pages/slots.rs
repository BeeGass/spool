//! The four slots of the AMS, the way one looks into it: how far each spool is still full, in its own
//! colour.

use std::sync::Arc;

use leptos::prelude::*;
use spool_core::materials;
use spool_core::texts;
use spool_core::tint::Rgb;
use spool_core::view::{Screen, Source, Spool, View};

use crate::parts::yes_or_no;
use crate::signals::{Signal, memo};
use crate::state::App;

/// What happens when a slot is touched.
pub type Pick = Arc<dyn Fn(u8) + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq)]
struct Slot {
    /// How far the colour reaches up, 0 to 100.
    full: u8,
    colour: Option<Rgb>,
    /// There is a spool, and nobody knows how much is on it. Its colour is hatched then.
    guess: bool,
    empty: bool,
    percent: String,
    name: String,
    aloud: String,
}

/// `PLA Basic`, or without a chip `PETG`. The colour is there to see.
fn short_name(spool: &Spool) -> String {
    match &spool.name {
        Some(name) => name.clone(),
        None if spool.kind.is_empty() => "No chip".to_owned(),
        None => materials::said(&spool.kind).to_owned(),
    }
}

fn look_into(view: &View, slot: u8) -> Slot {
    let source = Source::Slot(slot);
    if let Some(spool) = view.spool(source) {
        let percent = spool.percent();
        let left = percent.map_or_else(
            || "nobody knows how much is left".to_owned(),
            |percent| format!("{percent} percent left"),
        );
        return Slot {
            full: percent.unwrap_or(100),
            colour: spool.colour,
            guess: percent.is_none(),
            empty: false,
            percent: percent.map_or_else(|| "?".to_owned(), |percent| format!("{percent}%")),
            name: short_name(spool),
            aloud: format!("Slot {slot}, {}, {left}", texts::spool_name(spool)),
        };
    }
    // The spool that has just run out is missed: its place says what has to come back.
    if let Screen::RanOut { from, wants, .. } = &view.screen
        && *from == source
    {
        let kind = wants.as_ref().map(|wants| materials::said(&wants.kind));
        return Slot {
            percent: "0%".to_owned(),
            name: kind.unwrap_or("Empty").to_owned(),
            aloud: format!("Slot {slot}, ran out"),
            ..Slot::default()
        };
    }
    Slot {
        empty: true,
        name: "Empty".to_owned(),
        aloud: format!("Slot {slot}, empty"),
        ..Slot::default()
    }
}

/// All four in a row. The marked one has the ring.
pub fn slots(app: App, marked: Signal<Option<u8>>, pick: Option<Pick>) -> AnyView {
    let slots: Vec<AnyView> = (1..=4)
        .map(|slot| one(app, slot, marked, pick.clone()))
        .collect();
    view! { <div class="slots">{slots}</div> }.into_any()
}

fn one(app: App, slot: u8, marked: Signal<Option<u8>>, pick: Option<Pick>) -> AnyView {
    let seen = app.see(move |view| look_into(view, slot));
    let text = move |pick: fn(&Slot) -> &str| memo(move || seen.with(|slot| pick(slot).to_owned()));
    let height = memo(move || format!("translateY({}%)", seen.with(|slot| 100 - slot.full)));
    let colour = memo(move || {
        let colour = seen.with(|slot| slot.colour);
        colour.map_or_else(String::new, |colour| colour.to_string())
    });
    let known = memo(move || !seen.with(|slot| slot.guess));
    let empty = memo(move || seen.with(|slot| slot.empty));
    let inside = view! {
        <span class="well">
            <span class="fill" style:transform=height.live() style:background-color=colour.live()></span>
            <span class="guess" hidden=known></span>
            <span class="ring"></span>
        </span>
        <span class="under n">
            <span>{slot}</span>
            <span class="lcd">{text(|slot| &slot.percent)}</span>
        </span>
        <span class="name cut">{text(|slot| &slot.name)}</span>
    }
    .into_any();
    let aloud = text(|slot| &slot.aloud);
    let is = memo(move || marked.get() == Some(slot));
    match pick {
        Some(pick) => {
            let pressed = yes_or_no(is);
            view! {
                <button class="slot" type="button" data-empty=empty aria-pressed=pressed aria-label=aloud
                    on:click=move |_| pick(slot)>{inside}</button>
            }
            .into_any()
        }
        None => {
            let current = memo(move || is.get().then_some("true"));
            view! {
                <div class="slot" role="img" data-empty=empty aria-current=current aria-label=aloud>{inside}</div>
            }
            .into_any()
        }
    }
}

#[cfg(test)]
mod tests {
    use spool_core::time::Timestamp;
    use spool_core::view::{Ams, Filament, Message, Side};

    use super::*;

    fn with(spools: [Option<Spool>; 4]) -> View {
        View {
            ams: Some(Ams {
                side: Side::Left,
                slots: spools,
                humidity: None,
                warmth: None,
                drying: None,
            }),
            ..View::default()
        }
    }

    #[test]
    fn a_spool_of_unknown_weight_is_hatched_and_not_called_full() {
        let spool = Spool {
            kind: "PETG".into(),
            colour: Rgb::parse("#3468B2"),
            ..Spool::default()
        };
        let slot = look_into(&with([None, None, Some(spool), None]), 3);
        assert!(slot.guess && !slot.empty);
        assert_eq!((slot.percent.as_str(), slot.name.as_str()), ("?", "PETG"));
    }

    #[test]
    fn a_slot_that_ran_out_says_what_was_in_it() {
        let mut view = with([None, None, None, None]);
        assert_eq!(look_into(&view, 3).name, "Empty");
        view.screen = Screen::RanOut {
            from: Source::Slot(3),
            wants: Some(Filament {
                kind: "PETG".into(),
                colour: None,
            }),
            message: Message {
                code: "0700 8011".into(),
                text: None,
            },
            since: Timestamp(0),
        };
        let slot = look_into(&view, 3);
        assert_eq!((slot.percent.as_str(), slot.name.as_str()), ("0%", "PETG"));
        assert!(!slot.empty);
        assert!(look_into(&view, 4).empty);
    }
}
