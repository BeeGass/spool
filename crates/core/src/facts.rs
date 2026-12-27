//! What the merged report says, in types. Every field that is missing or makes no sense is empty.

use serde_json::{Map, Value};

use crate::materials;
use crate::report::{flags, number};
use crate::tint::Rgb;
use crate::view::{
    Air, AirPath, Ams, DryAdvice, Drying, Heat, LoadStep, Nozzle, Side, Sides, Source, Speed,
    Spool, Stick, Warmth,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub phase: Option<Phase>,
    /// What it does at the moment, `stg_cur`.
    pub stage: Option<i64>,
    pub percent: Option<u8>,
    pub left: Option<u32>,
    pub layer: Option<u32>,
    pub layers: Option<u32>,
    pub name: Option<String>,
    pub job_id: Option<String>,
    pub speed: Option<Speed>,
    pub heat: Heat,
    pub nozzles: Sides<Nozzle>,
    /// The nozzle in use.
    pub active: Option<Side>,
    pub light: Option<bool>,
    pub air: Air,
    pub ams: Option<Ams>,
    pub outside: Sides<Option<Spool>>,
    /// The step of a filament that is being changed.
    pub changing: Option<LoadStep>,
    /// Where the filament that is being changed comes from, as far as the printer says.
    pub changing_to: Option<Source>,
    /// Filament sticks out of the AMS, so it refuses to dry.
    pub filament_at_outlet: bool,
    pub chips_read: u64,
    pub door_open: Option<bool>,
    pub cover_open: Option<bool>,
    pub stick: Stick,
    pub stores_files: Option<bool>,
    pub developer: Option<bool>,
    pub liveview: Option<bool>,
    pub error: Option<String>,
    pub warnings: Vec<Warning>,
    pub homed: Option<bool>,
    pub skipped: Vec<u32>,
    pub forms: Forms,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Preparing,
    Running,
    Paused,
    Finished,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub code: String,
    /// 1 fatal, 2 serious, 3 common, 4 only information.
    pub severity: u8,
}

/// Which of the two forms of a command this printer understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forms {
    pub bed: bool,
    pub home: bool,
    pub movement: bool,
    pub fan: bool,
}

impl Default for Forms {
    fn default() -> Self {
        Self {
            bed: true,
            home: true,
            movement: true,
            fan: true,
        }
    }
}

impl Phase {
    fn read(text: &str) -> Option<Self> {
        Some(match text {
            "IDLE" | "INIT" | "OFFLINE" => Self::Idle,
            "PREPARE" | "SLICING" => Self::Preparing,
            "RUNNING" => Self::Running,
            "PAUSE" => Self::Paused,
            "FINISH" => Self::Finished,
            "FAILED" => Self::Failed,
            _ => return None,
        })
    }

    pub fn is_printing(self) -> bool {
        matches!(self, Self::Preparing | Self::Running | Self::Paused)
    }
}

