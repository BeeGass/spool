//! The print waits for somebody: the printer has seen something, or a spool is empty.

use leptos::prelude::*;
use spool_core::materials;
use spool_core::route::Route;
use spool_core::texts;
use spool_core::view::{Do, Filament, Job, Message, Screen, Source, View};
use spool_core::words;

use crate::pages::slots::slots;
use crate::parts::{do_key, key, light_key, message, option_key, steps, when};
use crate::signals::{Signal, memo};
use crate::state::App;

use super::display::Tell;
use super::job::{go_on, layers, stop, trouble, trouble_notice};
use super::{band, state};

/// The parts of a plate that are still being printed.
fn still_there(job: &Job) -> usize {
    job.parts.len().saturating_sub(job.skipped.len())
}

/// What the printer itself says about the pause.
fn said(app: App) -> Signal<Option<Message>> {
    app.see(|view| match &view.screen {
        Screen::NeedsLook { message, .. } | Screen::RanOut { message, .. } => Some(message.clone()),
        _ => None,
    })
}

pub fn look(app: App) -> AnyView {
    let said = said(app);
    let words = app.see(|view| {
        let job = view.job.as_ref();
        let code = match &view.screen {
            Screen::NeedsLook { message, .. } => message.code.as_str(),
            _ => "",
        };
        let look = texts::look(
            code,
            job.and_then(|job| job.layer),
            job.map_or(0, |job| job.parts.len()),
        );
        (look.title, look.sentence)
    });
    let trouble = trouble(app);
    let fine = memo(move || trouble.with(Option::is_none));
    let failed = memo(move || !fine.get());
    let parts = app.see(|view| view.job.as_ref().map_or(0, still_there));
    let several = memo(move || parts.get() > 1);
    // With several parts there is one more key, and the layers would push the message off the page.
    let gauge = memo(move || fine.get() && !several.get());
    let from = app.see(|view| match view.job.as_ref().and_then(|job| job.layer) {
        Some(layer) => format!("Carries on from layer {layer}"),
        None => "Carries on where it stopped".to_owned(),
    });
    let others = memo(move || match parts.get().saturating_sub(1) {
        1 => "The other one is finished".to_owned(),
        others => format!("The other {} are finished", words::number(others)),
    });
    let full = key(app, "Full picture")
        .sign("full")
        .class("quiet")
        .to(Route::Picture)
        .view();
    view! {
        <div class="story">
            <div class="left">
                <div class="text">
                    <h1 class="t1">{move || words.get().0}</h1>
                    <p class="p">{move || words.get().1}</p>
                </div>
                {when(gauge, move || {
                    view! { <div class="folded">{layers(app, false)}</div> }.into_any()
                })}
                {when(failed, move || trouble_notice(trouble))}
                {message(said)}
            </div>
            <div class="right">
                <div class="choices">
                    {option_key(do_key(app, "It looks fine, resume", |_| Do::Resume), "play", from)}
                    {when(several, move || {
                        option_key(key(app, "Skip a part").to(Route::Parts), "close", others)
                    })}
                    {option_key(stop(app, "Stop the print"), "stop", "It can’t be continued later")}
                </div>
                <div class="beside standing">{band(app)}{light_key(app).view()}</div>
                <div class="keys unfolded lying">{light_key(app).view()}{full}</div>
            </div>
        </div>
    }
    .into_any()
}

/// `a blue PETG spool`, `an orange PLA spool`, or what can be said when nobody knows what was on it.
fn new_spool(wants: Option<&Filament>) -> String {
    let Some(wants) = wants else {
        return "a new spool of the same filament".to_owned();
    };
    let kind = materials::said(&wants.kind);
    let name = match wants.colour {
        Some(colour) => format!("{} {kind}", colour.name()),
        None => kind.to_owned(),
    };
    let vowel = name.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']);
    format!("{} {name} spool", if vowel { "an" } else { "a" })
}

