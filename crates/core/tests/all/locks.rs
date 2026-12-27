//! Every rule about what may be pressed when, as in docs/explanation/safety.md.
//! For each rule one press that is allowed and one that is refused.

use crate::evening::{at, globe_trophy, hinge_bracket, printing, ready, spool, warmth};
use spool_core::locks::{Lock, Why, check, hottest_drying};
use spool_core::view::{
    Axis, Copied, Do, DryAdvice, Drying, Fan, Heater, Hitch, LoadStep, Loading, Message, Screen,
    Side, Sliced, Source, Speed, Spool, Step, Stick, View, WarmUp, Wish,
};

fn start(file: &Sliced, spools: &[Source]) -> Do {
    Do::Start {
        file: file.id.clone(),
        spools: spools.to_vec(),
        level_bed: true,
        flow_test: false,
        timelapse: true,
    }
}

const BRACKET: [Source; 2] = [Source::Slot(1), Source::Outside(Side::Right)];

fn starting(view: &View) -> Option<Lock> {
    let file = hinge_bracket();
    check(view, &start(&file, &BRACKET), Some(&file))
}

fn why(lock: Option<Lock>) -> Option<Why> {
    lock.map(|lock| lock.why)
}

fn paused() -> View {
    View {
        screen: Screen::Paused {
            since: at(21, 12).wall,
        },
        ..printing()
    }
}

fn drying() -> View {
    let mut view = ready();
    view.ams.as_mut().expect("a filament box").drying = Some(Drying {
        left: 680,
        of: Some(720),
        degrees: Some(45),
        started: None,
        humidity_before: None,
    });
    view
}

fn loading() -> View {
    View {
        loading: Some(Loading {
            to: Some(Source::Slot(1)),
            from: Some(Source::Slot(2)),
            side: Side::Left,
            step: LoadStep::PullingBack,
            hitch: None,
            message: None,
        }),
        ..ready()
    }
}

#[test]
fn a_print_can_start_when_nothing_is_in_the_way() {
    assert_eq!(starting(&ready()), None);
}

#[test]
fn a_start_needs_somebody_to_have_looked_at_the_bed() {
    let view = View {
        bed_clear: None,
        ..ready()
    };
    assert_eq!(why(starting(&view)), Some(Why::BedNotClear));
}

#[test]
fn a_start_waits_for_the_print_before_it() {
    let lock = starting(&View {
        bed_clear: Some(at(21, 0).wall),
        ..printing()
    })
    .expect("a lock");
    assert_eq!(
        lock.why,
        Why::StillPrinting {
            name: "globe-trophy".into()
        }
    );
    assert_eq!(lock.until, Some(at(21, 34).wall));
}

#[test]
fn a_start_needs_a_closed_door_a_stick_and_a_quiet_filament_box() {
    let with = |change: fn(&mut View)| {
        let mut view = ready();
        change(&mut view);
        why(starting(&view))
    };
    assert_eq!(with(|v| v.door_open = Some(true)), Some(Why::DoorOpen));
    assert_eq!(with(|v| v.cover_open = Some(true)), Some(Why::DoorOpen));
    assert_eq!(with(|v| v.stick = Stick::None), Some(Why::NoStick));
    assert_eq!(with(|v| v.stick = Stick::Faulty), Some(Why::StickFaulty));
    assert_eq!(
        with(|v| v.stick = Stick::ReadOnly),
        Some(Why::StickReadOnly)
    );
    assert_eq!(why(starting(&drying())), Some(Why::Drying));
    assert_eq!(
        starting(&drying()).and_then(|lock| lock.until),
        Some(at(22, 5).wall.plus_minutes(680))
    );
    assert_eq!(
        why(starting(&loading())),
        Some(Why::Loading {
            from: Source::Slot(1)
        })
    );
}

#[test]
fn a_start_needs_a_spool_that_fits_each_nozzle() {
    let (view, file) = (ready(), hinge_bracket());
    let refused = |spools: &[Source]| why(check(&view, &start(&file, spools), Some(&file)));
    let left = Why::NoSpoolFits {
        side: Side::Left,
        kind: "PLA".into(),
    };
    assert_eq!(
        refused(&[Source::Slot(3), BRACKET[1]]),
        Some(left.clone()),
        "PETG for PLA"
    );
    assert_eq!(
        refused(&[Source::Slot(4), BRACKET[1]]),
        Some(left.clone()),
        "an empty slot"
    );
    assert_eq!(
        refused(&[BRACKET[0]]),
        Some(Why::NoSpoolFits {
            side: Side::Right,
            kind: "PLA-S".into()
        }),
        "one is missing"
    );
    assert_eq!(
        refused(&[Source::Slot(2), BRACKET[1]]),
        None,
        "another colour is allowed"
    );
}

