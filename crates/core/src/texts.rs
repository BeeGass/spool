//! The words of the app, the same in the pages, in the alerts and in the answers to a press. They are the
//! ones on the board "Keys and messages".

use crate::history::{Event, What, Who};
use crate::locks::{Lock, Why};
use crate::materials;
use crate::time::Timestamp;
use crate::view::{
    Copied, Do, Failure, Heater, Job, Minutes, Origin, Refused, Screen, Side, Sliced, Source,
    Spool, Step, View,
};
use crate::words;

/// A line, and a smaller one below it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub title: String,
    pub detail: String,
}

/// Writes a time of day the way it is written where the reader lives.
pub type Clock<'a> = &'a dyn Fn(Timestamp) -> String;

pub fn text(title: impl Into<String>, detail: impl Into<String>) -> Text {
    Text {
        title: title.into(),
        detail: detail.into(),
    }
}

/// The word at the top of a page.
pub fn state(screen: &Screen) -> &'static str {
    match screen {
        Screen::Guard { .. } => "Wi-Fi off",
        Screen::NoAnswer { .. } => "No answer",
        Screen::RanOut { .. } | Screen::Paused { .. } | Screen::NeedsLook { .. } => "Paused",
        Screen::GettingReady { .. } => "Getting ready",
        Screen::Printing => "Printing",
        Screen::Stopped { .. } => "Stopped",
        Screen::Finished { .. } => "Finished",
        Screen::Nothing => "Ready",
    }
}

/// Why a key is locked.
pub fn lock(lock: &Lock, clock: Clock<'_>) -> Text {
    let at = lock.until.map(clock);
    match &lock.why {
        Why::OldPage => text(
            "This page was old",
            "It is up to date now. Look again, then press.",
        ),
        Why::NoAnswer => text("The printer isn’t answering", "Try again when it is back."),
        Why::WifiIsOn => text("The Wi-Fi is on already", "There is nothing to switch on."),
        Why::BedNotClear => text(
            "The bed is not marked as clear",
            "Look at it first, then tick the box.",
        ),
        Why::StillPrinting { name } => text(
            format!("{name} is still printing"),
            match at {
                Some(at) => format!("This one can start when it is done, at about {at}."),
                None => "This one can start when it is done.".to_owned(),
            },
        ),
        Why::Printing => text(
            "Locked while it prints",
            match at {
                Some(at) => format!("Until about {at}. Moving parts by hand would ruin the layer."),
                None => "Moving parts by hand would ruin the layer.".to_owned(),
            },
        ),
        Why::Feeding => text(
            "Locked while it prints",
            match at {
                Some(at) => format!("Until about {at}. The print needs its filament where it is."),
                None => "The print needs its filament where it is.".to_owned(),
            },
        ),
        Why::NothingPrints => text("Nothing is printing", "This key is for a print."),
        Why::NotPaused => text("It isn’t paused", "The printer is printing already."),
        Why::AlreadyPaused => text("It is paused already", "Press Resume to carry on."),
        Why::DoorOpen => text("The door is open", "Close it before you start."),
        Why::NoStick => text(
            "No USB stick in the printer",
            "Files are stored on it, so a print can’t start. Put the stick in.",
        ),
        Why::StickFaulty => text(
            "The USB stick can’t be used",
            "Format it as exFAT on the printer’s own screen.",
        ),
        Why::StickReadOnly => text(
            "The USB stick can only be read",
            "Files are stored on it, so a print can’t start. Put another one in.",
        ),
        Why::Drying => text(
            "Filament is drying",
            match at {
                Some(at) => format!(
                    "A print can start at about {at}. Or stop the drying on the Filament tab."
                ),
                None => "Stop the drying on the Filament tab first.".to_owned(),
            },
        ),
        Why::NotDrying => text("Nothing is drying", "The AMS has stopped already."),
        Why::Loading { from } => text(
            format!("{} is being loaded", place_of(*from)),
            "This can start when that is done, in about 2 minutes.",
        ),
        Why::NoSpoolFits { side, kind } => text(
            format!("No spool fits the {} nozzle", side.name()),
            format!(
                "It needs {}. Put a spool in, or choose one outside.",
                materials::said(kind)
            ),
        ),
        Why::OtherNozzle { side, needs, has } => text(
            "This file needs another nozzle",
            format!(
                "It was sliced for {} mm. The {} nozzle is {} mm.",
                words::nozzle(*needs),
                side.name(),
                words::nozzle(*has)
            ),
        ),
        Why::NotThere => text("This file is gone", "Send it again from the laptop."),
        Why::ColdNozzle { side } => text(
            format!("The {} nozzle is cold", side.name()),
            "Heat it to 180° first, or the filament is ground down.",
        ),
        Why::SlotEmpty { slot } => text(
            format!("Slot {slot} is empty"),
            "Push a filament end in until the AMS pulls it.",
        ),
        Why::NotInNozzle => text(
            "This spool isn’t in a nozzle",
            "There is nothing to pull back.",
        ),
        Why::NothingAsked => text("The printer has moved on", "It isn’t waiting any more."),
        Why::FilamentInNozzle => text(
            "Filament is still in a nozzle",
            "Unload it first. Drying would bake it in.",
        ),
        Why::EndsNotOut => text(
            "The filament ends are still in the AMS",
            "Pull them out, fasten them to their spools, then tick the box.",
        ),
        Why::HasChip => text("This spool has a chip", "It fills in its own details."),
        Why::TooHot { most } => text("That is too hot", format!("At most {most}° here.")),
        Why::TooCool { least } => text("That is too cool", format!("At least {least}° here.")),
        Why::NoSuchStep => text(
            "That can’t be set",
            "The app is newer than the server, or older.",
        ),
        Why::LastPart => text(
            "This is the last part",
            "Stop the print instead. Nothing would be left to finish.",
        ),
        Why::AlreadySkipped => text("This part is left out already", "Choose another one."),
    }
}

