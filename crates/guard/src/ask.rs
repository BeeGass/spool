//! What the console may have done as root. It creates an empty file, and nothing but the name counts.
//!
//! The console reads what the printer sends, so it might have been manipulated, and the folder with those
//! files belongs to it. That is why nothing in there is opened or followed, and nothing is deleted except the
//! three names.

use std::path::Path;

use rustix::fs::{AtFlags, CWD, Mode, OFlags, openat, unlinkat};
use rustix::io::Errno;
use spool_core::guard::{Answer, Ask};
use spool_core::time::MINUTE;

use crate::error::{Error, Result};
use crate::machine::Machine;
use crate::places::Places;
use crate::radio;
use crate::settings::Settings;
use crate::watch::ring;

/// How long any device with the password may join after `open`.
const OPEN_FOR: u64 = 15 * MINUTE;

/// Does everything that was asked for, and writes down what became of it.
pub fn run(machine: &impl Machine, places: &Places, settings: &Settings) -> Result<()> {
    for asked in take(&places.asks)? {
        let turn = places.turn()?;
        let outcome = match asked {
            Ask::Open => open(machine, places),
            Ask::Pin => pin(machine, places),
            Ask::On => on(machine, places, settings),
        };
        places.write_answer(&Answer {
            at: machine.now().wall,
            asked,
            done: matches!(outcome, Ok(true)),
        })?;
        drop(turn);
        ring(places);
        outcome?;
    }
    Ok(())
}

fn take(folder: &Path) -> Result<Vec<Ask>> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let opened = match openat(CWD, folder, flags, Mode::empty()) {
        Ok(opened) => opened,
        Err(Errno::NOENT) => return Ok(Vec::new()),
        Err(error) => return Err(Error::file(folder, error.into())),
    };
    let mut asked = Vec::new();
    for ask in Ask::ALL {
        match unlinkat(&opened, ask.name(), AtFlags::empty()) {
            Ok(()) => asked.push(ask),
            Err(Errno::NOENT) => {}
            Err(error) => return Err(Error::file(folder.join(ask.name()), error.into())),
        }
    }
    Ok(asked)
}

/// Not while somebody is in the Wi-Fi: a printer that works needs no second one beside it.
fn open(machine: &impl Machine, places: &Places) -> Result<bool> {
    let empty = radio::devices(places).is_ok_and(|devices| devices.is_empty());
    let Some(mut keys) = places.keys()? else {
        return Ok(false);
    };
    if !empty || places.alarm()?.is_some() {
        return Ok(false);
    }
    // Until a printer has been pinned, any device may join as it is.
    if keys.device.is_some() {
        keys.open = true;
        places.write_open_until(machine.now().up.plus(OPEN_FOR))?;
        places.write_keys(&keys)?;
        radio::renew(machine, places)?;
    }
    Ok(true)
}

/// Only if there is no doubt which device is the printer. The time in which any other may join is over
/// before anything else happens, and that is forgotten last: if this is broken off somewhere in between, the
/// watcher finds a time that is over, and does the rest.
fn pin(machine: &impl Machine, places: &Places) -> Result<bool> {
    let devices = radio::devices(places).unwrap_or_default();
    let ([device], Some(mut keys)) = (devices.as_slice(), places.keys()?) else {
        return Ok(false);
    };
    places.write_open_until(machine.now().up)?;
    keys.device = Some(*device);
    keys.open = false;
    places.write_keys(&keys)?;
    radio::renew(machine, places)?;
    places.forget_open_until()?;
    Ok(true)
}

