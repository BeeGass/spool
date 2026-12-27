//! The addresses of the service, and what goes over them besides the `View`. The app and the service share
//! it, so neither can expect something that the other does not send. Types go over the line in the form of
//! `wire`, with `wire::KIND` as their content type. A body of another version is answered with 415.
//!
//! | Address | Takes | Gives |
//! | --- | --- | --- |
//! | `GET /health` | | 200 |
//! | `GET /app/live` | WebSocket. Any text is answered with an empty message at once | `wire::VERSION` as a text, the whole `View`, then its changed parts, see `patch`. An empty message at least every 5 seconds |
//! | `POST /app/do` | `Press` | 202 `Accepted`, or 409 `Lock` |
//! | `POST /app/pause/<number>` | | The same for the key in an alert. The number is that of the print |
//! | `GET /app/camera` | WebSocket | A text `Stream`, then fragments of MP4 |
//! | `GET /app/still` | | The last single picture, JPEG, at once and with `TAKEN`. 204 as long as there is none. With `?at=<ms>` of this picture it may be kept |
//! | `GET /app/still?fresh=1` | | The same, but not older than 8 seconds if that is possible. Takes 6 seconds at most, and then gives the last one |
//! | `GET /app/files` | | `Vec<Sliced>`, the newest first |
//! | `POST /app/files?name=…` | The file itself | 201 `Vec<Sliced>`, or 422 `Refused` |
//! | `GET`, `DELETE /app/files/<id>` | | `Sliced` |
//! | `GET /app/files/<id>/plate.png`, `/above.png` | | Its picture from the front, and from above |
//! | `GET /app/files/<id>/parts` | | `Vec<Part>`. With `?form=<wire::VERSION>` it may be kept |
//! | `GET /app/timelapses` | | `Vec<Timelapse>`, the newest first |
//! | `GET`, `DELETE /app/timelapses/<name>` | | MP4, also in pieces (`Range`) |
//! | `GET /app/timelapses/<name>/picture` | | JPEG |
//! | `GET /app/log?before=<ms>` | | `Vec<Event>`, the newest first, `EVENTS` at most |
//! | `GET /app/guard` | | `Stopped` |
//! | `GET /app/settings` | | `Facts` |
//! | `PUT /app/settings` | `Settings` | `Settings` |
//! | `GET /app/first-start` | | `FirstStart` |
//! | `POST /app/first-start` | `Entrance` | 202 |
//! | `POST /app/first-start/finish` | | 200, or 409 when a line is still open |
//! | `GET`, `POST /app/key` | | `Upload`. A `POST` makes a new key |
//! | `GET /api/version`, `POST /api/files/local` | | For OrcaSlicer only |

use serde::{Deserialize, Serialize};

use crate::guard::{Hour, Try};
use crate::settings::Settings;
use crate::time::Timestamp;

/// Every request that changes something carries this header. A web page from elsewhere cannot send it, so
/// it cannot press keys through the owner's browser.
pub const HEADER: &str = "x-printer";

/// Comes with a single picture and says when it was taken, in milliseconds since 1970.
pub const TAKEN: &str = "x-taken";

/// How many lines of the log come at once.
pub const EVENTS: usize = 200;

/// The service says something at least this often, in seconds.
pub const SIGN_OF_LIFE: u64 = 5;

/// 1 GB, as the message about a larger one says.
pub const LARGEST_FILE: u64 = 1_000_000_000;

/// The press was sent on. Whether it worked is part of a later `View`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accepted {
    pub id: u64,
}

/// The first message of the live picture, as JSON: the browser's own part of the app reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    /// What the pieces after it are, such as `video/mp4; codecs="avc1.640029"`.
    Starts { kind: String },
    /// There is no picture now. The service tries again by itself.
    Nothing,
}

/// What the guard has counted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stopped {
    /// When counting began, as far as it is still known.
    pub since: Option<Timestamp>,
    /// Those of the last days, the earliest first.
    pub hours: Vec<Hour>,
    pub got_past: u64,
    /// The latest first.
    pub tries: Vec<Try>,
    /// When the counters were read last.
    pub at: Option<Timestamp>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    pub settings: Settings,
    /// What the printer calls itself, `X2D`.
    pub printer: Option<String>,
    /// And its filament box, `AMS 2 Pro`.
    pub ams: Option<String>,
    /// The topic that the alerts go to. `None` when nobody has said where they should go.
    pub topic: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstStart {
    /// The printer's own Wi-Fi. `None` without a guard, and then the printer is in some other network.
    pub wifi: Option<Wifi>,
    /// The service does not know where the printer is, so somebody has to type it.
    pub wants_address: bool,
    pub address: Option<String>,
    pub serial: Option<String>,
    /// There is a code. It is never sent back.
    pub has_code: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wifi {
    pub name: String,
    /// `None` when the server has not made one yet.
    pub password: Option<String>,
}

/// What the printer shows on its own screen, and what the service needs to talk to it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entrance {
    pub code: String,
    pub serial: String,
    /// Empty where nobody has to type it.
    pub address: String,
}

/// For OrcaSlicer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upload {
    pub address: String,
    pub key: String,
}

/// The code must not end up in a log by accident.
impl std::fmt::Debug for Entrance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entrance").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_is_never_written_to_a_log() {
        let entrance = Entrance {
            code: "12345678".into(),
            serial: "20P0".into(),
            address: String::new(),
        };
        assert!(!format!("{entrance:?}").contains("1234"));
    }

    #[test]
    fn the_first_message_of_the_picture_is_plain() {
        let starts = Stream::Starts {
            kind: "video/mp4".into(),
        };
        let text = serde_json::to_string(&starts).expect("text");
        assert_eq!(text, r#"{"starts":{"kind":"video/mp4"}}"#);
    }
}
