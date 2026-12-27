//! What the printer says about itself, in the form in which the real one says it.

use serde_json::{Map, Value, json};
use spool_core::facts::Phase;
use spool_core::view::{Side, Source, Stick};

use crate::machine::filament::{Spool, packed};
use crate::machine::job::stage;
use crate::machine::{Machine, Nozzle};

type Content = Map<String, Value>;

/// Where it can be reached, and what it says about its radio.
#[derive(Clone, Debug)]
pub struct Surroundings {
    pub camera: String,
    /// In dBm. It moves a little, so there is always something to say.
    pub signal: i32,
}

/// The printer writes its flags as hexadecimal digits.
fn hex(flags: u64) -> Value {
    Value::String(format!("{flags:X}"))
}

fn object(value: Value) -> Content {
    match value {
        Value::Object(content) => content,
        _ => Content::new(),
    }
}

/// Everything it says when it is asked for the complete report.
pub fn complete(machine: &Machine, around: &Surroundings) -> Content {
    let habits = &machine.habits;
    let job = machine.job.as_ref();
    let state = match machine.phase {
        Phase::Idle => "IDLE",
        Phase::Preparing => "PREPARE",
        Phase::Running => "RUNNING",
        Phase::Paused => "PAUSE",
        Phase::Finished => "FINISH",
        Phase::Failed => "FAILED",
    };
    let lamp = |node: &str| json!({"node": node, "mode": if machine.light { "on" } else { "off" }});
    let mut report = object(json!({
        "gcode_state": state,
        "stg_cur": machine.stage,
        "mc_percent": job.map_or(0, |job| job.percent()),
        "mc_remaining_time": job.map_or(0, |job| job.left(machine.pace())),
        "layer_num": job.map_or(0, |job| job.layer()),
        "total_layer_num": job.map_or(0, |job| job.plan.course.layers()),
        "subtask_name": machine.name,
        "job_id": if machine.name.is_empty() { "0".to_owned() } else { machine.prints.to_string() },
        "print_error": machine.error,
        "hms": [],
        "s_obj": job.map_or(&[][..], |job| &job.skipped),
        "spd_lvl": machine.level,
        "spd_mag": machine.pace(),
        "home_flag": if machine.homed { 7 } else { 0 },
        "sdcard": habits.stick == Stick::Good,
        "wifi_signal": format!("{}dBm", around.signal),
        "lights_report": [lamp("chamber_light"), lamp("chamber_light2")],
        "ams_status": ams_status(machine),
        "ams_rfid_status": u32::from(machine.filament.reading.is_some()),
        "ams": filament_box(machine),
        "vir_slot": Side::BOTH.map(|side| tray(match side {
            Side::Left => 254,
            Side::Right => 255,
        }, machine.outside.get(side).as_ref())),
        "device": device(machine),
        "stat": hex(u64::from(habits.door_open) << 23 | u64::from(habits.cover_open) << 24),
        "fun": hex(0xC1_0000_0000 | u64::from(!habits.developer_mode) << 29),
        "cfg": hex(u64::from(habits.stores_files) << 19 | u64::from(machine.light) << 7),
    }));
    let stick = match habits.stick {
        Stick::Unknown => None,
        Stick::None => Some(0),
        Stick::Good => Some(1),
        Stick::Faulty => Some(2),
        Stick::ReadOnly => Some(3),
    };
    report.extend(stick.map(|bits: u64| ("aux".to_owned(), hex(bits << 12))));
    report.extend(besides(machine, around));
    report
}