/// What a key is called when it did not work.
fn key(what: &Do) -> &'static str {
    match what {
        Do::Start { .. } => "Start",
        Do::Pause => "Pause",
        Do::Resume => "Resume",
        Do::Stop => "Stop",
        Do::Skip { .. } => "Skip a part",
        Do::Light { .. } => "Light",
        Do::Speed { .. } => "Speed",
        Do::Heat { what, .. } => what.name(),
        Do::WarmUp { .. } => "Warm up",
        Do::Air { .. } => "The air path",
        Do::Fan { which, .. } => which.name(),
        Do::Home => "Home",
        Do::Move { .. } => "The move",
        Do::Push { mm, .. } if *mm < 0 => "Pull back",
        Do::Push { .. } => "Push out",
        Do::Load { .. } => "Load",
        Do::Unload { .. } => "Unload",
        Do::CameOut { .. } => "The answer",
        Do::ReadChip { .. } => "Read again",
        Do::SetSpool { .. } | Do::TakeOff { .. } => "Save",
        Do::Dry { .. } => "Start drying",
        Do::StopDrying => "Stop drying",
        Do::BedIsClear { .. } => "The tick",
        Do::TellMe { .. } => "Tell me",
        Do::WifiOn => "The Wi-Fi",
        Do::TestAlert => "The test alert",
        Do::TryNow => "Try now",
    }
}

/// What a key says from the press until the printer's report confirms it.
pub fn doing(what: &Do) -> &'static str {
    match what {
        Do::Start { .. } => "Starting",
        Do::Pause => "Pausing",
        Do::Resume => "Resuming",
        Do::Stop => "Stopping",
        Do::Skip { .. } => "Skipping",
        Do::Load { .. } => "Loading",
        Do::Unload { .. } => "Unloading",
        Do::ReadChip { .. } => "Reading",
        Do::Dry { .. } => "Starting",
        Do::StopDrying => "Stopping",
        Do::Home => "Homing",
        Do::SetSpool { .. } | Do::TakeOff { .. } => "Saving",
        Do::WifiOn => "Switching on",
        Do::TryNow => "Trying",
        _ => "Sending",
    }
}

