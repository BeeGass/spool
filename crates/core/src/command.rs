//! What is sent to the printer. Every line is one message in JSON, with a number that the printer repeats
//! in its reply.

use serde_json::{Value, json};

use crate::facts::Forms;
use crate::materials;
use crate::tint::Rgb;
use crate::view::{Axis, Do, Fan, Heater, Side, Source, WarmUp};

/// Counts the messages up. The printer repeats the number in its reply.
#[derive(Clone, Copy, Debug)]
pub struct Counter(u64);

/// What some commands need to know about the state.
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub forms: Forms,
    /// The message that a pause is about, such as `0300 8003`.
    pub error: Option<String>,
    pub job_id: Option<String>,
    /// The material of the spool that is loaded or unloaded.
    pub kind: Option<String>,
    /// The material that is still in the nozzle, if it is another one.
    pub old_kind: Option<String>,
    /// Nozzle size on the side that a spool feeds, in tenths of a millimetre.
    pub nozzle: Option<u8>,
}

/// One message for the printer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub sequence: u64,
    pub text: String,
}

/// A print to start. The file is on the stick already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start<'a> {
    /// Its name on the stick, `hinge-bracket.gcode.3mf`.
    pub stick_name: &'a str,
    pub name: &'a str,
    pub plate: u8,
    /// One entry for each filament of the file, in the order of their numbers.
    pub spools: &'a [Option<Source>],
    pub level_bed: bool,
    pub flow_test: bool,
    pub timelapse: bool,
}

impl Counter {
    pub const fn new(first: u64) -> Self {
        Self(first)
    }

    fn line(&mut self, group: &str, command: &str, rest: Value) -> Line {
        let sequence = self.0;
        self.0 += 1;
        let mut content = json!({"sequence_id": sequence.to_string(), "command": command});
        if let (Value::Object(content), Value::Object(rest)) = (&mut content, rest) {
            content.extend(rest);
        }
        Line {
            sequence,
            text: json!({ group: content }).to_string(),
        }
    }

    fn gcode(&mut self, code: &str) -> Line {
        self.line("print", "gcode_line", json!({ "param": code }))
    }

    pub fn complete_report(&mut self) -> Line {
        self.line(
            "pushing",
            "pushall",
            json!({"version": 1, "push_target": 1}),
        )
    }

    /// The smallest question there is. For finding out whether the printer still listens.
    pub fn version(&mut self) -> Line {
        self.line("info", "get_version", json!({}))
    }

    pub fn start(&mut self, start: &Start<'_>) -> Line {
        let unit = |spool: &Option<Source>| spool.map_or((255, 255), unit_and_slot);
        let old: Vec<i32> = start
            .spools
            .iter()
            .map(|spool| match spool {
                Some(Source::Slot(slot)) => i32::from(*slot) - 1,
                _ => -1,
            })
            .collect();
        let new: Vec<Value> = start
            .spools
            .iter()
            .map(unit)
            .map(|(ams, slot)| json!({"ams_id": ams, "slot_id": slot}))
            .collect();
        self.line(
            "print",
            "project_file",
            json!({
                "param": format!("Metadata/plate_{}.gcode", start.plate),
                "url": format!("ftp:///{}", start.stick_name),
                "file": "", "md5": "",
                "subtask_name": start.name,
                "project_id": "0", "profile_id": "0", "task_id": "0", "subtask_id": "0",
                "bed_type": "auto",
                "bed_leveling": start.level_bed,
                "bed_levelling": start.level_bed,
                "flow_cali": start.flow_test,
                "vibration_cali": false,
                "layer_inspect": false,
                "timelapse": start.timelapse,
                "use_ams": start.spools.iter().any(|s| matches!(s, Some(Source::Slot(_)))),
                "ams_mapping": old,
                "ams_mapping2": new,
            }),
        )
    }

    fn heat(&mut self, what: Heater, to: u16, forms: Forms) -> Line {
        match what {
            Heater::Left | Heater::Right => self.line(
                "print",
                "set_nozzle_temp",
                json!({"extruder_index": u8::from(what == Heater::Left), "target_temp": to}),
            ),
            Heater::Bed if forms.bed => self.line("print", "set_bed_temp", json!({ "temp": to })),
            Heater::Bed => self.gcode(&format!("M140 S{to}\n")),
            Heater::Chamber => self.line("print", "set_ctt", json!({ "ctt_val": to })),
        }
    }

