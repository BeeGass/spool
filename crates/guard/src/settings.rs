//! What is different from one computer to the next, and the files that it goes into. The files are in
//! `files/`, with names between two `@` in place of the values. The module for NixOS fills in the same ones.

use std::path::Path;
use std::{fmt, fs, io};

use spool_core::conf;

use crate::error::{Error, Result};
use crate::table::Network;

const RULES: &str = include_str!("../files/rules.nft");
const HOSTAPD: &str = include_str!("../files/hostapd.conf");

/// Everything that `guard.conf` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The name of the Wi-Fi.
    pub network: String,
    /// Two letters. Each country has its own rules for radios.
    pub country: String,
    /// 1, 6 or 11: whichever is quietest where the printer stands.
    pub channel: u8,
    /// What the radio can do beyond the usual, in the words of hostapd: `SHORT-GI-20`.
    pub capabilities: Vec<String>,
    pub address: Network,
    /// The user who runs the console. The rules let nobody else talk to the printer.
    pub service: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            network: "printer-only".to_owned(),
            country: String::new(),
            channel: 6,
            capabilities: Vec::new(),
            address: Network::default(),
            service: "spool".to_owned(),
        }
    }
}

impl Settings {
    pub fn load(file: &Path) -> Result<Self> {
        let text = fs::read_to_string(file).map_err(|error| Error::file(file, error))?;
        let wrong = |why: String| Error::file(file, io::Error::other(why));
        let mut settings = Self::default();
        for (name, value) in
            conf::read(&text).map_err(|line| wrong(format!("line {line} makes no sense")))?
        {
            settings.set(name, value).map_err(wrong)?;
        }
        if settings.country.is_empty() {
            return Err(wrong("the country is missing".to_owned()));
        }
        Ok(settings)
    }

    /// Takes one of them, or says why not. Whatever gets in here goes into files that other programs read, so
    /// it is only what cannot mean anything else there.
    pub fn set(&mut self, name: &str, value: &str) -> std::result::Result<(), String> {
        let is = |fits: bool, like: &str| {
            fits.then_some(())
                .ok_or_else(|| format!("{name}: “{value}” is not {like}"))
        };
        let made_of = |more: &str| {
            let fits = |letter: char| letter.is_ascii_alphanumeric() || more.contains(letter);
            value.chars().all(fits)
        };
        match name {
            "network" => {
                let fits = (1..=32).contains(&value.len()) && made_of(" .-_");
                is(
                    fits,
                    "a name of up to 32 letters, digits, spaces, dots and lines",
                )?;
                self.network = value.to_owned();
            }
            "country" => {
                let fits = value.len() == 2 && value.bytes().all(|byte| byte.is_ascii_alphabetic());
                is(fits, "a country in two letters, like US")?;
                self.country = value.to_ascii_uppercase();
            }
            "channel" => {
                let channel = value
                    .parse()
                    .ok()
                    .filter(|channel| (1..=13).contains(channel));
                is(channel.is_some(), "a channel from 1 to 13")?;
                self.channel = channel.unwrap_or(self.channel);
            }
            "capabilities" => {
                is(made_of("-+ "), "a list like SHORT-GI-20 LDPC")?;
                self.capabilities = value.split_whitespace().map(str::to_owned).collect();
            }
            "address" => {
                self.address = value
                    .parse()
                    .map_err(|why| format!("{name}: “{value}” does not fit: {why}"))?;
            }
            "service" => {
                is(made_of("-_") && value.len() <= 32, "the name of a user")?;
                self.service = value.to_owned();
            }
            _ => return Err(format!("there is no setting “{name}”")),
        }
        Ok(())
    }

    /// The rules for nft.
    pub fn rules(&self) -> String {
        self.fill(RULES)
    }

    /// The settings of hostapd.
    pub fn hostapd(&self) -> String {
        self.fill(HOSTAPD)
    }

