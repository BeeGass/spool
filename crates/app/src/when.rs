//! Times and days the way the phone writes them.

use js_sys::Intl::DateTimeFormat;
use js_sys::{Array, Date, Function};
use spool_core::time::Timestamp;
use spool_core::view::Minutes;
use spool_core::words;
use wasm_bindgen::JsValue;

use crate::feel;

const MINUTE: i64 = 60 * 1000;
const DAY: i64 = 24 * 60 * MINUTE;

/// A day where the phone is, counted from 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(pub i64);

/// Making one of these takes the browser longer than using it a hundred times, so each is made once.
struct Writers {
    clock: Function,
    date: Function,
    weekday: Function,
    long_day: Function,
}

thread_local! {
    static WRITERS: Writers = Writers {
        clock: writer(&[("timeStyle", "short")]),
        date: writer(&[("day", "numeric"), ("month", "short")]),
        weekday: writer(&[("weekday", "short")]),
        long_day: writer(&[("weekday", "long"), ("day", "numeric"), ("month", "short")]),
    };
}

fn writer(options: &[(&str, &str)]) -> Function {
    let options: Vec<(&str, JsValue)> = options
        .iter()
        .map(|(name, value)| (*name, JsValue::from_str(value)))
        .collect();
    DateTimeFormat::new(&Array::new(), &feel::object(&options)).format()
}

fn write(pick: fn(&Writers) -> &Function, at: Timestamp) -> String {
    WRITERS.with(|writers| {
        pick(writers)
            .call1(&JsValue::NULL, &JsValue::from_f64(at.0 as f64))
            .ok()
            .and_then(|text: JsValue| text.as_string())
            .unwrap_or_default()
    })
}

/// `21:34`, or `9:34 PM`. It never breaks at the end of a line.
pub fn clock(at: Timestamp) -> String {
    write(|writers| &writers.clock, at).replace(' ', "\u{a0}")
}

/// Whether this phone writes the time of day the long way. Then the columns with times have to be wider.
pub fn is_long() -> bool {
    clock(phone()).chars().count() > 5
}

/// `19 Dec`.
pub fn date(at: Timestamp) -> String {
    write(|writers| &writers.date, at)
}

/// The time of day. When it is more than half a day away, also the weekday: `Sat 08:10`.
pub fn around(at: Timestamp, now: Timestamp) -> String {
    let near = (at.0 - now.0).abs() <= DAY / 2 || day(at) == day(now);
    if near {
        clock(at)
    } else if (at.0 - now.0).abs() < 6 * DAY {
        format!("{} {}", write(|writers| &writers.weekday, at), clock(at))
    } else {
        date(at)
    }
}

/// How much is left of a print, the way the large number says it: `27` and `min left`, from 100 minutes on
/// `3 h 27` and `left`, and from ten hours on only the hours, because more would not fit beside the picture.
pub fn left(minutes: Option<Minutes>) -> [String; 2] {
    let (number, unit) = match minutes {
        None => ("–".to_owned(), "min left"),
        Some(minutes @ 0..=99) => (minutes.to_string(), "min left"),
        Some(minutes @ 100..=599) => (words::hours(minutes), "left"),
        Some(minutes) => (format!("{} h", (minutes + 30) / 60), "left"),
    };
    [number, unit.to_owned()]
}

/// `Today`, and further back `19 Dec`.
pub fn short_day(at: Timestamp, now: Timestamp) -> String {
    if day(at) == day(now) {
        "Today".to_owned()
    } else {
        date(at)
    }
}

/// `Today`, `Yesterday`, `Monday 21 Dec`.
pub fn day_name(which: Day, today: Day) -> String {
    match today.0 - which.0 {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        // Noon is on the same day in every time zone and also when the clocks change.
        _ => write(|writers| &writers.long_day, noon(which)),
    }
}

fn noon(which: Day) -> Timestamp {
    let middle = which.0 * DAY + DAY / 2;
    Timestamp(middle + ahead(Timestamp(middle)) * MINUTE)
}

/// The day on which this was, where the phone is.
pub fn day(at: Timestamp) -> Day {
    day_at(at, ahead(at))
}

/// Minutes that the world's clock is ahead of the phone's.
fn ahead(at: Timestamp) -> i64 {
    Date::new(&JsValue::from_f64(at.0 as f64)).get_timezone_offset() as i64
}

fn day_at(at: Timestamp, ahead: i64) -> Day {
    Day((at.0 - ahead * MINUTE).div_euclid(DAY))
}

/// The phone's own clock.
pub fn phone() -> Timestamp {
    Timestamp(Date::now() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_stays_short_however_long_the_print_is() {
        let said = |minutes| left(minutes).join(" ");
        assert_eq!(said(Some(27)), "27 min left");
        assert_eq!(said(Some(99)), "99 min left");
        assert_eq!(said(Some(207)), "3 h 27 left");
        assert_eq!(said(Some(765)), "13 h left");
        assert_eq!(said(None), "– min left");
    }

    #[test]
    fn a_day_ends_at_midnight_where_the_phone_is() {
        // 25 December 2026, 23:30 in London and 00:30 in Berlin.
        let at = Timestamp(1_798_241_400_000);
        assert_eq!(day_at(at, 0), Day(20_812));
        assert_eq!(day_at(at, -60), Day(20_813), "Berlin is an hour ahead");
        assert_eq!(
            day_at(at, 480),
            Day(20_812),
            "it is afternoon in California"
        );
        assert_eq!(day_at(Timestamp(at.0 + 30 * MINUTE), 0), Day(20_813));
    }
}