    /// Everything that has to be sent for one press. Nothing for the presses that the service answers by
    /// itself, and nothing for a start, which has to copy the file first.
    pub fn lines(&mut self, what: &Do, context: &Context) -> Vec<Line> {
        let forms = context.forms;
        let heat = |kind: &Option<String>| Some(materials::find(kind.as_deref()?)?.load);
        let new_heat = heat(&context.kind).unwrap_or(220);
        let old_heat = heat(&context.old_kind).unwrap_or(new_heat);
        match what {
            Do::Pause => vec![self.line("print", "pause", json!({ "param": "" }))],
            Do::Resume => vec![match &context.error {
                Some(code) => self.line(
                    "print",
                    "resume",
                    json!({
                        "err": code.replace(' ', ""),
                        "param": "reserve",
                        "job_id": context.job_id.as_deref().unwrap_or("0"),
                    }),
                ),
                None => self.line("print", "resume", json!({ "param": "" })),
            }],
            Do::Stop => vec![self.line("print", "stop", json!({ "param": "" }))],
            Do::Skip { part } => {
                vec![self.line("print", "skip_objects", json!({ "obj_list": [part] }))]
            }
            Do::Light { on } => ["chamber_light", "chamber_light2"]
                .map(|lamp| {
                    self.line(
                        "system",
                        "ledctrl",
                        json!({
                            "led_node": lamp, "led_mode": if *on { "on" } else { "off" },
                            "led_on_time": 500, "led_off_time": 500, "loop_times": 0, "interval_time": 0,
                        }),
                    )
                })
                .to_vec(),
            Do::Speed { to } => {
                vec![self.line("print", "print_speed", json!({ "param": to.level().to_string() }))]
            }
            Do::Heat { what, to } => vec![self.heat(*what, to.unwrap_or(0), forms)],
            Do::WarmUp { material } => {
                let (nozzle, bed) = WarmUp::degrees(*material);
                vec![
                    self.heat(Heater::Left, nozzle, forms),
                    self.heat(Heater::Bed, bed, forms),
                ]
            }
            Do::Air { path } => {
                let mode = match path {
                    crate::view::AirPath::Cooling => 0,
                    crate::view::AirPath::KeepWarm => 1,
                };
                vec![self.line("print", "set_airduct", json!({"modeId": mode, "submode": -1}))]
            }
            Do::Fan { which, percent } => {
                let index = match which {
                    Fan::Part => 1,
                    Fan::Left => 2,
                    Fan::Exhaust => 3,
                    Fan::Right => 10,
                };
                vec![if forms.fan {
                    self.line("print", "set_fan", json!({"fan_index": index, "speed": percent}))
                } else {
                    let of_255 = (u32::from(*percent) * 255 + 50) / 100;
                    self.gcode(&format!("M106 P{index} S{of_255}\n"))
                }]
            }
            Do::Home => vec![if forms.home {
                self.line("print", "back_to_center", json!({}))
            } else {
                self.gcode("G28 \n")
            }],
            Do::Move { axis, mm } => {
                let letter = match axis {
                    Axis::X => "X",
                    Axis::Y => "Y",
                    Axis::Z => "Z",
                };
                let mm = i32::from(*mm);
                vec![if forms.movement {
                    let far = u8::from(mm.abs() >= 10);
                    self.line(
                        "print",
                        "xyz_ctrl",
                        json!({"axis": letter, "dir": mm.signum(), "mode": far}),
                    )
                } else {
                    let speed = if *axis == Axis::Z { 600 } else { 3000 };
                    self.gcode(&format!(
                        "M211 S \nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91 \nG1 {letter}{mm}.0 F{speed}\nM1002 pop_ref_mode\nM211 R\n"
                    ))
                }]
            }
            Do::Push { nozzle, mm } => vec![self.line(
                "print",
                "set_extrusion_length",
                json!({"extruder_index": u8::from(*nozzle == Side::Left), "length": mm}),
            )],
            Do::Load { from } => {
                let (ams, slot) = unit_and_slot(*from);
                let target = match from {
                    Source::Slot(_) => slot,
                    Source::Outside(_) => ams,
                };
                vec![self.change(ams, slot, target, [old_heat, new_heat])]
            }
            Do::Unload { from } => {
                let (ams, _) = unit_and_slot(*from);
                vec![self.change(ams, 255, 255, [new_heat, new_heat])]
            }
            Do::CameOut { yes } => {
                let answer = if *yes { "done" } else { "resume" };
                vec![self.line("print", "ams_control", json!({ "param": answer }))]
            }
            Do::ReadChip { slot } => vec![self.line(
                "print",
                "ams_get_rfid",
                json!({"ams_id": 0, "slot_id": slot.saturating_sub(1), "mode": 0}),
            )],
            Do::SetSpool {
                at, kind, colour, ..
            } => self.set_spool(*at, kind, *colour, context.nozzle),
            Do::TakeOff { side } => vec![self.take_off(*side)],
            Do::Dry { degrees, hours, .. } => vec![self.line(
                "print",
                "ams_filament_drying",
                json!({
                    "ams_id": 0, "zone_id": 0, "mode": 1,
                    "filament": context.kind.as_deref().unwrap_or("PLA"),
                    "temp": degrees, "duration": hours, "humidity": 0,
                    "rotate_tray": true, "cooling_temp": 45, "close_power_conflict": false,
                }),
            )],
            Do::StopDrying => vec![self.line(
                "print",
                "ams_filament_drying",
                json!({
                    "ams_id": 0, "zone_id": 0, "mode": 0, "filament": "",
                    "temp": 0, "duration": 0, "humidity": 0,
                    "rotate_tray": false, "cooling_temp": 0, "close_power_conflict": false,
                }),
            )],
            Do::Start { .. }
            | Do::BedIsClear { .. }
            | Do::TellMe { .. }
            | Do::WifiOn
            | Do::TestAlert
            | Do::TryNow => Vec::new(),
        }
    }

