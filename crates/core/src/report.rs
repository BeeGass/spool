//! The printer's reports. Each holds only what has changed, so they are merged into one.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::facts::Facts;

/// Everything the printer has said about its state so far.
#[derive(Clone, Debug, Default)]
pub struct Report {
    all: Map<String, Value>,
    names: Names,
}

/// What the printer and its filament box call themselves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Names {
    pub printer: Option<String>,
    pub ams: Option<String>,
}

/// What kind of message it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// Everything the printer has to say, because somebody asked for that.
    Everything,
    /// Only what has changed, or something that nobody here needs.
    Changes,
    /// The answer to a command.
    Reply(Reply),
}

/// The printer's answer to one command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub command: String,
    pub sequence: Option<u64>,
    pub worked: bool,
    pub reason: Option<String>,
    pub errno: Option<i64>,
}

/// Lists whose entries have a number. An entry replaces what is new in the one with the same number, and
/// leaves the others alone. Every other list replaces the old one.
const NUMBERED: [&str; 5] = ["ams", "tray", "info", "parts", "vir_slot"];

impl Report {
    /// Takes in one message.
    pub fn merge(&mut self, message: &str) -> Result<Said, serde_json::Error> {
        let mut message: Map<String, Value> = serde_json::from_str(message)?;
        let mut said = Said::Changes;
        for part in ["print", "system", "info"] {
            let Some(Value::Object(content)) = message.remove(part) else {
                continue;
            };
            match content.get("command").and_then(Value::as_str) {
                Some("push_status") => {
                    if content.get("msg").and_then(number) == Some(0) {
                        said = Said::Everything;
                    }
                    merge_map(&mut self.all, content);
                }
                Some("get_version") => self.names = Names::read(&content),
                Some(command) => said = Said::Reply(Reply::read(command.to_owned(), &content)),
                None if part == "print" => merge_map(&mut self.all, content),
                None => {}
            }
        }
        Ok(said)
    }

    pub fn facts(&self) -> Facts {
        Facts::read(&self.all)
    }

    pub fn names(&self) -> &Names {
        &self.names
    }

    /// Forgets everything, for a complete report from the beginning.
    pub fn clear(&mut self) {
        self.all.clear();
    }
}

impl Names {
    /// Each part of the printer is one module. `ota` stands for the printer itself, and `n3f/0` for the
    /// first AMS 2 Pro.
    fn read(content: &Map<String, Value>) -> Self {
        let modules = content.get("module").and_then(Value::as_array);
        let name = |fits: fn(&str) -> bool| {
            let module = modules?
                .iter()
                .find(|module| module.get("name").and_then(Value::as_str).is_some_and(fits))?;
            let name = module.get("product_name")?.as_str()?.trim();
            (!name.is_empty()).then(|| plain(name).to_owned())
        };
        let ams = |name: &str| {
            ["n3f", "n3s", "ams"]
                .iter()
                .any(|kind| name.starts_with(kind))
        };
        Self {
            printer: name(|name| name == "ota"),
            ams: name(ams),
        }
    }
}

/// `AMS 2 Pro` out of `Bambu Lab AMS 2 Pro (1)`. The printer counts its filament boxes, also when there is
/// only one.
fn plain(name: &str) -> &str {
    let name = name.trim_start_matches("Bambu Lab ");
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    match name.rsplit_once(" (") {
        Some((kind, rest)) if rest.strip_suffix(')').is_some_and(is_number) => kind,
        _ => name,
    }
}

impl Reply {
    fn read(command: String, content: &Map<String, Value>) -> Self {
        let errno = content.get("errno").and_then(number);
        let result = content.get("result").and_then(Value::as_str);
        Self {
            command,
            sequence: content
                .get("sequence_id")
                .and_then(number)
                .and_then(|n| u64::try_from(n).ok()),
            // There are more words for a refusal than one, and only one for the other.
            worked: result
                .is_none_or(|said| said.is_empty() || said.eq_ignore_ascii_case("success"))
                && errno.is_none_or(|errno| errno >= 0),
            reason: content
                .get("reason")
                .and_then(Value::as_str)
                .filter(|reason| !reason.is_empty())
                .map(str::to_owned),
            errno,
        }
    }
}

fn merge_map(old: &mut Map<String, Value>, new: Map<String, Value>) {
    for (key, value) in new {
        match old.get_mut(&key) {
            Some(there) => merge_value(&key, there, value),
            None => {
                old.insert(key, value);
            }
        }
    }
}

fn merge_value(key: &str, old: &mut Value, new: Value) {
    match (old, new) {
        (Value::Object(old), Value::Object(new)) => merge_map(old, new),
        (Value::Array(old), Value::Array(new))
            if NUMBERED.contains(&key) && new.iter().all(|entry| id(entry).is_some()) =>
        {
            for entry in new {
                let same = id(&entry).and_then(|n| old.iter_mut().find(|e| id(e) == Some(n)));
                match (same, entry) {
                    (Some(Value::Object(there)), Value::Object(entry)) => merge_map(there, entry),
                    (Some(there), entry) => *there = entry,
                    (None, entry) => old.push(entry),
                }
            }
        }
        (old, new) => *old = new,
    }
}

fn id(entry: &Value) -> Option<i64> {
    number(entry.get("id")?)
}

/// A whole number, also when it is written as text or with a point.
pub fn number(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.is_finite()).map(|f| f as i64)),
        Value::String(text) => {
            let text = text.trim();
            text.parse().ok().or_else(|| {
                text.parse()
                    .ok()
                    .filter(|f: &f64| f.is_finite())
                    .map(|f| f as i64)
            })
        }
        _ => None,
    }
}

/// A number written in hexadecimal digits, which is how the printer writes its flags.
pub fn flags(value: &Value) -> Option<u64> {
    match value {
        Value::String(text) => u64::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok(),
        Value::Number(n) => n.as_u64(),
        _ => None,
    }
}