/// What the real one also says, and the console has no use for. It makes the report as long as the real one.
fn besides(machine: &Machine, around: &Surroundings) -> Content {
    let habits = &machine.habits;
    let job = machine.job.as_ref();
    let printing = machine.phase.is_printing();
    let is_running = matches!(machine.phase, Phase::Preparing | Phase::Running);
    let plate = job.map_or(1, |job| job.order.plate);
    let mut report = object(json!({
        "stg": [],
        "gcode_file": if job.is_some() { format!("/data/Metadata/plate_{plate}.gcode") } else { String::new() },
        "gcode_file_prepare_percent": if printing { "100" } else { "0" },
        "project_id": "0",
        "profile_id": "0",
        "subtask_id": "0",
        "task_id": "0",
        "print_type": if printing { "local" } else { "idle" },
        "fail_reason": "0",
        "queue_number": 0,
        "queue_total": 0,
        "queue_est": 0,
        "queue_sts": 0,
        "lifecycle": "product",
        "model_id": "",
        "design_id": "",
        "ap_err": 0,
        "canvas_id": 0,
        "err": "0",
        "file": "",
        "mc_action": 0,
        "mc_err": 0,
        "mc_print_error_code": "0",
        "mc_print_stage": if is_running { "2" } else { "1" },
        "mc_print_sub_stage": 0,
        "mc_stage": if is_running { 2 } else { 1 },
        "print_gcode_action": machine.stage.max(0),
        "print_real_action": machine.stage.max(0),
        "plate_id": plate,
        "plate_cnt": 1,
        "plate_idx": 1,
        "percent": 100,
        "remain_time": 0,
        "state": if printing { 6 } else { 0 },
        "ver": "20000",
        "xcam_status": "0",
        "care": [{"id": "cr", "info": "38"}, {"id": "ls", "info": "11"}],
    }));
    report.extend(object(json!({
        "ipcam": {
            "agora_service": "disable",
            "brtc_service": "disable",
            "bs_state": 0,
            "ipcam_dev": "1",
            "ipcam_record": "enable",
            "laser_preview_res": 5,
            "mode_bits": 2,
            "resolution": "1080p",
            "rtsp_url": if habits.liveview { around.camera.as_str() } else { "disable" },
            "timelapse": if job.is_some_and(|job| job.order.timelapse) { "enable" } else { "disable" },
            "tl_store_hpd_type": 2,
            "tl_store_path_type": 2,
            "tutk_server": "disable",
        },
        "net": {"conf": 0, "info": [{"ip": 0, "mask": 0}, {"ip": 0, "mask": 0}]},
        "online": {"ahb": false, "ext": false, "rfid": true, "version": 7},
        "upload": {
            "file_size": 0, "finish_size": 0, "message": "Good", "oss_url": "", "progress": 0,
            "sequence_id": "0903", "speed": 0, "status": "idle", "task_id": "", "time_remaining": 0,
            "trouble_id": "",
        },
        "xcam": {
            "allow_skip_parts": true, "buildplate_marker_detector": true, "cfg": 72_009_426,
            "clump_detector": true, "first_layer_inspector": false, "halt_print_sensitivity": "medium",
            "pileup_detector": true, "print_halt": true, "printing_monitor": true, "spaghetti_detector": true,
        },
        "job": {
            "cur_stage": {"idx": 0, "state": if printing { 2 } else { 0 }},
            "stage": [{
                "clock_in": false, "color": ["", ""], "diameter": [0.4, 0.4], "est_time": 0, "heigh": 0.2,
                "idx": 0, "platform": "", "print_then": false, "proc_list": [], "tool": ["", ""], "type": 2,
            }],
        },
        "spare": {"nozzle_wiper": "0", "filter": "0", "belt": "0"},
    })));
    report
}

/// The upper byte: 0 nothing, 1 filament is changed, 2 a chip is read, 3 filament from the box is in a nozzle.
fn ams_status(machine: &Machine) -> u32 {
    match &machine.change {
        Some(change) => 1 << 8 | change.step.number(),
        None if machine.stage == stage::CHANGING_FILAMENT => 1 << 8,
        None if machine.filament.reading.is_some() => 2 << 8,
        None if machine.is_box_in_use() => 3 << 8,
        None => 0,
    }
}

/// The older way to name a place, in one number. It comes from printers with one nozzle, so the spool that
/// hangs outside for the second one has no number of its own: it looks like nothing.
fn old_number(source: Option<Source>) -> String {
    match source {
        Some(Source::Slot(slot)) => slot.saturating_sub(1),
        Some(Source::Outside(Side::Left)) => 254,
        Some(Source::Outside(Side::Right)) | None => 255,
    }
    .to_string()
}