/// Why a file that arrived is not kept. `name` as it was sent, `cube.3mf`.
pub fn refused(name: &str, refused: &Refused) -> Text {
    match refused {
        Refused::NotSliced => text(
            format!("{name} isn’t sliced"),
            "Slice it in OrcaSlicer, then send it again. The name then ends in .gcode.3mf.",
        ),
        Refused::OtherPrinter { model } => text(
            "This file is for another printer",
            match model_name(model) {
                Some(model) => {
                    // The names are read letter by letter, and A, H and X begin with a vowel.
                    let article = if model.starts_with('P') { "a" } else { "an" };
                    format!(
                        "It was sliced for {article} {model}. Choose the X2D in OrcaSlicer and slice it again."
                    )
                }
                None => "Choose the X2D in OrcaSlicer and slice it again.".to_owned(),
            },
        ),
        Refused::TooBig => text("This file is too big", "The app takes files up to 1 GB."),
        Refused::Unreadable => text(
            format!("{name} can’t be read"),
            "It may be damaged. Slice it again, then send it again.",
        ),
        Refused::NoRoom => text(
            "No room left on the server",
            "Delete files you no longer need, then send it again.",
        ),
    }
}

/// The maker's other printers, by the number in a sliced file.
fn model_name(number: &str) -> Option<&'static str> {
    Some(match number {
        "BL-P001" => "X1 Carbon",
        "BL-P002" => "X1",
        "C11" => "P1P",
        "C12" => "P1S",
        "C13" => "X1E",
        "N1" => "A1 mini",
        "N2S" => "A1",
        "N7" => "P2S",
        "N9" => "A2L",
        "N10" => "H3C",
        "N11" => "P3C",
        "O1D" => "H2D",
        "O1E" => "H2D Pro",
        "O1S" => "H2S",
        "O1C" | "O1C2" => "H2C",
        _ => return None,
    })
}

/// Why a press had no effect. It takes the place of the line it is about.
pub fn failure(what: &Do, failure: &Failure) -> Text {
    match failure {
        Failure::NoEffect => text(
            format!("{} didn’t work", key(what)),
            match what {
                Do::Pause | Do::Stop => "The printer is still printing. Press it again.",
                Do::Resume => "The printer is still paused. Press it again.",
                Do::Start { .. } => "The printer hasn’t started. Press Start again.",
                Do::Light { .. } => "The lamp hasn’t changed. Press it again.",
                Do::Dry { .. } => "Start it on the printer’s own screen.",
                Do::ReadChip { .. } => "No chip was found. Turn the spool a little and try again.",
                _ => "The printer hasn’t changed. Press it again.",
            },
        ),
        Failure::Refused { reason } => text(
            match what {
                Do::Dry { .. } => "Drying can’t start".to_owned(),
                _ => format!("{} didn’t work", key(what)),
            },
            match reason {
                Some(reason) => format!("The printer says: {reason}"),
                None => "The printer said no.".to_owned(),
            },
        ),
        Failure::CopyingStopped { done, of } => text(
            "The file didn’t reach the printer",
            format!(
                "Copying stopped at {}. Press Start again.",
                words::part_of(*done, *of)
            ),
        ),
        Failure::Locked { why } => text(format!("{} didn’t work", key(what)), in_the_way(why)),
        Failure::OtherPrint => text(
            format!("{} didn’t work", key(what)),
            "By then the printer had begun with another print.",
        ),
        Failure::ChamberTooWarm => text(
            "The chamber is too warm",
            "This filament would go soft. Open the door, and load it when the chamber has cooled down.",
        ),
        Failure::AmsTooWarm => text(
            "The AMS is too warm",
            "This filament would go soft. Load it when the AMS has cooled down.",
        ),
        Failure::ChamberStaysOff => text(
            "The chamber stays off",
            "PLA, PETG and TPU go soft in a warm chamber. Take them out first.",
        ),
        Failure::FilamentAtOutlet => text(
            "Drying can’t start",
            "Filament is still at the outlet. Unload it first.",
        ),
        Failure::RulesMissing => text(
            "The Wi-Fi stays off",
            "The rules aren’t loaded. Load them again on the server, then press this once more.",
        ),
        Failure::AlertNotSent => text(
            "The alert could not be sent",
            "The message server doesn’t answer.",
        ),
    }
}

