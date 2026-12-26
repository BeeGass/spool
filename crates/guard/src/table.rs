//! What the kernel has counted, as `nft --json` prints it.
//!
//! The rules are in `files/rules.nft`. The names of the chains, counters and sets, and what counts as nearby,
//! as home and as the internet, have to be the same there and here.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use std::str::FromStr;

use serde::Deserialize;
use serde_json::Value;
use spool_core::guard::{Counts, Kind, Try};
use spool_core::time::Timestamp;
use thiserror::Error;

const CHAINS: [&str; 6] = [
    "first_wall",
    "caught",
    "into_host",
    "through_host",
    "out_of_host",
    "from_host",
];

/// The latest tries. A set holds addresses of one kind only, so there are two.
const TRIES: [&str; 2] = ["tries", "tries6"];

/// The port on which a device asks for the time.
const TIME: u16 = 123;

/// The console shows no more than this. The counters have all of them.
const LATEST: usize = 100;

/// The kernel tells the age of a try in whole seconds, so the same one seems to move by up to this much
/// from one look to the next.
const BLUR: i64 = 1500;

/// How long a try is shown. The sets of the table forget it after the same time.
const SHOWN: i64 = 24 * 60 * 60 * 1000;

/// What this program wants to know about the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// The kernel numbers its tables. Loading the rules makes a new one, and its counters begin at zero.
    pub handle: u64,
    /// Every chain has rules, and every counter is there.
    pub whole: bool,
    /// What both walls have dropped.
    pub counts: Counts,
    pub got_past: u64,
    /// Where those were going that only the second wall has dropped.
    pub past: Counts,
    /// Packets of the console on their way to somewhere it may not go.
    pub service_out: u64,
    goals: Vec<Goal>,
}

/// Where the printer tried to go, and when it last did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Goal {
    to: IpAddr,
    udp: bool,
    port: u16,
    seconds_ago: u64,
}

/// The printer's network has four addresses: its own, the two devices in it, and the one that reaches both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Network {
    /// This computer.
    pub host: Ipv4Addr,
    pub everybody: Ipv4Addr,
}

