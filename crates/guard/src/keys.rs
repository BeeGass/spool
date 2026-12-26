//! The password of the printer's Wi-Fi, and which devices may use it.

use std::fmt;
use std::io::{self, Read};
use std::str::FromStr;

use thiserror::Error;

use crate::error::{Error, Result};
use crate::places::Places;

/// Where the letters come from.
pub const RANDOM: &str = "/dev/random";

/// Without `l`, `i` and `o`, which look like other characters on a small screen.
const LETTERS: &[u8; 23] = b"abcdefghjkmnpqrstuvwxyz";

/// 20 letters out of 23 are about 90 bits.
const LENGTH: usize = 20;

/// Bytes from here on would make the first letters more likely than the others.
const FAIR: u8 = 230;

/// In hostapd's file this address stands for every device.
const ANY: Mac = Mac([0; 6]);

const ABOUT: &str =
    "# Who may join the printer's Wi-Fi, and with which password. spool-guard writes this.";

/// Neither this nor a type that contains it can be printed by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(String);

/// The address of a radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mac([u8; 6]);

/// The file from which hostapd reads who may join.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub password: Password,
    /// The printer, once it is known which device that is.
    pub device: Option<Mac>,
    /// Any device that knows the password may join.
    pub open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("this is not a list of devices and their password")]
pub struct Unreadable;

/// Makes the password, unless there is one. It is in two files: hostapd's list, and one with nothing else
/// for the console, which does not get to know who is let in.
pub fn prepare(places: &Places, random: &mut impl Read) -> Result<()> {
    let shown = places.password()?;
    let list = places.keys().unwrap_or_else(|error| {
        // Without a list hostapd does not start. The page First start pins the printer again.
        eprintln!(
            "spool-guard: {error}. Until one is pinned, any device with the password may join"
        );
        None
    });
    let password = match list {
        Some(keys) => keys.password,
        None => {
            let password = match &shown {
                Some(password) => password.clone(),
                None => Password::draw(random).map_err(|error| Error::file(RANDOM, error))?,
            };
            places.write_keys(&Keys {
                password: password.clone(),
                device: None,
                open: true,
            })?;
            password
        }
    };
    if shown.as_ref() != Some(&password) {
        places.write_password(&password)?;
    }
    Ok(())
}

impl Password {
    fn draw(random: &mut impl Read) -> io::Result<Self> {
        let mut password = String::with_capacity(LENGTH);
        while password.len() < LENGTH {
            let mut byte = [0];
            random.read_exact(&mut byte)?;
            if byte[0] < FAIR {
                password.push(LETTERS[usize::from(byte[0]) % LETTERS.len()].into());
            }
        }
        Ok(Self(password))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Password {
    type Err = Unreadable;

    /// Takes everything that WPA2 allows, in case somebody has chosen one.
    fn from_str(text: &str) -> std::result::Result<Self, Unreadable> {
        let allowed =
            (8..=63).contains(&text.len()) && text.bytes().all(|byte| matches!(byte, b' '..=b'~'));
        allowed.then(|| Self(text.to_owned())).ok_or(Unreadable)
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password")
    }
}

impl FromStr for Mac {
    type Err = Unreadable;

    fn from_str(text: &str) -> std::result::Result<Self, Unreadable> {
        let mut address = [0; 6];
        let mut parts = text.split(':');
        for byte in &mut address {
            let part = parts.next().filter(|part| part.len() == 2);
            *byte = part
                .and_then(|part| u8::from_str_radix(part, 16).ok())
                .ok_or(Unreadable)?;
        }
        match parts.next() {
            None => Ok(Self(address)),
            Some(_) => Err(Unreadable),
        }
    }
}

impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g] = self.0;
        write!(f, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{g:02x}")
    }
}

impl FromStr for Keys {
    type Err = Unreadable;

    fn from_str(text: &str) -> std::result::Result<Self, Unreadable> {
        let mut password = None;
        let mut device = None;
        let mut open = false;
        for line in text.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (mac, key) = line.split_once(' ').ok_or(Unreadable)?;
            let key: Password = key.parse()?;
            if password.get_or_insert_with(|| key.clone()) != &key {
                return Err(Unreadable);
            }
            let mac: Mac = mac.parse()?;
            if mac == ANY {
                open = true;
            } else if device.replace(mac).is_some() {
                return Err(Unreadable);
            }
        }
        Ok(Self {
            password: password.ok_or(Unreadable)?,
            device,
            open,
        })
    }
}