    /// The old filament needs its own heat to come out, and the new one its own to go in.
    fn change(&mut self, ams: u8, slot: u8, target: u8, [old, new]: [u16; 2]) -> Line {
        self.line(
            "print",
            "ams_change_filament",
            json!({"ams_id": ams, "slot_id": slot, "target": target, "curr_temp": old, "tar_temp": new}),
        )
    }

    fn take_off(&mut self, side: Side) -> Line {
        let (ams, slot) = unit_and_slot(Source::Outside(side));
        self.line(
            "print",
            "ams_filament_setting",
            json!({
                "ams_id": ams, "slot_id": slot, "tray_id": OUTSIDE,
                "tray_info_idx": "", "setting_id": "",
                "tray_color": "FFFFFFFF",
                "nozzle_temp_min": 0, "nozzle_temp_max": 0,
                "tray_type": "",
            }),
        )
    }

    fn set_spool(&mut self, at: Source, kind: &str, colour: Rgb, nozzle: Option<u8>) -> Vec<Line> {
        let Some(material) = materials::find(kind) else {
            return Vec::new();
        };
        let (ams, slot) = unit_and_slot(at);
        let tray = if matches!(at, Source::Outside(_)) {
            OUTSIDE
        } else {
            slot
        };
        vec![
            self.line(
                "print",
                "ams_filament_setting",
                json!({
                    "ams_id": ams, "slot_id": slot, "tray_id": tray,
                    "tray_info_idx": material.code, "setting_id": "",
                    "tray_color": colour.for_printer(),
                    "nozzle_temp_min": material.nozzle[0], "nozzle_temp_max": material.nozzle[1],
                    "tray_type": material.kind,
                }),
            ),
            self.line(
                "print",
                "extrusion_cali_sel",
                json!({
                    "ams_id": ams, "slot_id": slot, "tray_id": tray, "cali_idx": -1,
                    "filament_id": material.code,
                    "nozzle_diameter": crate::words::nozzle(nozzle.unwrap_or(4)),
                }),
            ),
        ]
    }
}

/// The number that the printer wants for both spools outside, next to the one that tells them apart.
const OUTSIDE: u8 = 254;

/// How the printer names a place for a spool.
fn unit_and_slot(source: Source) -> (u8, u8) {
    match source {
        Source::Slot(slot) => (0, slot.saturating_sub(1)),
        Source::Outside(Side::Left) => (254, 0),
        Source::Outside(Side::Right) => (255, 0),
    }
}
