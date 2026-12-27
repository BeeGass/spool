//! The files that the guard shares with hostapd, with the console, and with itself.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::Serialize;
use spool_core::guard::{Answer, Off, Reading, Try};
use spool_core::time::Moment;

use crate::error::{Error, Result};
use crate::keys::{Keys, Password};
use crate::machine::time_of_day;

#[derive(Clone, Debug)]
pub struct Places {
    /// On the card. The console may enter it, and read the password there.
    kept: PathBuf,
    /// In memory, for everybody to read.
    run: PathBuf,
    /// Where the console puts what it asks for.
    pub asks: PathBuf,
    /// Where hostapd listens.
    pub hostapd: PathBuf,
    /// What hostapd reads when it starts.
    wifi: PathBuf,
}

impl Places {
    /// The real ones are under `/`. The tests have a folder of their own.
    pub fn under(root: &Path) -> Self {
        Self {
            kept: root.join("var/lib/spool-wifi"),
            run: root.join("run/spool-guard"),
            asks: root.join("run/spool/ask"),
            hostapd: root.join("run/spool-wifi/control/printer0"),
            wifi: root.join("run/spool-wifi/hostapd.conf"),
        }
    }

    pub fn keys_file(&self) -> PathBuf {
        self.kept.join("keys")
    }

    pub fn password_file(&self) -> PathBuf {
        self.kept.join("password")
    }

    /// While this exists the Wi-Fi stays off. Its unit has a condition for that.
    pub fn off_file(&self) -> PathBuf {
        self.kept.join("off")
    }

    /// Where the rules stand that nft loads.
    pub fn rules_file(&self) -> PathBuf {
        self.run.join("rules.nft")
    }

    pub fn write_rules(&self, rules: &str) -> Result<()> {
        write(&self.rules_file(), 0o644, rules.as_bytes())
    }

    pub fn write_wifi(&self, settings: &str) -> Result<()> {
        write(&self.wifi, 0o600, settings.as_bytes())
    }

    pub fn now_file(&self) -> PathBuf {
        self.run.join("now.json")
    }

    pub fn answer_file(&self) -> PathBuf {
        self.run.join("answer.json")
    }

    /// Until when any device may join, in milliseconds since the machine started. Gone after a restart, which
    /// ends that time as well.
    fn open_until_file(&self) -> PathBuf {
        self.run.join("open-until")
    }

    /// The end of this program's line to hostapd.
    pub fn radio(&self) -> PathBuf {
        self.run.join("radio")
    }

    /// Where the watcher hears that something was done, and looks at once.
    pub fn bell(&self) -> PathBuf {
        self.run.join("bell")
    }

    /// One at a time: whoever reads the rules, or changes something. Otherwise the watcher could raise the
    /// alarm again with what it had read just before somebody ended it. It ends when the file is dropped.
    pub fn turn(&self) -> Result<File> {
        let path = self.run.join("lock");
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .and_then(|file| file.lock().map(|()| file))
            .map_err(|source| Error::file(path, source))
    }

    /// `None` if there is no list yet.
    pub fn keys(&self) -> Result<Option<Keys>> {
        let path = self.keys_file();
        match read(&path)? {
            Some(text) => text.parse().map(Some).map_err(|_| Error::Keys(path)),
            None => Ok(None),
        }
    }

    pub fn write_keys(&self, keys: &Keys) -> Result<()> {
        write(&self.keys_file(), 0o600, keys.to_string().as_bytes())
    }

    /// The password that the console shows, unless it cannot be one.
    pub fn password(&self) -> Result<Option<Password>> {
        Ok(read(&self.password_file())?.and_then(|text| text.parse().ok()))
    }

    pub fn write_password(&self, password: &Password) -> Result<()> {
        write(&self.password_file(), 0o640, password.as_str().as_bytes())
    }

