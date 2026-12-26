//! How far the way to the printer works, and the five lines of the page Connect the printer.

use serde::{Deserialize, Serialize};

use crate::view::{Stick, View};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reach {
    /// Finish was pressed once, so there is a printer to talk to.
    pub set_up: bool,
    /// Its port for commands takes a connection.
    pub answers: bool,
    pub login: Option<Login>,
    pub developer: Option<bool>,
    pub liveview: Option<bool>,
    pub picture: bool,
    pub stores_files: Option<bool>,
    /// A small file could be written to the stick, found there and deleted.
    pub stick_works: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Login {
    Works,
    WrongCode,
    WrongSerial,
    OtherCertificate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub title: &'static str,
    pub says: &'static str,
    pub done: bool,
    /// It was looked at and is not right. A line that is neither this nor done simply waits its turn.
    pub wrong: bool,
}

impl Reach {
    /// Nobody but the owner can go on from here: there is no printer yet, or it does not let the service in.
    pub fn needs_setup(&self) -> bool {
        !self.set_up || self.login.is_some_and(|login| login != Login::Works)
    }
}

/// The five lines, in the order in which they are done on the printer's own screen.
pub fn lines(view: &View) -> [Line; 5] {
    let reach = &view.reach;
    let joined = view.guard.joined;
    let alone = view.guard.absent;
    let account = Line {
        title: if alone {
            "Skip the account"
        } else {
            "Skip the account and the Wi-Fi"
        },
        says: match (joined, reach.answers) {
            (Some(true), false) => "It has joined, but doesn’t answer yet",
            _ => "When it asks, on its own screen",
        },
        done: joined != Some(false) && reach.answers,
        wrong: false,
    };
    let developer = Line {
        title: "LAN Only and Developer Mode on",
        says: match (reach.login, reach.developer) {
            (Some(Login::WrongCode), _) => "The access code is wrong",
            (Some(Login::WrongSerial), _) => "The serial number doesn’t fit",
            (Some(Login::OtherCertificate), _) => "The printer shows another certificate",
            (Some(Login::Works), Some(false)) => "Developer Mode is still off. Settings, LAN Only",
            _ => "Settings, LAN Only",
        },
        done: reach.login == Some(Login::Works) && reach.developer == Some(true),
        wrong: match reach.login {
            Some(Login::Works) => reach.developer == Some(false),
            Some(Login::WrongCode | Login::WrongSerial | Login::OtherCertificate) => true,
            None => false,
        },
    };
    let wifi = Line {
        title: if alone {
            "In your network"
        } else {
            "In its own Wi-Fi"
        },
        says: match joined {
            _ if alone => "Settings, Wi-Fi. Its address stands there too",
            Some(false) => "Nothing has joined yet. Settings, Wi-Fi",
            _ => "Settings, Wi-Fi. Name and password are below",
        },
        done: joined == Some(true) || reach.answers,
        wrong: false,
    };
    let liveview = Line {
        title: "LAN Only Liveview on",
        says: if reach.login == Some(Login::Works) && !reach.picture {
            "No picture yet. Settings, LAN Only"
        } else {
            "Settings, LAN Only"
        },
        done: reach.liveview == Some(true) && reach.picture,
        wrong: reach.login == Some(Login::Works) && !reach.picture,
    };
    let stick = Line {
        title: "USB stick in, files stored on it",
        says: match (view.stick, reach.stores_files, reach.stick_works) {
            (Stick::None, _, _) => "No stick found",
            (Stick::Faulty, _, _) => "The stick can’t be used. Format it as exFAT",
            (Stick::ReadOnly, _, _) | (Stick::Good, Some(true), Some(false)) => {
                "The stick can only be read"
            }
            (Stick::Good, Some(false), _) => "Switch on Store Sent Files on External Storage",
            _ => "Settings, Print Options, External Storage",
        },
        done: view.stick == Stick::Good
            && reach.stores_files == Some(true)
            && reach.stick_works == Some(true),
        wrong: match view.stick {
            Stick::Unknown => false,
            Stick::Good => reach.stores_files == Some(false) || reach.stick_works == Some(false),
            Stick::None | Stick::Faulty | Stick::ReadOnly => true,
        },
    };
    [account, developer, wifi, liveview, stick]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(view: &View) -> [bool; 5] {
        lines(view).map(|line| line.done)
    }

    #[test]
    fn each_line_turns_green_by_itself() {
        let mut view = View::default();
        view.guard.joined = Some(false);
        assert_eq!(done(&view), [false; 5]);
        assert_eq!(
            lines(&view)[2].says,
            "Nothing has joined yet. Settings, Wi-Fi"
        );
        view.guard.joined = Some(true);
        assert_eq!(done(&view), [false, false, true, false, false]);
        assert_eq!(
            lines(&view)[0].says,
            "It has joined, but doesn’t answer yet"
        );
        view.reach.answers = true;
        view.reach.login = Some(Login::Works);
        view.reach.developer = Some(true);
        assert_eq!(done(&view), [true, true, true, false, false]);
        assert_eq!(lines(&view)[3].says, "No picture yet. Settings, LAN Only");
        view.reach.liveview = Some(true);
        view.reach.picture = true;
        view.stick = Stick::Good;
        view.reach.stores_files = Some(true);
        view.reach.stick_works = Some(true);
        assert_eq!(done(&view), [true; 5]);
    }

    #[test]
    fn without_a_guard_the_printer_is_in_some_other_network() {
        let mut view = View::default();
        view.guard.absent = true;
        assert_eq!(done(&view), [false; 5]);
        assert_eq!(lines(&view)[0].title, "Skip the account");
        assert_eq!(lines(&view)[2].title, "In your network");
        view.reach.answers = true;
        assert_eq!(done(&view), [true, false, true, false, false]);
    }

    #[test]
    fn a_line_is_wrong_only_after_it_was_looked_at() {
        let wrong = |view: &View| lines(view).map(|line| line.wrong);
        let mut view = View::default();
        view.guard.joined = Some(false);
        assert_eq!(wrong(&view), [false; 5], "at the start they only wait");
        view.reach.login = Some(Login::WrongCode);
        assert_eq!(wrong(&view), [false, true, false, false, false]);
        view.guard.joined = Some(true);
        view.reach.answers = true;
        view.reach.login = Some(Login::Works);
        view.reach.developer = Some(true);
        view.stick = Stick::Good;
        view.reach.stick_works = Some(false);
        assert_eq!(wrong(&view), [false, false, false, true, true]);
        view.reach.picture = true;
        view.reach.stick_works = Some(true);
        assert_eq!(wrong(&view), [false; 5]);
    }

    #[test]
    fn a_line_says_what_is_wrong() {
        let mut view = View::default();
        for (login, says) in [
            (Login::WrongCode, "The access code is wrong"),
            (Login::WrongSerial, "The serial number doesn’t fit"),
            (
                Login::OtherCertificate,
                "The printer shows another certificate",
            ),
        ] {
            view.reach.login = Some(login);
            assert_eq!(lines(&view)[1].says, says);
            assert!(!lines(&view)[1].done);
        }
        view.stick = Stick::None;
        assert_eq!(lines(&view)[4].says, "No stick found");
        view.stick = Stick::Good;
        view.reach.stores_files = Some(false);
        assert_eq!(
            lines(&view)[4].says,
            "Switch on Store Sent Files on External Storage"
        );
    }

    #[test]
    fn a_printer_that_shuts_the_service_out_needs_the_page_again() {
        let mut reach = Reach::default();
        assert!(reach.needs_setup());
        reach.set_up = true;
        assert!(!reach.needs_setup(), "a printer that is off is no reason");
        reach.login = Some(Login::OtherCertificate);
        assert!(reach.needs_setup());
    }
}
