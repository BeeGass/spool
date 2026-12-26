//! Filament on its way: into a nozzle, or back out of it. When the printer has a question about it, or
//! something is stuck, this page asks and says what to do.

use std::cmp::Ordering;

use leptos::prelude::*;
use spool_core::route::Route;
use spool_core::texts::{self, Text, text};
use spool_core::time::MINUTE;
use spool_core::tint::Rgb;
use spool_core::view::{Do, Hitch, LoadStep, Loading, Side, Source, View};
use spool_core::words;

use crate::camera::{self, Place};
use crate::parts::{back_bar, check, do_key, each, icon, message, print_link, when};
use crate::signals::{Signal, memo, memo_after};
use crate::state::App;

use super::slots::slots;

/// `Loading slot 1`, `Unloading slot 2`, `Loading, right nozzle`.
pub fn title(loading: &Loading) -> String {
    let verb = if loading.to.is_some() {
        "Loading"
    } else {
        "Unloading"
    };
    match loading.to.or(loading.from) {
        Some(Source::Slot(slot)) => format!("{verb} slot {slot}"),
        Some(Source::Outside(_)) | None => format!("{verb}, {} nozzle", loading.side.name()),
    }
}

/// The slot that gives the filament, or gets it back.
pub fn slot_on_its_way(loading: &Loading) -> Option<u8> {
    match loading.to.or(loading.from)? {
        Source::Slot(slot) => Some(slot),
        Source::Outside(_) => None,
    }
}

/// Whether somebody has to push the filament in by hand. Then the picture matters more than the slots.
pub fn is_by_hand(loading: &Loading) -> bool {
    slot_on_its_way(loading).is_none()
}

fn sentence(view: &View, loading: &Loading) -> String {
    let side = loading.side.name();
    let name = |source: Source| view.spool(source).map(texts::spool_name);
    match (loading.to, loading.from) {
        (Some(to @ Source::Slot(slot)), _) => {
            let new = name(to).unwrap_or_else(|| format!("slot {slot}"));
            format!(
                "The {side} nozzle changes to {new}. It takes about 2 minutes, and you can leave this page."
            )
        }
        (Some(to @ Source::Outside(_)), _) => match name(to) {
            Some(name) => format!("{name}, from the spool outside."),
            None => format!("From the spool outside, into the {side} nozzle."),
        },
        (None, Some(Source::Slot(slot))) => format!(
            "The filament in the {side} nozzle goes back to slot {slot}. It takes about a minute, and you can leave this page."
        ),
        (None, _) => {
            format!("The filament comes out of the {side} nozzle. Then you can take the spool off.")
        }
    }
}

/// One line of what has to happen.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Mark {
    is: &'static str,
    title: String,
    small: String,
}

/// `White filament`, or only `The filament` when nobody knows its colour.
fn called(view: &View, source: Source) -> String {
    let colour = view.spool(source).and_then(|spool| spool.colour);
    match colour.map(Rgb::name) {
        Some(colour) => words::sentence(&format!("{colour} filament")),
        None => "The filament".to_owned(),
    }
}

