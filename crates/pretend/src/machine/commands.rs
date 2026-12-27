//! What the printer does when it is told something.

use serde_json::{Map, Value};
use spool_core::facts::Phase;
use spool_core::report::number;
use spool_core::view::{Side, Source};

use super::filament::{Change, Drying, Spool, Step, place};
use super::job::{Order, Task, Until, stage};
use super::{Machine, error};
use crate::Refusal;

/// What has to be said after a command.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Nothing,
    /// The command is repeated, with the word that it worked.
    Worked,
    Refused(Refusal),
    /// Only its own app may send this, as long as Developer Mode is off.
    NotVerified,
    /// The complete report.
    Everything,
    /// The names of its parts.
    Version,
    /// It worked, and the file has to be read.
    Print(Order),
}

/// Seconds until the head has found its corner.
const HOMING: f64 = 25.0;

/// Seconds until a chip is read.
const READING: f64 = 10.0;

/// Colder than this, a nozzle does not push.
const MELTS: f64 = 170.0;

type Content = Map<String, Value>;

fn refused<T>(errno: i64, reason: &str) -> Result<T, Refusal> {
    Err(Refusal {
        errno,
        reason: reason.to_owned(),
    })
}

fn get(content: &Content, key: &str) -> Option<i64> {
    content.get(key).and_then(number)
}

fn text<'a>(content: &'a Content, key: &str) -> &'a str {
    content.get(key).and_then(Value::as_str).unwrap_or("")
}

