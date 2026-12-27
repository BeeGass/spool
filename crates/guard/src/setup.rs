//! Gives the printer a Wi-Fi of its own on this computer, and takes that away again. It writes the files that
//! belong to it, and tells the other programs for the network about it. NixOS has a module that does the same.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::machine::Machine;
use crate::places::{remove as forget, write};
use crate::settings::Settings;

/// What the radio is called from then on.
const RADIO: &str = "printer0";

/// Everything that starts with the computer, in this order.
const UNITS: [&str; 4] = [
    "spool-guard.service",
    "spool-guard-watch.service",
    "spool-guard-ask.path",
    "spool-wifi.service",
];

const LINK: &str = include_str!("../files/printer.link");

/// Only for a computer on which nothing else uses systemd-networkd.
const NETWORKD: (&str, &str) = (
    "etc/systemd/networkd.conf.d/60-spool.conf",
    include_str!("../files/networkd.conf"),
);

/// What it cannot do without: the program, the folders in which it can be, and the package that has it.
const NEEDS: [(&str, &[&str], &str); 3] = [
    ("nft", &SYSTEM, "nftables"),
    ("hostapd", &SYSTEM, "hostapd"),
    (
        "systemd-networkd",
        &["usr/lib/systemd", "lib/systemd"],
        "systemd-networkd",
    ),
];

const SYSTEM: [&str; 4] = ["usr/sbin", "usr/bin", "usr/local/sbin", "sbin"];

/// The other files, each with a folder that is there if somebody reads it, and with what is in it.
const FILES: [(&str, &str, &str); 5] = [
    (
        "etc/systemd/network/20-spool-printer.network",
        "etc/systemd",
        include_str!("../files/printer.network"),
    ),
    (
        "etc/sysctl.d/60-spool-printer.conf",
        "etc",
        include_str!("../files/sysctl.conf"),
    ),
    (
        "etc/modprobe.d/60-spool-printer.conf",
        "etc",
        include_str!("../files/modprobe.conf"),
    ),
    (
        "etc/NetworkManager/conf.d/60-spool-printer.conf",
        "etc/NetworkManager",
        include_str!("../files/networkmanager.conf"),
    ),
    (
        "etc/systemd/system/spool.service.d/guard.conf",
        "etc/systemd",
        include_str!("../files/service.conf"),
    ),
];

/// The computer, or the folder that stands for it in the tests.
pub struct Here<'a, M> {
    pub machine: &'a M,
    pub root: &'a Path,
    /// `guard.conf`.
    pub config: &'a Path,
    /// The console, which the unit starts with other options from then on.
    pub program: &'a Path,
}

