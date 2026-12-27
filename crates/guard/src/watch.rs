//! Looks at what the rules have counted, writes it down for the console, and switches the Wi-Fi off if one of
//! them has failed.

use std::io;
use std::os::unix::net::UnixDatagram;
use std::time::Duration;

use spool_core::guard::{Off, Reading, Try};
use spool_core::time::{Now, Timestamp};

use crate::error::{Error, Result};
use crate::keys::Mac;
use crate::machine::{Machine, Wifi};
use crate::places::{Places, remove};
use crate::radio;
use crate::systemd::Systemd;
use crate::table::{Network, Table};

const EVERY: Duration = Duration::from_secs(10);

/// Somebody has pressed something and is waiting, or hostapd is just starting. Then a look comes every
/// second, for a while.
const SOON: Duration = Duration::from_secs(1);
const LOOKS_SOON: u32 = 15;

/// Watches until something goes wrong. Then the Wi-Fi goes off with it, and systemd starts both again.
pub fn run(
    machine: &impl Machine,
    places: &Places,
    network: Network,
    systemd: &Systemd,
) -> Result<()> {
    let bell = Bell::new(places)?;
    let mut watcher = Watcher::new(machine, places, network)?;
    watcher.look()?;
    systemd.is_ready()?;
    let mut soon = LOOKS_SOON;
    loop {
        let rang = bell.wait(if soon > 0 { SOON } else { EVERY })?;
        soon = if rang {
            LOOKS_SOON
        } else {
            soon.saturating_sub(1)
        };
        watcher.look()?;
        systemd.is_alive()?;
    }
}

/// A single look, by whoever ends something: before other rules are loaded, and at a shutdown once the Wi-Fi
/// is off. Nobody else would see what was counted since the watcher has last looked.
pub fn once(
    machine: &impl Machine,
    places: &Places,
    network: Network,
    before_loading: bool,
) -> Result<()> {
    let mut watcher = Watcher {
        before_loading,
        ..Watcher::new(machine, places, network)?
    };
    watcher.look()
}

/// Whoever does something on behalf of the console rings here, so that it soon sees what came of it.
struct Bell(UnixDatagram);

impl Bell {
    fn new(places: &Places) -> Result<Self> {
        let path = places.bell();
        remove(&path)?;
        UnixDatagram::bind(&path)
            .map(Self)
            .map_err(|source| Error::file(path, source))
    }

    /// A signal can interrupt the wait. Look at the counters then too, before waiting again.
    fn wait(&self, time: Duration) -> Result<bool> {
        let heard = self
            .0
            .set_read_timeout(Some(time))
            .and_then(|()| self.0.recv(&mut [0]));
        match heard {
            Ok(_) => Ok(true),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(Error::file("the bell", error)),
        }
    }
}

/// Without a watcher nobody hears it, and the next one looks at everything anyway.
pub fn ring(places: &Places) {
    UnixDatagram::unbound()
        .and_then(|socket| socket.send_to(&[1], places.bell()))
        .ok();
}

struct Watcher<'a, M> {
    machine: &'a M,
    places: &'a Places,
    network: Network,
    /// Which start of the machine this is.
    boot: String,
    /// Other rules are about to come in place of these, so it does not matter whether all of them are there.
    /// A new guard would miss what an older one did not have.
    before_loading: bool,
    /// What the table held when it was last there.
    tries: Vec<Try>,
    /// How often the console has tried to get out until the last look, and in which loading of the rules.
    service_out: Option<(String, u64)>,
}

impl<'a, M: Machine> Watcher<'a, M> {
    fn new(machine: &'a M, places: &'a Places, network: Network) -> Result<Self> {
        Ok(Self {
            machine,
            places,
            network,
            boot: machine.boot()?,
            before_loading: false,
            tries: places.last_tries(),
            service_out: None,
        })
    }

