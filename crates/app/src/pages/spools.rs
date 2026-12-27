//! Choosing the spools for a print: everything that can reach a nozzle, and whether it fits.

use leptos::prelude::*;
use spool_core::route::Route;
use spool_core::spools::{self, Fit, Offer};
use spool_core::texts::{self, Text, text};
use spool_core::view::{Need, Source};
use spool_core::words;

use crate::parts::{back_bar, each, key, swatch, yes_or_no};
use crate::signals::{RwSignal, Signal, memo};
use crate::state::App;

use super::start::{Plan, what_it_needs};

pub fn page(plan: Plan) -> AnyView {
    let app = plan.app;
    let Some(file) = plan.file.get_untracked() else {
        return ().into_any();
    };
    // It counts only when Use these is pressed. The arrow leaves everything as it was.
    let chosen = RwSignal::new(plan.spools.get_untracked());
    let groups: Vec<AnyView> = file
        .filaments
        .iter()
        .enumerate()
        .map(|(at, need)| group(app, need, at, chosen))
        .collect();
    let id = file.id.clone();
    view! {
        {back_bar(app, format!("Spools for {}", file.name), ().into_any())}
        <div class="body">
            <div class="stack groups">{groups}</div>
            {key(app, "Use these").main().class("big").on(move || {
                plan.chosen.set(chosen.get_untracked());
                app.go(Route::File(id.clone()));
            }).view()}
        </div>
    }
    .into_any()
}

/// One filament of the file, with every spool that could be used for it.
fn group(app: App, need: &Need, at: usize, chosen: RwSignal<Vec<Option<Source>>>) -> AnyView {
    let title = words::sentence(&format!("{} nozzle", need.side.name()));
    let needs = format!("Needs {}", what_it_needs(need));
    let offers = {
        let need = need.clone();
        app.see(move |view| spools::offers(view, &need))
    };
    let kind = spool_core::materials::said(&need.kind).to_owned();
    view! {
        <section>
            <h2 class="t2">{title}</h2>
            <p class="s">{needs}</p>
            {each(offers, move |offers| {
                let rows: Vec<AnyView> =
                    offers.into_iter().map(|offer| row(app, offer, at, chosen, &kind)).collect();
                view! { <div class="offers">{rows}</div> }.into_any()
            })}
        </section>
    }
    .into_any()
}

/// What is said about a spool below its name.
fn fits(offer: Offer) -> String {
    // The heading above says already which nozzle it is about.
    let place = match offer.source {
        Source::Slot(slot) => format!("Slot {slot}"),
        Source::Outside(_) => "Outside".to_owned(),
    };
    let how = match offer.fit {
        Fit::Matches => "matches the file",
        Fit::OtherColour => "another colour",
        Fit::WrongMaterial => "wrong material",
        Fit::Unknown => "not set yet",
        Fit::Empty => return words::source(offer.source),
    };
    format!("{place}, {how}")
}

/// Why this one cannot be chosen.
fn refusal(offer: Offer, needs: &str) -> Text {
    let place = texts::place_of(offer.source);
    match offer.fit {
        Fit::Empty => match offer.source {
            Source::Slot(_) => text(
                format!("{place} is empty"),
                "Push a filament end in until the AMS pulls it.",
            ),
            Source::Outside(side) => text(
                "There is no spool outside",
                format!(
                    "Set one for the {} nozzle on the Filament tab.",
                    side.name()
                ),
            ),
        },
        Fit::Unknown => text(
            "Nobody has said what this is",
            "Set its material on the Filament tab first.",
        ),
        Fit::WrongMaterial | Fit::Matches | Fit::OtherColour => text(
            "This is another material",
            format!("The file was sliced for {needs}. The heat would be wrong."),
        ),
    }
}

fn row(
    app: App,
    offer: Offer,
    at: usize,
    chosen: RwSignal<Vec<Option<Source>>>,
    needs: &str,
) -> AnyView {
    let source = offer.source;
    let (colour, name) = app.view.with_untracked(|view| {
        let spool = view.spool(source);
        let name = match (spool, source) {
            (Some(spool), _) => texts::spool_name(spool),
            (None, Source::Slot(_)) => "Empty".to_owned(),
            (None, Source::Outside(_)) => "No spool".to_owned(),
        };
        (spool.and_then(|spool| spool.colour), name)
    });
    let grams = match (offer.fit, offer.grams) {
        (Fit::Empty, _) => String::new(),
        (_, Some(grams)) => format!("{grams} g"),
        (_, None) => "not known".to_owned(),
    };
    let is = yes_or_no(memo(move || {
        chosen.with(|chosen| chosen.get(at).copied().flatten() == Some(source))
    }));
    let can = offer.fit.can_be_chosen();
    let needs = needs.to_owned();
    view! {
        <button class="choice list-line line" type="button" aria-pressed=is
            aria-disabled=(!can).then_some("true")
            on:click=move |_| {
                if can {
                    chosen.update(|chosen| {
                        if let Some(chosen) = chosen.get_mut(at) {
                            *chosen = Some(source);
                        }
                    });
                } else {
                    app.say_why(refusal(offer, &needs));
                }
            }
        >
            {swatch(Signal::stored(colour), "swatch")}
            <span class="grow stack">
                <span class="b cut">{name}</span>
                <span class="s cut">{fits(offer)}</span>
            </span>
            <span class="n s">{grams}</span>
            <span class="round" aria-hidden="true"></span>
        </button>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use spool_core::view::Side;

    use super::*;

    #[test]
    fn a_spool_is_named_by_its_place_and_by_how_it_fits() {
        let offer = |source, fit| Offer {
            source,
            fit,
            grams: None,
        };
        assert_eq!(
            fits(offer(Source::Slot(2), Fit::OtherColour)),
            "Slot 2, another colour"
        );
        assert_eq!(
            fits(offer(Source::Outside(Side::Right), Fit::Matches)),
            "Outside, matches the file"
        );
        assert_eq!(
            fits(offer(Source::Outside(Side::Left), Fit::Empty)),
            "Outside, on the left"
        );
    }
}