fn marks(view: &View, loading: &Loading) -> Vec<Mark> {
    let side = loading.side.name();
    let asks = question(loading);
    // Between the filament that was pushed in and the clean nozzle, somebody has to look.
    let waits = asks == Some(Question::CameOut);
    let is = |step: LoadStep| match loading.step.cmp(&step) {
        _ if waits => "done",
        Ordering::Greater => "done",
        Ordering::Equal if loading.hitch == Some(Hitch::Stuck) => "wrong",
        Ordering::Equal => "now",
        Ordering::Less => "open",
    };
    // What it is called while it happens, and before and after that.
    let mark = |step, during: String, small: String, otherwise: String| {
        let is = is(step);
        let under_way = matches!(is, "now" | "wrong");
        Mark {
            is,
            title: if under_way { during } else { otherwise },
            small: if under_way { small } else { String::new() },
        }
    };
    let warmth = view.heat.nozzle(loading.side);
    let target = warmth.target.filter(|&target| target > 0);
    let warms = match (warmth.now, target) {
        (Some(now), Some(target)) => format!("{now} of {target}°"),
        _ => String::new(),
    };
    let mut heating = mark(
        LoadStep::Heating,
        format!("Heating the {side} nozzle"),
        warms,
        format!("{} nozzle hot", words::sentence(side)),
    );
    if let ("done", Some(_)) = (heating.is, target) {
        heating.small = words::degrees(target);
    }
    let mut marks = vec![heating];
    if let Some(from) = loading.from {
        let name = called(view, from);
        let back = match from {
            Source::Slot(slot) => format!("From the {side} nozzle to slot {slot}"),
            Source::Outside(_) => format!("Out of the {side} nozzle"),
        };
        marks.push(mark(
            LoadStep::PullingBack,
            format!("{name} going back"),
            back,
            format!("{name} pulled back"),
        ));
    }
    match loading.to {
        Some(to @ Source::Slot(slot)) => {
            let name = called(view, to);
            marks.push(mark(
                LoadStep::GoingIn,
                format!("{name} going in"),
                format!("Slot {slot} to the {side} nozzle"),
                format!("{name} in the nozzle"),
            ));
        }
        Some(Source::Outside(_)) => marks.push(mark(
            LoadStep::GoingIn,
            "Push the filament in until it stops".to_owned(),
            format!("Into the tube of the {side} nozzle"),
            "Filament pushed in until it stopped".to_owned(),
        )),
        None => return marks,
    }
    marks.push(if waits {
        Mark {
            is: "now",
            title: "Waiting for you".to_owned(),
            small: String::new(),
        }
    } else {
        mark(
            LoadStep::Rinsing,
            "Rinsing the nozzle".to_owned(),
            String::new(),
            "Nozzle rinsed".to_owned(),
        )
    });
    marks
}

/// What the printer needs from somebody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Question {
    /// Push the filament in.
    IsIn,
    /// Look whether it comes out of the nozzle.
    CameOut,
    /// Free it. The printer has said so itself.
    Stuck,
    /// Nothing has moved for minutes.
    Still,
}

fn question(loading: &Loading) -> Option<Question> {
    Some(match loading.hitch? {
        Hitch::Asks if loading.asks_for_filament() => Question::IsIn,
        Hitch::Asks => Question::CameOut,
        Hitch::Stuck if loading.message.is_some() => Question::Stuck,
        Hitch::Stuck => Question::Still,
    })
}

pub fn page(app: App) -> AnyView {
    // Until the page closes, the last thing that was known about it stays.
    let loading = memo_after(move |before: Option<&Option<Loading>>| {
        app.view
            .with(|view| view.loading.clone())
            .or_else(|| before.cloned().flatten())
    });
    let look = move |look: fn(&View, &Loading) -> String| {
        memo(move || {
            loading.with(|loading| {
                loading
                    .as_ref()
                    .map(|loading| app.view.with(|view| look(view, loading)))
                    .unwrap_or_default()
            })
        })
    };
    let by_hand = memo(move || loading.with(|loading| loading.as_ref().is_some_and(is_by_hand)));
    let slot = memo(move || loading.with(|loading| slot_on_its_way(loading.as_ref()?)));
    let marks = memo(move || {
        loading
            .with(|loading| {
                let loading = loading.as_ref()?;
                Some(app.view.with(|view| marks(view, loading)))
            })
            .unwrap_or_default()
    });
    let many = memo(move || marks.with(Vec::len));
    let mark = move |at: usize, pick: fn(&Mark) -> String| {
        memo(move || marks.with(|marks| marks.get(at).map(pick).unwrap_or_default()))
    };
    let lines = each(many, move |many| {
        let lines: Vec<AnyView> = (0..many)
            .map(|at| {
                let is =
                    memo(move || marks.with(|marks| marks.get(at).map_or("open", |mark| mark.is)));
                check(
                    is,
                    mark(at, |mark| mark.title.clone()),
                    mark(at, |mark| mark.small.clone()),
                )
            })
            .collect();
        lines.into_any()
    });
    let question = memo(move || loading.with(|loading| question(loading.as_ref()?)));
    let said = memo(move || loading.with(|loading| loading.as_ref()?.message.clone()));
    let quiet = memo(move || question.get().is_none());
    // The folded phone has no room for both.
    let no_slots = memo(move || by_hand.get());
    let no_picture = memo(move || !app.wide.get() && !by_hand.get());
    let larger = view! {
        <a class="touch wide" href=Route::Picture.path() aria-label="Full picture">{icon("full")}</a>
    }
    .into_any();
    view! {
        {back_bar(app, look(|_, loading| title(loading)), print_link(app, "unfolded"))}
        <div class="body way" data-by-hand=by_hand>
            <p class="p">{look(sentence)}</p>
            <div class="screen slots-only folded" hidden=no_slots>{slots(app, slot, None)}</div>
            <div class="screen look" hidden=no_picture>{camera::lens(app, Place::Loading, "", larger)}</div>
            <div class="marks" role="list">{lines}</div>
            {when(quiet, || {
                view! {
                    <p class="s note">"If it gets stuck, the printer stops and this page tells you what to do."</p>
                }
                .into_any()
            })}
            {each(question, move |question| match question {
                Some(question) => ask(app, question, loading, message(said)),
                None => ().into_any(),
            })}
        </div>
    }
    .into_any()
}

