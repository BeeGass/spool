//! Drying the filament in the AMS: the form that starts it, and the page while it runs.

use leptos::prelude::*;
use spool_core::locks::{self, DRYING};
use spool_core::materials;
use spool_core::texts::{self, Text, text};
use spool_core::time::{MINUTE, Timestamp};
use spool_core::view::{Do, Minutes, Side, Source, Spool, View, Wish};
use spool_core::words;

use crate::parts::{back_bar, check, do_key, each, fact, print_link, tick};
use crate::scale::{Adjust, Range, Scale, Zone};
use crate::signals::{RwSignal, Signal, memo, memo_after};
use crate::state::App;
use crate::when;

use super::filament::{air, load_key};
use super::print::bell;
use super::slots::slots;

const DEGREES: Range = Range::new(DRYING.0 as i32, DRYING.1 as i32, [1, 5, 5]);
const HOURS: Range = Range::new(1, 24, [1, 6, 6]);

pub fn page(app: App) -> AnyView {
    let runs = app.see(|view| view.drying().is_some());
    each(
        runs,
        move |runs| if runs { under_way(app) } else { form(app) },
    )
}

/// `40 min`, and from an hour on `11 h 20`.
pub fn for_so_long(minutes: Minutes) -> String {
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        words::hours(minutes)
    }
}

/// The spools in the four slots.
fn in_the_box(view: &View) -> impl Iterator<Item = (u8, &Spool)> {
    (1..=4).filter_map(|slot| Some((slot, view.spool(Source::Slot(slot))?)))
}

/// As long as the spool that needs it longest.
fn hours_needed(view: &View) -> u8 {
    in_the_box(view)
        .filter_map(|(_, spool)| {
            let known = || materials::find(&spool.kind).map(|known| known.dry);
            spool.dry.or_else(known).map(|dry| dry.hours)
        })
        .max()
        .unwrap_or(12)
}

/// The spool that goes soft first, when there is one that goes soft within reach of the AMS.
fn softest(view: &View) -> Option<(u8, &Spool)> {
    let most = locks::hottest_drying(view);
    let mut soft = in_the_box(view).filter(|(_, spool)| locks::bears(spool) == most);
    let first = soft.next().filter(|_| most < DRYING.1)?;
    // One that has a name says more than one that nobody knows.
    if first.1.kind.is_empty() {
        soft.find(|(_, spool)| !spool.kind.is_empty())
            .or(Some(first))
    } else {
        Some(first)
    }
}

/// Why the app does not allow more heat.
fn why_no_more(view: &View) -> Option<String> {
    let (slot, spool) = softest(view)?;
    let stops = format!(
        "That is why the app stops at {}°.",
        locks::hottest_drying(view)
    );
    if spool.kind.is_empty() {
        return Some(format!(
            "Nobody has said what is in slot {slot}. It may be PLA, which goes soft in more heat. {stops}"
        ));
    }
    let same = in_the_box(view)
        .filter(|(_, other)| materials::said(&other.kind) == materials::said(&spool.kind))
        .count();
    let all = in_the_box(view).count();
    let which = match (same, all) {
        (1, 1) => "This spool is".to_owned(),
        (1, _) => "One of these spools is".to_owned(),
        (same, all) if same == all => "These spools are".to_owned(),
        (same, _) => format!(
            "{} of these spools are",
            words::sentence(&words::number(same))
        ),
    };
    Some(format!(
        "{which} {}, which goes soft in more heat. {stops}",
        materials::said(&spool.kind)
    ))
}

/// The materials that the AMS is not hot enough for.
fn needs_more(view: &View) -> Option<String> {
    let mut kinds: Vec<&str> = Vec::new();
    for (_, spool) in in_the_box(view) {
        if let Some(known) = materials::find(&spool.kind).filter(|known| !known.dries_here)
            && !kinds.contains(&known.kind)
        {
            kinds.push(known.kind);
        }
    }
    match kinds.as_slice() {
        [] => None,
        [one] => Some(format!(
            "{one} needs more heat than the AMS can give, so drying here helps it only a little."
        )),
        [first @ .., last] => Some(format!(
            "{} and {last} need more heat than the AMS can give, so drying here helps them only a little.",
            first.join(", ")
        )),
    }
}

