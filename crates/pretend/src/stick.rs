//! The files on the USB stick. They are only in memory.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// The folder for the videos. It is always there.
pub const VIDEOS: &str = "timelapse";

#[derive(Clone, Debug)]
pub struct File {
    pub content: Arc<Vec<u8>>,
    pub at: SystemTime,
}

/// Names have no slash at the beginning, `timelapse/video.mp4`.
#[derive(Clone, Debug, Default)]
pub struct Files(BTreeMap<String, File>);

impl Files {
    pub fn put(&mut self, name: &str, content: Vec<u8>) {
        let file = File {
            content: Arc::new(content),
            at: SystemTime::now(),
        };
        self.0.insert(name.trim_start_matches('/').to_owned(), file);
    }

    pub fn get(&self, name: &str) -> Option<&File> {
        self.0.get(name)
    }

    pub fn delete(&mut self, name: &str) -> bool {
        self.0.remove(name).is_some()
    }

    pub fn sizes(&self) -> Vec<(String, u64)> {
        self.0
            .iter()
            .map(|(name, file)| (name.clone(), file.content.len() as u64))
            .collect()
    }

    pub fn is_folder(&self, name: &str) -> bool {
        name.is_empty()
            || name == VIDEOS
            || self
                .0
                .keys()
                .any(|file| file.strip_prefix(name).is_some_and(|r| r.starts_with('/')))
    }

    /// The lines of a list, as the file service of the printer writes them.
    pub fn list(&self, folder: &str) -> String {
        let mut folders: BTreeMap<&str, SystemTime> = BTreeMap::new();
        if folder.is_empty() {
            folders.insert(VIDEOS, UNIX_EPOCH);
        }
        let mut text = String::new();
        for (name, file) in &self.0 {
            let inside = if folder.is_empty() {
                Some(name.as_str())
            } else {
                name.strip_prefix(folder).and_then(|r| r.strip_prefix('/'))
            };
            match inside.map(|name| name.split_once('/')) {
                None => {}
                Some(Some((below, _))) => {
                    let at = folders.entry(below).or_insert(file.at);
                    *at = file.at.max(*at);
                }
                Some(None) => {
                    let name = name.rsplit('/').next().unwrap_or(name);
                    text += &line("-rw-rw-rw-", file.content.len(), file.at, name);
                }
            }
        }
        for (name, at) in folders {
            text += &line("drwxrwxrwx", 4096, at, name);
        }
        text
    }
}

fn line(rights: &str, size: usize, at: SystemTime, name: &str) -> String {
    let at = Date::of(at);
    let month = MONTHS[at.month as usize - 1];
    format!(
        "{rights}    1 1000     1000     {size:>8} {month} {:02} {:02}:{:02} {name}\r\n",
        at.day, at.hour, at.minute
    )
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A date in UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Date {
    pub fn of(at: SystemTime) -> Self {
        let seconds = at
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        let (days, rest) = (
            seconds.div_euclid(86_400),
            seconds.rem_euclid(86_400) as u32,
        );
        // Counted in years that begin in March, so that a leap day is the last one.
        let days = days + 719_468;
        let era = days.div_euclid(146_097);
        let of_era = days.rem_euclid(146_097);
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let day = (of_year - (153 * month + 2) / 5 + 1) as u32;
        let month = if month < 10 { month + 3 } else { month - 9 } as u32;
        Self {
            year: year + era * 400 + i64::from(month <= 2),
            month,
            day,
            hour: rest / 3600,
            minute: rest / 60 % 60,
            second: rest % 60,
        }
    }

    /// `2026-12-25_21-34-07`, as in the name of a video.
    pub fn in_a_name(self) -> String {
        format!(
            "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn dates_are_right_also_around_a_leap_day() {
        assert_eq!(Date::of(at(0)).in_a_name(), "1970-01-01_00-00-00");
        assert_eq!(Date::of(at(951_782_400)).in_a_name(), "2000-02-29_00-00-00");
        assert_eq!(
            Date::of(at(1_798_249_200 + 3_661)).in_a_name(),
            "2026-12-26_02-41-01"
        );
    }

    #[test]
    fn a_list_has_nine_fields_and_names_the_folders_once() {
        let mut files = Files::default();
        files.put("/globe trophy.gcode.3mf", vec![0; 1234]);
        files.put("timelapse/a.mp4", vec![0; 5]);
        files.put("timelapse/thumbnail/a.jpg", vec![0; 6]);
        let list = files.list("");
        let lines: Vec<&str> = list.lines().collect();
        assert_eq!(lines.len(), 2, "{list}");
        assert_eq!(lines[0].split_whitespace().count(), 10);
        assert_eq!(lines[0].split_whitespace().nth(4), Some("1234"));
        assert!(lines[0].ends_with(" globe trophy.gcode.3mf"));
        assert!(lines[1].starts_with('d') && lines[1].ends_with(" timelapse"));
        let videos = files.list("timelapse");
        assert_eq!(videos.lines().count(), 2, "{videos}");
        assert!(files.is_folder("timelapse/thumbnail"));
        assert!(!files.is_folder("timelapse/thumb"));
    }
}