/// One that few others use.
impl Default for Network {
    fn default() -> Self {
        Self {
            host: Ipv4Addr::new(10, 77, 0, 1),
            everybody: Ipv4Addr::new(10, 77, 0, 3),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("it has to be the first address of a private network of four, like 10.77.0.1/30")]
pub struct NotANetwork;

#[derive(Deserialize)]
struct Listing {
    nftables: Vec<Item>,
}

/// Every item has a single one of these, or something else that does not matter here.
#[derive(Deserialize)]
struct Item {
    counter: Option<Counter>,
    set: Option<Set>,
    rule: Option<Rule>,
    table: Option<Named>,
}

#[derive(Deserialize)]
struct Counter {
    name: String,
    packets: u64,
}

#[derive(Deserialize)]
struct Set {
    name: String,
    #[serde(default)]
    timeout: u64,
    #[serde(default)]
    elem: Vec<Value>,
}

#[derive(Deserialize)]
struct Rule {
    chain: String,
}

#[derive(Deserialize)]
struct Named {
    name: String,
    #[serde(default)]
    handle: u64,
}

#[derive(Deserialize)]
struct Element {
    elem: Used,
}

#[derive(Deserialize)]
struct Used {
    val: Joined,
    /// Only there if it is not the one of the set.
    timeout: Option<u64>,
    /// Whole seconds. Missing once there is nothing left at all.
    #[serde(default)]
    expires: u64,
}

#[derive(Deserialize)]
struct Joined {
    concat: (IpAddr, Protocol, u16),
}

/// A name if `/etc/protocols` has one.
#[derive(Deserialize)]
#[serde(untagged)]
enum Protocol {
    Name(String),
    Number(u8),
}

impl Table {
    /// The name of the table, in the family `inet`.
    pub const NAME: &str = "spool_guard";

    pub fn read(text: &str) -> serde_json::Result<Self> {
        let listing: Listing = serde_json::from_str(text)?;
        let mut counters = HashMap::new();
        let mut with_rules = HashSet::new();
        let mut goals = Vec::new();
        let mut handle = 0;
        for item in listing.nftables {
            if let Some(table) = item.table {
                handle = table.handle;
            }
            if let Some(counter) = item.counter {
                counters.insert(counter.name, counter.packets);
            }
            if let Some(rule) = item.rule {
                with_rules.insert(rule.chain);
            }
            if let Some(set) = item.set
                && TRIES.contains(&set.name.as_str())
            {
                goals.extend(
                    set.elem
                        .into_iter()
                        .filter_map(|one| goal(one, set.timeout)),
                );
            }
        }
        let mut whole = CHAINS.iter().all(|chain| with_rules.contains(*chain));
        let mut count = |name| {
            let packets = counters.get(name).copied();
            whole &= packets.is_some();
            packets.unwrap_or(0)
        };
        let got_past = count("got_past");
        // The counters are listed one after the other, and a packet can come in between.
        let past_internet = count("past_internet").min(got_past);
        let past = Counts {
            home: got_past - past_internet,
            internet: past_internet,
            ..Counts::default()
        };
        let counts = Counts {
            nearby: count("tried_nearby"),
            time: count("tried_time"),
            home: count("tried_home"),
            internet: count("tried_internet"),
        };
        let service_out = count("service_out");
        Ok(Self {
            handle,
            whole,
            counts: counts.plus(past),
            got_past,
            past,
            service_out,
            goals,
        })
    }

    /// The latest tries, the newest first. `before` are those of the last look: a try that has not been
    /// repeated since then keeps its time, and it stays when the rules have been loaded again.
    pub fn tries(&self, now: Timestamp, network: Network, before: &[Try]) -> Vec<Try> {
        let mut tries: Vec<Try> = self
            .goals
            .iter()
            .map(|goal| {
                let (to, port) = (goal.to.to_string(), goal.port);
                let at = Timestamp(now.0 - goal.seconds_ago as i64 * 1000);
                let known = before.iter().find(|one| {
                    one.to == to && one.port == port && (one.at.0 - at.0).abs() <= BLUR
                });
                Try {
                    at: known.map_or(at, |one| one.at),
                    to,
                    port,
                    kind: network.kind(goal.to, goal.udp && port == TIME),
                }
            })
            .collect();
        let is_listed = |one: &Try| tries.iter().any(|other| is_same(one, other));
        let kept: Vec<Try> = before
            .iter()
            .filter(|one| now.0 - one.at.0 < SHOWN && !is_listed(one))
            .cloned()
            .collect();
        tries.extend(kept);
        tries.sort_by(|a, b| (Reverse(a.at), &a.to, a.port).cmp(&(Reverse(b.at), &b.to, b.port)));
        tries.truncate(LATEST);
        tries
    }
}

/// Whether the table is among those that `nft --json list tables` prints.
pub fn is_listed(text: &str) -> serde_json::Result<bool> {
    let listing: Listing = serde_json::from_str(text)?;
    let mut tables = listing.nftables.into_iter().filter_map(|item| item.table);
    Ok(tables.any(|table| table.name == Table::NAME))
}

/// The same goal, at whatever time.
fn is_same(one: &Try, other: &Try) -> bool {
    (one.port, one.kind, &one.to) == (other.port, other.kind, &other.to)
}

/// The list is only there to be looked at. So an entry that nobody understands is left out, and the
/// counters are still right.
fn goal(element: Value, timeout: u64) -> Option<Goal> {
    let used = serde_json::from_value::<Element>(element).ok()?.elem;
    let (to, protocol, port) = used.val.concat;
    Some(Goal {
        to,
        udp: match protocol {
            Protocol::Name(name) => name == "udp",
            Protocol::Number(number) => number == 17,
        },
        port,
        seconds_ago: used.timeout.unwrap_or(timeout).saturating_sub(used.expires),
    })
}

impl Network {
    pub fn printer(self) -> Ipv4Addr {
        Ipv4Addr::from_bits(self.host.to_bits() + 1)
    }

    /// Which counter such a packet went to.
    fn kind(self, to: IpAddr, asks_time: bool) -> Kind {
        let nearby = match to {
            IpAddr::V4(to) => {
                to.octets()[0] == 0
                    || to.is_link_local()
                    || to == self.everybody
                    || to.is_multicast()
                    || to.is_broadcast()
            }
            IpAddr::V6(to) => to.is_unicast_link_local() || to.is_multicast(),
        };
        let home = match to {
            IpAddr::V4(to) => to.is_private() || to.is_loopback() || is_shared(to),
            IpAddr::V6(to) => to.is_unique_local(),
        };
        if asks_time && (nearby || to == self.host) {
            Kind::Time
        } else if nearby {
            Kind::Nearby
        } else if home {
            Kind::Home
        } else {
            Kind::Internet
        }
    }
}

/// `100.64.0.0/10`, which providers share among their customers, and which Tailscale uses.
fn is_shared(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    first == 100 && second & 0b1100_0000 == 64
}

impl FromStr for Network {
    type Err = NotANetwork;

    fn from_str(text: &str) -> Result<Self, NotANetwork> {
        let address = text.strip_suffix("/30").ok_or(NotANetwork)?;
        let host: Ipv4Addr = address.parse().map_err(|_| NotANetwork)?;
        if !host.is_private() || host.to_bits() % 4 != 1 {
            return Err(NotANetwork);
        }
        let everybody = Ipv4Addr::from_bits(host.to_bits() + 2);
        Ok(Self { host, everybody })
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/30", self.host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pretend::{NETWORK, loaded_again, saved, saved_without, saved_without_tries};

    fn network() -> Network {
        NETWORK.parse().unwrap()
    }

    #[test]
    fn every_counter_is_read_by_its_name() {
        let table = Table::read(&saved(&[("service_out", 2)])).unwrap();
        let counts = Counts {
            nearby: 198,
            time: 14,
            home: 5,
            internet: 3,
        };
        assert_eq!(
            (table.whole, table.counts, table.got_past, table.service_out),
            (true, counts, 0, 2)
        );
    }

    #[test]
    fn the_kernel_numbers_each_loading_of_the_rules() {
        let handle = |text: &str| Table::read(text).unwrap().handle;
        assert_eq!(handle(&saved(&[])), 10);
        assert_eq!(handle(&loaded_again(&saved(&[]), 11)), 11);
    }

    #[test]
    fn what_the_second_wall_caught_was_stopped_too() {
        let table = Table::read(&saved(&[("got_past", 7), ("past_internet", 3)])).unwrap();
        let past = Counts {
            home: 4,
            internet: 3,
            ..Counts::default()
        };
        assert_eq!((table.got_past, table.past), (7, past));
        assert_eq!((table.counts.home, table.counts.internet), (5 + 4, 3 + 3));
    }

    #[test]
    fn a_packet_that_comes_while_the_counters_are_listed_counts_once() {
        let table = Table::read(&saved(&[("got_past", 1), ("past_internet", 2)])).unwrap();
        assert_eq!((table.past.home, table.past.internet), (0, 1));
    }

    #[test]
    fn a_table_with_an_empty_chain_is_not_whole() {
        for chain in CHAINS {
            assert!(
                !Table::read(&saved_without(chain)).unwrap().whole,
                "{chain}"
            );
        }
    }

    #[test]
    fn a_table_without_one_of_the_counters_is_not_whole() {
        for counter in ["got_past", "past_internet", "tried_home"] {
            assert!(
                !Table::read(&saved_without(counter)).unwrap().whole,
                "{counter}"
            );
        }
    }

    #[test]
    fn cut_off_text_is_an_error_and_not_an_empty_table() {
        let text = saved(&[]);
        assert!(Table::read(&text[..text.len() / 2]).is_err());
        assert!(Table::read("").is_err());
    }

    #[test]
    fn the_time_of_a_try_comes_from_the_timeout_that_is_left() {
        let table = Table::read(&saved(&[])).unwrap();
        let now = Timestamp::from_seconds(1_000_000);
        let tries: Vec<_> = table
            .tries(now, network(), &[])
            .into_iter()
            .map(|one| (now.seconds() - one.at.seconds(), one.to, one.port, one.kind))
            .collect();
        let of = |ago, to: &str, port, kind| (ago, to.to_owned(), port, kind);
        assert_eq!(
            tries,
            [
                // The set's own timeout, and 86390 seconds of it are left.
                of(10, "239.255.255.250", 1900, Kind::Nearby),
                of(75, "ff02::fb", 5353, Kind::Nearby),
                // Its own timeout: 3600, and 3000 are left.
                of(600, "10.0.0.1", 123, Kind::Time),
                of(4000, "203.0.113.9", 8883, Kind::Internet),
                // In its last second.
                of(86400, "192.168.1.1", 53, Kind::Home),
            ]
        );
    }

    #[test]
    fn nft_can_leave_out_the_name_of_a_protocol_and_a_time_that_is_over() {
        let text = saved(&[]);
        let table = Table::read(&text).unwrap();
        for (usual, seldom) in [
            (r#""udp""#, "17"),
            (r#""tcp""#, "6"),
            (r#""expires":0,"#, ""),
        ] {
            let other = text.replace(usual, seldom);
            assert_ne!(other, text, "{usual}");
            assert_eq!(Table::read(&other).unwrap(), table, "{usual}");
        }
    }

    #[test]
    fn a_try_that_was_not_repeated_does_not_move() {
        let table = Table::read(&saved(&[])).unwrap();
        let first = table.tries(Timestamp(1_000_000_000), network(), &[]);
        // The next look is a little late, and the kernel has rounded the same second again.
        let second = table.tries(Timestamp(1_000_000_900), network(), &first);
        assert_eq!(second, first);
        // Ten seconds later with the same 10 seconds left means that they were all repeated.
        let third = table.tries(Timestamp(1_000_010_000), network(), &second);
        assert_eq!(third.len(), first.len());
        assert!(third.iter().zip(&first).all(|(now, then)| now.at > then.at));
    }

    /// The kernel forgets them when the rules are loaded again.
    #[test]
    fn a_try_stays_for_a_day_whatever_becomes_of_the_table() {
        let now = Timestamp(1_000_000_000);
        let first = Table::read(&saved(&[])).unwrap().tries(now, network(), &[]);
        let again = Table::read(&saved_without_tries()).unwrap();
        let after = |seconds: i64, before: &[Try]| {
            again.tries(Timestamp(now.0 + seconds * 1000), network(), before)
        };
        let soon = after(10, &first);
        assert_eq!(soon, first[..4], "the last one was a day old");
        // They were 10, 75, 600 and 4000 seconds old.
        assert_eq!(after(86400 - 100, &soon), first[..2]);
        assert_eq!(after(86400, &soon), []);
    }

    #[test]
    fn every_try_has_the_kind_that_the_rules_count_it_as() {
        let network = network();
        let kinds = |to: &str| {
            let to = to.parse().unwrap();
            (network.kind(to, false), network.kind(to, true))
        };
        let nearby = (Kind::Nearby, Kind::Time);
        let home = (Kind::Home, Kind::Home);
        let internet = (Kind::Internet, Kind::Internet);
        for (to, expected) in [
            ("0.0.0.0", nearby),
            ("169.254.3.4", nearby),
            ("10.0.0.3", nearby),
            ("224.0.0.251", nearby),
            ("239.255.255.250", nearby),
            ("255.255.255.255", nearby),
            ("fe80::1", nearby),
            ("ff02::1", nearby),
            // The server itself: a question for the time is only that, everything else is a try at home.
            ("10.0.0.1", (Kind::Home, Kind::Time)),
            ("10.0.0.2", home),
            ("100.64.0.1", home),
            ("100.127.255.254", home),
            ("127.0.0.1", home),
            ("172.31.0.1", home),
            ("192.168.1.1", home),
            ("fd00::1", home),
            ("100.128.0.1", internet),
            ("172.32.0.1", internet),
            ("203.0.113.9", internet),
            ("2001:db8::1", internet),
        ] {
            assert_eq!(kinds(to), expected, "{to}");
        }
    }

    #[test]
    fn a_network_has_four_addresses() {
        let network: Network = "192.168.7.253/30".parse().unwrap();
        assert_eq!(network.printer(), Ipv4Addr::new(192, 168, 7, 254));
        assert_eq!(network.everybody, Ipv4Addr::new(192, 168, 7, 255));
        assert_eq!(network.to_string(), "192.168.7.253/30");
        assert_eq!("10.77.0.1/30".parse(), Ok(Network::default()));
        for wrong in [
            "10.0.0.1",
            "10.0.0.1/",
            "10.0.0.1/24",
            "10.0.0.2/30",
            "10.0.0/30",
            "8.8.8.9/30",
            "/30",
        ] {
            assert_eq!(wrong.parse::<Network>(), Err(NotANetwork), "{wrong}");
        }
    }

    #[test]
    fn the_list_of_tables_tells_whether_ours_is_there() {
        let list = |name| {
            format!(
                r#"{{"nftables": [{{"metainfo": {{"json_schema_version": 1}}}}, {{"table": {{"family": "inet", "name": "{name}", "handle": 1}}}}]}}"#
            )
        };
        assert!(is_listed(&list(Table::NAME)).unwrap());
        assert!(!is_listed(&list("filter")).unwrap());
        assert!(!is_listed(r#"{"nftables": []}"#).unwrap());
    }
}
