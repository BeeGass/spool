//! What is kept, file by file. docs/reference/configuration.md has the list.
//!
//! Every file is written whole: first next to its place, then moved there. After a power cut there is
//! either the old one or the new one, and never half of one. Only the log is written line by line.
//!
//! All of it is public, so that a state can be laid out from outside before the service starts. That is
//! how the example evening gets there for trying the app out.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use rand::distr::{Alphanumeric, SampleString};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use spool_core::console::Weight;
use spool_core::guard::Tally;
use spool_core::history::Event;
use spool_core::settings::Settings;
use spool_core::sliced::{self, Arrival, Fingerprint};
use spool_core::time::Timestamp;
use spool_core::view::{FileId, Origin, Part, Refused, Sliced, Timelapse};

use crate::system;

/// Files are only taken while more than this is free. So the system never runs full.
pub const STAYS_FREE: u64 = 2_000_000_000;

#[derive(Clone, Debug)]
pub struct Store {
    folder: PathBuf,
}

/// The way into the printer. Entered at First start.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Printer {
    pub serial: String,
    pub code: String,
    /// Where it is, if somebody had to type that. In the Wi-Fi of the guard it never changes.
    pub address: Option<IpAddr>,
    /// SHA-256 of its certificate in hexadecimal digits. Empty until the first login has worked.
    pub certificate: Option<String>,
    /// Finish was pressed.
    pub finished: bool,
}

/// One plate of a sliced file, as it is kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub sliced: Sliced,
    pub parts: Vec<Part>,
}

/// What the service knows about the printer's stick.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OnStick {
    /// What the service has copied there, the oldest first.
    pub copied: Vec<Copied>,
    /// Whole paths to delete as soon as the printer is there.
    pub remove: Vec<String>,
    /// The videos that were there when somebody looked last. A new print's video is not among them.
    /// `None` when nobody has looked yet.
    pub videos: Option<Vec<String>>,
    /// Prints whose video is still to be fetched.
    pub films: Vec<Film>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    pub name: String,
    pub fingerprint: String,
    pub size: u64,
}

/// A print that has made a video.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Film {
    pub title: String,
    pub file: Option<FileId>,
    pub started: Option<Timestamp>,
    pub ended: Timestamp,
    pub layers: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Picture {
    Front,
    Above,
}

/// Why a file that arrived is not there now.
#[derive(Debug, thiserror::Error)]
pub enum NotKept {
    #[error(transparent)]
    Refused(#[from] Refused),
    #[error("the file could not be written: {0}")]
    Failed(#[from] io::Error),
}

/// A file on its way in. If it does not get to the end, nothing of it stays.
pub struct Incoming {
    store: Store,
    folder: Aside,
    file: File,
    fingerprint: Fingerprint,
    size: u64,
}

/// A folder that goes away again, unless it has got its place in the meantime.
struct Aside(PathBuf);

const FILE: &str = "file.gcode.3mf";
const PLATES: &str = "plates.json";
const VIDEOS: &str = "timelapses/list.json";
/// A video that is still on its way.
const NEW_VIDEO: &str = ".new";

/// The code must not end up in a log by accident.
impl std::fmt::Debug for Printer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Printer")
            .field("finished", &self.finished)
            .finish_non_exhaustive()
    }
}

impl Store {
    /// Makes the folders that are missing.
    pub fn open(folder: impl Into<PathBuf>) -> io::Result<Self> {
        let folder = folder.into();
        for inner in ["files", "timelapses", "log"] {
            fs::create_dir_all(folder.join(inner))?;
        }
        Ok(Self { folder })
    }

    pub fn printer(&self) -> io::Result<Option<Printer>> {
        self.read("printer.json")
    }

    pub fn keep_printer(&self, printer: &Printer) -> io::Result<()> {
        self.write("printer.json", &to_json(printer)?)
    }

    /// The login name of the one person who may use the app.
    pub fn owner(&self) -> io::Result<Option<String>> {
        self.read_text("owner")
    }

    pub fn keep_owner(&self, login: &str) -> io::Result<()> {
        self.write("owner", login.as_bytes())
    }

    /// What OrcaSlicer needs for sending files.
    pub fn key(&self) -> io::Result<Option<String>> {
        self.read_text("upload-key")
    }

    pub fn keep_key(&self, key: &str) -> io::Result<()> {
        self.write("upload-key", key.as_bytes())
    }

    pub fn settings(&self) -> io::Result<Option<Settings>> {
        self.read("settings.json")
    }

    pub fn keep_settings(&self, settings: &Settings) -> io::Result<()> {
        self.write("settings.json", &to_json(settings)?)
    }

    pub fn spools(&self) -> io::Result<Option<Vec<Weight>>> {
        self.read("spools.json")
    }

