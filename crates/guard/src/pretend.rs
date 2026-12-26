//! For the tests: a machine whose programs answer from saved output, and a hostapd on a real socket.

use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use serde_json::{Value, json};
use spool_core::time::{Moment, Now, Timestamp};
use tempfile::TempDir;

use crate::error::{Error, Result};
use crate::keys::Keys;
use crate::machine::{Machine, Wifi};
use crate::places::Places;

pub const NETWORK: &str = "10.0.0.1/30";
pub const PRINTER: &str = "a0:b1:c2:d3:e4:f5";
pub const LAPTOP: &str = "02:00:00:00:00:07";

const PASSWORD: &str = "abcdefghjkmnpqrstuvw";

/// What nft 1.1.6 has printed for the real rules, with the network above, some numbers in the counters and
/// five tries. Each item has a line of its own.
const SAVED: &str = include_str!("../saved/table.json");

/// The saved table with other numbers in some of the counters.
pub fn saved(counters: &[(&str, u64)]) -> String {
    let mut listing: Value = serde_json::from_str(SAVED).unwrap();
    for (name, packets) in counters {
        let counter = items(&mut listing)
            .iter_mut()
            .find(|item| item["counter"]["name"] == **name)
            .unwrap();
        counter["counter"]["packets"] = json!(packets);
    }
    listing.to_string()
}

/// The table as it is after the rules were loaded once more.
pub fn loaded_again(table: &str, handle: u64) -> String {
    let mut listing: Value = serde_json::from_str(table).unwrap();
    for item in items(&mut listing) {
        if let Some(table) = item.get_mut("table") {
            table["handle"] = json!(handle);
        }
    }
    listing.to_string()
}

/// The saved table without the counter of this name, or without the rules in the chain of this name.
pub fn saved_without(name: &str) -> String {
    let mut listing: Value = serde_json::from_str(SAVED).unwrap();
    items(&mut listing)
        .retain(|item| item["counter"]["name"] != name && item["rule"]["chain"] != name);
    listing.to_string()
}

/// The saved table without the tries that it remembers.
pub fn saved_without_tries() -> String {
    let mut listing: Value = serde_json::from_str(SAVED).unwrap();
    for item in items(&mut listing) {
        if let Some(set) = item.get_mut("set").and_then(Value::as_object_mut) {
            set.remove("elem");
        }
    }
    listing.to_string()
}

fn items(listing: &mut Value) -> &mut Vec<Value> {
    listing["nftables"].as_array_mut().unwrap()
}

pub struct Pretend {
    pub places: Places,
    pub nft_works: Cell<bool>,
    pub systemctl_works: Cell<bool>,
    /// What nft lists.
    pub table: RefCell<Option<String>>,
    /// What is in the file with the rules.
    pub loads: RefCell<Option<String>>,
    pub wifi: Cell<Wifi>,
    /// How often it was switched on.
    pub boots: Cell<u32>,
    now: Cell<Now>,
    loaded: Cell<u32>,
    told: RefCell<Vec<String>>,
    /// Goes away with the rest.
    folder: TempDir,
}

impl Pretend {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::under(folder.path());
        for path in [
            places.keys_file(),
            places.now_file(),
            places.hostapd.clone(),
        ] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
        }
        Self {
            places,
            nft_works: Cell::new(true),
            systemctl_works: Cell::new(true),
            table: RefCell::new(Some(saved(&[]))),
            loads: RefCell::new(None),
            wifi: Cell::new(Wifi::On),
            boots: Cell::new(1),
            now: Cell::new(Now {
                wall: Timestamp::from_seconds(1_782_000_000),
                up: Moment(3_600_000),
            }),
            loaded: Cell::new(0),
            told: RefCell::default(),
            folder,
        }
    }

    pub fn later(&self, milliseconds: u64) {
        self.now.set(self.now.get().later(milliseconds));
    }

    /// What systemctl was told to do with the Wi-Fi.
    pub fn told(&self) -> Vec<String> {
        self.told.borrow().clone()
    }

    /// How often the rules were loaded.
    pub fn loaded(&self) -> u32 {
        self.loaded.get()
    }

    /// Lets these devices join. `any` stands for all of them.
    pub fn keys(&self, devices: &[&str]) {
        let device = devices.iter().find(|device| **device != "any");
        let keys = Keys {
            password: PASSWORD.parse().unwrap(),
            device: device.map(|device| device.parse().unwrap()),
            open: devices.contains(&"any"),
        };
        self.places.write_keys(&keys).unwrap();
    }

    /// The devices that hostapd would let in.
    pub fn may_join(&self) -> Vec<String> {
        let keys = self.places.keys().unwrap().unwrap();
        let device = keys.device.map(|device| device.to_string());
        let any = keys.open.then(|| "any".to_owned());
        device.into_iter().chain(any).collect()
    }

    fn nft(&self, arguments: &[&str]) -> std::result::Result<String, &'static str> {
        if !self.nft_works.get() {
            return Err("Operation not permitted (you must be root)");
        }
        let missing = "Error: No such file or directory";
        match arguments {
            ["--json", "list", "table", "inet", "spool_guard"] => {
                self.table.borrow().clone().ok_or(missing)
            }
            ["--json", "list", "tables"] => {
                let ours = self.table.borrow().as_ref().map(|_| "spool_guard");
                let tables = ["filter", "nat"].into_iter().chain(ours);
                let tables =
                    tables.map(|name| json!({ "table": { "family": "inet", "name": name } }));
                Ok(json!({ "nftables": tables.collect::<Vec<_>>() }).to_string())
            }
            ["-f", file] => {
                let rules = fs::read_to_string(file).unwrap();
                assert!(rules.contains("\ntable inet spool_guard {\n"));
                self.loaded.update(|times| times + 1);
                if let Some(table) = self.loads.borrow().clone() {
                    self.table.replace(Some(table));
                }
                Ok(String::new())
            }
            other => panic!("nft {other:?}"),
        }
    }

    fn systemctl(&self, arguments: &[&str]) -> std::result::Result<String, &'static str> {
        if !self.systemctl_works.get() {
            return Err("Failed to connect to system scope bus");
        }
        Ok(match arguments {
            [
                "show",
                "--property=ActiveState",
                "--value",
                "spool-wifi.service",
            ] => {
                let state = match self.wifi.get() {
                    Wifi::On => "active",
                    Wifi::Starting => "activating",
                    Wifi::Off => "inactive",
                };
                format!("{state}\n")
            }
            [what, "--no-block", "spool-wifi.service"] => {
                self.told.borrow_mut().push((*what).to_owned());
                match *what {
                    "start" if self.places.off_file().exists() => {}
                    "start" => self.wifi.set(Wifi::On),
                    "stop" => self.wifi.set(Wifi::Off),
                    "try-restart" => {}
                    other => panic!("systemctl {other}"),
                }
                String::new()
            }
            other => panic!("systemctl {other:?}"),
        })
    }
}