    fn look(&mut self) -> Result<()> {
        let turn = self.places.turn()?;
        let now = self.machine.now();
        let table = self.machine.table()?;
        let off = match self.places.alarm()? {
            Some(off) => Some(off),
            None => self.alarm(now.wall, table.as_ref())?,
        };
        // Also if somebody has started it by hand since then, and if it has only begun to start.
        if off.is_some() && self.machine.wifi()? != Wifi::Off {
            self.machine.stop_wifi()?;
        }
        self.close(now)?;
        let wifi = (off.is_none() && self.devices().is_some()) || self.machine.wifi()? == Wifi::On;

        let mut reading = Reading {
            at: now.wall,
            rules: table.as_ref().is_some_and(|table| table.whole),
            wifi,
            joined: wifi && self.devices().is_some_and(|devices| !devices.is_empty()),
            off,
            ..Reading::default()
        };
        let mut more_out = 0;
        if let Some(table) = table {
            reading.loading = format!("{}-{}", self.boot, table.handle);
            self.tries = table.tries(now.wall, self.network, &self.tries);
            more_out = risen(
                self.service_out.as_ref(),
                &reading.loading,
                table.service_out,
            );
            self.service_out = Some((reading.loading.clone(), table.service_out));
            reading.counters = table.counts;
            reading.got_past = table.got_past;
        }
        reading.tries.clone_from(&self.tries);
        self.places.write_now(&reading)?;
        drop(turn);

        match more_out {
            0 => Ok(()),
            more => Err(Error::ServiceOut(more)),
        }
    }

    /// `None` if hostapd doesn't answer. If it does, it runs, and nobody has to start `systemctl` in order to
    /// find out, which would be most of the work of a look.
    fn devices(&self) -> Option<Vec<Mac>> {
        radio::devices(self.places).ok()
    }

    /// Writes the alarm down if there is a reason for one. From then on the Wi-Fi cannot start.
    fn alarm(&self, now: Timestamp, table: Option<&Table>) -> Result<Option<Off>> {
        let packets = table.map_or(0, |table| table.got_past);
        let there = table.is_some_and(|table| table.whole || self.before_loading);
        if packets == 0 && there {
            return Ok(None);
        }
        let past = table.map(|table| table.past).unwrap_or_default();
        let off = Off {
            at: now,
            packets,
            home: past.home,
            internet: past.internet,
        };
        self.places.write_alarm(&off)?;
        let why = match packets {
            0 => "the rules are missing".to_owned(),
            _ => format!("{packets} packets got past the first wall"),
        };
        eprintln!("spool-guard: {why}. The printer's Wi-Fi goes off");
        Ok(Some(off))
    }

    /// Ends the time in which any device may join. A restart of the machine ends it too, because then nobody
    /// knows any more when it began.
    ///
    /// hostapd is told in any case, and only then is the time forgotten. So this also finishes what somebody
    /// has begun who was killed half way. `models/Window.tla` has all the ways in which that can
    /// happen.
    fn close(&self, now: Now) -> Result<()> {
        let Some(mut keys) = self.places.keys()? else {
            return Ok(());
        };
        // Until the printer has been pinned nobody would be left.
        if keys.device.is_none() {
            return Ok(());
        }
        match self.places.open_until()? {
            Some(end) if now.up < end => return Ok(()),
            None if !keys.open => return Ok(()),
            _ => {}
        }
        if keys.open {
            keys.open = false;
            self.places.write_keys(&keys)?;
        }
        radio::renew(self.machine, self.places)?;
        self.places.forget_open_until()
    }
}