    pub fn keep_spools(&self, spools: &[Weight]) -> io::Result<()> {
        self.write("spools.json", &to_json(spools)?)
    }

    pub fn tally(&self) -> io::Result<Option<Tally>> {
        self.read("guard.json")
    }

    pub fn keep_tally(&self, tally: &Tally) -> io::Result<()> {
        self.write("guard.json", &to_json(tally)?)
    }

    pub fn on_stick(&self) -> io::Result<Option<OnStick>> {
        self.read("stick.json")
    }

    pub fn keep_on_stick(&self, stick: &OnStick) -> io::Result<()> {
        self.write("stick.json", &to_json(stick)?)
    }

    /// The whole log, the oldest event first. A line that was cut off by a power cut is left out.
    pub fn events(&self) -> io::Result<Vec<Event>> {
        let mut months: Vec<PathBuf> = fs::read_dir(self.folder.join("log"))?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension() == Some(OsStr::new("jsonl")))
            .collect();
        months.sort();
        let mut events = Vec::new();
        for month in months {
            let lines = fs::read(month)?;
            let lines = lines.split(|byte| *byte == b'\n');
            events.extend(lines.filter_map(|line| serde_json::from_slice::<Event>(line).ok()));
        }
        // Some are written a little after they happened.
        events.sort_by_key(|event| event.at);
        Ok(events)
    }

    pub fn add_event(&self, event: &Event) -> io::Result<()> {
        let path = self
            .folder
            .join(format!("log/{}.jsonl", month_of(event.at)));
        let mut file = system::private().read(true).append(true).open(path)?;
        let mut line = to_json(event)?;
        line.push(b'\n');
        // What stands behind half a line would be lost with it.
        if file.metadata()?.len() > 0 {
            let mut last = [0];
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                line.insert(0, b'\n');
            }
        }
        file.write_all(&line)?;
        file.sync_data()
    }

    /// The sliced files, the newest first.
    pub fn files(&self) -> io::Result<Vec<Kept>> {
        let mut files: Vec<Vec<Kept>> = Vec::new();
        for entry in fs::read_dir(self.folder.join("files"))? {
            let entry = entry?;
            // Left over from something that was broken off.
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                fs::remove_dir_all(entry.path())?;
                continue;
            }
            let Some(plates) = plates_in(&entry.path()) else {
                continue;
            };
            // After a power cut the end of a file may be missing.
            let size = fs::metadata(entry.path().join(FILE)).map_or(0, |file| file.len());
            if plates.first().is_some_and(|kept| kept.sliced.size == size) {
                files.push(plates);
            }
        }
        files.sort_by_key(|plates| {
            std::cmp::Reverse(plates.first().map(|kept| kept.sliced.arrived))
        });
        Ok(files.into_iter().flatten().collect())
    }

    /// Reads a sliced file and keeps it, as if it had just been sent.
    pub fn add_file(
        &self,
        name: &str,
        mut content: impl Read,
        from: Origin,
        at: Timestamp,
    ) -> Result<Vec<Kept>, NotKept> {
        let mut incoming = self.receive()?;
        let mut buffer = vec![0; 256 * 1024];
        loop {
            match content.read(&mut buffer)? {
                0 => return incoming.finish(name, from, at, None),
                read => incoming.add(&buffer[..read])?,
            }
        }
    }

    /// Opens a place for a file that arrives piece by piece.
    pub fn receive(&self) -> io::Result<Incoming> {
        let folder = self.aside("new");
        fs::create_dir_all(&folder)?;
        let file = create(&folder.join(FILE))?;
        Ok(Incoming {
            store: self.clone(),
            folder: Aside(folder),
            file,
            fingerprint: Fingerprint::default(),
            size: 0,
        })
    }

    /// Replaces what is written about the plates of a file. Without any plate the file goes away.
    pub fn keep_plates(&self, fingerprint: &str, plates: &[Kept]) -> io::Result<()> {
        let folder = self.folder.join("files").join(fingerprint);
        if plates.is_empty() {
            let gone = self.aside("gone");
            fs::rename(&folder, &gone)?;
            return fs::remove_dir_all(gone);
        }
        self.write(&format!("files/{fingerprint}/{PLATES}"), &to_json(plates)?)
    }

    /// The whole file, for copying it to the stick.
    pub fn file(&self, id: &FileId) -> PathBuf {
        self.folder.join("files").join(fingerprint(id)).join(FILE)
    }

    pub fn picture(&self, id: &FileId, which: Picture) -> io::Result<Vec<u8>> {
        let folder = self.folder.join("files").join(fingerprint(id));
        fs::read(folder.join(picture_name(plate(id), which)))
    }

    /// The videos, the newest first.
    pub fn timelapses(&self) -> io::Result<Vec<Timelapse>> {
        remove_if_there(&self.video(NEW_VIDEO))?;
        let mut videos: Vec<Timelapse> = self.read(VIDEOS)?.unwrap_or_default();
        videos.retain(|video| {
            fs::metadata(self.video(&video.name)).is_ok_and(|file| file.len() == video.size)
        });
        Ok(videos)
    }

    pub fn keep_timelapses(&self, videos: &[Timelapse]) -> io::Result<()> {
        self.write(VIDEOS, &to_json(videos)?)
    }

    /// Adds a video. `size` is taken from the video itself.
    pub fn add_timelapse(
        &self,
        about: Timelapse,
        video: &[u8],
        picture: Option<&[u8]>,
    ) -> io::Result<()> {
        self.write(&format!("timelapses/{}", about.name), video)?;
        if let Some(picture) = picture {
            self.keep_video_picture(&about.name, picture)?;
        }
        let mut videos = self.timelapses()?;
        videos.retain(|video| video.name != about.name);
        videos.push(Timelapse {
            size: video.len() as u64,
            ..about
        });
        videos.sort_by_key(|video| std::cmp::Reverse(video.ended));
        self.keep_timelapses(&videos)
    }

    pub fn video(&self, name: &str) -> PathBuf {
        self.folder.join("timelapses").join(name)
    }

    pub fn video_picture(&self, name: &str) -> PathBuf {
        self.folder.join(format!("timelapses/{name}.jpg"))
    }

    /// An empty file next to the videos, for one that is on its way. `finish_video` gives it its name.
    pub fn receive_video(&self) -> io::Result<File> {
        create(&self.video(NEW_VIDEO))
    }

    pub fn finish_video(&self, name: &str) -> io::Result<()> {
        fs::rename(self.video(NEW_VIDEO), self.video(name))
    }

    pub fn keep_video_picture(&self, name: &str, picture: &[u8]) -> io::Result<()> {
        self.write(&format!("timelapses/{name}.jpg"), picture)
    }

    pub fn remove_video(&self, name: &str) -> io::Result<()> {
        remove_if_there(&self.video(name))?;
        remove_if_there(&self.video_picture(name))
    }

    /// How much more can be written before the card is too full.
    pub fn room(&self) -> io::Result<u64> {
        Ok(system::room(&self.folder)?.saturating_sub(STAYS_FREE))
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> io::Result<Option<T>> {
        match fs::read(self.folder.join(name)) {
            Ok(content) => Ok(Some(serde_json::from_slice(&content)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn read_text(&self, name: &str) -> io::Result<Option<String>> {
        match fs::read_to_string(self.folder.join(name)) {
            Ok(text) => Ok(Some(text.trim().to_owned()).filter(|text| !text.is_empty())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn write(&self, name: &str, content: &[u8]) -> io::Result<()> {
        let place = self.folder.join(name);
        let new = self.folder.join(format!("{name}.new"));
        let mut file = create(&new)?;
        file.write_all(content)?;
        file.sync_data()?;
        fs::rename(new, place)
    }

    /// A name for a folder that is not a file yet, or no longer one.
    fn aside(&self, what: &str) -> PathBuf {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        self.folder.join(format!("files/.{what}-{number}"))
    }
}

impl Incoming {
    pub fn add(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.fingerprint.add(bytes);
        self.size += bytes.len() as u64;
        self.file.write_all(bytes)
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// The whole file is there. Reads it, and gives it its place. `first` is the plate that comes first in
    /// the list, if somebody has chosen one.
    pub fn finish(
        self,
        name: &str,
        from: Origin,
        at: Timestamp,
        first: Option<u8>,
    ) -> Result<Vec<Kept>, NotKept> {
        let Self {
            store,
            folder,
            mut file,
            fingerprint,
            size,
        } = self;
        let arrival = Arrival {
            name: name.to_owned(),
            size,
            fingerprint: fingerprint.finish(),
            at,
            from,
        };
        file.flush()?;
        // Windows does not move a folder while something in it is open.
        drop(file);
        let file = File::open(folder.0.join(FILE))?;
        let mut plates = sliced::read(BufReader::new(file), &arrival)?;
        plates.sort_by_key(|plate| (Some(plate.sliced.plate) != first, plate.sliced.plate));
        for plate in &plates {
            let pictures = [
                (Picture::Front, &plate.picture),
                (Picture::Above, &plate.from_above),
            ];
            for (which, picture) in pictures {
                if let Some(picture) = picture {
                    let name = picture_name(plate.sliced.plate, which);
                    create(&folder.0.join(name))?.write_all(picture)?;
                }
            }
        }
        let kept: Vec<Kept> = plates
            .into_iter()
            .map(|plate| Kept {
                sliced: plate.sliced,
                parts: plate.parts,
            })
            .collect();
        create(&folder.0.join(PLATES))?.write_all(&to_json(&kept)?)?;
        let place = store.folder.join("files").join(&arrival.fingerprint);
        // The same file was sent before. What was known about it is replaced.
        if place.exists() {
            let gone = store.aside("gone");
            fs::rename(&place, &gone)?;
            fs::rename(&folder.0, &place)?;
            fs::remove_dir_all(gone)?;
        } else {
            fs::rename(&folder.0, &place)?;
        }
        Ok(kept)
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        if self.0.exists() {
            // What cannot be removed now goes away at the next start.
            fs::remove_dir_all(&self.0).unwrap_or_default();
        }
    }
}

fn plates_in(folder: &Path) -> Option<Vec<Kept>> {
    serde_json::from_slice(&fs::read(folder.join(PLATES)).ok()?).ok()
}

/// The part of the number of a file that stands for its content.
pub fn fingerprint(id: &FileId) -> &str {
    id.0.split('-').next().unwrap_or_default()
}

fn plate(id: &FileId) -> u8 {
    let number = id.0.split('-').nth(1).and_then(|plate| plate.parse().ok());
    number.unwrap_or(1)
}

fn picture_name(plate: u8, which: Picture) -> String {
    match which {
        Picture::Front => format!("{plate}.png"),
        Picture::Above => format!("{plate}-above.png"),
    }
}

/// Nobody but the service has to read any of it.
pub(crate) fn create(path: &Path) -> io::Result<File> {
    system::private().write(true).truncate(true).open(path)
}

pub(crate) fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// A key or a password that nobody can guess.
pub(crate) fn secret() -> String {
    const LENGTH: usize = 32;
    Alphanumeric.sample_string(&mut rand::rng(), LENGTH)
}

fn to_json(content: &(impl Serialize + ?Sized)) -> io::Result<Vec<u8>> {
    Ok(serde_json::to_vec(content)?)
}

/// `2026-12`, in UTC.
fn month_of(at: Timestamp) -> String {
    // Counted in eras of 400 years from March, so that the day that some years have more is the last one.
    let days = at.seconds().div_euclid(24 * 60 * 60) + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day_of_year = day - (365 * year + year / 4 - year / 100);
    let from_march = (5 * day_of_year + 2) / 153;
    let month = if from_march < 10 {
        from_march + 3
    } else {
        from_march - 9
    };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use spool_core::history::{What, Who};

    fn store() -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().expect("a folder");
        let store = Store::open(folder.path()).expect("a store");
        (folder, store)
    }

    #[test]
    fn a_month_has_its_own_file() {
        for (seconds, month) in [
            (0, "1970-01"),
            (951_782_399, "2000-02"),
            (951_868_800, "2000-03"),
            (1_798_675_199, "2026-12"),
            (1_798_761_600, "2027-01"),
            (4_107_542_400, "2100-03"),
        ] {
            assert_eq!(month_of(Timestamp::from_seconds(seconds)), month);
        }
    }

    #[test]
    fn half_a_line_in_the_log_costs_only_itself() {
        let (folder, store) = store();
        let event = |seconds| Event {
            at: Timestamp::from_seconds(seconds),
            by: Who::You,
            what: What::BedClear,
        };
        store.add_event(&event(1_798_600_000)).expect("a line");
        let path = folder.path().join("log/2026-12.jsonl");
        let log = fs::OpenOptions::new().append(true).open(path);
        let mut log = log.expect("the log");
        log.write_all(br#"{"at":17986000"#).expect("half a line");
        store.add_event(&event(1_798_600_060)).expect("a line");
        store.add_event(&event(1_798_700_000)).expect("a line");
        let events = store.events().expect("the log");
        assert_eq!(
            events,
            [
                event(1_798_600_000),
                event(1_798_600_060),
                event(1_798_700_000)
            ]
        );
    }

    #[test]
    fn only_the_service_can_read_the_access_code() {
        let (folder, store) = store();
        let printer = Printer {
            serial: "20P9AA000000001".into(),
            code: "12345678".into(),
            address: None,
            certificate: None,
            finished: false,
        };
        store.keep_printer(&printer).expect("written");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file = fs::metadata(folder.path().join("printer.json")).expect("a file");
            assert_eq!(file.permissions().mode() & 0o777, 0o600);
        }
        assert!(!format!("{printer:?}").contains("1234"));
        assert_eq!(store.printer().expect("read"), Some(printer));
    }

    #[test]
    fn what_is_not_there_is_none_and_what_is_broken_says_so() {
        let (folder, store) = store();
        assert_eq!(store.settings().expect("nothing"), None);
        assert_eq!(store.owner().expect("nothing"), None);
        fs::write(folder.path().join("settings.json"), b"{").expect("written");
        assert!(store.settings().is_err());
    }
}
