//! What the guard on the server counts, and how the service adds it up.

use serde::{Deserialize, Serialize};

use crate::time::Timestamp;

/// What the watcher writes to `/run/spool-guard/now.json` every 10 seconds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    pub at: Timestamp,
    /// The rules are loaded.
    pub rules: bool,
    /// The Wi-Fi runs.
    pub wifi: bool,
    /// A device is in the Wi-Fi.
    pub joined: bool,
    /// Which loading of the rules the numbers are from: with each one they begin at zero. Empty without
    /// rules.
    pub loading: String,
    pub counters: Counts,
    pub got_past: u64,
    pub off: Option<Off>,
    pub tries: Vec<Try>,
}

/// Why the watcher switched the Wi-Fi off. Also the content of `/var/lib/spool-wifi/off`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Off {
    pub at: Timestamp,
    /// Packets that got past the first wall. 0 when the rules were missing.
    pub packets: u64,
    /// So many of them were going somewhere in the house, the server itself included.
    pub home: u64,
    /// And so many further than that.
    pub internet: u64,
}

/// What the service may ask of root. It creates an empty file with this name in `/run/spool/ask`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// For 15 minutes any device that knows the password may join.
    Open,
    /// Only the device that is connected now may join from now on.
    Pin,
    /// Load the rules, read them back, take the alarm away, and start the Wi-Fi.
    On,
}

/// What became of it. The content of `/run/spool-guard/answer.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub at: Timestamp,
    pub asked: Ask,
    pub done: bool,
}

impl Ask {
    pub const ALL: [Self; 3] = [Self::Open, Self::Pin, Self::On];

    /// The name of the file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Pin => "pin",
            Self::On => "on",
        }
    }
}

/// Packets that were dropped, by where they were going.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub nearby: u64,
    pub time: u64,
    pub home: u64,
    pub internet: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Try {
    pub at: Timestamp,
    pub to: String,
    pub port: u16,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Nearby,
    Time,
    Home,
    Internet,
}

/// What the `View` says about the guard. The counts have an address of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guard {
    /// The printer is not in a Wi-Fi of this server. So nobody stops it or counts anything, and nothing
    /// else here means anything.
    pub absent: bool,
    /// `None` when the watcher has said nothing for a while.
    pub wifi: Option<bool>,
    pub joined: Option<bool>,
    /// When the printer came into its Wi-Fi, or left it.
    pub since: Option<Timestamp>,
    pub got_past: u64,
    pub off: Option<Off>,
}

/// The counts of one hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hour {
    /// When it began.
    pub at: Timestamp,
    pub counts: Counts,
    /// The printer was in the Wi-Fi at some time in this hour.
    pub on: bool,
}

/// Totals by the hour, so that the phone can add up a day in its own time zone.
///
/// It is stored together with the counters it was made from. So nothing is lost or counted twice when the
/// service starts again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    pub hours: Vec<Hour>,
    /// The counters of the last reading, and which loading of the rules they were from.
    loading: String,
    before: Counts,
}

const HOUR: i64 = 60 * 60 * 1000;
const DAY: i64 = 24 * HOUR;

/// How long hours are kept.
const KEPT: i64 = 60 * DAY;

impl Counts {
    pub fn total(&self) -> u64 {
        self.nearby + self.time + self.home + self.internet
    }

    pub fn plus(self, other: Self) -> Self {
        Self {
            nearby: self.nearby + other.nearby,
            time: self.time + other.time,
            home: self.home + other.home,
            internet: self.internet + other.internet,
        }
    }

    /// How much was added since `before`, if both are from the same loading of the rules.
    fn since(self, before: Self) -> Self {
        Self {
            nearby: self.nearby.saturating_sub(before.nearby),
            time: self.time.saturating_sub(before.time),
            home: self.home.saturating_sub(before.home),
            internet: self.internet.saturating_sub(before.internet),
        }
    }
}

impl Tally {
    /// When the first try that is still kept was counted.
    pub fn since(&self) -> Option<Timestamp> {
        self.hours.first().map(|hour| hour.at)
    }

