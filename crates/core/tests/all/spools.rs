//! Choosing spools for a file, with the spools of the example evening.

use crate::evening::{hinge_bracket, ready, spool};
use spool_core::spools::{Fit, fit, may_run_out, offers, propose_all};
use spool_core::view::{Side, Source};

#[test]
fn the_bracket_gets_black_from_slot_1_and_support_from_outside() {
    let (view, file) = (ready(), hinge_bracket());
    assert_eq!(
        propose_all(&view, &file),
        [Some(Source::Slot(1)), Some(Source::Outside(Side::Right))]
    );
    let left: Vec<Fit> = offers(&view, &file.filaments[0])
        .iter()
        .map(|o| o.fit)
        .collect();
    assert_eq!(
        left,
        [
            Fit::Matches,
            Fit::OtherColour,
            Fit::WrongMaterial,
            Fit::Empty,
            Fit::Empty
        ],
        "black PLA, white PLA, PETG, nothing, nothing outside"
    );
    assert_eq!(
        fit(&view, &file.filaments[1], Source::Slot(1)),
        Fit::WrongMaterial,
        "it feeds the other nozzle"
    );
}

#[test]
fn of_two_equal_spools_the_emptier_one_that_is_enough_comes_first() {
    let (mut view, file) = (ready(), hinge_bracket());
    let black = |grams| spool("PLA", "PLA Basic", "#161616", Some(grams));
    let ams = view.ams.as_mut().expect("a filament box");
    ams.slots = [Some(black(820)), Some(black(30)), Some(black(120)), None];
    assert_eq!(
        propose_all(&view, &file)[0],
        Some(Source::Slot(3)),
        "30 g are not enough for 41 g"
    );
}

#[test]
fn a_spool_that_nobody_knows_is_never_proposed() {
    let (mut view, file) = (ready(), hinge_bracket());
    let ams = view.ams.as_mut().expect("a filament box");
    ams.slots = [Some(spool("", "", "", None)), None, None, None];
    assert_eq!(propose_all(&view, &file)[0], None);
    assert_eq!(offers(&view, &file.filaments[0])[0].fit, Fit::Unknown);
}

#[test]
fn a_spool_with_too_little_on_it_is_a_warning() {
    let (mut view, file) = (ready(), hinge_bracket());
    let chosen = [Source::Slot(1), Source::Outside(Side::Right)];
    assert_eq!(may_run_out(&view, &file, &chosen), None);
    let ams = view.ams.as_mut().expect("a filament box");
    ams.slots[0] = Some(spool("PLA", "PLA Basic", "#161616", Some(12)));
    assert_eq!(
        may_run_out(&view, &file, &chosen),
        Some((Source::Slot(1), 41, 12))
    );
}
