//! Tells systemd that the guard is watching. If it stops hearing that, it takes the Wi-Fi away and starts
//! both again.

use std::ffi::OsString;
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;

use crate::error::{Error, Result};

#[derive(Debug)]
pub struct Systemd {
    /// Missing if somebody runs the program by hand.
    listens: Option<PathBuf>,
}

impl Systemd {
    /// `address` is what the variable `NOTIFY_SOCKET` holds.
    pub fn new(address: Option<OsString>) -> Self {
        Self {
            listens: address.map(PathBuf::from),
        }
    }

    /// The first look is done, so the Wi-Fi may start.
    pub fn is_ready(&self) -> Result<()> {
        self.say("READY=1")
    }

    pub fn is_alive(&self) -> Result<()> {
        self.say("WATCHDOG=1")
    }

    fn say(&self, what: &str) -> Result<()> {
        let Some(listens) = &self.listens else {
            return Ok(());
        };
        UnixDatagram::unbound()
            .and_then(|socket| socket.send_to(what.as_bytes(), listens))
            .map(drop)
            .map_err(Error::Systemd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systemd_hears_both() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notify");
        let socket = UnixDatagram::bind(&path).unwrap();
        let systemd = Systemd::new(Some(path.into()));
        let heard = || {
            let mut text = [0; 32];
            let length = socket.recv(&mut text).unwrap();
            String::from_utf8(text[..length].to_vec()).unwrap()
        };
        systemd.is_ready().unwrap();
        assert_eq!(heard(), "READY=1");
        systemd.is_alive().unwrap();
        assert_eq!(heard(), "WATCHDOG=1");
    }

    #[test]
    fn nobody_has_to_listen_when_it_is_run_by_hand() {
        Systemd::new(None).is_ready().unwrap();
        assert!(
            Systemd::new(Some("/no/such/socket".into()))
                .is_ready()
                .is_err()
        );
    }
}
