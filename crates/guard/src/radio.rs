//! Asks hostapd who is in the Wi-Fi, over the socket that its own command line tool uses as well.

use std::io;
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;
use std::time::Duration;

use crate::error::Result;
use crate::keys::Mac;
use crate::machine::Machine;
use crate::places::{Places, remove};

/// hostapd answers at once, or it hangs.
const PATIENCE: Duration = Duration::from_secs(2);

/// The most devices that a radio can number, so asking for the next one comes to an end.
const MOST: usize = 2007;

struct Radio {
    socket: UnixDatagram,
    /// hostapd answers to a name in the file system, so this end has one too.
    own: PathBuf,
}

/// The devices that are in the Wi-Fi: those that have shown that they know the password.
pub fn devices(places: &Places) -> io::Result<Vec<Mac>> {
    Radio::open(places)?.devices()
}

/// Has hostapd read the list of devices again, if it runs. It sends those away that are no longer on it.
pub fn renew(machine: &impl Machine, places: &Places) -> Result<()> {
    match Radio::open(places).and_then(|radio| radio.ask("RELOAD_WPA_PSK")) {
        Ok(_) => Ok(()),
        // Starting it again does the same, only that the printer has to join again.
        Err(error) => {
            eprintln!(
                "spool-guard: hostapd does not listen, so it starts again if it runs: {error}"
            );
            machine.restart_wifi()
        }
    }
}

impl Radio {
    fn open(places: &Places) -> io::Result<Self> {
        let own = places.radio();
        // It is still there if this program was killed.
        remove(&own).map_err(io::Error::other)?;
        let radio = Self {
            socket: UnixDatagram::bind(&own)?,
            own,
        };
        radio.socket.connect(&places.hostapd)?;
        radio.socket.set_read_timeout(Some(PATIENCE))?;
        radio.socket.set_write_timeout(Some(PATIENCE))?;
        Ok(radio)
    }

    fn ask(&self, what: &str) -> io::Result<String> {
        self.socket.send(what.as_bytes())?;
        let mut answer = [0; 4096];
        let length = self.socket.recv(&mut answer)?;
        let answer = String::from_utf8_lossy(&answer[..length]);
        match answer.trim_end() {
            "FAIL" | "UNKNOWN COMMAND" => Err(io::Error::other(format!("it refused {what}"))),
            _ => Ok(answer.into_owned()),
        }
    }

    /// Each answer describes one device: its address in the first line, then a line for each thing that is
    /// known about it. The answer after the last one is empty.
    fn devices(&self) -> io::Result<Vec<Mac>> {
        let mut devices = Vec::new();
        let mut answer = self.ask("STA-FIRST")?;
        for _ in 0..MOST {
            let Some(address) = answer.lines().next() else {
                break;
            };
            let flags = answer.lines().find_map(|line| line.strip_prefix("flags="));
            if flags.is_some_and(|flags| flags.contains("[AUTHORIZED]")) {
                devices.push(address.parse().map_err(io::Error::other)?);
            }
            answer = self.ask(&format!("STA-NEXT {address}"))?;
        }
        Ok(devices)
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        if let Err(error) = remove(&self.own) {
            eprintln!("spool-guard: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pretend::{Hostapd, LAPTOP, PRINTER, Pretend};

    #[test]
    fn only_devices_that_know_the_password_are_in_the_wifi() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        assert_eq!(devices(&machine.places).unwrap(), []);
        hostapd.has(&[(LAPTOP, false), (PRINTER, true)]);
        assert_eq!(
            devices(&machine.places).unwrap(),
            [PRINTER.parse().unwrap()]
        );
        hostapd.has(&[(LAPTOP, true), (PRINTER, true)]);
        assert_eq!(devices(&machine.places).unwrap().len(), 2);
        assert!(!machine.places.radio().exists());
    }

    #[test]
    fn without_hostapd_nobody_knows() {
        let machine = Pretend::new();
        assert!(devices(&machine.places).is_err());
    }

    #[test]
    fn a_hostapd_that_does_not_take_the_new_list_is_started_again() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        renew(&machine, &machine.places).unwrap();
        assert_eq!((hostapd.renewed(), machine.told()), (1, vec![]));
        hostapd.refuse();
        renew(&machine, &machine.places).unwrap();
        assert_eq!(machine.told(), ["try-restart"]);
    }
}