/// What is left in the nozzles. It would bake in while the filament behind it is warm for hours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rest {
    Nothing,
    In(Side, Option<Source>),
    /// It is on its way out.
    Leaves(Side, Source),
}

fn rest(view: &View) -> Rest {
    if let Some(loading) = &view.loading
        && let (None, Some(from)) = (loading.to, loading.from)
    {
        return Rest::Leaves(loading.side, from);
    }
    Side::BOTH
        .iter()
        .find_map(|&side| {
            let nozzle = view.nozzles.get(side);
            nozzle
                .has_filament()
                .then_some(Rest::In(side, nozzle.holds))
        })
        .unwrap_or(Rest::Nothing)
}

/// The line about the nozzles, with the key that empties them.
fn nozzles(app: App) -> AnyView {
    let rest = app.see(rest);
    let is = memo(move || match rest.get() {
        Rest::Nothing => "done",
        Rest::In(..) => "wrong",
        Rest::Leaves(..) => "now",
    });
    let title = memo(move || match rest.get() {
        Rest::Nothing => "No filament is left in the nozzles".to_owned(),
        Rest::In(side, _) => format!("Filament is still in the {} nozzle", side.name()),
        Rest::Leaves(side, _) => format!("Emptying the {} nozzle", side.name()),
    });
    let small = memo(move || match rest.get() {
        Rest::Nothing => "",
        Rest::In(_, Some(_)) => "Drying would bake it in",
        Rest::In(_, None) => "Unload it on the printer’s own screen first",
        Rest::Leaves(..) => "This takes about a minute",
    });
    let from = memo(move || match rest.get() {
        Rest::Nothing | Rest::In(_, None) => None,
        Rest::In(_, from) => from,
        Rest::Leaves(_, from) => Some(from),
    });
    let key = each(from, move |from| match from {
        Some(from) => load_key(app, Signal::stored(from), false),
        None => ().into_any(),
    });
    view! {
        <div class="row still">
            <div class="marks grow" role="list">{check(is, title, small)}</div>
            {key}
        </div>
    }
    .into_any()
}

fn form(app: App) -> AnyView {
    let intro = app.see(|view| {
        let damp = view.ams.as_ref().and_then(|ams| ams.humidity);
        let damp = damp.map(|percent| texts::humidity(percent).1);
        format!(
            "The AMS warms up and pushes the damp air out. The printer can’t print meanwhile. {}",
            damp.unwrap_or_default()
        )
    });
    let most = app.see(|view| i32::from(locks::hottest_drying(view)));
    let warm = RwSignal::new(None);
    let degrees = Adjust::new(
        app,
        DEGREES,
        5,
        memo(move || Some(warm.get().unwrap_or(DEGREES.to).min(most.get()))),
        Signal::stored(None),
        move |to| warm.set(Some(to)),
    )
    .most(most);
    let needed = app.see(|view| i32::from(hours_needed(view)));
    let long = RwSignal::new(None);
    let hours = Adjust::new(
        app,
        HOURS,
        1,
        memo(move || Some(long.get().unwrap_or_else(|| needed.get()))),
        Signal::stored(None),
        move |to| long.set(Some(to)),
    );
    let blocked = memo(move || {
        let from = most.get();
        (from < DEGREES.to).then_some(Zone {
            is: "blocked",
            from,
            to: DEGREES.to,
        })
    });
    let ends = memo(move || {
        let hours = i64::from(hours.shown().unwrap_or_default());
        format!(
            "done about {}",
            app.time(app.now.get().plus_minutes(hours * 60))
        )
    });
    let why = app.see(|view| why_no_more(view).unwrap_or_default());
    let hardly = app.see(|view| needs_more(view).unwrap_or_default());
    let out = RwSignal::new(false);
    let start = do_key(app, "Start drying", move |_| Do::Dry {
        degrees: degrees.shown().unwrap_or_default() as u8,
        hours: hours.shown().unwrap_or_default() as u8,
        ends_are_out: out.get(),
    });
    let is_empty = |line: Signal<String>| memo(move || line.with(String::is_empty));
    view! {
        {back_bar(app, "Dry the filament", print_link(app, "unfolded"))}
        <div class="body dry">
            <p class="p">{intro}</p>
            {box_folded(app)}
            <div class="stack g8">
                {degrees.setting(
                    "Temperature",
                    Some(memo(move || format!("up to {}°", most.get()))),
                    memo(move || format!("{}°", degrees.shown().unwrap_or_default())),
                    None,
                    Some(blocked),
                )}
                <p class="s" hidden=is_empty(why)>{why}</p>
                <p class="s" hidden=is_empty(hardly)>{hardly}</p>
            </div>
            {hours.setting(
                "Time",
                Some(ends),
                memo(move || format!("{} h", hours.shown().unwrap_or_default())),
                None,
                None,
            )}
            <div class="stack g6 before">
                {nozzles(app)}
                {tick(
                    "The filament ends are pulled out of the AMS and fastened to their spools",
                    out.into(),
                    move |is| out.set(is),
                )}
            </div>
            {start.sign("dry").main().class("big").view()}
        </div>
    }
    .into_any()
}

