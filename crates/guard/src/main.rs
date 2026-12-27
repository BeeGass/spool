//! Keeps the 3D printer in a network of its own. It loads the rules that do it, watches what they count, and
//! does the three things as root that the console may ask for.
//!
//! The rules in the kernel do the stopping. This only reads what they have counted, and switches the
//! printer's Wi-Fi off if they are not there or one of them has failed. The rules are in `files/rules.nft`,
//! and the units that start this in `packaging/linux/systemd`.

mod ask;
mod error;
mod keys;
mod machine;
mod places;
#[cfg(test)]
mod pretend;
mod radio;
mod settings;
mod setup;
mod systemd;
mod table;
mod watch;

use std::env;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lexopt::Parser;
use lexopt::prelude::*;

use crate::error::{Error, Result};
use crate::keys::RANDOM;
use crate::machine::{Machine, ThisOne};
use crate::places::Places;
use crate::settings::Settings;
use crate::setup::Here;
use crate::systemd::Systemd;

const CONFIG: &str = "/etc/spool/guard.conf";

const HELP: &str = "\
Keeps the 3D printer in a Wi-Fi of its own on this computer, from which nothing leads anywhere.

  spool-guard setup --country <US> [options]   Gives the printer such a Wi-Fi, with the next start
  spool-guard remove                           Takes it away again, with the next start
  spool-guard rules                            Prints the rules that keep the printer in

For `setup`:
  --country <US>             Where this computer is. Each country has its own rules for radios
  --radio <wlan0>            The radio for the printer, if there is more than one that is free
  --network <printer-only>   The name of the Wi-Fi
  --channel <6>              1, 6 or 11: whichever is quietest where the printer stands
  --capabilities <list>      What the radio can do beyond the usual, such as SHORT-GI-20
  --address <10.77.0.1/30>   This computer's address in that Wi-Fi, in a network that nothing else uses

The units of systemd call the others:
  load                       Puts the rules in place
  password                   Makes the password of the Wi-Fi, unless there is one
  radio                      Writes down for hostapd what the Wi-Fi is like
  watch                      Reads what the rules have counted, and switches the Wi-Fi off if they fail
  look [--before-loading]    Does that once: before other rules are loaded, or when the computer goes off
  ask                        Does what the console has asked for: open, pin or on

  --config <file>            The settings, /etc/spool/guard.conf
  --version, --help
";

/// The settings that `setup` takes from the command line.
const SETTINGS: [&str; 6] = [
    "address",
    "capabilities",
    "channel",
    "country",
    "network",
    "service",
];

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Request {
    Help,
    Version,
    Setup {
        radio: Option<String>,
        changes: Vec<(String, String)>,
    },
    Remove,
    Rules,
    Load,
    Password,
    Radio,
    Watch,
    Look {
        before_loading: bool,
    },
    Ask,
}

fn main() -> ExitCode {
    let (request, config) = match request(Parser::from_env()) {
        Ok(asked) => asked,
        Err(error) => {
            eprintln!("spool-guard: {error}. `spool-guard --help` has everything that it can do");
            return ExitCode::from(2);
        }
    };
    match carry_out(request, &config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("spool-guard: {error}");
            ExitCode::FAILURE
        }
    }
}

fn request(mut arguments: Parser) -> std::result::Result<(Request, PathBuf), lexopt::Error> {
    let mut command = None;
    let mut config = PathBuf::from(CONFIG);
    let mut before_loading = false;
    let mut radio = None;
    let mut changes = Vec::new();
    while let Some(argument) = arguments.next()? {
        match argument {
            Short('h') | Long("help") => return Ok((Request::Help, config)),
            Short('V') | Long("version") => return Ok((Request::Version, config)),
            Long("config") => config = arguments.value()?.into(),
            Long("before-loading") => before_loading = true,
            Long("radio") => radio = Some(arguments.value()?.string()?),
            Long(name) if SETTINGS.contains(&name) => {
                let name = name.to_owned();
                changes.push((name, arguments.value()?.string()?));
            }
            Value(word) if command.is_none() => command = Some(word.string()?),
            other => return Err(other.unexpected()),
        }
    }
    let request = match command.as_deref() {
        Some("setup") => Request::Setup { radio, changes },
        // Nothing else takes any of them.
        Some(_) if radio.is_some() || !changes.is_empty() => {
            return Err("only `setup` changes the settings".into());
        }
        Some("look") => Request::Look { before_loading },
        Some(_) if before_loading => return Err("only `look` takes --before-loading".into()),
        Some("remove") => Request::Remove,
        Some("rules") => Request::Rules,
        Some("load") => Request::Load,
        Some("password") => Request::Password,
        Some("radio") => Request::Radio,
        Some("watch") => Request::Watch,
        Some("ask") => Request::Ask,
        Some(other) => return Err(format!("there is no command `{other}`").into()),
        None => return Err("a command is missing".into()),
    };
    Ok((request, config))
}

