//! Two clocks. One says what time it is and may jump, the other only counts.

use serde::{Deserialize, Serialize};

/// Milliseconds since 1970, in UTC. For everything that is shown or stored.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Timestamp(pub i64);

/// Milliseconds since the service started. For everything that ends after a while: a small server has no clock
/// that runs without power, so the time of day can jump by hours shortly after a start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment(pub u64);

/// Both clocks at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    pub wall: Timestamp,
    pub up: Moment,
}

pub const SECOND: u64 = 1000;
pub const MINUTE: u64 = 60 * SECOND;

impl Timestamp {
    pub const fn from_seconds(seconds: i64) -> Self {
        Self(seconds * 1000)
    }

    pub const fn seconds(self) -> i64 {
        self.0.div_euclid(1000)
    }

    pub const fn plus_minutes(self, minutes: i64) -> Self {
        Self(self.0 + minutes * MINUTE as i64)
    }

    /// Whole minutes from `earlier` until this, never below 0.
    pub fn minutes_since(self, earlier: Self) -> u32 {
        ((self.0 - earlier.0).max(0) / MINUTE as i64) as u32
    }
}

impl Moment {
    pub const fn plus(self, milliseconds: u64) -> Self {
        Self(self.0 + milliseconds)
    }

    /// Milliseconds from `earlier` until this, never below 0.
    pub const fn since(self, earlier: Self) -> u64 {
        self.0.saturating_sub(earlier.0)
    }
}

impl Now {
    /// The time of day at a moment that has passed or is still to come.
    pub const fn wall_at(self, moment: Moment) -> Timestamp {
        Timestamp(self.wall.0 + moment.0 as i64 - self.up.0 as i64)
    }

    /// Both clocks a while later. For the tests and for `pretend`.
    pub const fn later(self, milliseconds: u64) -> Self {
        Self {
            wall: Timestamp(self.wall.0 + milliseconds as i64),
            up: Moment(self.up.0 + milliseconds),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_keeps_its_distance_when_the_time_of_day_jumps() {
        let start = Now {
            wall: Timestamp::from_seconds(1000),
            up: Moment(0),
        };
        let printed = start.later(5 * MINUTE).up;
        let jumped = Now {
            wall: Timestamp::from_seconds(50_000),
            up: Moment(6 * MINUTE),
        };
        assert_eq!(jumped.wall_at(printed), Timestamp::from_seconds(49_940));
        assert_eq!(jumped.up.since(printed), MINUTE);
    }

    #[test]
    fn minutes_are_whole_and_never_negative() {
        let at = Timestamp::from_seconds(600);
        assert_eq!(at.plus_minutes(3).minutes_since(at), 3);
        assert_eq!(Timestamp(at.0 + 59_999).minutes_since(at), 0);
        assert_eq!(at.minutes_since(at.plus_minutes(3)), 0);
    }
}