    /// The alarm, if there is one. The file alone is enough: if nobody understands what it says, its date
    /// tells when.
    pub fn alarm(&self) -> Result<Option<Off>> {
        let path = self.off_file();
        let content = match fs::read(&path) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(Error::file(path, error)),
        };
        if let Ok(off) = serde_json::from_slice(&content) {
            return Ok(Some(off));
        }
        let written = fs::metadata(&path).and_then(|file| file.modified());
        Ok(Some(Off {
            at: time_of_day(written.map_err(|source| Error::file(path, source))?),
            packets: 0,
            home: 0,
            internet: 0,
        }))
    }

    pub fn write_alarm(&self, off: &Off) -> Result<()> {
        write_json(&self.off_file(), 0o640, off)
    }

    /// The card knows it when this returns. Otherwise an alarm that is over could be back after a power cut.
    pub fn end_alarm(&self) -> Result<()> {
        let path = self.off_file();
        remove(&path)?;
        sync_folder(&path).map_err(|source| Error::file(path, source))
    }

    pub fn write_now(&self, reading: &Reading) -> Result<()> {
        write_json(&self.now_file(), 0o644, reading)
    }

    /// The latest tries at the last look, whoever took it. They are only there to be read by somebody, so a
    /// file that is missing or says something else is as good as an empty list.
    pub fn last_tries(&self) -> Vec<Try> {
        fs::read(self.now_file())
            .ok()
            .and_then(|text| serde_json::from_slice::<Reading>(&text).ok())
            .map_or_else(Vec::new, |reading| reading.tries)
    }

    pub fn write_answer(&self, answer: &Answer) -> Result<()> {
        write_json(&self.answer_file(), 0o644, answer)
    }

    pub fn open_until(&self) -> Result<Option<Moment>> {
        let text = read(&self.open_until_file())?;
        Ok(text.and_then(|text| text.parse().ok()).map(Moment))
    }

    pub fn write_open_until(&self, end: Moment) -> Result<()> {
        write(&self.open_until_file(), 0o600, end.0.to_string().as_bytes())
    }

    pub fn forget_open_until(&self) -> Result<()> {
        remove(&self.open_until_file())
    }
}

/// `None` if there is no such file.
fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::file(path, error)),
    }
}

pub fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(Error::file(path, error)),
        _ => Ok(()),
    }
}

fn write_json(path: &Path, mode: u32, content: &impl Serialize) -> Result<()> {
    let content = serde_json::to_vec(content).map_err(|error| Error::file(path, error.into()))?;
    write(path, mode, &content)
}

/// A reader finds either the old file or the new one, never half of it, also after a power cut.
pub fn write(path: &Path, mode: u32, content: &[u8]) -> Result<()> {
    let draft = path.with_extension("new");
    let written = || {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode)
            .open(&draft)?;
        // The mask of the unit takes rights away, and an old draft keeps those that it had.
        file.set_permissions(Permissions::from_mode(mode))?;
        file.write_all(content)?;
        file.sync_all()?;
        fs::rename(&draft, path)?;
        sync_folder(path)
    };
    written().map_err(|source| Error::file(path, source))
}

/// After this the card knows that the file has a new name, or is gone.
fn sync_folder(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(folder) => File::open(folder)?.sync_all(),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use spool_core::time::Timestamp;

    use super::*;
    use crate::pretend::Pretend;

    #[test]
    fn an_alarm_counts_even_if_the_file_says_nothing() {
        let machine = Pretend::new();
        let places = &machine.places;
        assert_eq!(places.alarm().unwrap(), None);
        for content in [b"".as_slice(), b"{\"at\":", b"\xff\xfe"] {
            fs::write(places.off_file(), content).unwrap();
            let off = places.alarm().unwrap().unwrap();
            assert!(off.at > Timestamp(0) && off.packets == 0);
        }
        let off = Off {
            at: Timestamp(5),
            packets: 3,
            home: 2,
            internet: 1,
        };
        places.write_alarm(&off).unwrap();
        assert_eq!(places.alarm().unwrap(), Some(off));
        places.end_alarm().unwrap();
        places.end_alarm().unwrap();
        assert_eq!(places.alarm().unwrap(), None);
    }

    #[test]
    fn a_file_gets_its_rights_even_if_an_old_draft_had_others() {
        let machine = Pretend::new();
        let path = machine.places.keys_file();
        fs::write(path.with_extension("new"), "an old draft that was longer").unwrap();
        write(&path, 0o600, b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!path.with_extension("new").exists());
    }

    #[test]
    fn only_one_has_its_turn() {
        let machine = Pretend::new();
        let turn = machine.places.turn().unwrap();
        let another = File::open(machine.places.run.join("lock")).unwrap();
        assert!(another.try_lock().is_err());
        drop(turn);
        // A program that another test starts right now has the file too, until it begins to run.
        let is_free = || {
            let free = another.try_lock().is_ok();
            if !free {
                thread::sleep(Duration::from_millis(10));
            }
            free
        };
        assert!((0..1000).any(|_| is_free()));
    }
}