impl<M: Machine> Here<'_, M> {
    /// `radio` is the one that somebody has named, and `changes` are the settings that are new.
    pub fn set_up(&self, radio: Option<&str>, changes: &[(String, String)]) -> Result<()> {
        if self.root.join("etc/NIXOS").exists() {
            return Err(Error::Setup(
                "on NixOS the module does all of this, with the options services.spool.wifi"
                    .to_owned(),
            ));
        }
        if !self.root.join("run/systemd/system").is_dir() {
            return Err(Error::Setup(
                "this needs systemd, which starts everything here and keeps it apart".to_owned(),
            ));
        }
        for (program, folders, package) in NEEDS {
            let is_in = |folder: &&str| self.root.join(folder).join(program).exists();
            if !folders.iter().any(is_in) {
                return Err(Error::Setup(format!(
                    "the program {program} is missing. It is in the package {package}"
                )));
            }
        }
        let mut settings = match self.config.exists() {
            true => Settings::load(self.config)?,
            false => Settings::default(),
        };
        for (name, value) in changes {
            settings.set(name, value).map_err(Error::Setup)?;
        }
        if settings.country.is_empty() {
            return Err(Error::Setup(
                "each country has its own rules for radios, so --country is needed, such as US"
                    .to_owned(),
            ));
        }
        let radio = self.radio(radio)?;

        self.put(self.config, &settings.to_string())?;
        let link = LINK.replace("@RADIO@", &radio);
        self.put(&self.link(), &link)?;
        let program = self.program.to_string_lossy();
        for (path, reader, content) in FILES {
            if self.root.join(reader).is_dir() {
                let content = settings.fill(content).replace("@PROGRAM@", &program);
                self.put(&self.root.join(path), &content)?;
            }
        }
        let networkd = ["is-active", "--quiet", "systemd-networkd.service"];
        if self.machine.run("systemctl", &networkd).is_err() {
            let (path, content) = NETWORKD;
            self.put(&self.root.join(path), content)?;
        }
        self.systemctl(&["daemon-reload"])?;
        self.systemctl(&[&["enable"], &UNITS[..]].concat())?;
        self.let_it_ask_for_its_address()
    }

    /// The password stays, so that the printer still knows it if somebody changes their mind.
    pub fn remove(&self) -> Result<()> {
        // The rules are the last to go, with the next start of the computer.
        self.systemctl(&[&["disable", "--now"], &UNITS[1..]].concat())?;
        self.systemctl(&["disable", UNITS[0]])?;
        for (path, ..) in FILES {
            forget(&self.root.join(path))?;
        }
        forget(&self.root.join(NETWORKD.0))?;
        // Only if nobody has put anything else there.
        fs::remove_dir(self.root.join("etc/systemd/system/spool.service.d")).unwrap_or_default();
        forget(&self.link())?;
        forget(self.config)?;
        self.systemctl(&["daemon-reload"])?;
        if self.runs_ufw() {
            self.machine.run("ufw", &UFW_NO_MORE)?;
        }
        if self.runs_firewalld() && self.firewalld(&["--get-zones"])?.contains(ZONE) {
            self.firewalld(&["--delete-zone=spool-printer"])?;
            self.machine.run("firewall-cmd", &["--reload"])?;
        }
        Ok(())
    }

    fn systemctl(&self, words: &[&str]) -> Result<()> {
        self.machine.run("systemctl", words).map(drop)
    }

    fn link(&self) -> PathBuf {
        self.root.join("etc/systemd/network/10-spool-printer.link")
    }

    fn put(&self, path: &Path, content: &str) -> Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|error| Error::file(folder, error))?;
        }
        write(path, 0o644, content.as_bytes())
    }

    /// The address of the radio for the printer. It must not be the one that this computer itself needs.
    fn radio(&self, wanted: Option<&str>) -> Result<String> {
        let radios = self.radios()?;
        let names = || radios.join(" or ");
        let free = |name: &&String| self.is_free(name);
        let chosen = match wanted {
            Some(wanted) => match radios.iter().find(|name| *name == wanted) {
                Some(name) => name,
                None if radios.is_empty() => return Err(Error::Setup(NO_RADIO.to_owned())),
                None => {
                    let names = names();
                    return Err(Error::Setup(format!(
                        "{wanted} is no radio of this computer. There is {names}"
                    )));
                }
            },
            None => match radios.iter().filter(free).collect::<Vec<_>>()[..] {
                [] if radios.is_empty() => return Err(Error::Setup(NO_RADIO.to_owned())),
                [] => &radios[0],
                [one] => one,
                [..] => {
                    let names = names();
                    return Err(Error::Setup(format!(
                        "there is more than one radio. --radio says which: {names}"
                    )));
                }
            },
        };
        if !self.is_free(chosen) {
            return Err(Error::Setup(format!(
                "{chosen} is what connects this computer to its own network, and the printer needs a radio for \
                 itself. Connect the computer with a cable, or plug in a second radio"
            )));
        }
        // The one that it was made with. Some programs change the other while they look for networks.
        let path = self
            .root
            .join("sys/class/net")
            .join(chosen)
            .join("phy80211/macaddress");
        let address = fs::read_to_string(&path).map_err(|error| Error::file(path, error))?;
        Ok(address.trim().to_owned())
    }

    fn radios(&self) -> Result<Vec<String>> {
        let folder = self.root.join("sys/class/net");
        let entries = fs::read_dir(&folder).map_err(|error| Error::file(&folder, error))?;
        let mut radios: Vec<String> = entries
            .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
            .filter(|name| folder.join(name).join("phy80211").exists())
            .collect();
        radios.sort();
        Ok(radios)
    }

    /// Whether this computer still reaches its own network without this radio.
    fn is_free(&self, radio: &str) -> bool {
        let routes = fs::read_to_string(self.root.join("proc/net/route")).unwrap_or_default();
        // A line has the name of the card and where the route leads, which is nothing but zeros for the one
        // that leads everywhere.
        let mut ways = routes.lines().filter_map(|line| {
            let mut words = line.split_whitespace();
            let card = words.next()?;
            (words.next()? == "00000000").then_some(card)
        });
        let mut others = ways.clone();
        !ways.any(|card| card == radio) || others.any(|card| card != radio)
    }

    /// The printer asks for its address, and a firewall of the computer would usually drop the question. The
    /// rules of the guard let nothing else through to it.
    fn let_it_ask_for_its_address(&self) -> Result<()> {
        if self.runs_ufw() {
            self.machine.run("ufw", &UFW)?;
        }
        if self.runs_firewalld() {
            if !self.firewalld(&["--get-zones"])?.contains(ZONE) {
                self.firewalld(&["--new-zone=spool-printer"])?;
            }
            let zone = "--zone=spool-printer";
            self.firewalld(&[zone, "--add-service=dhcp"])?;
            self.firewalld(&[zone, "--add-interface=printer0"])?;
            self.machine.run("firewall-cmd", &["--reload"])?;
        }
        Ok(())
    }

    fn runs_ufw(&self) -> bool {
        let said = self.machine.run("ufw", &["status"]);
        said.is_ok_and(|said| said.contains("Status: active"))
    }

    fn runs_firewalld(&self) -> bool {
        self.machine.run("firewall-cmd", &["--state"]).is_ok()
    }

    /// What it knows for the next start.
    fn firewalld(&self, words: &[&str]) -> Result<String> {
        let words = [&["--permanent"], words].concat();
        self.machine.run("firewall-cmd", &words)
    }
}