#[test]
fn a_file_for_another_nozzle_cannot_start() {
    let mut file = hinge_bracket();
    file.nozzles.left = Some(6);
    assert_eq!(
        why(check(&ready(), &start(&file, &BRACKET), Some(&file))),
        Some(Why::OtherNozzle {
            side: Side::Left,
            needs: 6,
            has: 4
        })
    );
    let mut only_left = globe_trophy();
    only_left.nozzles.right = Some(6);
    assert_eq!(
        check(
            &ready(),
            &start(&only_left, &[Source::Slot(2)]),
            Some(&only_left)
        ),
        None,
        "the right nozzle is not used"
    );
}

#[test]
fn a_file_that_is_gone_cannot_start() {
    let file = hinge_bracket();
    assert_eq!(
        why(check(&ready(), &start(&file, &BRACKET), None)),
        Some(Why::NotThere)
    );
}

#[test]
fn nothing_moves_by_hand_during_a_print() {
    let head = Do::Move {
        axis: Axis::X,
        mm: -10,
    };
    let out = Do::Push {
        nozzle: Side::Left,
        mm: 10,
    };
    let load = Do::Load {
        from: Source::Slot(1),
    };
    let unload = Do::Unload {
        from: Source::Slot(2),
    };
    let by_hand = [
        (Do::Home, Why::Printing),
        (head, Why::Printing),
        (out, Why::Printing),
        (load, Why::Feeding),
        (unload, Why::Feeding),
        (Do::ReadChip { slot: 1 }, Why::Feeding),
    ];
    let preparing = View {
        screen: Screen::GettingReady {
            step: Step::Heating,
            copied: Some(Copied { done: 1, of: 1 }),
            starts_in: Some(8),
            since: at(22, 9).wall,
        },
        ..printing()
    };
    for (what, why) in &by_hand {
        for view in [&printing(), &paused(), &preparing] {
            let lock = check(view, what, None).expect("a lock");
            assert_eq!(lock.why, *why, "{what:?}");
            assert_eq!(lock.until, Some(at(21, 34).wall), "{what:?}");
        }
    }
    let mut warm = ready();
    warm.heat.left = warmth(180, 220);
    for (what, _) in &by_hand {
        assert_eq!(
            check(&warm, what, None),
            None,
            "{what:?} when nothing prints"
        );
    }
}

#[test]
fn no_cold_filament_is_pushed() {
    let push = Do::Push {
        nozzle: Side::Left,
        mm: 10,
    };
    let with = |now, target| {
        let mut view = ready();
        view.heat.left = warmth(now, target);
        why(check(&view, &push, None))
    };
    assert_eq!(
        with(179, 220),
        Some(Why::ColdNozzle { side: Side::Left }),
        "the target does not count"
    );
    assert_eq!(with(180, 0), None);
    let mut view = ready();
    view.heat.right.now = None;
    assert_eq!(
        why(check(
            &view,
            &Do::Push {
                nozzle: Side::Right,
                mm: -10
            },
            None
        )),
        Some(Why::ColdNozzle { side: Side::Right }),
        "a nozzle that says nothing counts as cold"
    );
}

#[test]
fn heat_has_limits() {
    let heat = |what, to| why(check(&ready(), &Do::Heat { what, to: Some(to) }, None));
    assert_eq!(
        [
            heat(Heater::Left, 300),
            heat(Heater::Bed, 120),
            heat(Heater::Chamber, 65)
        ],
        [None, None, None]
    );
    assert_eq!(heat(Heater::Left, 301), Some(Why::TooHot { most: 300 }));
    assert_eq!(heat(Heater::Bed, 121), Some(Why::TooHot { most: 120 }));
    assert_eq!(heat(Heater::Chamber, 66), Some(Why::TooHot { most: 65 }));
    assert_eq!(heat(Heater::Chamber, 39), Some(Why::TooCool { least: 40 }));
    assert_eq!(
        check(
            &ready(),
            &Do::Heat {
                what: Heater::Chamber,
                to: None
            },
            None
        ),
        None,
        "off is always allowed"
    );
}