/// Folded the slots are not on the same screen as the form, so it has its own.
fn box_folded(app: App) -> AnyView {
    view! {
        <div class="screen slots-screen folded">
            {slots(app, Signal::stored(None), None)}
            {air(app)}
        </div>
    }
    .into_any()
}

/// `11 h 20` and `left`, in the last hour `40` and `min left`.
fn still(left: Minutes) -> [String; 2] {
    if left < 60 {
        [left.to_string(), "min left".to_owned()]
    } else {
        [words::hours(left), "left".to_owned()]
    }
}

/// The scale is as long as the drying takes, with the hours below it.
fn time(of: Minutes) -> (Range, Minutes) {
    let (every, lines) = match of {
        0..=360 => (15, [1, 4, 4]),
        361..=720 => (30, [1, 2, 6]),
        _ => (60, [1, 6, 6]),
    };
    let to = i32::try_from(of.div_ceil(every)).unwrap_or(i32::MAX).max(1);
    (Range::new(0, to, lines).per(60 / every as i32), every)
}

/// The time at which it ends, in steps of five minutes. The printer counts in whole minutes, so the exact
/// time would jump back and forth.
fn steady(before: Option<Timestamp>, exact: Timestamp) -> Timestamp {
    let step = 5 * MINUTE as i64;
    match before {
        Some(before) if (before.0 - exact.0).abs() < step => before,
        _ => Timestamp((exact.0 + step / 2).div_euclid(step) * step),
    }
}

fn under_way(app: App) -> AnyView {
    let drying = memo_after(move |before: Option<&Option<_>>| {
        app.view
            .with(|view| view.drying().cloned())
            .or_else(|| before.cloned().flatten())
    });
    let left = memo(move || drying.with(|dry| dry.as_ref().map_or(0, |dry| dry.left)));
    let part = move |at: usize| memo(move || still(left.get())[at].clone());
    let ends = memo_after(move |before: Option<&Timestamp>| {
        let exact = app.view.with(|view| view.at);
        steady(before.copied(), exact.plus_minutes(i64::from(left.get())))
    });
    let day = memo(move || {
        let days = when::day(ends.get()).0 - when::day(app.now.get()).0;
        match days {
            0 => "today",
            1 => "tomorrow",
            _ => "",
        }
    });
    let of = memo(move || drying.with(|dry| dry.as_ref()?.of));
    let gauge = each(of, move |of| match of {
        Some(of) if of > 0 => gauge(left, of),
        _ => ().into_any(),
    });
    let warm = memo(move || {
        let degrees = drying.with(|dry| dry.as_ref()?.degrees);
        app.view.with(|view| how_warm(view, degrees))
    });
    let started = memo(move || {
        let at = drying.with(|dry| dry.as_ref()?.started);
        at.map_or_else(|| "–".to_owned(), |at| app.time(at))
    });
    view! {
        {back_bar(app, "Drying", print_link(app, "unfolded"))}
        <div class="body dries">
            <p class="p">
                "The AMS keeps the filament warm and pushes the damp air out. Printing has to wait."
            </p>
            <div class="screen">
                <div class="time-left">
                    <span class="row base g8">
                        <span class="n">{part(0)}</span>
                        <span class="t2">{part(1)}</span>
                    </span>
                    <span class="amount">
                        <span>{memo(move || format!("Done about {}", when::clock(ends.get())))}</span>
                        <span class="s">{day}</span>
                    </span>
                </div>
                <div class="slots-screen folded">
                    {slots(app, Signal::stored(None), None)}
                    {air(app)}
                </div>
            </div>
            {gauge}
            <div class="facts">
                {fact("Temperature", warm)}
                {fact("Started", started)}
            </div>
            <div class="stack g14">
                {bell(app, "Tell me when it is done", Wish::DryingDone)}
                {do_key(app, "Stop drying", |_| Do::StopDrying).sign("stop").class("quiet").view()}
                <p class="s">"Afterwards, push each filament end back into its slot."</p>
            </div>
        </div>
    }
    .into_any()
}

