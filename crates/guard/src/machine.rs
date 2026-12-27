//! The programs that the guard runs, and the clocks.

use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustix::time::{ClockId, clock_gettime};
use spool_core::time::{Moment, Now, Timestamp};

use crate::error::{Error, Result};
use crate::places::Places;
use crate::settings::Settings;
use crate::table::{Table, is_listed};

/// The unit that makes the printer's Wi-Fi.
const WIFI: &str = "spool-wifi.service";

/// Where the kernel says which start of the machine this is.
const BOOT: &str = "/proc/sys/kernel/random/boot_id";

/// What systemd knows about the printer's Wi-Fi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wifi {
    /// Off, or going off.
    Off,
    /// It is about to start, and nothing holds it back any more except somebody who stops it.
    Starting,
    On,
}

/// Everything that a test has to answer in place of the machine.
pub trait Machine {
    /// Runs a program and gives back what it printed. It is an error if the program says that it failed.
    fn run(&self, program: &'static str, arguments: &[&str]) -> Result<String>;

    fn now(&self) -> Now;

    /// Another name for each start of the machine.
    fn boot(&self) -> Result<String>;

    /// The table in the kernel, or `None` if it is not there.
    fn table(&self) -> Result<Option<Table>> {
        let list = ["--json", "list", "table", "inet", Table::NAME];
        match self.run("nft", &list) {
            Ok(text) => Ok(Some(Table::read(&text)?)),
            // This happens if there is no such table, but also if nft cannot read any. Only the first is an
            // alarm, so the list of all tables has to tell the two apart.
            Err(error) => match is_listed(&self.run("nft", &["--json", "list", "tables"])?)? {
                true => Err(error),
                false => Ok(None),
            },
        }
    }

    /// Puts the rules in place of the ones that are there, in one step.
    fn load(&self, places: &Places, settings: &Settings) -> Result<()> {
        places.write_rules(&settings.rules())?;
        let file = places.rules_file();
        self.run("nft", &["-f", &file.to_string_lossy()]).map(drop)
    }

    fn wifi(&self) -> Result<Wifi> {
        let state = ["show", "--property=ActiveState", "--value", WIFI];
        Ok(Wifi::read(self.run("systemctl", &state)?.trim()))
    }

    fn start_wifi(&self) -> Result<()> {
        self.tell_wifi("start")
    }

    fn stop_wifi(&self) -> Result<()> {
        self.tell_wifi("stop")
    }

    /// Does nothing if it is not running. One that is just starting has not read its files yet.
    fn restart_wifi(&self) -> Result<()> {
        self.tell_wifi("try-restart")
    }

    /// Without waiting for it. The Wi-Fi itself waits for the watcher, and the two must not wait for each
    /// other.
    fn tell_wifi(&self, what: &str) -> Result<()> {
        self.run("systemctl", &[what, "--no-block", WIFI]).map(drop)
    }
}

impl Wifi {
    /// `state` is the `ActiveState` of the unit.
    fn read(state: &str) -> Self {
        match state {
            "active" | "reloading" | "refreshing" => Self::On,
            "activating" => Self::Starting,
            _ => Self::Off,
        }
    }
}

/// The machine that this program runs on.
#[derive(Clone, Copy, Debug)]
pub struct ThisOne;

impl Machine for ThisOne {
    fn run(&self, program: &'static str, arguments: &[&str]) -> Result<String> {
        let output = Command::new(program)
            .args(arguments)
            // Some of the answers are read here.
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
            .map_err(|source| Error::Start { program, source })?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        Err(Error::Failed {
            command: format!("{program} {}", arguments.join(" ")),
            said: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }

    fn now(&self) -> Now {
        // It counts from the start of the machine, so all programs on it see the same number.
        let up = Duration::try_from(clock_gettime(ClockId::Monotonic)).unwrap_or_default();
        Now {
            wall: time_of_day(SystemTime::now()),
            up: Moment(up.as_millis() as u64),
        }
    }

    fn boot(&self) -> Result<String> {
        let name = fs::read_to_string(BOOT).map_err(|error| Error::file(BOOT, error))?;
        Ok(name.trim_end().to_owned())
    }
}

pub fn time_of_day(time: SystemTime) -> Timestamp {
    let passed = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    Timestamp(passed.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pretend::{Pretend, saved};

    #[test]
    fn a_missing_table_is_something_else_than_an_nft_that_does_not_work() {
        let machine = Pretend::new();
        assert!(machine.table().unwrap().is_some_and(|table| table.whole));
        machine.table.replace(None);
        assert_eq!(machine.table().unwrap(), None);
        machine.nft_works.set(false);
        assert!(matches!(machine.table(), Err(Error::Failed { .. })));
        machine.table.replace(Some(saved(&[])));
        assert!(machine.table().is_err());
    }

    #[test]
    fn a_wifi_that_is_about_to_start_is_not_off() {
        for (state, wifi) in [
            ("active", Wifi::On),
            ("reloading", Wifi::On),
            ("refreshing", Wifi::On),
            // Also in the pause after it has failed.
            ("activating", Wifi::Starting),
            ("deactivating", Wifi::Off),
            ("inactive", Wifi::Off),
            ("failed", Wifi::Off),
        ] {
            assert_eq!(Wifi::read(state), wifi, "{state}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn each_start_of_the_machine_has_a_name_of_its_own() {
        let boot = ThisOne.boot().unwrap();
        assert_eq!((boot.len(), boot.matches('-').count()), (36, 4), "{boot}");
        assert_eq!(ThisOne.boot().unwrap(), boot);
    }

    #[test]
    fn a_program_that_fails_is_an_error_with_its_own_words() {
        let shell = |script| ThisOne.run("sh", &["-c", script]);
        assert_eq!(shell("echo yes").unwrap(), "yes\n");
        let error = shell("echo no >&2; exit 3").unwrap_err();
        assert_eq!(error.to_string(), "`sh -c echo no >&2; exit 3` failed: no");
        assert!(matches!(
            ThisOne.run("no-such-program", &[]),
            Err(Error::Start { .. })
        ));
    }

    #[test]
    fn the_clock_that_counts_never_goes_back() {
        let first = ThisOne.now();
        let second = ThisOne.now();
        assert!(first.up > Moment(0) && second.up >= first.up);
    }
}