/// A lock in one line, for a start that was allowed when it was pressed.
fn in_the_way(why: &Why) -> String {
    let lock = lock(&why.clone().into(), &|_| String::new());
    format!("{}. {}", lock.title, lock.detail)
}

/// How the page Needs a look explains one of the printer's messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub title: &'static str,
    pub sentence: String,
    /// For the log and the alerts, after "Paused:".
    pub short: &'static str,
}

/// `code` as the manual writes it, `0300 8003`.
pub fn look(code: &str, layer: Option<u32>, parts: usize) -> Look {
    known_look(code, layer, parts).unwrap_or_else(|| Look {
        title: "The printer paused itself",
        sentence: "Its message below says why.".to_owned(),
        short: "see its message",
    })
}

/// The messages that matter most have words of their own.
fn known_look(code: &str, layer: Option<u32>, parts: usize) -> Option<Look> {
    let known = |title, sentence: &str, short| Look {
        title,
        sentence: sentence.to_owned(),
        short,
    };
    Some(match code {
        "0300 8003" | "0C00 8042" | "0C00 C004" | "0C00 0300 0003 0008" | "0C00 0300 0003 001B" => Look {
            title: if parts > 1 {
                "A part may have come loose"
            } else {
                "The print may have come loose"
            },
            sentence: match layer {
                Some(layer) => format!(
                    "The printer saw loose strands at layer {layer} and paused itself. Look at the picture, then choose."
                ),
                None => "The printer saw loose strands and paused itself. Look at the picture, then choose."
                    .to_owned(),
            },
            short: "loose strands",
        },
        "0300 8014" => known(
            "Filament may stick to the nozzle",
            "If you see a clump, stop the print and clean the nozzle. If not, resume.",
            "a clump at the nozzle",
        ),
        "0C00 8005" | "0300 800A" => known(
            "The waste chute is full",
            "Old filament has piled up in it. Clear it, then resume.",
            "the waste chute is full",
        ),
        "0300 8017" | "0500 806E" | "0C00 0300 0002 0010" => known(
            "Something is lying on the bed",
            "Take it off, then resume.",
            "something on the bed",
        ),
        "0300 800F" | "0300 8042" => known(
            "The door is open",
            "Close the door and the top cover, then resume.",
            "the door is open",
        ),
        "0300 800D" | "0300 801C" | "0300 802F" => known(
            "Too little filament comes out",
            "Look at the print. If it is good enough, resume.",
            "too little filament",
        ),
        "0300 8011" => known(
            "Another plate is on the bed",
            "The file was sliced for a different one. Change the plate, then resume.",
            "another plate",
        ),
        "0300 8007" => known(
            "The power went out",
            "If the print still sticks to the bed, it can go on. Look at the picture first.",
            "the power went out",
        ),
        "0500 8084" => known(
            "The camera is dirty",
            "Wipe it, then resume.",
            "the camera is dirty",
        ),
        _ if is_stuck(code) => known(
            "The filament is stuck",
            "Free the spool, then resume.",
            "the filament is stuck",
        ),
        _ => return None,
    })
}

/// `0700 8003` to `0700 8010`, and the same for the spools outside.
pub fn is_stuck(code: &str) -> bool {
    let Some((part, rest)) = code.split_once(' ') else {
        return false;
    };
    let step = u32::from_str_radix(rest, 16).unwrap_or(0);
    matches!(part, "0700" | "07FF" | "07FE")
        && (0x8003..=0x8010).contains(&step)
        && !crate::confirm::ASKS.contains(&code)
}

/// Whether the app knows more about a message than its number.
pub fn is_known(code: &str) -> bool {
    known_look(code, None, 1).is_some()
}

/// `layer 437 of 500`, as far as it is known.
fn at_layer(layer: Option<u32>, layers: Option<u32>) -> Option<String> {
    Some(match (layer?, layers) {
        (layer, Some(layers)) => format!("layer {layer} of {layers}"),
        (layer, None) => format!("layer {layer}"),
    })
}

