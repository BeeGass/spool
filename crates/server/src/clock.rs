//! What time it is. Normally what the machine says. For the tests and for trying the app out, the day can
//! begin at another time and pass faster.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use spool_core::time::{Moment, Now, Timestamp};

/// The time of day follows the machine only when it is off by more than this. Otherwise a time that is worked
/// out from both clocks would tremble, and each tremble would be sent to the phones.
const TREMBLE: i64 = 500;

#[derive(Clone, Debug)]
pub struct Clock {
    began: Instant,
    /// The time of day when `began` was, in milliseconds.
    beginning: Arc<AtomicI64>,
    /// `None` follows the machine.
    other: Option<Other>,
}

/// A day of its own.
#[derive(Clone, Debug)]
struct Other {
    /// So many times faster than the real one.
    factor: u32,
    /// What was left out so far, in milliseconds.
    skipped: Arc<AtomicU64>,
}

impl Clock {
    pub fn of_the_machine() -> Self {
        Self {
            began: Instant::now(),
            beginning: Arc::new(AtomicI64::new(machine().0)),
            other: None,
        }
    }

    /// A day that begins at `time` now, and passes `factor` times as fast.
    pub fn from(time: Timestamp, factor: u32) -> Self {
        Self {
            began: Instant::now(),
            beginning: Arc::new(AtomicI64::new(time.0)),
            other: Some(Other {
                factor: factor.max(1),
                skipped: Arc::default(),
            }),
        }
    }

    pub fn now(&self) -> Now {
        let passed = milliseconds(self.began.elapsed());
        let mut beginning = self.beginning.load(Ordering::Relaxed);
        let up = match &self.other {
            Some(Other { factor, skipped }) => {
                passed * u64::from(*factor) + skipped.load(Ordering::Relaxed)
            }
            None => {
                let real = machine().0 - passed as i64;
                if (real - beginning).abs() > TREMBLE {
                    beginning = real;
                    self.beginning.store(real, Ordering::Relaxed);
                }
                passed
            }
        };
        Now {
            wall: Timestamp(beginning + up as i64),
            up: Moment(up),
        }
    }

    /// Lets so many milliseconds pass at once. The machine's own clock does not do that.
    pub fn skip(&self, milliseconds: u64) {
        if let Some(Other { skipped, .. }) = &self.other {
            skipped.fetch_add(milliseconds, Ordering::Relaxed);
        }
    }

    /// How long that many milliseconds of this clock really take.
    pub fn takes(&self, milliseconds: u64) -> Duration {
        let factor = self.other.as_ref().map_or(1, |other| other.factor);
        Duration::from_millis(milliseconds) / factor
    }

    pub async fn sleep(&self, milliseconds: u64) {
        tokio::time::sleep(self.takes(milliseconds)).await;
    }
}

impl Default for Clock {
    fn default() -> Self {
        Self::of_the_machine()
    }
}

fn machine() -> Timestamp {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    Timestamp(since.map_or(0, |since| milliseconds(since) as i64))
}

fn milliseconds(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_clocks_keep_their_distance() {
        let clock = Clock::of_the_machine();
        let distance = |now: Now| now.wall.0 - now.up.0 as i64;
        let first = distance(clock.now());
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(1));
            assert_eq!(distance(clock.now()), first);
        }
    }

    #[test]
    fn a_day_can_begin_elsewhere_and_pass_faster() {
        let evening = Timestamp::from_seconds(1_798_243_620);
        let clock = Clock::from(evening, 1000);
        std::thread::sleep(Duration::from_millis(5));
        let now = clock.now();
        assert!(now.up.0 >= 5000, "{now:?}");
        assert_eq!(now.wall.0 - evening.0, now.up.0 as i64);
        assert_eq!(clock.takes(30_000), Duration::from_millis(30));
    }

    #[test]
    fn a_part_of_such_a_day_can_be_left_out() {
        const HOUR: u64 = 3_600_000;
        let evening = Timestamp::from_seconds(1_798_243_620);
        let clock = Clock::from(evening, 1);
        let copy = clock.clone();
        clock.skip(HOUR);
        let now = copy.now();
        assert!((HOUR..HOUR + 60_000).contains(&now.up.0), "{now:?}");
        assert_eq!(now.wall.0 - evening.0, now.up.0 as i64);

        let real = Clock::of_the_machine();
        real.skip(HOUR);
        assert!(real.now().up.0 < HOUR);
    }
}