const NO_RADIO: &str = "this computer has no radio for a Wi-Fi";

const ZONE: &str = "spool-printer";

const UFW: [&str; 10] = [
    "allow", "in", "on", RADIO, "to", "any", "port", "67", "proto", "udp",
];

const UFW_NO_MORE: [&str; 11] = [
    "delete", "allow", "in", "on", RADIO, "to", "any", "port", "67", "proto", "udp",
];

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use spool_core::time::{Moment, Now, Timestamp};
    use tempfile::TempDir;

    use super::*;

    /// A computer that only exists as a folder, and writes down what its programs are told.
    struct Computer {
        folder: TempDir,
        /// The firewalls that run.
        firewalls: Vec<&'static str>,
        /// Whether systemd-networkd runs for something else.
        networkd: bool,
        told: RefCell<Vec<String>>,
    }

    impl Machine for Computer {
        fn run(&self, program: &'static str, words: &[&str]) -> Result<String> {
            let line = format!("{program} {}", words.join(" "));
            let answer = match line.as_str() {
                "ufw status" if self.firewalls.contains(&"ufw") => "Status: active\n",
                "firewall-cmd --state" if self.firewalls.contains(&"firewalld") => "running\n",
                "ufw status" => "Status: inactive\n",
                "firewall-cmd --state" => {
                    return Err(Error::Failed {
                        command: line,
                        said: "not running".to_owned(),
                    });
                }
                "firewall-cmd --permanent --get-zones" => "drop public trusted\n",
                "systemctl is-active --quiet systemd-networkd.service" if self.networkd => "",
                "systemctl is-active --quiet systemd-networkd.service" => {
                    return Err(Error::Failed {
                        command: line,
                        said: String::new(),
                    });
                }
                _ => {
                    self.told.borrow_mut().push(line);
                    ""
                }
            };
            Ok(answer.to_owned())
        }

        fn now(&self) -> Now {
            Now {
                wall: Timestamp(0),
                up: Moment(0),
            }
        }

        fn boot(&self) -> Result<String> {
            Ok("boot".to_owned())
        }
    }

    impl Computer {
        /// With these radios, and with ways to everywhere over these cards.
        fn new(radios: &[&str], ways: &[&str]) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let root = folder.path();
            for folder in [
                "run/systemd/system",
                "etc/systemd",
                "usr/sbin",
                "usr/lib/systemd",
                "proc/net",
            ] {
                fs::create_dir_all(root.join(folder)).unwrap();
            }
            for program in [
                "usr/sbin/nft",
                "usr/sbin/hostapd",
                "usr/lib/systemd/systemd-networkd",
            ] {
                fs::write(root.join(program), "").unwrap();
            }
            let cards = root.join("sys/class/net");
            fs::create_dir_all(cards.join("eth0")).unwrap();
            for (radio, number) in radios.iter().zip(1..) {
                let radio = cards.join(radio).join("phy80211");
                fs::create_dir_all(&radio).unwrap();
                let address = format!("02:00:00:00:00:0{number}\n");
                fs::write(radio.join("macaddress"), address).unwrap();
            }
            let mut routes = "Iface\tDestination\tGateway\tFlags\n".to_owned();
            for card in ways {
                routes += &format!(
                    "{card}\t00000000\t0102A8C0\t0003\n{card}\t0002A8C0\t00000000\t0001\n"
                );
            }
            fs::write(root.join("proc/net/route"), routes).unwrap();
            Self {
                folder,
                firewalls: Vec::new(),
                networkd: false,
                told: RefCell::default(),
            }
        }

        fn config(&self) -> PathBuf {
            self.folder.path().join("etc/spool/guard.conf")
        }

        fn set_up(
            &self,
            radio: Option<&str>,
            changes: &[(&str, &str)],
        ) -> std::result::Result<(), String> {
            let changes: Vec<_> = changes
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect();
            let done = self.here(&self.config()).set_up(radio, &changes);
            done.map_err(|error| error.to_string())
        }

        fn here<'a>(&'a self, config: &'a Path) -> Here<'a, Self> {
            Here {
                machine: self,
                root: self.folder.path(),
                config,
                program: Path::new("/usr/local/bin/spool"),
            }
        }

        fn remove(&self) {
            self.here(&self.config()).remove().unwrap();
        }

        fn has(&self, path: &str) -> Option<String> {
            fs::read_to_string(self.folder.path().join(path)).ok()
        }

        fn radio(&self) -> Option<String> {
            let link = self.has("etc/systemd/network/10-spool-printer.link")?;
            let line = link
                .lines()
                .find_map(|line| line.strip_prefix("PermanentMACAddress="));
            line.map(str::to_owned)
        }
    }

    const US: (&str, &str) = ("country", "US");

    #[test]
    fn it_writes_everything_and_says_so_to_systemd() {
        let computer = Computer::new(&["wlan0"], &["eth0"]);
        computer
            .set_up(None, &[US, ("network", "Workshop")])
            .unwrap();
        assert_eq!(computer.radio().as_deref(), Some("02:00:00:00:00:01"));
        let network = computer.has("etc/systemd/network/20-spool-printer.network");
        assert!(network.unwrap().contains("\nAddress=10.77.0.1/30\n"));
        let service = computer
            .has("etc/systemd/system/spool.service.d/guard.conf")
            .unwrap();
        assert!(service.contains("\nExecStart=\nExecStart=/usr/local/bin/spool --config "));
        assert!(service.contains(r#" --network "Workshop" --printer 10.77.0.2"#));
        assert!(
            !service.contains('@') && computer.has("etc/sysctl.d/60-spool-printer.conf").is_some()
        );
        // Without this a Raspberry Pi would let in everybody who knows the password.
        let driver = computer.has("etc/modprobe.d/60-spool-printer.conf");
        assert!(driver.is_some_and(|it| it.contains("\noptions brcmfmac feature_disable=")));
        // NetworkManager is not there, so it does not have to know.
        assert_eq!(
            computer.has("etc/NetworkManager/conf.d/60-spool-printer.conf"),
            None
        );
        assert_eq!(
            *computer.told.borrow(),
            [
                "systemctl daemon-reload",
                "systemctl enable spool-guard.service spool-guard-watch.service spool-guard-ask.path \
                 spool-wifi.service",
            ]
        );
        let settings = Settings::load(&computer.config()).unwrap();
        assert_eq!(settings.network, "Workshop");

        // The second time only says what is different. By then the radio has its new name.
        let again = Computer::new(&["printer0"], &["eth0"]);
        fs::create_dir_all(again.config().parent().unwrap()).unwrap();
        fs::write(again.config(), settings.to_string()).unwrap();
        again.set_up(None, &[("channel", "11")]).unwrap();
        let settings = Settings::load(&again.config()).unwrap();
        assert_eq!(
            (settings.network.as_str(), settings.channel),
            ("Workshop", 11)
        );
    }

    #[test]
    fn a_computer_keeps_its_own_ways_through_the_network() {
        for networkd in [false, true] {
            let mut computer = Computer::new(&["wlan0"], &["eth0"]);
            computer.networkd = networkd;
            computer.set_up(None, &[US]).unwrap();
            // Where it runs anyway, its settings are somebody else's.
            let settings = computer.has(NETWORKD.0);
            assert_eq!(settings.is_none(), networkd);
            assert!(settings.is_none_or(|it| it.contains("\nManageForeignRoutes=no\n")));
        }
    }

    #[test]
    fn it_takes_no_radio_that_the_computer_needs() {
        let chosen = |radios: &[&str], ways: &[&str], wanted| {
            let computer = Computer::new(radios, ways);
            let done = computer.set_up(wanted, &[US]);
            assert_eq!(done.is_err(), computer.radio().is_none());
            done.map(|()| computer.radio().unwrap())
        };
        let (first, second) = ("02:00:00:00:00:01", "02:00:00:00:00:02");
        assert_eq!(chosen(&["wlan0"], &[], None).unwrap(), first);
        assert_eq!(chosen(&["wlan0"], &["eth0", "wlan0"], None).unwrap(), first);
        assert_eq!(
            chosen(&["wlan0", "wlan1"], &["wlan0"], None).unwrap(),
            second
        );
        assert_eq!(
            chosen(&["wlan0", "wlan1"], &["eth0"], Some("wlan1")).unwrap(),
            second
        );
        for (radios, ways, wanted, why) in [
            (
                &["wlan0"][..],
                &["wlan0"][..],
                None,
                "connects this computer",
            ),
            (
                &["wlan0", "wlan1"],
                &["wlan0"],
                Some("wlan0"),
                "connects this computer",
            ),
            (&["wlan0", "wlan1"], &["eth0"], None, "wlan0 or wlan1"),
            (&["wlan0"], &["eth0"], Some("eth0"), "eth0 is no radio"),
            (&[], &["eth0"], None, "no radio for a Wi-Fi"),
            (&[], &["eth0"], Some("wlan0"), "no radio for a Wi-Fi"),
        ] {
            let said = chosen(radios, ways, wanted).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn it_says_what_is_missing_before_it_changes_anything() {
        let computer = Computer::new(&["wlan0"], &["eth0"]);
        assert!(
            computer
                .set_up(None, &[])
                .unwrap_err()
                .contains("--country")
        );
        assert!(computer.set_up(None, &[US, ("channel", "99")]).is_err());
        fs::remove_file(computer.folder.path().join("usr/sbin/nft")).unwrap();
        assert!(
            computer
                .set_up(None, &[US])
                .unwrap_err()
                .contains("nftables")
        );
        fs::remove_dir(computer.folder.path().join("run/systemd/system")).unwrap();
        assert!(
            computer
                .set_up(None, &[US])
                .unwrap_err()
                .contains("systemd")
        );
        fs::write(computer.folder.path().join("etc/NIXOS"), "").unwrap();
        assert!(
            computer
                .set_up(None, &[US])
                .unwrap_err()
                .contains("services.spool.wifi")
        );
        assert!(computer.told.borrow().is_empty() && !computer.config().exists());
    }

    #[test]
    fn the_firewall_of_the_computer_lets_the_printer_ask_for_its_address() {
        let mut computer = Computer::new(&["wlan0"], &["eth0"]);
        computer.firewalls = vec!["ufw", "firewalld"];
        fs::create_dir_all(computer.folder.path().join("etc/NetworkManager")).unwrap();
        computer.set_up(None, &[US]).unwrap();
        assert!(
            computer
                .has("etc/NetworkManager/conf.d/60-spool-printer.conf")
                .is_some()
        );
        assert_eq!(
            computer.told.borrow()[2..],
            [
                "ufw allow in on printer0 to any port 67 proto udp",
                "firewall-cmd --permanent --new-zone=spool-printer",
                "firewall-cmd --permanent --zone=spool-printer --add-service=dhcp",
                "firewall-cmd --permanent --zone=spool-printer --add-interface=printer0",
                "firewall-cmd --reload",
            ]
        );
    }

    #[test]
    fn nothing_of_it_is_left_afterwards() {
        let computer = Computer::new(&["wlan0"], &["eth0"]);
        computer.set_up(None, &[US]).unwrap();
        computer.told.borrow_mut().clear();
        computer.remove();
        let is_left = FILES.iter().any(|(path, ..)| computer.has(path).is_some());
        assert_eq!(computer.has(NETWORKD.0), None);
        assert!(!is_left && computer.radio().is_none() && !computer.config().exists());
        let units = computer.folder.path().join("etc/systemd/system");
        assert_eq!(fs::read_dir(units).unwrap().count(), 0);
        assert_eq!(
            *computer.told.borrow(),
            [
                "systemctl disable --now spool-guard-watch.service spool-guard-ask.path spool-wifi.service",
                "systemctl disable spool-guard.service",
                "systemctl daemon-reload",
            ]
        );
        // Also if there was nothing.
        computer.remove();
    }
}