fn gauge(left: Signal<Minutes>, of: Minutes) -> AnyView {
    let done = memo(move || of.saturating_sub(left.get()));
    let said = memo(move || format!("{} of {}", words::hours(done.get()), words::duration(of)));
    let (range, every) = time(of);
    let scale = Scale::fixed(
        range,
        memo(move || Some(f64::from(done.get()) / f64::from(every))),
        memo(move || format!("Time, {}", said.get())),
    );
    view! {
        <div class="gauge">
            <div class="apart base">
                <span class="label">"Time"</span>
                <span class="n">{said}</span>
            </div>
            {scale.view()}
        </div>
    }
    .into_any()
}

/// `45°, the most PLA takes`.
fn how_warm(view: &View, degrees: Option<u8>) -> String {
    let Some(degrees) = degrees else {
        return "–".to_owned();
    };
    let soft =
        softest(view).filter(|(_, spool)| !spool.kind.is_empty() && locks::bears(spool) == degrees);
    match soft {
        Some((_, spool)) => format!(
            "{degrees}°, the most {} takes",
            materials::said(&spool.kind)
        ),
        None => format!("{degrees}°"),
    }
}

/// What is said when it is over, to somebody who has seen it run.
pub fn is_over(before: &View, now: &View) -> Option<Text> {
    let seen = now.at.0 - before.at.0 < MINUTE as i64;
    let over = before.drying().is_some() && now.drying().is_none() && now.ams.is_some();
    (seen && over && now.answers()).then(|| {
        text(
            "The AMS has stopped drying",
            "Push each filament end back into its slot.",
        )
    })
}

#[cfg(test)]
mod tests {
    use spool_core::view::{Ams, DryAdvice, Drying, LoadStep, Loading};

    use super::*;

    fn view(kinds: [&str; 4]) -> View {
        View {
            at: Timestamp(1_000_000),
            ams: Some(Ams {
                side: Side::Left,
                slots: kinds.map(|kind| {
                    (kind != "none").then(|| Spool {
                        kind: kind.into(),
                        ..Spool::default()
                    })
                }),
                humidity: Some(24),
                warmth: Some(29),
                drying: None,
            }),
            ..View::default()
        }
    }

    fn dries(view: &mut View) {
        view.ams.as_mut().expect("a box").drying = Some(Drying {
            left: 680,
            of: Some(720),
            degrees: Some(45),
            started: None,
            humidity_before: Some(24),
        });
    }

    #[test]
    fn the_softest_spool_is_the_reason_for_the_limit() {
        let why = |kinds| why_no_more(&view(kinds)).unwrap_or_default();
        assert_eq!(
            why(["PLA", "PLA", "PETG", "none"]),
            "Two of these spools are PLA, which goes soft in more heat. That is why the app stops at 45°."
        );
        assert!(why(["PLA", "none", "none", "none"]).starts_with("This spool is PLA,"));
        assert!(why(["PLA", "PLA", "none", "none"]).starts_with("These spools are PLA,"));
        assert!(why(["ABS", "PLA", "PETG", "none"]).starts_with("One of these spools is PLA,"));
        assert_eq!(why(["PETG", "ABS", "none", "none"]), "");
        assert_eq!(why(["none"; 4]), "");
    }

