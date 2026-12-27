//! The guard has switched the printer's Wi-Fi off: what got past the first wall, where it was going, and
//! how the Wi-Fi comes back.

use leptos::prelude::*;
use spool_core::guard::{Guard, Off};
use spool_core::texts;
use spool_core::view::{Do, View};

use crate::parts::{do_key, each, notice, state_word, steps, when};
use crate::signals::{Signal, memo};
use crate::state::App;

use super::print::switched_off;
use super::stopped::{count_line, more};

/// The large number at the top of the Log, and what it means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zero {
    /// `None` when nobody could count.
    pub past: Option<u64>,
    /// It should not be so.
    pub bad: bool,
    pub title: &'static str,
    pub says: &'static str,
}

pub fn zero(guard: &Guard) -> Zero {
    if guard.absent {
        return Zero {
            past: None,
            bad: false,
            title: "No guard here",
            says: "Nobody counts what the printer sends. Your router can block its way to the internet.",
        };
    }
    let past = guard.off.map_or(guard.got_past, |off| off.packets);
    let (title, says) = match (past, guard.off) {
        (0, None) => (
            "Nothing got out",
            "packets from the printer reached the internet or your home network",
        ),
        (0, Some(_)) => {
            return Zero {
                past: None,
                bad: true,
                title: "The rules were missing",
                says: "for up to 10 seconds, so nobody counted. The server’s ordinary firewall was still there.",
            };
        }
        (1, _) => (
            "Got past the first wall",
            "packet from the printer. The second wall stopped it, so nothing left the house.",
        ),
        _ => (
            "Got past the first wall",
            "packets from the printer. The second wall stopped them, so nothing left the house.",
        ),
    };
    Zero {
        past: Some(past),
        bad: past > 0,
        title,
        says,
    }
}

/// `your home network 3, the internet 0`.
pub fn whereto(off: &Off) -> String {
    if off.packets == 0 {
        "Each day, and the latest tries".to_owned()
    } else {
        format!(
            "your home network {}, the internet {}",
            off.home, off.internet
        )
    }
}

pub fn state() -> AnyView {
    state_word(Signal::stored("error"), "Wi-Fi off".into())
}

/// Where the packets that got past were going.
pub fn going(app: App) -> AnyView {
    let off = app.see(|view| view.guard.off);
    let title = memo(move || match off.get().map_or(0, |off| off.packets) {
        0 => "What it tried".to_owned(),
        1 => "Where it was going".to_owned(),
        packets => format!("Where the {packets} were going"),
    });
    let counted = memo(move || off.get().is_some_and(|off| off.packets > 0));
    let count = move |of: fn(&Off) -> u64| memo(move || off.with(|off| off.as_ref().map_or(0, of)));
    let counts = when(counted, move || {
        [
            count_line("Your home network", count(|off| off.home), true),
            count_line("The internet", count(|off| off.internet), true),
        ]
        .into_any()
    });
    view! {
        <section>
            <h2 class="t2">{title}</h2>
            {counts}{more()}
        </section>
    }
    .into_any()
}

/// Why the Wi-Fi did not come on when somebody asked for it.
fn refused(view: &View) -> Option<texts::Text> {
    let last = view.doing.iter().rfind(|doing| doing.what == Do::WifiOn)?;
    let failure = last.failed.as_ref()?;
    Some(texts::failure(&last.what, failure))
}

/// What has happened, and three steps back to a printer that can be seen.
pub fn page(app: App) -> AnyView {
    let refused = app.see(refused);
    let below = each(refused, |refused| {
        match refused {
        Some(why) => notice(
            Signal::stored("alert"),
            why.title.into(),
            why.detail.into(),
        ),
        None => view! {
            <p class="s">
                "It comes on only if the rules are loaded. Otherwise it stays off, and this page says so."
            </p>
        }
        .into_any(),
    }
    });
    let steps = steps(vec![
        "Look at what it tried.".into(),
        "On the server, load the rules again: sudo systemctl reload spool-guard".into(),
        "Then switch the Wi-Fi on here.".into(),
    ]);
    view! {
        <div class="stack g6">
            <h2 class="t1">"The printer’s Wi-Fi is off"</h2>
            <p class="p">{switched_off(app)}</p>
        </div>
        <div class="stack g14">
            <h2 class="t2 unfolded">"What to do"</h2>
            {steps}
        </div>
        <div class="stack g14">
            {do_key(app, "Switch the Wi-Fi on again", |_| Do::WifiOn).sign("wifi").class("wifi-on").view()}
            {below}
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use spool_core::time::Timestamp;
    use spool_core::view::{Doing, Failure};

    use super::*;

    fn off(packets: u64) -> Guard {
        Guard {
            got_past: packets,
            off: Some(Off {
                at: Timestamp(0),
                packets,
                home: packets,
                internet: 0,
            }),
            ..Guard::default()
        }
    }

    #[test]
    fn the_large_number_is_zero_as_long_as_nothing_got_past() {
        let quiet = zero(&Guard::default());
        assert_eq!((quiet.past, quiet.title), (Some(0), "Nothing got out"));
        assert_eq!(zero(&off(3)).past, Some(3));
        assert!(zero(&off(1)).says.starts_with("packet from"));
    }

    #[test]
    fn without_rules_nobody_counted_and_zero_would_be_a_lie() {
        assert_eq!(zero(&off(0)).past, None);
        assert!(zero(&off(0)).bad);
    }

    #[test]
    fn without_a_guard_the_app_claims_nothing() {
        let guard = Guard {
            absent: true,
            ..Guard::default()
        };
        let zero = zero(&guard);
        assert_eq!((zero.past, zero.bad), (None, false));
        assert_eq!(zero.title, "No guard here");
    }

    #[test]
    fn it_is_bad_from_the_first_packet_on_and_not_only_when_the_wifi_is_off() {
        let guard = Guard {
            got_past: 2,
            ..Guard::default()
        };
        assert_eq!(zero(&guard).title, "Got past the first wall");
    }

    #[test]
    fn where_they_were_going_is_only_said_when_somebody_counted() {
        let said = |packets| off(packets).off.as_ref().map(whereto);
        assert_eq!(
            said(3).as_deref(),
            Some("your home network 3, the internet 0")
        );
        assert_eq!(said(0).as_deref(), Some("Each day, and the latest tries"));
    }

    #[test]
    fn the_page_says_why_the_wifi_stays_off_until_it_is_asked_for_again() {
        let mut view = View::default();
        let mut press = Doing {
            id: 1,
            what: Do::WifiOn,
            since: Timestamp(0),
            failed: Some(Failure::RulesMissing),
        };
        view.doing.push(press.clone());
        assert_eq!(
            refused(&view).map(|why| why.title).as_deref(),
            Some("The Wi-Fi stays off")
        );
        press.id = 2;
        press.failed = None;
        view.doing.push(press);
        assert_eq!(refused(&view), None);
    }
}