fn ask(
    app: App,
    question: Question,
    loading: Signal<Option<Loading>>,
    message: AnyView,
) -> AnyView {
    let side = loading.with_untracked(|loading| {
        loading
            .as_ref()
            .map_or(Side::Left, |loading| loading.side)
            .name()
    });
    let asked: Text = match question {
        Question::CameOut => text(
            "Is filament coming out?",
            format!(
                "Look at the {side} nozzle. If nothing comes, push the filament in a little and try again."
            ),
        ),
        Question::IsIn => text(
            "Is the filament in?",
            format!("Push it into the tube of the {side} nozzle until it goes no further."),
        ),
        Question::Stuck => text(
            "The filament is stuck",
            "Free the spool, then press Try again.",
        ),
        Question::Still => text(
            "Nothing moves any more",
            "For 5 minutes nothing has happened. Free the spool, then press Try again.",
        ),
    };
    let answer =
        move |words: &'static str, yes: bool| do_key(app, words, move |_| Do::CameOut { yes });
    let again = || answer("Try again", false).sign("retry");
    let keys = match question {
        Question::CameOut => view! {
            <div class="answers">
                {answer("Yes, it came out", true).sign("check").main().class("big").view()}
                {again().view()}
            </div>
        }
        .into_any(),
        // The printer goes on by itself from there.
        Question::IsIn => answer("It goes no further", false)
            .sign("check")
            .main()
            .class("big")
            .view(),
        Question::Stuck | Question::Still => again().main().class("big").view(),
    };
    view! {
        <div class="stack g4" role="alert">
            <h2 class="t1">{asked.title}</h2>
            <p class="p">{asked.detail}</p>
        </div>
        {keys}
        {message}
    }
    .into_any()
}

/// What is said when filament has arrived, or is out again. Only for somebody who has seen it on its way, and
/// not for what happened while the phone was in a pocket.
pub fn is_over(before: &View, now: &View) -> Option<Text> {
    let loading = before.loading.as_ref()?;
    let seen = now.at.0 - before.at.0 < MINUTE as i64;
    if !seen || now.loading.is_some() || !now.answers() || now.is_printing() {
        return None;
    }
    let side = loading.side.name();
    let nozzle = now.nozzles.get(loading.side);
    let Some(to) = loading.to else {
        let title = match loading.from {
            Some(Source::Slot(slot)) => format!("Slot {slot} is unloaded"),
            Some(Source::Outside(_)) | None => "The filament is out".to_owned(),
        };
        return (!nozzle.has_filament())
            .then(|| text(title, format!("The {side} nozzle is empty now.")));
    };
    if nozzle.holds != Some(to) {
        return None;
    }
    let name = now
        .spool(to)
        .map_or_else(|| "The filament".to_owned(), texts::spool_name);
    let title = match to {
        Source::Slot(slot) => format!("Slot {slot} is loaded"),
        Source::Outside(_) => "The spool outside is loaded".to_owned(),
    };
    Some(text(title, format!("{name} is in the {side} nozzle now.")))
}

#[cfg(test)]
mod tests {
    use spool_core::time::Timestamp;
    use spool_core::view::{Ams, Message, Spool, Warmth};

    use super::*;

    fn spool(name: &str, colour: &str) -> Spool {
        Spool {
            kind: "PLA".into(),
            name: Some(name.into()),
            colour: Rgb::parse(colour),
            chip: true,
            ..Spool::default()
        }
    }

    fn view(loading: Option<Loading>) -> View {
        let mut view = View {
            at: Timestamp(1_000_000),
            ams: Some(Ams {
                side: Side::Left,
                slots: [
                    Some(spool("PLA Basic", "#161616")),
                    Some(spool("PLA Matte", "#F5F4F0")),
                    None,
                    None,
                ],
                humidity: None,
                warmth: None,
                drying: None,
            }),
            loading,
            ..View::default()
        };
        view.heat.left = Warmth {
            now: Some(142),
            target: Some(220),
        };
        view
    }