/// The printer has paused itself.
pub fn alert_paused(code: &str, name: &str, layer: Option<u32>, layers: Option<u32>) -> Text {
    let place = at_layer(layer, layers).map(|at| format!(", {at}"));
    text(
        format!("Paused: {}", look(code, layer, 1).short),
        format!(
            "{name}{}. Look at the picture, then choose.",
            place.unwrap_or_default()
        ),
    )
}

/// The printer has given up a print.
pub fn alert_stopped(code: &str, name: &str, layer: Option<u32>, layers: Option<u32>) -> Text {
    let place = at_layer(layer, layers).map(|at| format!(" at {at}"));
    let why = known_look(code, layer, 1).map_or_else(
        || "Its message is in the app.".to_owned(),
        |look| format!("{}.", look.title),
    );
    text(
        format!("{name} stopped"),
        format!("The printer stopped it{}. {why}", place.unwrap_or_default()),
    )
}

/// The start `what` did not work, and whoever pressed it may have put the phone away since.
pub fn alert_not_started(name: &str, what: &Do, why: &Failure) -> Text {
    let detail = match why {
        Failure::NoEffect => "The printer was told to print it, and does nothing.".to_owned(),
        Failure::CopyingStopped { done, of } => format!(
            "The file didn’t reach the printer. Copying stopped at {}.",
            words::part_of(*done, *of)
        ),
        _ => failure(what, why).detail,
    };
    text(format!("{name} hasn’t started"), detail)
}

/// The printer has a warning, and goes on. `print` is the name of a print that is under way, and its layers.
pub fn alert_look(code: &str, print: Option<(&str, Option<u32>, Option<u32>)>) -> Text {
    text(
        format!("Have a look: {}", look(code, None, 1).short),
        match print {
            Some((name, layer, layers)) => {
                let place = at_layer(layer, layers).map(|at| format!(", {at}"));
                format!("{name} is still printing{}.", place.unwrap_or_default())
            }
            None => "Nothing is printing.".to_owned(),
        },
    )
}

pub fn alert_ran_out(from: Source, name: &str, layer: Option<u32>, layers: Option<u32>) -> Text {
    let place = at_layer(layer, layers).map(|at| format!(" at {at}"));
    text(
        format!("{} ran out", place_of(from)),
        format!("{name} waits{}.", place.unwrap_or_default()),
    )
}

pub fn alert_finished(
    name: &str,
    took: Option<Minutes>,
    grams: Option<u16>,
    bed: Option<u16>,
) -> Text {
    let numbers = [
        took.map(words::duration),
        grams.map(|grams| format!("{grams} g")),
    ];
    let numbers: Vec<String> = numbers.into_iter().flatten().collect();
    let numbers = (!numbers.is_empty()).then(|| format!("{}.", numbers.join(", ")));
    let bed = bed.map(|bed| {
        if bed < crate::cool::COOL {
            "The bed is cool already.".to_owned()
        } else {
            format!("The bed is still {bed}°.")
        }
    });
    let parts: Vec<String> = [numbers, bed].into_iter().flatten().collect();
    text(format!("{name} is finished"), parts.join(" "))
}

pub fn alert_bed_cool(name: &str) -> Text {
    text("The bed is cool", format!("{name} comes off now."))
}

pub fn alert_dry(hours: Option<u8>, degrees: Option<u8>) -> Text {
    let push = "Push each filament end back into its slot.";
    text(
        "Drying is done",
        match (hours, degrees) {
            (Some(hours), Some(degrees)) => format!("{hours} hours at {degrees}°. {push}"),
            _ => push.to_owned(),
        },
    )
}

pub fn alert_no_answer(layer: Option<u32>, layers: Option<u32>) -> Text {
    let place = at_layer(layer, layers).map(|at| format!(" It was at {at}."));
    text(
        "The printer isn’t answering",
        format!("For 5 minutes.{}", place.unwrap_or_default()),
    )
}

pub fn alert_guard(packets: u64) -> Text {
    let what = match packets {
        0 => "The rules were missing.".to_owned(),
        _ => format!("{} got past the first wall.", packets_said(packets)),
    };
    text(
        "The guard needs a look",
        format!("{what} The printer’s Wi-Fi is off."),
    )
}

pub fn alert_test() -> Text {
    text(
        "This is a test",
        "Alerts from the printer reach this phone.",
    )
}