impl Facts {
    pub fn read(all: &Map<String, Value>) -> Self {
        let device = |path: &[&str]| -> Option<&Value> {
            path.iter()
                .try_fold(all.get("device")?, |at, key| at.get(key))
        };
        let count = |key: &str| all.get(key).and_then(number).and_then(small::<u32>);
        let flag = |key: &str| all.get(key).and_then(flags);
        let ams = all.get("ams");

        let extruders = entries(device(&["extruder", "info"]));
        let nozzle_sizes = entries(device(&["nozzle", "info"]));
        let extruder = |side: Side| {
            extruders
                .iter()
                .find(|e| e.get("id").and_then(number) == Some(number_of(side)))
        };
        let nozzle = |side: Side| Nozzle {
            size: nozzle_sizes
                .iter()
                .find(|n| n.get("id").and_then(number) == Some(number_of(side)))
                .and_then(|n| decimal(n.get("diameter")?))
                .map(|mm| (mm * 10.0).round() as u8)
                .filter(|&tenths| tenths > 0),
            holds: extruder(side)
                .and_then(|e| e.get("snow"))
                .and_then(number)
                .and_then(source),
            filled: extruder(side)
                .and_then(|e| e.get("info"))
                .and_then(number)
                .map(|info| info & 0b10 != 0),
        };
        // Each nozzle names the source that it is about to have. Only this way of writing it knows the spool
        // outside on the right.
        let next = |side: Side| {
            let next = extruder(side)?.get("star").and_then(number);
            let next = next.and_then(source)?;
            (nozzle(side).holds != Some(next)).then_some(next)
        };
        let warmth = |value: Option<&Value>| {
            value
                .and_then(number)
                .and_then(small::<u32>)
                .map_or_else(Warmth::default, |packed| Warmth {
                    now: Some((packed & 0xFFFF) as u16),
                    target: Some((packed >> 16) as u16),
                })
        };
        let heat = Heat {
            left: warmth(extruder(Side::Left).and_then(|e| e.get("temp"))),
            right: warmth(extruder(Side::Right).and_then(|e| e.get("temp"))),
            bed: warmth(device(&["bed", "info", "temp"])),
            chamber: warmth(device(&["ctc", "info", "temp"])),
        };

        let fans = entries(device(&["airduct", "parts"]));
        let fan = |id: i64| {
            fans.iter()
                .find(|f| f.get("id").and_then(number) == Some(id))
                .and_then(|f| f.get("state"))
                .and_then(number)
                .map(|state| (state & 0xFF).min(100) as u8)
        };
        let air = Air {
            path: match device(&["airduct", "modeCur"]).and_then(number) {
                Some(0) => Some(AirPath::Cooling),
                Some(1) => Some(AirPath::KeepWarm),
                _ => None,
            },
            part: fan(16),
            left: fan(32),
            right: fan(160),
            exhaust: fan(48),
        };

        let outside = |id: i64| {
            entries(all.get("vir_slot"))
                .iter()
                .find(|tray| tray.get("id").and_then(number) == Some(id))
                .and_then(spool)
                .filter(|spool| !spool.kind.is_empty())
        };

        let status = all.get("ams_status").and_then(number).unwrap_or(0);
        let error = all
            .get("print_error")
            .and_then(number)
            .and_then(small::<u32>)
            .filter(|&code| code != 0)
            .map(|code| format!("{:04X} {:04X}", code >> 16, code & 0xFFFF));
        let fun = flag("fun");
        let bit = |flags: Option<u64>, n: u32| flags.map(|flags| flags >> n & 1 == 1);

        Self {
            phase: all
                .get("gcode_state")
                .and_then(Value::as_str)
                .and_then(Phase::read),
            stage: all.get("stg_cur").and_then(number),
            percent: count("mc_percent").map(|p| p.min(100) as u8),
            left: count("mc_remaining_time"),
            layer: count("layer_num"),
            layers: count("total_layer_num").filter(|&layers| layers > 0),
            name: text(all.get("subtask_name")),
            job_id: text(all.get("job_id")),
            speed: count("spd_lvl").and_then(|level| {
                Speed::ALL
                    .into_iter()
                    .find(|s| u32::from(s.level()) == level)
            }),
            heat,
            nozzles: Sides {
                left: nozzle(Side::Left),
                right: nozzle(Side::Right),
            },
            active: device(&["extruder", "state"])
                .and_then(number)
                .and_then(|state| {
                    let nozzle = state >> 4 & 0xF;
                    Side::BOTH
                        .into_iter()
                        .find(|&side| number_of(side) == nozzle)
                }),
            light: light(all.get("lights_report")),
            air,
            ams: ams.and_then(filament_box),
            outside: Sides {
                left: outside(254),
                right: outside(255),
            },
            changing: (status >> 8 == 1)
                .then_some(status & 0xFF)
                .map(|step| match step {
                    3 | 4 => LoadStep::PullingBack,
                    5 | 6 => LoadStep::GoingIn,
                    7 => LoadStep::Rinsing,
                    _ => LoadStep::Heating,
                }),
            changing_to: Side::BOTH.into_iter().find_map(next).or_else(|| {
                let target = ams?.get("tray_tar").and_then(number);
                target.and_then(old_source)
            }),
            filament_at_outlet: ams
                .and_then(|ams| entries(ams.get("ams")).first())
                .map_or(&[][..], |unit| entries(unit.get("dry_sf_reason")))
                .iter()
                .any(|reason| matches!(number(reason), Some(3 | 10))),
            chips_read: ams
                .and_then(|ams| ams.get("tray_read_done_bits"))
                .and_then(flags)
                .unwrap_or(0),
            door_open: bit(flag("stat"), 23),
            cover_open: bit(flag("stat"), 24),
            stick: match flag("aux").map(|aux| aux >> 12 & 0b11) {
                None => Stick::Unknown,
                Some(0) => Stick::None,
                Some(1) => Stick::Good,
                Some(2) => Stick::Faulty,
                Some(_) => Stick::ReadOnly,
            },
            stores_files: bit(flag("cfg"), 19),
            developer: bit(fun, 29).map(|off| !off),
            liveview: all
                .get("ipcam")
                .and_then(|camera| camera.get("rtsp_url"))
                .and_then(Value::as_str)
                .map(|address| !address.is_empty() && address != "disable"),
            error,
            warnings: warnings(all.get("hms")),
            homed: count("home_flag").map(|home| home & 0b111 == 0b111),
            skipped: entries(all.get("s_obj"))
                .iter()
                .filter_map(|part| number(part).and_then(small::<u32>))
                .collect(),
            forms: Forms {
                bed: bit(fun, 39).unwrap_or(true),
                home: bit(fun, 32).unwrap_or(true),
                movement: bit(fun, 38).unwrap_or(true),
                fan: fun.is_none() || device(&["airduct"]).is_some(),
            },
        }
    }