    #[test]
    fn a_spool_that_nobody_knows_is_a_reason_too() {
        let why = |kinds| why_no_more(&view(kinds)).unwrap_or_default();
        assert_eq!(
            why(["PETG", "", "none", "none"]),
            "Nobody has said what is in slot 2. It may be PLA, which goes soft in more heat. That is why the app stops at 45°."
        );
        assert!(
            why(["", "PLA", "none", "none"]).starts_with("One of these spools is PLA,"),
            "what is known says more"
        );
    }

    #[test]
    fn some_materials_need_more_than_the_box_can_give() {
        let hardly = |kinds| needs_more(&view(kinds)).unwrap_or_default();
        assert_eq!(
            hardly(["ABS", "PLA", "none", "none"]),
            "ABS needs more heat than the AMS can give, so drying here helps it only a little."
        );
        assert!(hardly(["ABS", "ABS", "PC", "PA"]).starts_with("ABS, PC and PA need more heat"));
        assert_eq!(hardly(["PLA", "PETG", "", "none"]), "");
    }

    #[test]
    fn it_takes_as_long_as_the_slowest_spool() {
        let mut view = view(["PLA", "PETG", "none", "none"]);
        assert_eq!(hours_needed(&view), 12);
        let ams = view.ams.as_mut().expect("a box");
        for (slot, hours) in ams.slots.iter_mut().zip([6, 8]) {
            slot.as_mut().expect("a spool").dry = Some(DryAdvice { degrees: 45, hours });
        }
        assert_eq!(hours_needed(&view), 8);
    }

    #[test]
    fn what_is_left_in_a_nozzle_has_to_come_out_first() {
        let mut view = view(["PLA", "PLA", "none", "none"]);
        assert_eq!(rest(&view), Rest::Nothing);
        view.nozzles.right.filled = Some(true);
        assert_eq!(rest(&view), Rest::In(Side::Right, None));
        let slot = Source::Slot(2);
        view.nozzles.left.holds = Some(slot);
        assert_eq!(rest(&view), Rest::In(Side::Left, Some(slot)));
        view.loading = Some(Loading {
            to: None,
            from: Some(slot),
            side: Side::Left,
            step: LoadStep::PullingBack,
            hitch: None,
            message: None,
        });
        assert_eq!(rest(&view), Rest::Leaves(Side::Left, slot));
    }

    #[test]
    fn the_scale_counts_hours_however_long_it_takes() {
        let ends = |of| {
            let (range, every) = time(of);
            (range.to, every)
        };
        assert_eq!(ends(720), (24, 30));
        assert_eq!(ends(240), (16, 15));
        assert_eq!(ends(1440), (24, 60));
        assert_eq!(ends(50), (4, 15), "the end is never cut off");
    }

    #[test]
    fn the_time_at_which_it_ends_does_not_jump() {
        let at = |minutes: i64, seconds: i64| Timestamp((minutes * 60 + seconds) * 1000);
        let first = steady(None, at(622, 10));
        assert_eq!(first, at(620, 0));
        assert_eq!(steady(Some(first), at(623, 50)), first);
        assert_eq!(steady(Some(first), at(640, 0)), at(640, 0));
    }

    #[test]
    fn hours_and_minutes_read_as_on_the_pages() {
        assert_eq!(still(680), ["11 h 20", "left"]);
        assert_eq!(still(59), ["59", "min left"]);
        assert_eq!(for_so_long(680), "11 h 20");
        assert_eq!(for_so_long(40), "40 min");
        let view = view(["PLA", "none", "none", "none"]);
        assert_eq!(how_warm(&view, Some(45)), "45°, the most PLA takes");
        assert_eq!(how_warm(&view, Some(40)), "40°");
    }

    #[test]
    fn the_end_is_said_to_somebody_who_has_seen_it_run() {
        let mut before = view(["PLA", "none", "none", "none"]);
        let mut now = before.clone();
        assert_eq!(is_over(&before, &now), None, "it did not run");
        dries(&mut before);
        assert!(is_over(&before, &now).is_some());
        now.at = Timestamp(before.at.0 + 10 * MINUTE as i64);
        assert_eq!(is_over(&before, &now), None, "nobody was looking");
    }
}