/// One line for each device, as hostapd wants it.
impl fmt::Display for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{ABOUT}")?;
        for mac in self.device.into_iter().chain(self.open.then_some(ANY)) {
            writeln!(f, "{mac} {}", self.password.as_str())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::*;
    use crate::pretend::Pretend;

    const PRINTER: &str = "a0:b1:c2:d3:e4:f5";
    const KEY: &str = "abcdefghjkmnpqrstuvw";

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_password_has_20_of_the_23_letters_and_each_is_as_likely_as_the_others() {
        // Every byte once: ten times each letter, and the last 26 bytes are skipped.
        let every: Vec<u8> = (0..=255).collect();
        let mut random = every.as_slice();
        let mut counts = [0; 256];
        for _ in 0..11 {
            let password = Password::draw(&mut random).unwrap();
            assert_eq!(password.as_str().len(), LENGTH);
            for letter in password.as_str().bytes() {
                counts[usize::from(letter)] += 1;
            }
        }
        assert!(
            Password::draw(&mut random).is_err(),
            "230 letters are 11 passwords and a half"
        );
        for letter in LETTERS {
            assert!((9..=10).contains(&counts[usize::from(*letter)]), "{letter}");
        }
        assert_eq!(counts.iter().sum::<i32>(), 220);
    }

    #[test]
    fn the_first_start_makes_a_password_and_the_next_keeps_it() {
        let machine = Pretend::new();
        let places = &machine.places;
        let mut random = fs::File::open("/dev/random").unwrap();
        prepare(places, &mut random).unwrap();
        let keys = places.keys().unwrap().unwrap();
        assert_eq!((keys.device, keys.open), (None, true));
        assert_eq!(
            fs::read_to_string(places.password_file()).unwrap(),
            keys.password.as_str()
        );
        assert_eq!(
            (mode(&places.keys_file()), mode(&places.password_file())),
            (0o600, 0o640)
        );

        prepare(places, &mut io::empty()).unwrap();
        assert_eq!(places.keys().unwrap(), Some(keys));
    }

    #[test]
    fn either_file_is_made_again_from_the_other() {
        let machine = Pretend::new();
        let places = &machine.places;
        let keys: Keys = format!("{PRINTER} {KEY}").parse().unwrap();
        places.write_keys(&keys).unwrap();
        prepare(places, &mut io::empty()).unwrap();
        assert_eq!(fs::read_to_string(places.password_file()).unwrap(), KEY);
        assert_eq!(
            places.keys().unwrap(),
            Some(keys),
            "the printer stays pinned"
        );

        fs::write(places.keys_file(), "a0:b1:c2").unwrap();
        prepare(places, &mut io::empty()).unwrap();
        let keys = places.keys().unwrap().unwrap();
        assert_eq!(
            (keys.password.as_str(), keys.device, keys.open),
            (KEY, None, true)
        );
    }

    #[test]
    fn the_file_has_one_line_for_each_that_may_join() {
        let lines = |device: Option<&str>, open| {
            let keys = Keys {
                password: KEY.parse().unwrap(),
                device: device.map(|mac| mac.parse().unwrap()),
                open,
            };
            let text = keys.to_string();
            assert_eq!(text.parse(), Ok(keys));
            let lines: Vec<_> = text.lines().skip(1).map(str::to_owned).collect();
            lines
        };
        let (printer, any) = (
            format!("{PRINTER} {KEY}"),
            format!("00:00:00:00:00:00 {KEY}"),
        );
        assert_eq!(lines(None, true), [any.as_str()]);
        assert_eq!(lines(Some(PRINTER), false), [printer.as_str()]);
        assert_eq!(lines(Some(PRINTER), true), [printer, any]);
    }

    #[test]
    fn a_file_that_makes_no_sense_is_refused() {
        for wrong in [
            String::new(),
            "# only a remark\n".to_owned(),
            format!("{PRINTER}{KEY}"),
            format!("a0:b1:c2:d3:e4 {KEY}"),
            format!("a0:b1:c2:d3:e4:f5:06 {KEY}"),
            format!("{PRINTER} short"),
            format!("{PRINTER} {KEY}\n00:00:00:00:00:00 another-password"),
            format!("{PRINTER} {KEY}\na0:b1:c2:d3:e4:f6 {KEY}"),
        ] {
            assert_eq!(wrong.parse::<Keys>(), Err(Unreadable), "{wrong}");
        }
    }

    #[test]
    fn the_password_does_not_show_up_in_messages() {
        let keys: Keys = format!("{PRINTER} {KEY}").parse().unwrap();
        assert!(!format!("{keys:?}").contains(KEY));
    }
}