/// How much was added. With each loading of the rules the counters begin again at zero.
fn risen(before: Option<&(String, u64)>, loading: &str, now: u64) -> u64 {
    match before {
        Some((same, before)) if same == loading => now.saturating_sub(*before),
        Some(_) => now,
        // It may have been told already.
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use spool_core::time::{MINUTE, SECOND};

    use super::*;
    use crate::pretend::{
        Hostapd, LAPTOP, NETWORK, PRINTER, Pretend, loaded_again, saved, saved_without,
        saved_without_tries,
    };

    fn watcher(machine: &Pretend) -> Watcher<'_, Pretend> {
        Watcher::new(machine, &machine.places, NETWORK.parse().unwrap()).unwrap()
    }

    fn look_once(machine: &Pretend, before_loading: bool) -> Result<()> {
        let network = NETWORK.parse().unwrap();
        once(machine, &machine.places, network, before_loading)
    }

    fn reading(machine: &Pretend) -> Reading {
        let text = fs::read(machine.places.now_file()).unwrap();
        serde_json::from_slice(&text).unwrap()
    }

    #[test]
    fn a_quiet_look_writes_down_what_was_counted() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        hostapd.has(&[(PRINTER, true)]);
        watcher(&machine).look().unwrap();
        let reading = reading(&machine);
        assert_eq!(reading.at, machine.now().wall);
        assert!(reading.rules && reading.wifi && reading.joined);
        assert_eq!((reading.counters.total(), reading.got_past), (220, 0));
        assert_eq!((reading.off, reading.tries.len()), (None, 5));
        assert_eq!(machine.told(), Vec::<String>::new());
    }

    #[test]
    fn the_numbers_say_which_loading_of_the_rules_they_are_from() {
        let machine = Pretend::new();
        let look = || {
            watcher(&machine).look().unwrap();
            reading(&machine).loading
        };
        let first = look();
        assert_eq!((first.as_str(), look()), ("boot 1-10", first.clone()));
        machine.table.replace(Some(loaded_again(&saved(&[]), 11)));
        assert_eq!(look(), "boot 1-11");
        // After a restart of the machine the kernel begins with the same numbers again.
        machine.boots.set(2);
        machine.table.replace(Some(saved(&[])));
        assert_eq!(look(), "boot 2-10");
        // Without rules nobody counts.
        machine.table.replace(None);
        assert_eq!(look(), "");
    }

    #[test]
    fn a_wifi_without_the_printer_is_no_alarm() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        hostapd.has(&[(PRINTER, false)]);
        watcher(&machine).look().unwrap();
        assert!(reading(&machine).wifi && !reading(&machine).joined);
        drop(hostapd);
        machine.wifi.set(Wifi::Off);
        watcher(&machine).look().unwrap();
        assert!(!reading(&machine).wifi && reading(&machine).off.is_none());
    }

    /// To start `systemctl` and ask that would be most of the work of a look.
    #[test]
    fn a_hostapd_that_answers_runs_and_nobody_else_is_asked() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        hostapd.has(&[(PRINTER, true)]);
        machine.wifi.set(Wifi::Off);
        watcher(&machine).look().unwrap();
        assert!(reading(&machine).wifi && reading(&machine).joined);
        // If it doesn't answer, systemd knows better.
        hostapd.refuse();
        watcher(&machine).look().unwrap();
        assert!(!reading(&machine).wifi && !reading(&machine).joined);
    }

    #[test]
    fn a_packet_past_the_first_wall_switches_the_wifi_off() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        let mut watcher = watcher(&machine);
        watcher.look().unwrap();
        machine.later(10 * SECOND);
        let past = saved(&[("got_past", 3), ("past_internet", 1)]);
        machine.table.replace(Some(past));
        watcher.look().unwrap();
        let off = Off {
            at: machine.now().wall,
            packets: 3,
            home: 2,
            internet: 1,
        };
        assert_eq!(machine.places.alarm().unwrap(), Some(off));
        assert_eq!(machine.told(), ["stop"]);
        let first = reading(&machine);
        assert_eq!(
            (first.off, first.wifi, first.got_past),
            (Some(off), false, 3)
        );
        assert_eq!(first.counters.total(), 220 + 3, "they were stopped as well");
        // It takes a moment to end, and answered until now.
        drop(hostapd);

        // The first alarm stays as it was, and the Wi-Fi off, also after somebody started it by hand.
        machine.later(10 * SECOND);
        machine.table.replace(Some(saved(&[("got_past", 9)])));
        machine.wifi.set(Wifi::On);
        watcher.look().unwrap();
        assert_eq!(machine.places.alarm().unwrap(), Some(off));
        assert_eq!(machine.told(), ["stop", "stop"]);
        assert!(!reading(&machine).wifi);
    }

    /// It has passed the condition of its unit already, so the alarm alone would not hold it back.
    #[test]
    fn a_wifi_that_is_just_starting_goes_off_in_an_alarm() {
        let machine = Pretend::new();
        machine.wifi.set(Wifi::Starting);
        watcher(&machine).look().unwrap();
        assert!(!reading(&machine).wifi && machine.told().is_empty());
        machine.table.replace(Some(saved(&[("got_past", 1)])));
        watcher(&machine).look().unwrap();
        assert_eq!(machine.told(), ["stop"]);
        assert_eq!(machine.wifi.get(), Wifi::Off);
    }

    #[test]
    fn a_missing_table_switches_the_wifi_off_and_nobody_has_counted() {
        let machine = Pretend::new();
        let mut watcher = watcher(&machine);
        watcher.look().unwrap();
        machine.table.replace(None);
        watcher.look().unwrap();
        let off = machine.places.alarm().unwrap().unwrap();
        assert_eq!((off.packets, off.home, off.internet), (0, 0, 0));
        let reading = reading(&machine);
        assert!(!reading.rules && !reading.wifi && reading.off == Some(off));
        assert_eq!((reading.counters.total(), reading.tries.len()), (0, 5));
    }

    #[test]
    fn a_wall_without_rules_is_as_good_as_none() {
        for chain in ["first_wall", "through_host", "caught"] {
            let machine = Pretend::new();
            machine.table.replace(Some(saved_without(chain)));
            watcher(&machine).look().unwrap();
            assert!(machine.places.alarm().unwrap().is_some(), "{chain}");
            assert_eq!(machine.told(), ["stop"], "{chain}");
        }
    }

    /// The guard and its rules can be new both at once, and then a newer guard looks at older rules.
    #[test]
    fn rules_that_are_about_to_be_replaced_need_not_be_whole() {
        let machine = Pretend::new();
        machine.table.replace(Some(saved_without("past_internet")));
        look_once(&machine, true).unwrap();
        assert_eq!(machine.places.alarm().unwrap(), None);
        assert!(machine.told().is_empty());
    }

    #[test]
    fn whoever_replaces_the_rules_still_hears_that_a_wall_has_failed() {
        for before_loading in [false, true] {
            let machine = Pretend::new();
            let past = saved(&[("got_past", 2), ("service_out", 5)]);
            machine.table.replace(Some(past));
            look_once(&machine, before_loading).unwrap();
            let off = machine.places.alarm().unwrap().unwrap();
            assert_eq!((off.packets, off.home), (2, 2));
            assert_eq!(reading(&machine).off, Some(off));
            assert_eq!(machine.told(), ["stop"]);

            let machine = Pretend::new();
            machine.table.replace(None);
            look_once(&machine, before_loading).unwrap();
            assert!(machine.places.alarm().unwrap().is_some());
        }
    }

    #[test]
    fn the_latest_tries_are_still_there_after_a_deployment() {
        let machine = Pretend::new();
        look_once(&machine, true).unwrap();
        let before = reading(&machine).tries;
        assert_eq!(before.len(), 5);
        machine.later(10 * SECOND);
        let empty = loaded_again(&saved_without_tries(), 11);
        machine.table.replace(Some(empty));
        // A new watcher, because there is a new guard too.
        watcher(&machine).look().unwrap();
        assert_eq!(reading(&machine).tries, before[..4]);
        // What nobody can read is no obstacle.
        fs::write(machine.places.now_file(), "{").unwrap();
        watcher(&machine).look().unwrap();
        assert_eq!(reading(&machine).tries, []);
    }

    #[test]
    fn an_nft_that_does_not_work_ends_the_watcher_and_is_no_alarm() {
        let machine = Pretend::new();
        machine.nft_works.set(false);
        assert!(watcher(&machine).look().is_err());
        assert!(look_once(&machine, true).is_err());
        assert_eq!(machine.places.alarm().unwrap(), None);
    }

    #[test]
    fn a_console_that_tries_to_get_out_ends_the_watcher() {
        let machine = Pretend::new();
        let mut watcher = watcher(&machine);
        machine.table.replace(Some(saved(&[("service_out", 4)])));
        watcher.look().unwrap();
        watcher.look().unwrap();
        machine.table.replace(Some(saved(&[("service_out", 6)])));
        assert!(matches!(watcher.look(), Err(Error::ServiceOut(2))));
        assert!(
            reading(&machine).rules,
            "the numbers are written down first"
        );
        // The rules were loaded again, and it has tried more often since then than before.
        let again = loaded_again(&saved(&[("service_out", 7)]), 11);
        machine.table.replace(Some(again));
        assert!(matches!(watcher.look(), Err(Error::ServiceOut(7))));
        watcher.look().unwrap();
    }

    #[test]
    fn after_15_minutes_only_the_printer_may_join() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        machine.keys(&[PRINTER, "any"]);
        let end = machine.now().up.plus(15 * MINUTE);
        machine.places.write_open_until(end).unwrap();
        let mut watcher = watcher(&machine);
        machine.later(15 * MINUTE - SECOND);
        watcher.look().unwrap();
        assert_eq!(machine.may_join(), [PRINTER, "any"]);
        machine.later(SECOND);
        watcher.look().unwrap();
        assert_eq!(machine.may_join(), [PRINTER]);
        assert_eq!(hostapd.renewed(), 1);
        assert_eq!(machine.places.open_until().unwrap(), None);
    }

    #[test]
    fn a_restart_of_the_server_ends_the_15_minutes() {
        let machine = Pretend::new();
        machine.wifi.set(Wifi::Off);
        machine.keys(&[PRINTER, "any"]);
        watcher(&machine).look().unwrap();
        assert_eq!(machine.may_join(), [PRINTER]);
        // It is said in any case, because hostapd may have read the old list a moment ago without answering
        // yet. If it does not run, systemd does nothing.
        assert_eq!(machine.told(), ["try-restart"]);
        watcher(&machine).look().unwrap();
        assert_eq!(machine.told().len(), 1);
    }

    /// Somebody was killed after the list was written, and before hostapd heard of it.
    #[test]
    fn a_list_that_nobody_was_told_about_is_told_once_its_time_is_over() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        machine.keys(&[PRINTER]);
        let end = machine.now().up.plus(MINUTE);
        machine.places.write_open_until(end).unwrap();
        watcher(&machine).look().unwrap();
        assert_eq!(hostapd.renewed(), 0, "it may still be opened");
        machine.later(MINUTE);
        watcher(&machine).look().unwrap();
        watcher(&machine).look().unwrap();
        assert_eq!(hostapd.renewed(), 1);
        assert_eq!(machine.may_join(), [PRINTER]);
        assert_eq!(machine.places.open_until().unwrap(), None);
    }

    #[test]
    fn until_a_printer_is_pinned_any_device_may_join() {
        let machine = Pretend::new();
        machine.keys(&["any"]);
        machine.later(60 * MINUTE);
        watcher(&machine).look().unwrap();
        assert_eq!(machine.may_join(), ["any"]);
    }

    #[test]
    fn the_bell_ends_the_wait() {
        let machine = Pretend::new();
        let bell = Bell::new(&machine.places).unwrap();
        ring(&machine.places);
        assert!(bell.wait(Duration::from_secs(60)).unwrap());
        assert!(!bell.wait(Duration::from_millis(5)).unwrap());
        // One that is left over from before is no obstacle.
        drop(bell);
        ring(&machine.places);
        Bell::new(&machine.places).unwrap();
    }

    #[test]
    fn two_devices_count_as_joined_too() {
        let machine = Pretend::new();
        let hostapd = Hostapd::new(&machine.places);
        hostapd.has(&[(PRINTER, true), (LAPTOP, true)]);
        watcher(&machine).look().unwrap();
        assert!(reading(&machine).joined);
    }
}