impl Machine for Pretend {
    fn run(&self, program: &'static str, arguments: &[&str]) -> Result<String> {
        assert!(self.folder.path().exists());
        let answer = match program {
            "nft" => self.nft(arguments),
            "systemctl" => self.systemctl(arguments),
            other => panic!("{other}"),
        };
        answer.map_err(|said| Error::Failed {
            command: program.to_owned(),
            said: said.to_owned(),
        })
    }

    fn now(&self) -> Now {
        self.now.get()
    }

    fn boot(&self) -> Result<String> {
        Ok(format!("boot {}", self.boots.get()))
    }
}

/// Answers on the socket as hostapd 2.11 does.
pub struct Hostapd {
    socket: PathBuf,
    state: Arc<Mutex<State>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct State {
    /// The address of each device, and whether it has shown that it knows the password.
    devices: Vec<(String, bool)>,
    renewed: u32,
    refuses: bool,
    /// Only the list of devices.
    refuses_list: bool,
}

impl Hostapd {
    pub fn new(places: &Places) -> Self {
        let socket = UnixDatagram::bind(&places.hostapd).unwrap();
        let state = Arc::new(Mutex::new(State::default()));
        let thread = thread::spawn({
            let state = Arc::clone(&state);
            move || {
                let mut question = [0; 256];
                loop {
                    let (length, from) = socket.recv_from(&mut question).unwrap();
                    let question = str::from_utf8(&question[..length]).unwrap();
                    if question == "TERMINATE" {
                        return;
                    }
                    let answer = state.lock().unwrap().answer(question);
                    let from = from.as_pathname().unwrap();
                    socket.send_to(answer.as_bytes(), from).unwrap();
                }
            }
        });
        Self {
            socket: places.hostapd.clone(),
            state,
            thread: Some(thread),
        }
    }

    pub fn has(&self, devices: &[(&str, bool)]) {
        let devices = devices
            .iter()
            .map(|(mac, knows)| ((*mac).to_owned(), *knows));
        self.state.lock().unwrap().devices = devices.collect();
    }

    /// How often it has read the list of devices again.
    pub fn renewed(&self) -> u32 {
        self.state.lock().unwrap().renewed
    }

    pub fn refuse(&self) {
        self.state.lock().unwrap().refuses = true;
    }

    pub fn refuse_list(&self) {
        self.state.lock().unwrap().refuses_list = true;
    }
}

impl State {
    fn answer(&mut self, question: &str) -> String {
        if self.refuses {
            return "FAIL\n".to_owned();
        }
        match question.split_once(' ') {
            None if question == "STA-FIRST" => self.describe(0),
            None if question == "RELOAD_WPA_PSK" && self.refuses_list => "FAIL\n".to_owned(),
            None if question == "RELOAD_WPA_PSK" => {
                self.renewed += 1;
                "OK\n".to_owned()
            }
            Some(("STA-NEXT", mac)) => {
                match self.devices.iter().position(|(device, _)| device == mac) {
                    Some(place) => self.describe(place + 1),
                    None => "FAIL\n".to_owned(),
                }
            }
            _ => "UNKNOWN COMMAND\n".to_owned(),
        }
    }

    fn describe(&self, place: usize) -> String {
        let Some((mac, knows)) = self.devices.get(place) else {
            return String::new();
        };
        let flags = if *knows {
            "[AUTH][ASSOC][AUTHORIZED][WMM]"
        } else {
            "[AUTH][ASSOC][WMM]"
        };
        format!("{mac}\nflags={flags}\naid=1\ncapability=0x431\nlisten_interval=10\n")
    }
}

impl Drop for Hostapd {
    fn drop(&mut self) {
        let ended =
            UnixDatagram::unbound().and_then(|socket| socket.send_to(b"TERMINATE", &self.socket));
        if let (Ok(_), Some(thread)) = (ended, self.thread.take()) {
            thread.join().unwrap();
        }
    }
}