#[test]
fn fans_and_moves_come_in_steps() {
    let view = ready();
    assert_eq!(
        check(
            &view,
            &Do::Fan {
                which: Fan::Part,
                percent: 100
            },
            None
        ),
        None
    );
    for percent in [101, 200, 55] {
        assert_eq!(
            why(check(
                &view,
                &Do::Fan {
                    which: Fan::Part,
                    percent
                },
                None
            )),
            Some(Why::NoSuchStep),
            "{percent}"
        );
    }
    for mm in [-10, -1, 1, 10] {
        assert_eq!(check(&view, &Do::Move { axis: Axis::Z, mm }, None), None);
    }
    for mm in [0, 5, 100] {
        assert_eq!(
            why(check(&view, &Do::Move { axis: Axis::Z, mm }, None)),
            Some(Why::NoSuchStep),
            "{mm}"
        );
    }
}

#[test]
fn warming_up_is_for_a_printer_at_rest() {
    let warm = Do::WarmUp {
        material: WarmUp::Pla,
    };
    assert_eq!(check(&ready(), &warm, None), None);
    assert_eq!(why(check(&printing(), &warm, None)), Some(Why::Printing));
}

#[test]
fn pause_resume_and_stop_fit_the_state() {
    let (ready, printing, paused) = (ready(), printing(), paused());
    let of = |view: &View, what: Do| why(check(view, &what, None));
    assert_eq!(
        [of(&printing, Do::Pause), of(&printing, Do::Stop)],
        [None, None]
    );
    assert_eq!(
        [of(&paused, Do::Resume), of(&paused, Do::Stop)],
        [None, None]
    );
    assert_eq!(of(&paused, Do::Pause), Some(Why::AlreadyPaused));
    assert_eq!(of(&printing, Do::Resume), Some(Why::NotPaused));
    for what in [
        Do::Pause,
        Do::Resume,
        Do::Stop,
        Do::Speed { to: Speed::Sport },
    ] {
        assert_eq!(of(&ready, what), Some(Why::NothingPrints));
    }
    assert_eq!(of(&printing, Do::Speed { to: Speed::Sport }), None);
}

#[test]
fn resume_waits_for_new_filament() {
    let message = Message {
        code: "0700 8011".into(),
        text: None,
    };
    let mut view = View {
        screen: Screen::RanOut {
            from: Source::Slot(4),
            wants: None,
            message,
            since: at(20, 0).wall,
        },
        ..printing()
    };
    assert_eq!(
        why(check(&view, &Do::Resume, None)),
        Some(Why::SlotEmpty { slot: 4 })
    );
    let ams = view.ams.as_mut().expect("a filament box");
    ams.slots[3] = Some(spool("PETG", "", "#3468B2", None));
    assert_eq!(check(&view, &Do::Resume, None), None);
}

#[test]
fn a_part_is_skipped_once_and_never_the_last_one() {
    let mut view = printing();
    let job = view.job.as_mut().expect("a print");
    job.parts = vec![187, 203, 219];
    job.skipped = vec![187];
    assert_eq!(check(&view, &Do::Skip { part: 203 }, None), None);
    assert_eq!(
        why(check(&view, &Do::Skip { part: 187 }, None)),
        Some(Why::AlreadySkipped)
    );
    view.job.as_mut().expect("a print").skipped = vec![187, 203];
    assert_eq!(
        why(check(&view, &Do::Skip { part: 219 }, None)),
        Some(Why::LastPart)
    );
    assert_eq!(
        why(check(&ready(), &Do::Skip { part: 203 }, None)),
        Some(Why::NothingPrints)
    );
}

#[test]
fn filament_is_loaded_from_a_slot_that_has_some_and_only_one_at_a_time() {
    let load = |slot| Do::Load {
        from: Source::Slot(slot),
    };
    assert_eq!(check(&ready(), &load(1), None), None);
    assert_eq!(
        why(check(&ready(), &load(4), None)),
        Some(Why::SlotEmpty { slot: 4 })
    );
    assert_eq!(
        why(check(&loading(), &load(1), None)),
        Some(Why::Loading {
            from: Source::Slot(1)
        })
    );
    assert_eq!(why(check(&drying(), &load(1), None)), Some(Why::Drying));
    assert_eq!(
        why(check(
            &ready(),
            &Do::Unload {
                from: Source::Slot(1)
            },
            None
        )),
        Some(Why::NotInNozzle)
    );
    assert_eq!(
        check(
            &ready(),
            &Do::Unload {
                from: Source::Slot(2)
            },
            None
        ),
        None
    );
}