    pub fn fill(&self, file: &str) -> String {
        let capabilities = self.capabilities.iter().map(|one| format!("[{one}]"));
        [
            ("@NETWORK@", self.network.clone()),
            ("@COUNTRY@", self.country.clone()),
            ("@CHANNEL@", self.channel.to_string()),
            ("@CAPABILITIES@", capabilities.collect()),
            ("@ADDRESS@", self.address.to_string()),
            ("@HOST@", self.address.host.to_string()),
            ("@PRINTER@", self.address.printer().to_string()),
            ("@EVERYBODY@", self.address.everybody.to_string()),
            ("@SERVICE@", self.service.clone()),
        ]
        .iter()
        .fold(file.to_owned(), |file, (name, value)| {
            file.replace(name, value)
        })
    }
}

/// As the file has it.
impl fmt::Display for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            network,
            country,
            channel,
            capabilities,
            address,
            service,
        } = self;
        writeln!(
            f,
            "# The 3D printer's own Wi-Fi. `spool-guard setup` writes this, and `spool-guard` reads it."
        )?;
        writeln!(f, "network = {network}")?;
        writeln!(f, "country = {country}")?;
        writeln!(f, "channel = {channel}")?;
        if !capabilities.is_empty() {
            writeln!(f, "capabilities = {}", capabilities.join(" "))?;
        }
        writeln!(f, "address = {address}")?;
        writeln!(f, "service = {service}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings {
            country: "US".to_owned(),
            ..Settings::default()
        }
    }

    fn loaded(text: &str) -> Result<Settings> {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("guard.conf");
        fs::write(&file, text).unwrap();
        Settings::load(&file)
    }

    #[test]
    fn what_was_written_is_read_again() {
        let mut settings = settings();
        assert_eq!(loaded(&settings.to_string()).unwrap(), settings);
        for (name, value) in [
            ("network", "Workshop 2.4"),
            ("country", "de"),
            ("channel", "11"),
            ("capabilities", "SHORT-GI-20 LDPC"),
            ("address", "192.168.99.5/30"),
            ("service", "450"),
        ] {
            settings.set(name, value).unwrap();
        }
        assert_eq!(settings.country, "DE");
        assert_eq!(loaded(&settings.to_string()).unwrap(), settings);
    }

    #[test]
    fn nothing_gets_in_that_could_mean_something_else() {
        for (name, value) in [
            ("network", ""),
            ("network", "a name that is far too long for a Wi-Fi"),
            ("network", "printer\" drop"),
            ("network", "printer%i"),
            ("country", "USA"),
            ("country", "1a"),
            ("channel", "14"),
            ("channel", "0"),
            ("channel", "auto"),
            ("capabilities", "SHORT-GI-20]\nssid=other"),
            ("address", "10.77.0.1"),
            ("address", "10.77.0.2/30"),
            ("address", "10.77.0.1/24"),
            ("address", "8.8.8.9/30"),
            ("service", "spool\" accept"),
            ("servcie", "spool"),
        ] {
            let mut changed = settings();
            assert!(changed.set(name, value).is_err(), "{name} = {value}");
            assert_eq!(changed, settings());
        }
        for text in ["", "country = US\nchannel", "country = US\nchannel = x"] {
            assert!(loaded(text).is_err(), "{text}");
        }
    }

    #[test]
    fn every_place_in_the_files_is_filled_in() {
        let settings = settings();
        let rules = settings.rules();
        assert!(rules.contains("ip saddr 10.77.0.2 ip daddr 10.77.0.1 ct state established"));
        assert!(rules.contains("elements = { 0.0.0.0/8, 169.254.0.0/16, 10.77.0.3, "));
        assert!(rules.contains("meta skuid \"spool\" ip daddr 10.77.0.2 tcp dport"));
        let hostapd = settings.hostapd();
        assert!(hostapd.contains("\nssid=printer-only\n") && hostapd.contains("\nht_capab=\n"));
        for file in [rules, hostapd] {
            let left = file.lines().find(|line| {
                let mut parts = line.split('@').skip(1).step_by(2);
                parts.any(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase()))
            });
            assert_eq!(left, None);
        }
    }

    #[test]
    fn hostapd_gets_what_the_radio_can_do() {
        let mut settings = settings();
        settings.set("capabilities", "SHORT-GI-20 LDPC").unwrap();
        assert!(
            settings
                .hostapd()
                .contains("\nht_capab=[SHORT-GI-20][LDPC]\n")
        );
    }
}