fn filament_box(machine: &Machine) -> Value {
    let filament = &machine.filament;
    let filled = filament.filled();
    let reading = filament.reading.map_or(0, |(slot, _)| 1 << (slot - 1));
    let with_chip = filament
        .slots
        .iter()
        .zip(0..)
        .filter(|(slot, _)| slot.as_ref().is_some_and(|spool| spool.chip))
        .fold(0, |bits, (_, n)| bits | 1 << n);
    let drying = filament.drying.as_ref();
    let nozzle = machine.nozzles.get(machine.active());
    let coming = machine.change.as_ref().map(|change| change.new);
    let unit = filament.is_there.then(|| {
        json!({
            "id": "0",
            // An AMS 2 Pro that feeds the left nozzle. The second digit from the right says that it dries.
            "info": format!("{:X}", 0x2103 | u32::from(drying.is_some()) << 5),
            "humidity": (5 - (filament.humidity / 20.0) as u32).to_string(),
            "humidity_raw": format!("{:.0}", filament.humidity),
            "temp": format!("{:.1}", filament.warmth.now),
            "dry_time": drying.map_or(0, |drying| (drying.left / 60.0).ceil() as u32),
            "dry_setting": {
                "dry_filament": drying.map_or("", |drying| drying.kind.as_str()),
                "dry_temperature": drying.map_or(0, |drying| drying.degrees),
                "dry_duration": drying.map_or(0, |drying| drying.hours),
            },
            "dry_sf_reason": machine.cannot_dry(),
            "check": 0,
            "chip_id": "",
            "tray": (0..4)
                .map(|n| match &filament.slots[n] {
                    Some(spool) => tray(n, Some(spool)),
                    None => json!({"id": n.to_string(), "state": 0}),
                })
                .collect::<Vec<_>>(),
        })
    });
    let there = if unit.is_some() { "1" } else { "0" };
    json!({
        "ams": Vec::from_iter(unit),
        "ams_exist_bits": there,
        "ams_exist_bits_raw": there,
        "tray_exist_bits": format!("{filled:x}"),
        "tray_is_bbl_bits": format!("{with_chip:x}"),
        "tray_read_done_bits": format!("{:x}", filled & !reading),
        "tray_reading_bits": format!("{reading:x}"),
        "tray_tar": old_number(coming.unwrap_or(nozzle.holds)),
        "tray_now": old_number(nozzle.holds),
        "tray_pre": old_number(nozzle.before),
        "calibrate_remain_flag": true,
        "cali_id": 0,
        "cali_stat": 0,
        "insert_flag": true,
        "power_on_flag": false,
        "unbind_ams_stat": 0,
        "version": 5,
    })
}

const NO_CHIP: &str = "00000000000000000000000000000000";

/// A place for a spool, also when nothing hangs there.
fn tray(id: usize, spool: Option<&Spool>) -> Value {
    let chip = spool.is_some_and(|spool| spool.chip);
    let material = spool.and_then(Spool::material);
    let [min, max] = spool.map_or([0, 0], |spool| spool.nozzle);
    let colour = spool.map_or("00000000", |spool| spool.colour.as_str());
    let dry = material.filter(|_| chip).map(|material| material.dry);
    json!({
        "id": id.to_string(),
        "state": if spool.is_some() { 11 } else { 0 },
        "tray_type": spool.map_or("", |spool| spool.kind.as_str()),
        "tray_sub_brands": spool.map_or("", |spool| spool.name.as_str()),
        "tray_color": colour,
        "cols": [colour],
        "ctype": 0,
        "tray_info_idx": spool.map_or("", |spool| spool.code.as_str()),
        "tray_id_name": if chip { "A00-K0" } else { "" },
        "tray_uuid": if chip { format!("{:032X}", 0x5A00_0000_u64 + id as u64 + 1) } else { NO_CHIP.to_owned() },
        "tag_uid": if chip { format!("{:016X}", 0xE100_0000_u64 + id as u64 + 1) } else { "0000000000000000".to_owned() },
        "tray_weight": if chip { "1000" } else { "0" },
        "tray_diameter": if chip { "1.75" } else { "0.00" },
        "remain": spool.map_or(0, Spool::percent),
        "nozzle_temp_min": min.to_string(),
        "nozzle_temp_max": max.to_string(),
        "drying_temp": dry.map_or(0, |dry| dry.degrees).to_string(),
        "drying_time": dry.map_or(0, |dry| dry.hours).to_string(),
        "bed_temp": "0",
        "bed_temp_type": "0",
        "cali_idx": -1,
        "k": 0.02,
        "n": 1,
        "total_len": if chip { 330_000 } else { 0 },
        "xcam_info": "000000000000000000000000",
    })
}