    fn black(step: LoadStep) -> Loading {
        Loading {
            to: Some(Source::Slot(1)),
            from: Some(Source::Slot(2)),
            side: Side::Left,
            step,
            hitch: None,
            message: None,
        }
    }

    fn outside(code: &str) -> Loading {
        Loading {
            to: Some(Source::Outside(Side::Right)),
            from: None,
            side: Side::Right,
            step: LoadStep::GoingIn,
            hitch: Some(Hitch::Asks),
            message: Some(Message {
                code: code.into(),
                text: None,
            }),
        }
    }

    fn read(loading: &Loading) -> Vec<(&'static str, String, String)> {
        let view = view(Some(loading.clone()));
        marks(&view, loading)
            .into_iter()
            .map(|mark| (mark.is, mark.title, mark.small))
            .collect()
    }

    fn line(is: &'static str, title: &str, small: &str) -> (&'static str, String, String) {
        (is, title.to_owned(), small.to_owned())
    }

    #[test]
    fn every_line_says_what_happens_now_and_what_has_happened() {
        assert_eq!(
            read(&black(LoadStep::Heating))[0],
            line("now", "Heating the left nozzle", "142 of 220°")
        );
        assert_eq!(
            read(&black(LoadStep::GoingIn)),
            [
                line("done", "Left nozzle hot", "220°"),
                line("done", "White filament pulled back", ""),
                line(
                    "now",
                    "Black filament going in",
                    "Slot 1 to the left nozzle"
                ),
                line("open", "Nozzle rinsed", ""),
            ]
        );
    }

    #[test]
    fn unloading_ends_when_the_filament_is_back() {
        let back = Loading {
            to: None,
            ..black(LoadStep::PullingBack)
        };
        assert_eq!(title(&back), "Unloading slot 2");
        assert_eq!(
            read(&back),
            [
                line("done", "Left nozzle hot", "220°"),
                line(
                    "now",
                    "White filament going back",
                    "From the left nozzle to slot 2"
                ),
            ]
        );
    }

    #[test]
    fn the_printers_question_comes_after_everything_that_was_done() {
        let asks = outside("07FF 8007");
        assert_eq!(title(&asks), "Loading, right nozzle");
        assert_eq!(question(&asks), Some(Question::CameOut));
        assert_eq!(
            read(&asks),
            [
                line("done", "Right nozzle hot", ""),
                line("done", "Filament pushed in until it stopped", ""),
                line("now", "Waiting for you", ""),
            ]
        );
        let pushes = outside("07FF 8006");
        assert_eq!(question(&pushes), Some(Question::IsIn));
        assert_eq!(
            read(&pushes)[1],
            line(
                "now",
                "Push the filament in until it stops",
                "Into the tube of the right nozzle"
            )
        );
    }

    #[test]
    fn what_is_stuck_is_marked_where_it_happened() {
        let stuck = Loading {
            hitch: Some(Hitch::Stuck),
            ..black(LoadStep::PullingBack)
        };
        assert_eq!(question(&stuck), Some(Question::Still));
        assert_eq!(read(&stuck)[1].0, "wrong");
    }

    #[test]
    fn the_end_is_said_only_when_the_filament_has_arrived() {
        let before = view(Some(black(LoadStep::Rinsing)));
        let mut now = view(None);
        assert_eq!(is_over(&before, &now), None, "it is not in the nozzle");
        now.nozzles.left.holds = Some(Source::Slot(1));
        assert_eq!(
            is_over(&before, &now),
            Some(text(
                "Slot 1 is loaded",
                "PLA Basic black is in the left nozzle now."
            ))
        );
        now.at = Timestamp(before.at.0 + 5 * 60 * 1000);
        assert_eq!(is_over(&before, &now), None, "nobody was looking");
    }

    #[test]
    fn the_end_of_unloading_is_an_empty_nozzle() {
        let before = view(Some(Loading {
            to: None,
            ..black(LoadStep::PullingBack)
        }));
        let mut now = view(None);
        assert_eq!(
            is_over(&before, &now).map(|text| text.title),
            Some("Slot 2 is unloaded".to_owned())
        );
        now.nozzles.left.holds = Some(Source::Slot(2));
        assert_eq!(is_over(&before, &now), None);
    }
}