    /// The spool in use: the one that feeds the active nozzle, or the only one that feeds a nozzle.
    pub fn feeding(&self) -> Option<Source> {
        match self.active {
            Some(side) => self.nozzles.get(side).holds,
            None => self.nozzles.left.holds.or(self.nozzles.right.holds),
        }
    }
}

/// The printer counts its nozzles from the right.
fn number_of(side: Side) -> i64 {
    match side {
        Side::Left => 1,
        Side::Right => 0,
    }
}

fn small<T: TryFrom<i64>>(n: i64) -> Option<T> {
    T::try_from(n).ok()
}

fn entries(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn decimal(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
    .filter(|n: &f64| n.is_finite() && (0.0..=25.0).contains(n))
}

/// The unit in the upper byte and the slot in the lower one. Units 254 and 255 are the spools outside.
fn source(packed: i64) -> Option<Source> {
    match (packed >> 8, packed & 0xFF) {
        (254, _) => Some(Source::Outside(Side::Left)),
        (255, slot) if slot != 255 => Some(Source::Outside(Side::Right)),
        (0, slot @ 0..=3) => Some(Source::Slot(slot as u8 + 1)),
        _ => None,
    }
}

/// The older way of naming a source, in one number.
fn old_source(number: i64) -> Option<Source> {
    match number {
        0..=3 => Some(Source::Slot(number as u8 + 1)),
        254 => Some(Source::Outside(Side::Left)),
        _ => None,
    }
}

fn light(report: Option<&Value>) -> Option<bool> {
    let mut seen = None;
    for lamp in entries(report) {
        let node = lamp.get("node").and_then(Value::as_str).unwrap_or("");
        if node.starts_with("chamber_light") {
            let on = lamp.get("mode").and_then(Value::as_str) == Some("on");
            seen = Some(seen.unwrap_or(false) || on);
        }
    }
    seen
}

fn warnings(report: Option<&Value>) -> Vec<Warning> {
    entries(report)
        .iter()
        .filter_map(|entry| {
            let part = |key: &str| entry.get(key).and_then(number).and_then(small::<u32>);
            let (attr, code) = (part("attr")?, part("code")?);
            Some(Warning {
                code: format!(
                    "{:04X} {:04X} {:04X} {:04X}",
                    attr >> 16,
                    attr & 0xFFFF,
                    code >> 16,
                    code & 0xFFFF
                ),
                severity: (code >> 16).min(255) as u8,
            })
        })
        .collect()
}

fn filament_box(ams: &Value) -> Option<Ams> {
    // A box that was unplugged stays in the list, because that is merged. Only its bit goes.
    if ams.get("ams_exist_bits").and_then(flags) == Some(0) {
        return None;
    }
    let units = entries(ams.get("ams"));
    let unit = units
        .iter()
        .find(|unit| unit.get("id").and_then(number) == Some(0))
        .or_else(|| units.first())?;
    let there = ams.get("tray_exist_bits").and_then(flags);
    let trays = entries(unit.get("tray"));
    let slot = |n: usize| {
        if there.is_some_and(|bits| bits >> n & 1 == 0) {
            return None;
        }
        let tray = trays
            .iter()
            .find(|tray| tray.get("id").and_then(number) == Some(n as i64));
        match tray {
            Some(tray) => spool(tray),
            None => there.map(|_| Spool::default()),
        }
    };
    let info = unit.get("info").and_then(flags);
    let minutes = unit
        .get("dry_time")
        .and_then(number)
        .and_then(small::<u32>)
        .filter(|&minutes| minutes > 0);
    let setting = unit.get("dry_setting");
    let dry = |key: &str| {
        setting
            .and_then(|setting| setting.get(key))
            .and_then(number)
            .and_then(small::<u32>)
            .filter(|&n| n > 0)
    };
    Some(Ams {
        side: match info.map(|info| info >> 8 & 0xF) {
            Some(0) => Side::Right,
            _ => Side::Left,
        },
        slots: [slot(0), slot(1), slot(2), slot(3)],
        humidity: unit
            .get("humidity_raw")
            .and_then(number)
            .filter(|n| (0..=100).contains(n))
            .map(|n| n as u8),
        warmth: unit
            .get("temp")
            .and_then(number)
            .filter(|n| (0..=120).contains(n))
            .map(|n| n as u16),
        drying: minutes.map(|left| Drying {
            left,
            of: dry("dry_duration").map(|hours| hours * 60),
            degrees: dry("dry_temperature").and_then(|n| u8::try_from(n).ok()),
            started: None,
            humidity_before: None,
        }),
    })
}

/// A spool as the printer describes it. The app adds the weight of one without a chip later.
fn spool(tray: &Value) -> Option<Spool> {
    let word = |key: &str| {
        tray.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|word| !word.is_empty())
    };
    let count = |key: &str| {
        tray.get(key)
            .and_then(number)
            .and_then(small::<u16>)
            .filter(|&n| n > 0)
    };
    let chip = word("tray_uuid").is_some_and(|id| id.bytes().any(|b| b != b'0'));
    let full = count("tray_weight");
    let remain = tray
        .get("remain")
        .and_then(number)
        .filter(|n| (0..=100).contains(n));
    let kind = word("tray_type").unwrap_or("");
    let known = materials::find(kind);
    Some(Spool {
        kind: kind.to_owned(),
        name: word("tray_sub_brands").map(str::to_owned),
        colour: word("tray_color")
            .filter(|colour| *colour != "00000000")
            .and_then(Rgb::parse),
        chip,
        grams: match (chip, remain, full) {
            (true, Some(percent), Some(full)) => Some((i64::from(full) * percent / 100) as u16),
            _ => None,
        },
        full,
        nozzle: count("nozzle_temp_min")
            .zip(count("nozzle_temp_max"))
            .map(<[u16; 2]>::from)
            .or(known.map(|m| m.nozzle)),
        dry: count("drying_temp")
            .zip(count("drying_time"))
            .and_then(|(degrees, hours)| {
                Some(DryAdvice {
                    degrees: u8::try_from(degrees).ok()?,
                    hours: u8::try_from(hours).ok()?,
                })
            })
            .or(known.map(|m| m.dry)),
    })
}