fn is_on(content: &Content, key: &str) -> bool {
    content.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// A number between 0 and `most`. Missing and negative ones count as 0.
fn degrees(value: Option<i64>, most: u16) -> u16 {
    value.unwrap_or(0).clamp(0, i64::from(most)) as u16
}

fn percent(value: Option<i64>) -> u8 {
    value.unwrap_or(0).clamp(0, 100) as u8
}

/// The printer counts its nozzles from the right.
fn side(index: Option<i64>) -> Side {
    if index == Some(1) {
        Side::Left
    } else {
        Side::Right
    }
}

impl Machine {
    pub fn command(&mut self, group: &str, content: &Content) -> Answer {
        let name = text(content, "command");
        let ignored = self.habits.ignore.contains(name);
        match (group, name) {
            ("pushing", "pushall") if ignored => return Answer::Nothing,
            ("pushing", "pushall") => return Answer::Everything,
            ("info", "get_version") if ignored => return Answer::Nothing,
            ("info", "get_version") => return Answer::Version,
            ("print" | "system", _) => {}
            _ => return Answer::Nothing,
        }
        if !self.habits.developer_mode {
            return Answer::NotVerified;
        }
        if let Some(refusal) = self.habits.refuse.get(name) {
            return Answer::Refused(refusal.clone());
        }
        if ignored {
            return Answer::Worked;
        }
        let result = match name {
            "project_file" => match self.accept(content) {
                Ok(order) => return Answer::Print(order),
                Err(refusal) => Err(refusal),
            },
            "pause" => self.pause(),
            "resume" => self.resume(),
            "stop" => self.stop(),
            "skip_objects" => self.skip(content),
            "print_speed" => {
                self.level = get(content, "param").unwrap_or(2).clamp(1, 4) as u8;
                Ok(())
            }
            "set_nozzle_temp" => {
                let side = side(get(content, "extruder_index"));
                self.nozzles.get_mut(side).heat.target = degrees(get(content, "target_temp"), 300);
                Ok(())
            }
            "set_bed_temp" => {
                self.bed.target = degrees(get(content, "temp"), 120);
                Ok(())
            }
            "set_ctt" => self.heat_chamber(degrees(get(content, "ctt_val"), 65)),
            "set_airduct" => {
                self.keeps_warm = get(content, "modeId") == Some(1);
                Ok(())
            }
            "set_fan" => {
                self.set_fan(get(content, "fan_index"), percent(get(content, "speed")));
                Ok(())
            }
            "back_to_center" => self.home(),
            "xyz_ctrl" => self.only_when_idle(),
            "set_extrusion_length" => self.push(side(get(content, "extruder_index"))),
            "ams_change_filament" => self.change_filament(content),
            "ams_control" => self.answer_to_question(text(content, "param")),
            "ams_get_rfid" => self.read_chip(content),
            "ams_filament_setting" => self.set_spool(content),
            "extrusion_cali_sel" => Ok(()),
            "ams_filament_drying" => self.dry(content),
            "gcode_line" => self.lines(text(content, "param")),
            "clean_print_error" => {
                self.error = error::NOTHING;
                Ok(())
            }
            "ledctrl" => {
                self.light = text(content, "led_mode") == "on";
                Ok(())
            }
            _ => return Answer::Nothing,
        };
        match result {
            Ok(()) => Answer::Worked,
            Err(refusal) => Answer::Refused(refusal),
        }
    }

    fn only_when_idle(&self) -> Result<(), Refusal> {
        if self.phase.is_printing() {
            refused(-1, "the device is printing")
        } else {
            Ok(())
        }
    }

    fn accept(&mut self, content: &Content) -> Result<Order, Refusal> {
        self.only_when_idle()?;
        let url = text(content, "url");
        let file = url
            .split_once("://")
            .map_or(url, |(_, path)| path)
            .trim_start_matches('/')
            .to_owned();
        let plate = text(content, "param")
            .trim_start_matches("Metadata/plate_")
            .trim_end_matches(".gcode")
            .parse()
            .unwrap_or(1);
        let list = |key: &str| content.get(key).and_then(Value::as_array);
        let spools = match (list("ams_mapping2"), list("ams_mapping")) {
            (Some(new), _) => new
                .iter()
                .filter_map(Value::as_object)
                .map(
                    |spool| match (get(spool, "ams_id"), get(spool, "slot_id")) {
                        (Some(255), Some(255)) => None,
                        (unit, slot) => place(unit?, slot?),
                    },
                )
                .collect(),
            (None, Some(old)) => old
                .iter()
                .map(|slot| place(0, number(slot).unwrap_or(-1)))
                .collect(),
            (None, None) => Vec::new(),
        };
        let order = Order {
            file,
            name: text(content, "subtask_name").to_owned(),
            plate,
            spools,
            level_bed: is_on(content, "bed_leveling") || is_on(content, "bed_levelling"),
            flow_test: is_on(content, "flow_cali"),
            timelapse: is_on(content, "timelapse"),
        };
        self.prints += 1;
        self.name = order.name.clone();
        self.job = None;
        self.ending = None;
        self.error = error::NOTHING;
        self.phase = Phase::Preparing;
        self.stage = stage::IDLE;
        Ok(order)
    }

    fn pause(&mut self) -> Result<(), Refusal> {
        if !matches!(self.phase, Phase::Preparing | Phase::Running) || self.job.is_none() {
            return refused(-1, "nothing is printing");
        }
        self.pause_with(error::PAUSED_BY_HAND);
        Ok(())
    }

    fn resume(&mut self) -> Result<(), Refusal> {
        let Some(job) = self.job.as_mut().filter(|_| self.phase == Phase::Paused) else {
            return refused(-1, "nothing is paused");
        };
        let feeding = job.spool(job.feeding());
        let side = job.side_in_use();
        let is_empty = match feeding {
            Some(Source::Slot(slot)) => self.filament.slot(slot).is_none(),
            Some(Source::Outside(side)) => self.outside.get(side).is_none(),
            None => false,
        };
        if is_empty {
            return refused(-1, "there is no filament");
        }
        // The end of the empty spool is still in the nozzle, and the new one has to get in first.
        if self.error == error::SLOT_RAN_OUT || error::OUTSIDE_RAN_OUT.contains(&self.error) {
            let nozzle = self.nozzles.get_mut(side);
            nozzle.before = nozzle.holds.take();
        }
        if job.done > 0.0 && self.nozzles.get(side).holds != feeding {
            job.tasks.push_front(Task {
                stage: stage::CHANGING_FILAMENT,
                until: Until::Loaded,
            });
        }
        self.stage = job.tasks.front().map_or(stage::PRINTING, |task| task.stage);
        self.phase = Phase::Running;
        self.error = error::NOTHING;
        Ok(())
    }

    fn stop(&mut self) -> Result<(), Refusal> {
        if !self.phase.is_printing() {
            return refused(-1, "nothing is printing");
        }
        self.all_off();
        self.change = None;
        self.ending = None;
        self.fail(error::STOPPED);
        Ok(())
    }

    fn skip(&mut self, content: &Content) -> Result<(), Refusal> {
        let printing = self.phase.is_printing();
        let Some(job) = self.job.as_mut().filter(|_| printing) else {
            return refused(-1, "nothing is printing");
        };
        let wanted: Vec<u32> = content
            .get("obj_list")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|part| u32::try_from(number(part)?).ok())
            .collect();
        if wanted.iter().any(|part| !job.plan.parts.contains(part)) {
            return refused(-1, "there is no such part");
        }
        for part in wanted {
            if !job.skipped.contains(&part) {
                job.skipped.push(part);
            }
        }
        Ok(())
    }

    fn heat_chamber(&mut self, to: u16) -> Result<(), Refusal> {
        let soft = Side::BOTH.into_iter().any(|side| {
            self.nozzles
                .get(side)
                .holds
                .and_then(|source| self.spool(source))
                .and_then(Spool::material)
                .is_some_and(|material| matches!(material.kind, "PLA" | "PETG" | "TPU"))
        });
        match to {
            0 => {}
            _ if soft => return refused(-2, "the filament gets soft"),
            1..40 => {
                self.chamber.target = 0;
                return refused(-4, "too low");
            }
            _ => {}
        }
        self.chamber.target = to;
        Ok(())
    }

    fn set_fan(&mut self, index: Option<i64>, percent: u8) {
        match index {
            Some(1) => self.fans.part = percent,
            Some(2) => self.fans.left = percent,
            Some(3) => self.fans.exhaust = percent,
            Some(10) => self.fans.right = percent,
            _ => {}
        }
    }

    fn home(&mut self) -> Result<(), Refusal> {
        self.only_when_idle()?;
        self.homed = false;
        self.homing = Some(HOMING);
        self.stage = stage::HOMING;
        Ok(())
    }

    fn push(&mut self, side: Side) -> Result<(), Refusal> {
        self.only_when_idle()?;
        if self.nozzles.get(side).heat.now < MELTS {
            return refused(-1, "the nozzle is too cold");
        }
        Ok(())
    }

    fn change_filament(&mut self, content: &Content) -> Result<(), Refusal> {
        if matches!(self.phase, Phase::Preparing | Phase::Running) || self.change.is_some() {
            return refused(-1, "the device is busy");
        }
        if self.filament.drying.is_some() {
            return refused(-4, "the filament box is too warm");
        }
        let unit = get(content, "ams_id");
        let slot = get(content, "slot_id");
        let heat = |key: &str| degrees(get(content, key), 300);
        let unload = slot == Some(255);
        let side = match unit {
            Some(0 | 254) => Side::Left,
            Some(255) => Side::Right,
            _ => return refused(-1, "there is no such place"),
        };
        let new = unit
            .zip(slot)
            .filter(|_| !unload)
            .and_then(|(unit, slot)| place(unit, slot));
        if new.is_some_and(|source| self.spool(source).is_none()) {
            return refused(-1, "there is no filament");
        }
        let old = self.nozzles.get(side).holds;
        if unload && old.is_none() {
            return refused(-1, "the nozzle is empty");
        }
        // The hotter one of the two is right for the old filament and for the new one.
        self.nozzles.get_mut(side).heat.target = match heat("curr_temp").max(heat("tar_temp")) {
            0 => 220,
            degrees => degrees,
        };
        self.change = Some(Change::new(side, old, new, false));
        Ok(())
    }

    /// `done`: it came out. `resume`: try again.
    fn answer_to_question(&mut self, answer: &str) -> Result<(), Refusal> {
        let Some(change) = &mut self.change else {
            return refused(-1, "there is no question");
        };
        match (answer, change.step) {
            ("done", Step::Asking) => change.go_to(Step::Rinsing),
            ("resume", Step::Asking | Step::Stuck) => change.go_to(Step::GoingIn),
            ("abort", _) => {
                let side = change.side;
                self.nozzles.get_mut(side).heat.target = 0;
                self.change = None;
            }
            _ => return refused(-1, "that is no answer"),
        }
        self.error = error::NOTHING;
        Ok(())
    }

    fn read_chip(&mut self, content: &Content) -> Result<(), Refusal> {
        let slot = get(content, "slot_id")
            .and_then(|slot| u8::try_from(slot).ok())
            .map_or(0, |slot| slot.saturating_add(1));
        if self.filament.slot(slot).is_none() {
            return refused(-1, "the slot is empty");
        }
        let in_use = Side::BOTH
            .into_iter()
            .any(|side| self.nozzles.get(side).holds == Some(Source::Slot(slot)));
        if self.phase.is_printing() && in_use {
            return refused(-1, "the spool is printing");
        }
        self.filament.reading = Some((slot, READING));
        Ok(())
    }

    fn set_spool(&mut self, content: &Content) -> Result<(), Refusal> {
        let slot = get(content, "slot_id").unwrap_or(0);
        let Some(at) = get(content, "ams_id").and_then(|unit| place(unit, slot)) else {
            return refused(-1, "there is no such place");
        };
        let known = self.spool(at);
        if known.is_some_and(|spool| spool.chip) {
            return refused(-1, "the spool has a chip");
        }
        if known.is_none() && matches!(at, Source::Slot(_)) {
            return refused(-1, "the slot is empty");
        }
        let grams = known.map(|spool| spool.grams);
        let mut spool = Spool::plain(text(content, "tray_type"), "");
        spool.colour = text(content, "tray_color").to_uppercase();
        spool.code = text(content, "tray_info_idx").to_owned();
        let heat = |key: &str| degrees(get(content, key), 300);
        spool.nozzle = [heat("nozzle_temp_min"), heat("nozzle_temp_max")];
        if let Some(grams) = grams {
            spool.grams = grams;
        }
        if spool.kind.is_empty() {
            self.take_out(at);
        } else {
            self.put_in(at, spool);
        }
        Ok(())
    }

    fn dry(&mut self, content: &Content) -> Result<(), Refusal> {
        if get(content, "mode") != Some(1) {
            self.filament.drying = None;
            return Ok(());
        }
        if !self.cannot_dry().is_empty() {
            return refused(-1, "drying is not possible now");
        }
        let hours = get(content, "duration").unwrap_or(0).clamp(1, 24) as u32;
        self.filament.drying = Some(Drying {
            left: f64::from(hours) * 3600.0,
            hours,
            degrees: degrees(get(content, "temp"), 65).max(45),
            kind: text(content, "filament").to_owned(),
        });
        Ok(())
    }

    /// Why it does not dry now, in the printer's numbers.
    pub fn cannot_dry(&self) -> Vec<u32> {
        let mut reasons = Vec::new();
        if self.phase.is_printing() || self.change.is_some() {
            reasons.push(0);
        }
        if self.is_box_in_use() {
            reasons.push(3);
        }
        if self.filament.drying.is_some() {
            reasons.push(6);
        }
        reasons
    }

    /// The older form of some commands: lines as they are in a sliced file.
    fn lines(&mut self, lines: &str) -> Result<(), Refusal> {
        for line in lines.lines() {
            let mut words = line.split_whitespace();
            let command = words.next().unwrap_or("");
            let value = |letter: char| {
                line.split_whitespace()
                    .skip(1)
                    .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
                    .map(|value| value.round() as i64)
            };
            match command {
                "M140" | "M190" => self.bed.target = degrees(value('S'), 120),
                "M104" | "M109" => {
                    let heat = degrees(value('S'), 300);
                    self.nozzles.get_mut(side(value('T'))).heat.target = heat;
                }
                "M141" | "M191" => self.heat_chamber(degrees(value('S'), 65))?,
                "M106" => {
                    let speed = value('S').unwrap_or(255).clamp(0, 255);
                    self.set_fan(value('P').or(Some(1)), ((speed * 100 + 127) / 255) as u8);
                }
                "G28" => self.home()?,
                "G0" | "G1" => self.only_when_idle()?,
                _ => {}
            }
        }
        Ok(())
    }
}