#[test]
fn only_the_two_answers_to_a_question_are_taken_while_the_printer_asks() {
    let mut view = loading();
    assert_eq!(
        why(check(&view, &Do::CameOut { yes: true }, None)),
        Some(Why::NothingAsked)
    );
    view.loading.as_mut().expect("a spool on its way").hitch = Some(Hitch::Asks);
    assert_eq!(check(&view, &Do::CameOut { yes: true }, None), None);
}

/// The heat goes off when nobody answers for long.
#[test]
fn filament_is_not_pushed_again_through_a_cold_nozzle() {
    let asks = |code: &str, now| {
        let mut view = loading();
        let loading = view.loading.as_mut().expect("a spool on its way");
        loading.hitch = Some(Hitch::Asks);
        loading.message = Some(Message {
            code: code.into(),
            text: None,
        });
        view.heat.left.now = now;
        view
    };
    let again = Do::CameOut { yes: false };
    let cold = Some(Why::ColdNozzle { side: Side::Left });
    for now in [None, Some(31), Some(179)] {
        let view = asks("07FE 8007", now);
        assert_eq!(why(check(&view, &again, None)), cold);
        assert_eq!(check(&view, &Do::CameOut { yes: true }, None), None);
        assert_eq!(
            check(&asks("07FE 8006", now), &again, None),
            None,
            "whether it is in is asked before the heat"
        );
    }
    assert_eq!(check(&asks("07FE 8007", Some(180)), &again, None), None);
}

#[test]
fn drying_needs_four_things() {
    let dry = |degrees, hours, ends_are_out| Do::Dry {
        degrees,
        hours,
        ends_are_out,
    };
    let mut empty = ready();
    empty.nozzles.left = empty.nozzles.right;
    assert_eq!(check(&empty, &dry(45, 12, true), None), None);
    assert_eq!(
        why(check(&empty, &dry(45, 12, false), None)),
        Some(Why::EndsNotOut)
    );
    assert_eq!(
        why(check(&ready(), &dry(45, 12, true), None)),
        Some(Why::FilamentInNozzle)
    );
    assert_eq!(
        why(check(&printing(), &dry(45, 12, true), None)),
        Some(Why::Feeding)
    );
    assert_eq!(
        why(check(&empty, &dry(50, 12, true), None)),
        Some(Why::TooHot { most: 45 }),
        "PLA goes soft"
    );
    assert_eq!(
        why(check(&empty, &dry(39, 12, true), None)),
        Some(Why::TooCool { least: 40 })
    );
    assert_eq!(
        why(check(&empty, &dry(45, 0, true), None)),
        Some(Why::NoSuchStep)
    );
    assert_eq!(
        why(check(&empty, &dry(45, 25, true), None)),
        Some(Why::NoSuchStep)
    );
    let ams = empty.ams.as_mut().expect("a filament box");
    ams.slots = [Some(spool("PETG", "", "#3468B2", None)), None, None, None];
    assert_eq!(
        check(&empty, &dry(65, 12, true), None),
        None,
        "PETG bears more"
    );
    assert_eq!(
        why(check(&empty, &dry(66, 12, true), None)),
        Some(Why::TooHot { most: 65 })
    );
}

#[test]
fn a_spool_that_nobody_knows_is_dried_like_the_softest_one() {
    let mut view = ready();
    let slots = |view: &mut View, kinds: [&str; 4]| {
        let ams = view.ams.as_mut().expect("a filament box");
        for (slot, kind) in ams.slots.iter_mut().zip(kinds) {
            *slot = (kind != "none").then(|| Spool {
                kind: kind.into(),
                ..Spool::default()
            });
        }
    };
    slots(&mut view, ["PETG", "ABS", "none", "none"]);
    assert_eq!(hottest_drying(&view), 65);
    slots(&mut view, ["PETG", "", "none", "none"]);
    assert_eq!(hottest_drying(&view), 45, "it may be PLA");
    slots(&mut view, ["PETG", "BVOH", "none", "none"]);
    assert_eq!(hottest_drying(&view), 45, "it is not in the table");
    let ams = view.ams.as_mut().expect("a filament box");
    ams.slots[1].as_mut().expect("a spool").dry = Some(DryAdvice {
        degrees: 55,
        hours: 8,
    });
    assert_eq!(hottest_drying(&view), 55, "its chip says so");
}

#[test]
fn drying_ends_only_when_it_runs() {
    assert_eq!(check(&drying(), &Do::StopDrying, None), None);
    assert_eq!(
        why(check(&ready(), &Do::StopDrying, None)),
        Some(Why::NotDrying)
    );
}

