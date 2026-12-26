//! What every browser brings along. The standard library's own ways to read, write and work with such
//! numbers and letters would take a tenth of what the phone has to load.

#[cfg(target_arch = "wasm32")]
use browser as from;
#[cfg(not(target_arch = "wasm32"))]
use library as from;

pub fn exp(x: f64) -> f64 {
    from::exp(x)
}

pub fn ln(x: f64) -> f64 {
    from::ln(x)
}

pub fn pow(x: f64, y: f64) -> f64 {
    from::pow(x, y)
}

pub fn hypot(x: f64, y: f64) -> f64 {
    from::hypot(x, y)
}

/// The number that a text begins with, if there is one.
pub fn number(text: &str) -> Option<f64> {
    let number = from::number(text);
    (!number.is_nan()).then_some(number)
}

/// The same in small letters, in every script.
pub fn lower(text: &str) -> String {
    from::lower(text)
}

/// The number, or the end of the range that it is beyond. The library's own `clamp` can fail, and
/// brings along everything that it takes to say why.
pub fn within(value: f64, least: f64, most: f64) -> f64 {
    value.max(least).min(most)
}

/// A number with one to four digits after its point, the way a style wants it.
pub fn fixed(value: f64, digits: usize) -> String {
    let parts = 10_i64.pow(digits as u32);
    let all = (value * parts as f64).round() as i64;
    let sign = if all < 0 { "-" } else { "" };
    let all = all.unsigned_abs();
    let parts = parts.unsigned_abs();
    format!("{sign}{}.{:0digits$}", all / parts, all % parts)
}

#[cfg(target_arch = "wasm32")]
mod browser {
    pub use js_sys::Math::{exp, hypot, log as ln, pow};
    pub use js_sys::parse_float as number;

    pub fn lower(text: &str) -> String {
        js_sys::JsString::from(text).to_lower_case().into()
    }
}

/// The tests run without a browser.
#[cfg(not(target_arch = "wasm32"))]
mod library {
    pub fn exp(x: f64) -> f64 {
        x.exp()
    }

    pub fn ln(x: f64) -> f64 {
        x.ln()
    }

    pub fn pow(x: f64, y: f64) -> f64 {
        x.powf(y)
    }

    pub fn hypot(x: f64, y: f64) -> f64 {
        x.hypot(y)
    }

    pub fn number(text: &str) -> f64 {
        text.trim().parse().unwrap_or(f64::NAN)
    }

    pub fn lower(text: &str) -> String {
        text.to_lowercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_the_library_would() {
        for value in [
            0.0, 0.04, 0.05, 1.0, 9.96, -0.04, -0.26, -12.3, 100.0, 1234.56, 0.9999,
        ] {
            for digits in 1..=4 {
                let library = format!("{value:.digits$}");
                let ours = fixed(value, digits);
                let same = |text: &str| text.parse::<f64>().expect("a number");
                assert!(
                    (same(&library) - same(&ours)).abs() < 1.5 / 10_f64.powi(digits as i32),
                    "{library} and {ours}"
                );
                assert_eq!(ours.split('.').nth(1).map(str::len), Some(digits), "{ours}");
            }
        }
        assert_eq!(fixed(-0.26, 1), "-0.3");
        assert_eq!(fixed(-0.01, 1), "0.0");
        assert_eq!(fixed(12.007, 2), "12.01");
    }

    #[test]
    fn a_text_without_a_number_is_none() {
        assert_eq!(number(" -12.5"), Some(-12.5));
        assert_eq!(number("soon"), None);
    }

    #[test]
    fn nothing_leaves_its_range() {
        assert_eq!(within(0.5, 0.0, 1.0), 0.5);
        assert_eq!(within(-3.0, 0.0, 1.0), 0.0);
        assert_eq!(within(3.0, 0.0, 1.0), 1.0);
        assert_eq!(within(f64::NAN, 0.0, 1.0), 0.0);
    }
}