fn device(machine: &Machine) -> Value {
    let air = &machine.fans;
    let heat = |now: u32, target: u16| json!({"info": {"temp": u32::from(target) << 16 | now}, "state": u8::from(target > 0)});
    // Which part it is, what it does, and the range in which it turns.
    let part = |id: u32, func: u32, state: u8| json!({"id": id, "func": func, "state": state, "range": 100 << 16});
    let extruders = [Side::Right, Side::Left].map(|side| extruder(machine, side));
    let nozzles = [0, 1].map(
        |id| json!({"id": id, "diameter": 0.4, "type": "HS01", "tm": 0, "wear": 0, "stat": 0}),
    );
    json!({
        "type": 1,
        "bed_temp": machine.bed.packed(),
        "extruder": {"state": extruder_state(machine), "info": extruders},
        "nozzle": {"exist": 3, "state": 0, "info": nozzles},
        "bed": heat(machine.bed.degrees(), machine.bed.target),
        "ctc": heat(machine.chamber.degrees(), machine.chamber.target),
        "airduct": {
            "modeCur": u8::from(machine.keeps_warm),
            "subMode": -1,
            "modeList": [
                {"modeId": 0, "ctrl": [16, 32, 160, 48], "off": []},
                {"modeId": 1, "ctrl": [16, 32], "off": [48]},
            ],
            "parts": [
                part(16, 0, air.part), part(32, 1, air.left), part(160, 1, air.right), part(48, 2, air.exhaust),
            ],
        },
        "fan": air.part,
        "cam": {"laser": {"cond": 0, "state": 0}},
        "ext_tool": {"calib": 2, "low_prec": true, "mount": 0, "th_temp": 0, "type": ""},
        "laser": {"power": 0},
        "plate": {"base": 0, "cali2d_id": "", "cur_id": "", "mat": 1, "tar_id": ""},
    })
}

/// How many nozzles there are, which one is in use, and whether it is busy with filament.
fn extruder_state(machine: &Machine) -> u32 {
    let active = number(machine.active());
    2 | active << 4 | active << 8 | u32::from(machine.change.is_some()) << 19
}

/// The printer counts its nozzles from the right.
fn number(side: Side) -> u32 {
    match side {
        Side::Left => 1,
        Side::Right => 0,
    }
}

fn extruder(machine: &Machine, side: Side) -> Value {
    let Nozzle {
        heat,
        holds,
        before,
    } = machine.nozzles.get(side);
    let change = machine.change.as_ref().filter(|change| change.side == side);
    // Filament is in it from the moment in which the new one goes in.
    let is_filled = holds.is_some() || change.is_some_and(|change| change.step.number() >= 6);
    json!({
        "id": number(side),
        "filam_bak": [],
        "hnow": number(side),
        "hpre": number(side),
        "htar": number(side),
        "info": u32::from(is_filled) << 1,
        "temp": heat.packed(),
        "snow": packed(*holds),
        "spre": packed(*before),
        "star": packed(change.map_or(*holds, |change| change.new)),
        "stat": change.map_or(0, |change| change.step.number()),
    })
}

/// Lists whose entries have a number and are reported one by one.
const NUMBERED: [&str; 5] = ["ams", "tray", "info", "parts", "vir_slot"];

/// What is different in the new report. Of a list with numbers only the entries that changed are in it.
pub fn changes(old: &Content, new: &Content) -> Content {
    new.iter()
        .filter_map(|(key, value)| {
            let change = match old.get(key) {
                Some(before) => change(key, before, value)?,
                None => value.clone(),
            };
            Some((key.clone(), change))
        })
        .collect()
}

fn change(key: &str, old: &Value, new: &Value) -> Option<Value> {
    if old == new {
        return None;
    }
    match (old, new) {
        (Value::Object(old), Value::Object(new)) => Some(Value::Object(changes(old, new))),
        (Value::Array(old), Value::Array(new))
            if NUMBERED.contains(&key) && new.iter().all(|entry| entry.get("id").is_some()) =>
        {
            let different = new.iter().filter_map(|entry| {
                let id = entry.get("id")?;
                let Some(before) = old.iter().find(|before| before.get("id") == Some(id)) else {
                    return Some(entry.clone());
                };
                let mut entry = change("", before, entry)?;
                if let Value::Object(entry) = &mut entry {
                    entry.insert("id".to_owned(), id.clone());
                }
                Some(entry)
            });
            Some(Value::Array(different.collect()))
        }
        _ => Some(new.clone()),
    }
}

/// Its parts and what they call themselves.
pub fn version(serial: &str, has_box: bool) -> Value {
    let part = |name: &str, product: &str, serial: &str| {
        json!({
            "name": name, "product_name": product, "sn": serial, "hw_ver": "OTA", "sw_ver": "01.01.02.00",
            "loader_ver": "", "ota_ver": "", "project_name": "N6", "visible": !product.is_empty(), "flag": 0,
        })
    };
    let mut parts = vec![
        part("ota", "Bambu Lab X2D", serial),
        part("mc", "", "20P9MC000000001"),
        part("th", "", "20P9TH000000001"),
    ];
    if has_box {
        parts.push(part("n3f/0", "AMS 2 Pro (1)", "19C9AA000000001"));
    }
    Value::Array(parts)
}
