//! Things that get warm and cool down again, each at its own pace.

/// How fast something warms up and cools down.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// How far above its target it would get if nobody switched the heater off, in degrees.
    pub push: f64,
    /// Seconds in which it covers 63 % of the way up.
    pub up: f64,
    /// The same on the way down.
    pub down: f64,
}

pub const NOZZLE: Pace = Pace {
    push: 60.0,
    up: 60.0,
    down: 150.0,
};

pub const BED: Pace = Pace {
    push: 30.0,
    up: 300.0,
    down: 516.0,
};

pub const CHAMBER: Pace = Pace {
    push: 20.0,
    up: 600.0,
    down: 1200.0,
};

/// The filament box while it dries.
pub const BOX: Pace = Pace {
    push: 10.0,
    up: 420.0,
    down: 1500.0,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heated {
    pub now: f64,
    /// 0 when it is off.
    pub target: u16,
}

impl Heated {
    pub fn at(now: u16, target: u16) -> Self {
        Self {
            now: f64::from(now),
            target,
        }
    }

    /// Lets time pass. Without heat it ends up at `rest` degrees.
    pub fn pass(&mut self, seconds: f64, pace: Pace, rest: f64) {
        let target = f64::from(self.target);
        let towards = |now: f64, end: f64, pace: f64| end + (now - end) * (-seconds / pace).exp();
        self.now = if self.target > 0 && self.now < target {
            towards(self.now, target + pace.push, pace.up).min(target)
        } else {
            towards(self.now, rest, pace.down).max(target.min(self.now))
        };
    }

    pub fn is_reached(&self) -> bool {
        self.now >= f64::from(self.target) - 1.0
    }

    pub fn degrees(&self) -> u32 {
        self.now.round().max(0.0) as u32
    }

    /// Both numbers in one, as the printer reports them.
    pub fn packed(&self) -> u32 {
        u32::from(self.target) << 16 | self.degrees()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds_until(mut body: Heated, pace: Pace, rest: f64, degrees: u32) -> u32 {
        (0..10_000)
            .find(|_| {
                body.pass(1.0, pace, rest);
                body.degrees() == degrees
            })
            .expect("it gets there")
    }

    #[test]
    fn a_nozzle_is_hot_in_a_minute_and_a_half() {
        let taken = seconds_until(Heated::at(25, 220), NOZZLE, 25.0, 220);
        assert!((75..100).contains(&taken), "{taken} s");
    }

    #[test]
    fn a_bed_takes_four_minutes_up_and_ten_down_to_35_degrees() {
        let up = seconds_until(Heated::at(25, 60), BED, 25.0, 60);
        assert!((200..260).contains(&up), "{up} s");
        let down = seconds_until(Heated::at(60, 0), BED, 25.0, 35);
        assert!((600..700).contains(&down), "{down} s");
    }

    #[test]
    fn it_stops_at_its_target_from_both_sides() {
        let mut body = Heated::at(200, 150);
        body.pass(100_000.0, NOZZLE, 25.0);
        assert_eq!(body.degrees(), 150);
        body.target = 151;
        body.pass(100_000.0, NOZZLE, 25.0);
        assert_eq!(body.degrees(), 151);
    }

    #[test]
    fn both_numbers_are_in_one() {
        assert_eq!(Heated::at(38, 0).packed(), 38);
        assert_eq!(Heated::at(142, 220).packed(), 220 * 65536 + 142);
    }
}
