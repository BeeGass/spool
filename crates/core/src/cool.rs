//! When the bed is cool enough to take a part off, and how long that will take.

use crate::time::{MINUTE, Moment};

/// Below this a part comes off without force.
pub const COOL: u16 = 30;

/// A warm room keeps the bed above 30 degrees for ever, so it also counts as cool when it is nearly as
/// warm as the chamber.
pub fn is_cool(bed: u16, chamber: Option<u16>) -> bool {
    bed < COOL || chamber.is_some_and(|chamber| chamber > 27 && bed <= chamber + 3)
}

/// The first reading after a print, and the latest one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cooling {
    first: (Moment, u16),
    latest: (Moment, u16),
}

impl Cooling {
    pub fn new(at: Moment, bed: u16) -> Self {
        Self {
            first: (at, bed),
            latest: (at, bed),
        }
    }

    pub fn read(&mut self, at: Moment, bed: u16) {
        if bed > self.latest.1 + 1 {
            // Somebody heats it again.
            *self = Self::new(at, bed);
        } else if bed != self.latest.1 {
            self.latest = (at, bed);
        }
    }

    /// Whole minutes until the bed is cool. The bed comes closer to the warmth of the chamber by the same
    /// share in each minute, so two readings give the speed. Empty until they are far enough apart.
    pub fn minutes_left(&self, chamber: Option<u16>, now: Moment) -> Option<u32> {
        let around = f64::from(chamber.unwrap_or(25).min(COOL - 3));
        let (first, latest) = (f64::from(self.first.1), f64::from(self.latest.1));
        let passed = self.latest.0.since(self.first.0) as f64 / MINUTE as f64;
        if passed < 3.0 || first - latest < 4.0 || latest <= around {
            return None;
        }
        let slowness = passed / ((first - around) / (latest - around)).ln();
        let left = slowness * ((latest - around) / (f64::from(COOL) - around)).ln();
        let since = now.since(self.latest.0) as f64 / MINUTE as f64;
        Some((left - since).round().max(1.0) as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(minutes: f64) -> Moment {
        Moment((minutes * MINUTE as f64) as u64)
    }

    #[test]
    fn the_example_of_the_design_takes_ten_more_minutes() {
        let mut cooling = Cooling::new(after(0.0), 60);
        assert_eq!(cooling.minutes_left(Some(25), after(0.0)), None);
        cooling.read(after(6.7), 41);
        assert_eq!(cooling.minutes_left(Some(25), after(6.7)), Some(10));
        assert_eq!(
            cooling.minutes_left(Some(25), after(8.7)),
            Some(8),
            "it counts down in between"
        );
    }

    #[test]
    fn a_bed_that_is_heated_again_starts_over() {
        let mut cooling = Cooling::new(after(0.0), 60);
        cooling.read(after(5.0), 45);
        cooling.read(after(6.0), 55);
        assert_eq!(cooling.minutes_left(Some(25), after(6.0)), None);
    }

    #[test]
    fn cool_is_below_thirty_or_nearly_as_warm_as_the_chamber() {
        assert!(is_cool(29, Some(25)));
        assert!(!is_cool(30, Some(25)));
        assert!(is_cool(34, Some(32)));
        assert!(!is_cool(36, Some(32)));
        assert!(!is_cool(31, None));
    }
}