#[test]
fn the_bed_is_marked_after_a_print_and_not_during_one() {
    let clear = Do::BedIsClear { yes: true };
    assert_eq!(check(&ready(), &clear, None), None);
    assert_eq!(why(check(&printing(), &clear, None)), Some(Why::Printing));
}

#[test]
fn a_spool_that_feeds_the_print_keeps_its_details() {
    let set = |slot| Do::SetSpool {
        at: Source::Slot(slot),
        kind: "PETG".into(),
        colour: spool_core::tint::Rgb([0x34, 0x68, 0xB2]),
        grams: Some(300),
    };
    assert_eq!(check(&printing(), &set(3), None), None);
    let mut feeding = printing();
    feeding.job.as_mut().expect("a print").feeding = Some(Source::Slot(3));
    assert_eq!(why(check(&feeding, &set(3), None)), Some(Why::Feeding));
    assert_eq!(
        why(check(&ready(), &set(1), None)),
        Some(Why::HasChip),
        "the chip knows better"
    );
    assert_eq!(
        why(check(&ready(), &set(4), None)),
        Some(Why::SlotEmpty { slot: 4 })
    );
    let wrong = Do::SetSpool {
        at: Source::Slot(3),
        kind: "<b>".into(),
        colour: spool_core::tint::Rgb([0, 0, 0]),
        grams: None,
    };
    assert_eq!(why(check(&ready(), &wrong, None)), Some(Why::NoSuchStep));
}

#[test]
fn a_material_that_nobody_can_choose_here_can_still_be_weighed() {
    let weigh = |colour: &str| Do::SetSpool {
        at: Source::Outside(Side::Right),
        kind: "PLA-S".into(),
        colour: spool_core::tint::Rgb::parse(colour).expect("a colour"),
        grams: Some(300),
    };
    assert_eq!(check(&ready(), &weigh("#FFFFFF"), None), None);
    assert_eq!(
        why(check(&ready(), &weigh("#161616"), None)),
        Some(Why::NoSuchStep),
        "it would become another material on the way"
    );
}

#[test]
fn a_spool_outside_is_taken_off_when_no_print_needs_it() {
    let off = Do::TakeOff { side: Side::Right };
    assert_eq!(check(&ready(), &off, None), None);
    assert_eq!(
        check(&printing(), &off, None),
        None,
        "this print has nothing to do with it"
    );
    let mut feeding = printing();
    feeding.job.as_mut().expect("a print").feeding = Some(Source::Outside(Side::Right));
    assert_eq!(why(check(&feeding, &off, None)), Some(Why::Feeding));
    let mut needed = printing();
    needed.job.as_mut().expect("a print").needs = vec![(Source::Outside(Side::Right), 5)];
    assert_eq!(why(check(&needed, &off, None)), Some(Why::Feeding));
    let mut loading = loading();
    loading.loading.as_mut().expect("on its way").to = Some(Source::Outside(Side::Right));
    assert_eq!(
        why(check(&loading, &off, None)),
        Some(Why::Loading {
            from: Source::Outside(Side::Right)
        })
    );
}

#[test]
fn a_printer_that_does_not_answer_is_asked_nothing() {
    let silent = View {
        screen: Screen::NoAnswer {
            since: at(20, 12).wall,
        },
        ..printing()
    };
    for what in [
        Do::Pause,
        Do::Light { on: true },
        Do::Heat {
            what: Heater::Bed,
            to: None,
        },
        Do::Home,
    ] {
        assert_eq!(
            why(check(&silent, &what, None)),
            Some(Why::NoAnswer),
            "{what:?}"
        );
    }
    for what in [
        Do::TestAlert,
        Do::TellMe {
            about: Wish::BedCool,
            on: true,
        },
    ] {
        assert_eq!(
            check(&silent, &what, None),
            None,
            "{what:?} does not need the printer"
        );
    }
}

#[test]
fn the_wifi_is_switched_on_only_where_the_guard_switched_it_off() {
    let guarded = View {
        screen: Screen::Guard {
            since: at(21, 9).wall,
        },
        ..printing()
    };
    assert_eq!(check(&guarded, &Do::WifiOn, None), None);
    assert_eq!(why(check(&guarded, &Do::Pause, None)), Some(Why::NoAnswer));
    assert_eq!(why(check(&ready(), &Do::WifiOn, None)), Some(Why::WifiIsOn));
}