/// What has to be done, in the order in which it is done.
fn how(from: Source, wants: Option<&Filament>) -> [String; 3] {
    let spool = new_spool(wants);
    match from {
        Source::Slot(_) => [
            "Open the AMS and lift out the empty spool.".to_owned(),
            format!("Put in {spool}. Push the end in until the AMS pulls it."),
            "Close the lid. Resume lights up when the filament is in.".to_owned(),
        ],
        Source::Outside(_) => [
            "Take the empty spool off.".to_owned(),
            format!("Put on {spool}. Push the end in until it stops."),
            "Press Resume when the filament is in.".to_owned(),
        ],
    }
}

fn empty_spool(view: &View) -> Option<(Source, Option<Filament>)> {
    match &view.screen {
        Screen::RanOut { from, wants, .. } => Some((*from, wants.clone())),
        _ => None,
    }
}

pub fn ran_out(app: App, tell: Signal<Tell>) -> AnyView {
    let said = said(app);
    let empty = app.see(empty_spool);
    let title = app.see(|view| {
        empty_spool(view).map_or_else(String::new, |(from, _)| {
            format!("{} ran out", texts::place_of(from))
        })
    });
    let sentence = app.see(|view| {
        let Some(job) = &view.job else {
            return String::new();
        };
        let place = match (job.layer, job.layers) {
            (Some(layer), Some(layers)) => format!(" at layer {layer} of {layers}"),
            _ => String::new(),
        };
        format!(
            "{} stopped{place}. It carries on from there once new filament is in.",
            job.name
        )
    });
    let marked = memo(move || match empty.get() {
        Some((Source::Slot(slot), _)) => Some(slot),
        _ => None,
    });
    let step = move |at: usize| {
        memo(move || {
            empty.with(|empty| {
                empty
                    .as_ref()
                    .map(|(from, wants)| how(*from, wants.as_ref())[at].clone())
                    .unwrap_or_default()
            })
        })
    };
    let since = memo(move || tell.with(|tell| tell.since.clone()));
    let trouble = trouble(app);
    let failed = memo(move || trouble.with(Option::is_some));
    view! {
        <div class="story">
            <div class="left">
                <div class="text lying">
                    <div class="apart unfolded">{state(app)}<span class="s">{since}</span></div>
                    <h1 class="t1">{title}</h1>
                    <p class="p">{sentence}</p>
                </div>
                <div class="screen slots-only">{slots(app, marked, None)}</div>
                {message(said)}
            </div>
            <div class="right">
                <div class="how">
                    <h2 class="t2 unfolded">"Put in new filament"</h2>
                    {steps((0..3).map(step).collect())}
                    {when(failed, move || trouble_notice(trouble))}
                </div>
                <div class="job-keys">
                    {go_on(app).view()}
                    {stop(app, "Stop").view()}
                    {light_key(app).class("light quiet spread standing").view()}
                </div>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use spool_core::tint::Rgb;

    use super::*;

    fn filament(kind: &str, colour: &str) -> Filament {
        Filament {
            kind: kind.into(),
            colour: Rgb::parse(colour),
        }
    }

    #[test]
    fn the_new_spool_is_named_as_one_would_ask_for_it() {
        let blue = filament("PETG", "#3468B2");
        assert_eq!(new_spool(Some(&blue)), "a blue PETG spool");
        let orange = filament("PLA", "#F2781E");
        assert_eq!(new_spool(Some(&orange)), "an orange PLA spool");
        let abs = filament("ABS", "");
        assert_eq!(new_spool(Some(&abs)), "an ABS spool");
        assert_eq!(new_spool(None), "a new spool of the same filament");
    }

    #[test]
    fn a_spool_outside_has_steps_of_its_own() {
        let blue = filament("PETG", "#3468B2");
        let [_, inside, _] = how(Source::Slot(3), Some(&blue));
        assert_eq!(
            inside,
            "Put in a blue PETG spool. Push the end in until the AMS pulls it."
        );
        let outside = how(Source::Outside(spool_core::view::Side::Right), None);
        assert!(outside.iter().all(|step| !step.contains("AMS")));
    }

    #[test]
    fn a_part_that_was_left_out_is_no_longer_counted() {
        let job = Job {
            parts: vec![1, 2, 3, 4, 5, 6],
            skipped: vec![4],
            ..Job::default()
        };
        assert_eq!(still_there(&job), 5);
    }
}