/// `dry enough`, and what it means for the page Dry the filament.
pub fn humidity(percent: u8) -> (&'static str, String) {
    match percent {
        0..=30 => (
            "dry enough",
            format!("Humidity is {percent}% now, so this can wait."),
        ),
        31..=45 => (
            "a little damp",
            format!("Humidity is {percent}% now, so drying helps."),
        ),
        _ => (
            "damp",
            format!("Humidity is {percent}% now. Dry the filament before the next print."),
        ),
    }
}

/// `Slot 2`, `The spool outside`.
pub fn place_of(source: Source) -> String {
    match source {
        Source::Slot(slot) => format!("Slot {slot}"),
        Source::Outside(_) => "The spool outside".to_owned(),
    }
}

/// `PLA Matte white`, `Blue PETG`, `Support for PLA`.
pub fn spool_name(spool: &Spool) -> String {
    let colour = spool.colour.map(crate::tint::Rgb::name);
    match (&spool.name, colour) {
        (Some(name), _) if materials::is_support(&spool.kind) => name.clone(),
        (Some(name), Some(colour)) => format!("{name} {colour}"),
        (Some(name), None) => name.clone(),
        (None, Some(colour)) if !spool.kind.is_empty() => {
            words::sentence(&format!("{colour} {}", materials::said(&spool.kind)))
        }
        (None, _) if !spool.kind.is_empty() => words::sentence(materials::said(&spool.kind)),
        (None, _) => "A spool without a chip".to_owned(),
    }
}

/// `White PLA`, or `Both nozzles` when a file needs more than one filament.
pub fn filaments(file: &Sliced) -> String {
    match file.filaments.as_slice() {
        [one] => words::sentence(&format!(
            "{} {}",
            one.colour.name(),
            materials::said(&one.kind)
        )),
        _ if file.uses(Side::Left) && file.uses(Side::Right) => "Both nozzles".to_owned(),
        several => words::sentence(&format!("{} filaments", words::number(several.len()))),
    }
}

/// What stands below a line of Getting ready.
pub fn step_detail(step: Step, view: &View, copied: Option<Copied>) -> Option<String> {
    match step {
        Step::Copying => copied.map(|copied| {
            if copied.done >= copied.of {
                format!("All {} arrived", words::size(copied.of))
            } else {
                words::part_of(copied.done, copied.of)
            }
        }),
        Step::Heating => {
            let warm = |name: &str, warmth: crate::view::Warmth| {
                let (now, target) = (warmth.now?, warmth.target.filter(|&target| target > 0)?);
                Some(format!("{name} {now} of {target}"))
            };
            let parts: Vec<String> = [
                warm("left nozzle", view.heat.left)
                    .or_else(|| warm("right nozzle", view.heat.right)),
                warm("bed", view.heat.bed),
            ]
            .into_iter()
            .flatten()
            .collect();
            (!parts.is_empty()).then(|| words::sentence(&parts.join(", ")))
        }
        Step::Levelling | Step::FirstLayer => None,
    }
}