fn carry_out(request: Request, config: &Path) -> Result<()> {
    let root = Path::new("/");
    let places = Places::under(root);
    let settings = || Settings::load(config);
    // They are always installed together.
    let program = env::current_exe()
        .map(|guard| guard.with_file_name("spool"))
        .unwrap_or_else(|_| "/usr/bin/spool".into());
    let here = Here {
        machine: &ThisOne,
        root,
        config,
        program: &program,
    };
    match request {
        Request::Help => {
            println!("{HELP}");
            Ok(())
        }
        Request::Version => {
            println!("spool-guard {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Request::Setup { radio, changes } => {
            as_root()?;
            here.set_up(radio.as_deref(), &changes)?;
            println!(
                "The printer gets its own Wi-Fi with the next start of this computer, because its radio gets \
                 another name then. After that the app shows the name and the password of the Wi-Fi."
            );
            Ok(())
        }
        Request::Remove => {
            as_root()?;
            here.remove()?;
            println!(
                "The printer's Wi-Fi is off. The rules around it are gone with the next start of this computer."
            );
            Ok(())
        }
        Request::Rules => {
            print!("{}", settings()?.rules());
            Ok(())
        }
        Request::Load => ThisOne.load(&places, &settings()?),
        Request::Password => {
            let mut random = File::open(RANDOM).map_err(|error| Error::file(RANDOM, error))?;
            keys::prepare(&places, &mut random)
        }
        Request::Radio => places.write_wifi(&settings()?.hostapd()),
        Request::Watch => {
            let systemd = Systemd::new(env::var_os("NOTIFY_SOCKET"));
            watch::run(&ThisOne, &places, settings()?.address, &systemd)
        }
        Request::Look { before_loading } => {
            watch::once(&ThisOne, &places, settings()?.address, before_loading)
        }
        Request::Ask => ask::run(&ThisOne, &places, &settings()?),
    }
}

fn as_root() -> Result<()> {
    if rustix::process::geteuid().is_root() {
        return Ok(());
    }
    let why = "only root can change that, so it needs `sudo` before it";
    Err(Error::Setup(why.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Option<Request> {
        let asked = request(Parser::from_args(line.split_whitespace())).ok();
        asked.map(|(request, _)| request)
    }

    #[test]
    fn each_command_takes_only_what_belongs_to_it() {
        for (line, expected) in [
            ("load", Request::Load),
            ("password", Request::Password),
            ("radio", Request::Radio),
            ("watch", Request::Watch),
            ("ask", Request::Ask),
            ("rules", Request::Rules),
            ("remove", Request::Remove),
            (
                "look",
                Request::Look {
                    before_loading: false,
                },
            ),
            (
                "look --before-loading",
                Request::Look {
                    before_loading: true,
                },
            ),
            (
                "setup --country US --radio wlan1 --channel 11",
                Request::Setup {
                    radio: Some("wlan1".to_owned()),
                    changes: vec![
                        ("country".to_owned(), "US".to_owned()),
                        ("channel".to_owned(), "11".to_owned()),
                    ],
                },
            ),
            ("watch --help", Request::Help),
            ("--version", Request::Version),
        ] {
            assert_eq!(parsed(line), Some(expected), "{line}");
        }
        for wrong in [
            "",
            "guess",
            "password now",
            "watch --before-loading",
            "load --country US",
            "remove --radio wlan0",
            "setup --contry US",
            "--config",
        ] {
            assert_eq!(parsed(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_settings_are_where_the_packages_put_them() {
        let config = |line: &str| {
            let asked = request(Parser::from_args(line.split_whitespace()));
            asked.unwrap().1
        };
        assert_eq!(config("load"), Path::new("/etc/spool/guard.conf"));
        assert_eq!(config("load --config here.conf"), Path::new("here.conf"));
    }
}