    /// The hours of the last days. The phone does not show more of them, and it asks for them again and
    /// again while the printer is busy looking for others.
    pub fn latest(&self, now: Timestamp, days: i64) -> Vec<Hour> {
        let from = now.0 - days * DAY;
        self.hours
            .iter()
            .filter(|hour| hour.at.0 >= from)
            .copied()
            .collect()
    }

    /// Takes in one reading. Says whether anything has changed. If the rules were loaded again, all of it is
    /// new. A number that is lower than before would be no safe sign of that, because it may have passed the
    /// old one already. `models/Counts.lean` proves both.
    pub fn read(&mut self, reading: &Reading) -> bool {
        let before = if reading.loading == self.loading {
            self.before
        } else {
            Counts::default()
        };
        let added = reading.counters.since(before);
        self.loading.clone_from(&reading.loading);
        self.before = reading.counters;
        if added.total() == 0 && !reading.joined {
            return false;
        }
        let begins = Timestamp(reading.at.0.div_euclid(HOUR) * HOUR);
        let changed = match self.hours.iter_mut().rfind(|hour| hour.at == begins) {
            Some(hour) => {
                let before = *hour;
                hour.counts = hour.counts.plus(added);
                hour.on |= reading.joined;
                *hour != before
            }
            None => {
                self.hours.push(Hour {
                    at: begins,
                    counts: added,
                    on: reading.joined,
                });
                true
            }
        };
        self.hours.retain(|hour| hour.at.0 > begins.0 - KEPT);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(minute: i64, nearby: u64, time: u64) -> Reading {
        Reading {
            at: Timestamp::from_seconds(minute * 60),
            rules: true,
            wifi: true,
            joined: true,
            loading: "a boot-10".into(),
            counters: Counts {
                nearby,
                time,
                ..Counts::default()
            },
            ..Reading::default()
        }
    }

    #[test]
    fn differences_are_added_up_by_the_hour() {
        let mut tally = Tally::default();
        tally.read(&reading(0, 10, 1));
        tally.read(&reading(30, 14, 2));
        tally.read(&reading(70, 20, 2));
        let totals: Vec<u64> = tally.hours.iter().map(|hour| hour.counts.total()).collect();
        assert_eq!(totals, [16, 6]);
    }

    #[test]
    fn numbers_from_another_loading_of_the_rules_are_all_new() {
        let again = |minute, nearby| Reading {
            loading: "a boot-11".into(),
            ..reading(minute, nearby, 0)
        };
        let mut tally = Tally::default();
        tally.read(&reading(0, 100, 0));
        tally.read(&again(1, 3));
        assert_eq!(tally.hours[0].counts.nearby, 103);
        // Also when they have passed the old ones by the time of the next look.
        let mut tally = Tally::default();
        tally.read(&reading(0, 100, 0));
        tally.read(&again(1, 130));
        tally.read(&again(2, 131));
        assert_eq!(tally.hours[0].counts.nearby, 231);
        // Without rules nothing is counted, and they come back as another loading.
        tally.read(&Reading {
            joined: true,
            ..Reading::default()
        });
        assert_eq!(tally.hours[0].counts.nearby, 231);
    }

    #[test]
    fn the_phone_gets_only_the_last_days_and_learns_when_counting_began() {
        let mut tally = Tally::default();
        for day in 0..20 {
            tally.read(&reading(day * 24 * 60, 10, 0));
        }
        let now = Timestamp::from_seconds(19 * 24 * 60 * 60);
        let latest = tally.latest(now, 8);
        assert_eq!(latest.len(), 9);
        assert_eq!(latest.last().map(|hour| hour.at), Some(now));
        assert_eq!(tally.since(), Some(Timestamp(0)));
    }

    #[test]
    fn a_printer_that_is_off_leaves_no_hours() {
        let mut tally = Tally::default();
        let off = Reading {
            joined: false,
            ..reading(0, 0, 0)
        };
        assert!(!tally.read(&off));
        assert!(tally.hours.is_empty());
    }
}