/// An alarm ends only if the rules are really there afterwards. Without one they are left alone, because
/// loading them would set back to zero what they have counted since the last look.
fn on(machine: &impl Machine, places: &Places, settings: &Settings) -> Result<bool> {
    if places.alarm()?.is_some() {
        machine.load(places, settings)?;
        if !machine.table()?.is_some_and(|table| table.whole) {
            return Ok(false);
        }
        places.end_alarm()?;
    }
    machine.start_wifi()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use spool_core::guard::Off;
    use spool_core::time::Timestamp;

    use super::*;
    use crate::machine::Wifi;
    use crate::pretend::{Hostapd, LAPTOP, NETWORK, PRINTER, Pretend, saved, saved_without};
    use crate::watch;

    const ALARM: Off = Off {
        at: Timestamp(1),
        packets: 3,
        home: 0,
        internet: 3,
    };

    /// Asks as the console does, and gives back whether it was done.
    fn ask(machine: &Pretend, what: Ask) -> Result<bool> {
        fs::create_dir_all(&machine.places.asks).unwrap();
        fs::write(machine.places.asks.join(what.name()), "").unwrap();
        let outcome = run(machine, &machine.places, &Settings::default());
        let answer = fs::read(machine.places.answer_file()).unwrap();
        let answer: Answer = serde_json::from_slice(&answer).unwrap();
        assert_eq!((answer.asked, answer.at), (what, machine.now().wall));
        assert!(!machine.places.asks.join(what.name()).exists());
        outcome.map(|()| answer.done)
    }

    #[test]
    fn pin_leaves_only_the_device_that_is_there() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        machine.keys(&["any"]);
        hostapd.has(&[(LAPTOP, false), (PRINTER, true)]);
        assert!(ask(&machine, Ask::Pin).unwrap());
        assert_eq!(machine.may_join(), [PRINTER]);
        assert_eq!(hostapd.renewed(), 1);
        assert_eq!(machine.places.open_until().unwrap(), None);
    }

    #[test]
    fn the_watcher_finishes_a_pin_that_was_broken_off() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        machine.keys(&["any"]);
        hostapd.has(&[(PRINTER, true)]);
        hostapd.refuse_list();
        machine.systemctl_works.set(false);
        assert!(ask(&machine, Ask::Pin).is_err());
        // The list on the card is right, but hostapd still lets everybody in.
        assert_eq!(machine.may_join(), [PRINTER]);
        assert!(machine.told().is_empty());

        machine.systemctl_works.set(true);
        let look = || {
            let network = NETWORK.parse().unwrap();
            watch::once(&machine, &machine.places, network, false).unwrap();
        };
        look();
        look();
        assert_eq!(machine.told(), ["try-restart"]);
    }

    #[test]
    fn pin_needs_exactly_one_device() {
        let machine = Pretend::new();
        machine.keys(&["any"]);
        assert!(!ask(&machine, Ask::Pin).unwrap(), "no Wi-Fi");
        let hostapd = Hostapd::new(&machine.places);
        assert!(!ask(&machine, Ask::Pin).unwrap(), "nobody");
        hostapd.has(&[(LAPTOP, true), (PRINTER, true)]);
        assert!(!ask(&machine, Ask::Pin).unwrap(), "two");
        assert_eq!(machine.may_join(), ["any"]);
        assert_eq!(hostapd.renewed(), 0);
    }

    #[test]
    fn open_lets_any_device_in_beside_the_printer() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        machine.keys(&[PRINTER]);
        assert!(ask(&machine, Ask::Open).unwrap());
        assert_eq!(machine.may_join(), [PRINTER, "any"]);
        assert_eq!(hostapd.renewed(), 1);
        let end = machine.places.open_until().unwrap().unwrap();
        assert_eq!(end.since(machine.now().up), 15 * MINUTE);

        // The new one is the printer from now on, and the time is over.
        hostapd.has(&[(LAPTOP, true)]);
        assert!(ask(&machine, Ask::Pin).unwrap());
        assert_eq!(machine.may_join(), [LAPTOP]);
        assert_eq!(machine.places.open_until().unwrap(), None);
    }

    #[test]
    fn open_changes_nothing_before_the_first_pin() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        machine.keys(&["any"]);
        assert!(ask(&machine, Ask::Open).unwrap());
        assert_eq!(machine.may_join(), ["any"]);
        assert_eq!(machine.places.open_until().unwrap(), None);
        assert_eq!(hostapd.renewed(), 0);
    }

    #[test]
    fn open_is_refused_with_a_printer_in_the_wifi_without_a_wifi_and_during_an_alarm() {
        let machine = Pretend::new();
        machine.keys(&[PRINTER]);
        assert!(!ask(&machine, Ask::Open).unwrap());
        let hostapd = Hostapd::new(&machine.places);
        hostapd.has(&[(PRINTER, true)]);
        assert!(!ask(&machine, Ask::Open).unwrap());
        hostapd.has(&[]);
        machine.places.write_alarm(&ALARM).unwrap();
        assert!(!ask(&machine, Ask::Open).unwrap());
        assert_eq!(machine.may_join(), [PRINTER]);
    }

    #[test]
    fn on_loads_the_rules_and_only_then_ends_the_alarm() {
        let machine = Pretend::new();
        machine.table.replace(None);
        machine.wifi.set(Wifi::Off);
        machine.places.write_alarm(&ALARM).unwrap();
        assert!(!ask(&machine, Ask::On).unwrap(), "the file was empty");
        machine.loads.replace(Some(saved_without("first_wall")));
        assert!(!ask(&machine, Ask::On).unwrap(), "a wall is missing");
        assert_eq!(machine.places.alarm().unwrap(), Some(ALARM));
        assert_eq!(machine.told(), Vec::<String>::new());

        machine.loads.replace(Some(saved(&[])));
        assert!(ask(&machine, Ask::On).unwrap());
        assert_eq!(machine.places.alarm().unwrap(), None);
        assert_eq!(machine.told(), ["start"]);
        assert_eq!(machine.loaded(), 3);
    }

    /// Loading them again would set back to zero what they have counted since the watcher has last looked.
    #[test]
    fn on_without_an_alarm_leaves_the_rules_alone() {
        let machine = Pretend::new();
        machine.wifi.set(Wifi::Off);
        assert!(ask(&machine, Ask::On).unwrap());
        assert_eq!(machine.loaded(), 0);
        assert_eq!(machine.told(), ["start"]);
        assert_eq!(machine.wifi.get(), Wifi::On);
    }

    #[test]
    fn rules_that_cannot_be_loaded_are_answered_and_are_an_error() {
        let machine = Pretend::new();
        machine.nft_works.set(false);
        machine.places.write_alarm(&ALARM).unwrap();
        assert!(ask(&machine, Ask::On).is_err());
        let answer = fs::read_to_string(machine.places.answer_file()).unwrap();
        assert!(answer.contains(r#""done":false"#));
        assert_eq!(machine.places.alarm().unwrap(), Some(ALARM));
    }

    #[test]
    fn only_the_three_names_are_taken_and_nothing_is_followed() {
        let machine = Pretend::new();
        let asks = &machine.places.asks;
        assert_eq!(take(asks).unwrap(), []);
        fs::create_dir_all(asks).unwrap();
        let kept = machine.places.keys_file();
        machine.keys(&[PRINTER]);
        symlink(&kept, asks.join("pin")).unwrap();
        fs::write(asks.join("open"), "what it says does not matter").unwrap();
        fs::write(asks.join("off"), "").unwrap();
        assert_eq!(take(asks).unwrap(), [Ask::Open, Ask::Pin]);
        assert!(kept.exists() && asks.join("off").exists());

        fs::remove_file(asks.join("off")).unwrap();
        fs::remove_dir(asks).unwrap();
        let elsewhere = machine.places.keys_file().with_file_name("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("on"), "").unwrap();
        symlink(&elsewhere, asks).unwrap();
        assert!(take(asks).is_err());
        assert!(elsewhere.join("on").exists());
    }

    #[test]
    fn a_folder_in_place_of_a_file_is_an_error() {
        let machine = Pretend::new();
        fs::create_dir_all(machine.places.asks.join("on")).unwrap();
        assert!(take(&machine.places.asks).is_err());
    }
}
