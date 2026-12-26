//! What can be changed on the Settings page and is kept on the server. The look and the vibration belong to
//! the phone and are kept there.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub needs_look: bool,
    pub ran_out: bool,
    pub finished: bool,
    pub bed_cool: bool,
    pub no_answer: bool,
    /// Whether an alert brings a picture. Everybody in the tailnet can read the alerts.
    pub picture: bool,
    /// Minutes until heat that was set by hand goes off.
    pub heat_minutes: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            needs_look: true,
            ran_out: true,
            finished: true,
            bed_cool: false,
            no_answer: true,
            picture: true,
            heat_minutes: 30,
        }
    }
}

impl Settings {
    /// 10 to 120 minutes in steps of 10, whatever was asked for.
    #[must_use]
    pub fn sound(self) -> Self {
        Self {
            heat_minutes: (self.heat_minutes.clamp(10, 120) + 5) / 10 * 10,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heat_goes_off_after_ten_to_a_hundred_and_twenty_minutes() {
        let after = |minutes| {
            Settings {
                heat_minutes: minutes,
                ..Settings::default()
            }
            .sound()
            .heat_minutes
        };
        assert_eq!(
            [after(0), after(30), after(34), after(200)],
            [10, 30, 30, 120]
        );
    }

    #[test]
    fn a_switch_that_an_older_file_does_not_have_gets_its_usual_value() {
        let read: Settings = serde_json::from_str(r#"{"finished":false}"#).expect("settings");
        assert!(!read.finished && read.needs_look);
        assert_eq!(read.heat_minutes, 30);
    }
}