/// One line of the log: what happened, and who or how. `None` for what only a restart needs.
pub fn event(event: &Event) -> Option<Text> {
    let by = match event.by {
        Who::You => "by you, on the phone",
        Who::Printer => "on the printer’s own screen",
        Who::Guard => "by the guard",
        Who::App => "by the app",
    };
    let at_layer = |layer: &Option<u32>| match layer {
        Some(layer) => format!("by the printer, layer {layer}"),
        None => "by the printer".to_owned(),
    };
    Some(match &event.what {
        What::Joined => text("Printer switched on", "joined its private Wi-Fi"),
        What::Left => text("Printer left the Wi-Fi", "switched off, or out of reach"),
        What::SpoolPut {
            at,
            kind,
            colour,
            chip,
        } => {
            let spool = Spool {
                kind: kind.clone(),
                colour: *colour,
                ..Spool::default()
            };
            let at = match at {
                Source::Slot(slot) => format!("put in slot {slot}"),
                Source::Outside(side) => format!("put outside, on the {}", side.name()),
            };
            let how = if *chip {
                "read from the spool"
            } else {
                "it has no chip"
            };
            text(format!("{} {at}", spool_name(&spool)), how)
        }
        What::Arrived { name, from } => text(
            format!("{name} arrived"),
            match from {
                Origin::Laptop => "from the laptop",
                Origin::Phone => "from the phone",
            },
        ),
        What::Deleted { name } => text(format!("{name} deleted"), by),
        What::BedClear => text("Bed marked as clear", by),
        What::Started { name, .. } => text(format!("{name} started"), by),
        What::Found { name, .. } => text(
            format!("{name} is printing"),
            "started while the server was off",
        ),
        What::Lost { name, .. } => text(format!("{name} is over"), "nobody saw how it ended"),
        What::Printing { .. } => return None,
        What::Paused {
            code: Some(code),
            layer,
            ..
        } => text(
            format!("Paused: {}", look(code, None, 1).short),
            at_layer(layer),
        ),
        What::Paused { .. } => text("Paused", by),
        What::RanOut { from, layer, .. } => {
            text(format!("{} ran out", place_of(*from)), at_layer(layer))
        }
        What::Resumed { .. } => text("Resumed", by),
        What::Skipped { part, .. } => text(format!("Part {part} left out"), by),
        What::Stopped {
            name, code, layer, ..
        } => text(
            format!("{name} stopped"),
            match (code, layer) {
                (Some(_), _) => at_layer(layer),
                (None, Some(layer)) => format!("{by}, layer {layer}"),
                (None, None) => by.to_owned(),
            },
        ),
        What::Finished {
            name, took, grams, ..
        } => {
            let took = took.map(words::duration);
            let grams = grams.map(|grams| format!("{grams} g"));
            let parts: Vec<String> = [took, grams].into_iter().flatten().collect();
            text(format!("{name} finished"), parts.join(", "))
        }
        What::Warned { code, layer } => text(
            format!("Have a look: {}", look(code, None, 1).short),
            at_layer(layer),
        ),
        What::HeatOff { minutes } => text(
            "Heat switched off",
            format!("after {minutes} minutes without a print"),
        ),
        What::Loaded { from } => text(format!("{} loaded", place_of(*from)), by),
        What::Unloaded { from } => text(format!("{} unloaded", place_of(*from)), by),
        What::Drying { degrees, hours, .. } => text(
            "Drying started",
            match (hours, degrees) {
                (Some(hours), Some(degrees)) => format!("{hours} hours at {degrees}°"),
                _ => by.to_owned(),
            },
        ),
        What::DryingEnded { done: true } => text("Drying is done", "by the printer"),
        What::DryingEnded { done: false } => text("Drying stopped", by),
        What::WifiOff { packets: 0 } => {
            text("Wi-Fi switched off", "by the guard, the rules were missing")
        }
        What::WifiOff { packets } => text(
            "Wi-Fi switched off",
            format!("by the guard, after {}", packets_said(*packets)),
        ),
        What::WifiOn => text("Wi-Fi switched on again", by),
        What::Connected => text("Printer connected", by),
    })
}

/// `1 packet`, `3 packets`.
pub fn packets_said(packets: u64) -> String {
    if packets == 1 {
        "1 packet".to_owned()
    } else {
        format!("{packets} packets")
    }
}

/// The sentence below "The printer isn’t answering".
pub fn carries_on(job: Option<&Job>, at: Option<&str>, clock: Clock<'_>) -> String {
    let Some(job) = job.filter(|job| job.ended.is_none()) else {
        return "Nothing was printing when it was last heard.".to_owned();
    };
    let mut text = "A print carries on without the app.".to_owned();
    if let (Some(layer), Some(layers)) = (job.layer, job.layers) {
        text += &match at {
            Some(at) => format!(" At {at} it was at layer {layer} of {layers}"),
            None => format!(" It was at layer {layer} of {layers}"),
        };
        text += &match job.done_at {
            Some(done) => format!(", due at {}.", clock(done)),
            None => ".".to_owned(),
        };
    }
    text
}

/// `of the left nozzle`, for the heat keys.
pub fn heater(side: Side) -> Heater {
    match side {
        Side::Left => Heater::Left,
        Side::Right => Heater::Right,
    }
}
