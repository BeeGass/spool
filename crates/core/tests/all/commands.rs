//! Every command, against the list in docs/reference/printer-protocol.md.

use serde_json::{Value, json};
use spool_core::command::{Context, Counter, Start};
use spool_core::facts::Forms;
use spool_core::tint::Rgb;
use spool_core::view::{AirPath, Axis, Do, Fan, Heater, Side, Source, Speed};

fn sent(first: u64, what: &Do, context: &Context) -> Vec<Value> {
    Counter::new(first)
        .lines(what, context)
        .iter()
        .map(|line| serde_json::from_str(&line.text).expect("JSON"))
        .collect()
}

/// What stands in that list next to each press. The numbers in front are the `sequence_id`.
fn list() -> Vec<(u64, Do, Context, Value)> {
    let plain = Context::default;
    let of = |kind: &str| Context {
        kind: Some(kind.into()),
        ..Context::default()
    };
    vec![
        (
            3,
            Do::Pause,
            plain(),
            json!({"print":{"sequence_id":"3","command":"pause","param":""}}),
        ),
        (
            4,
            Do::Resume,
            plain(),
            json!({"print":{"sequence_id":"4","command":"resume","param":""}}),
        ),
        (
            5,
            Do::Resume,
            Context {
                error: Some("0300 8003".into()),
                job_id: Some("77".into()),
                ..plain()
            },
            json!({"print":{"sequence_id":"5","command":"resume","err":"03008003","param":"reserve","job_id":"77"}}),
        ),
        (
            6,
            Do::Stop,
            plain(),
            json!({"print":{"sequence_id":"6","command":"stop","param":""}}),
        ),
        (
            7,
            Do::Skip { part: 187 },
            plain(),
            json!({"print":{"sequence_id":"7","command":"skip_objects","obj_list":[187]}}),
        ),
        (
            9,
            Do::Speed {
                to: Speed::Standard,
            },
            plain(),
            json!({"print":{"sequence_id":"9","command":"print_speed","param":"2"}}),
        ),
        (
            10,
            Do::Heat {
                what: Heater::Left,
                to: Some(220),
            },
            plain(),
            json!({"print":{"sequence_id":"10","command":"set_nozzle_temp","extruder_index":1,"target_temp":220}}),
        ),
        (
            11,
            Do::Heat {
                what: Heater::Bed,
                to: Some(60),
            },
            plain(),
            json!({"print":{"sequence_id":"11","command":"set_bed_temp","temp":60}}),
        ),
        (
            12,
            Do::Heat {
                what: Heater::Chamber,
                to: Some(45),
            },
            plain(),
            json!({"print":{"sequence_id":"12","command":"set_ctt","ctt_val":45}}),
        ),
        (
            13,
            Do::Air {
                path: AirPath::Cooling,
            },
            plain(),
            json!({"print":{"sequence_id":"13","command":"set_airduct","modeId":0,"submode":-1}}),
        ),
        (
            14,
            Do::Fan {
                which: Fan::Left,
                percent: 70,
            },
            plain(),
            json!({"print":{"sequence_id":"14","command":"set_fan","fan_index":2,"speed":70}}),
        ),
        (
            15,
            Do::Home,
            plain(),
            json!({"print":{"sequence_id":"15","command":"back_to_center"}}),
        ),
        (
            16,
            Do::Move {
                axis: Axis::X,
                mm: 10,
            },
            plain(),
            json!({"print":{"sequence_id":"16","command":"xyz_ctrl","axis":"X","dir":1,"mode":1}}),
        ),
        (
            17,
            Do::Push {
                nozzle: Side::Left,
                mm: 10,
            },
            plain(),
            json!({"print":{"sequence_id":"17","command":"set_extrusion_length","extruder_index":1,"length":10}}),
        ),
        (
            18,
            Do::Load {
                from: Source::Slot(1),
            },
            of("PLA"),
            json!({"print":{"sequence_id":"18","command":"ams_change_filament","ams_id":0,"slot_id":0,"target":0,"curr_temp":220,"tar_temp":220}}),
        ),
        (
            19,
            Do::Load {
                from: Source::Outside(Side::Right),
            },
            of("PLA-S"),
            json!({"print":{"sequence_id":"19","command":"ams_change_filament","ams_id":255,"slot_id":0,"target":255,"curr_temp":220,"tar_temp":220}}),
        ),
        (
            20,
            Do::Unload {
                from: Source::Slot(2),
            },
            of("PLA"),
            json!({"print":{"sequence_id":"20","command":"ams_change_filament","ams_id":0,"slot_id":255,"target":255,"curr_temp":220,"tar_temp":220}}),
        ),
        (
            21,
            Do::CameOut { yes: true },
            plain(),
            json!({"print":{"sequence_id":"21","command":"ams_control","param":"done"}}),
        ),
        (
            22,
            Do::CameOut { yes: false },
            plain(),
            json!({"print":{"sequence_id":"22","command":"ams_control","param":"resume"}}),
        ),
        (
            23,
            Do::ReadChip { slot: 1 },
            plain(),
            json!({"print":{"sequence_id":"23","command":"ams_get_rfid","ams_id":0,"slot_id":0,"mode":0}}),
        ),
        (
            26,
            Do::Dry {
                degrees: 45,
                hours: 12,
                ends_are_out: true,
            },
            of("PLA"),
            json!({"print":{"sequence_id":"26","command":"ams_filament_drying","ams_id":0,"zone_id":0,"mode":1,"filament":"PLA","temp":45,
                "duration":12,"humidity":0,"rotate_tray":true,"cooling_temp":45,"close_power_conflict":false}}),
        ),
        (
            27,
            Do::StopDrying,
            plain(),
            json!({"print":{"sequence_id":"27","command":"ams_filament_drying","ams_id":0,"zone_id":0,"mode":0,"filament":"","temp":0,
                "duration":0,"humidity":0,"rotate_tray":false,"cooling_temp":0,"close_power_conflict":false}}),
        ),
    ]
}

#[test]
fn every_command_is_the_one_in_the_design() {
    for (first, what, context, expected) in list() {
        assert_eq!(sent(first, &what, &context), [expected], "{what:?}");
    }
}

#[test]
fn the_light_has_two_lamps() {
    let lamp = |sequence: &str, node: &str| {
        json!({"system":{"sequence_id":sequence,"command":"ledctrl","led_node":node,"led_mode":"on",
        "led_on_time":500,"led_off_time":500,"loop_times":0,"interval_time":0}})
    };
    assert_eq!(
        sent(8, &Do::Light { on: true }, &Context::default()),
        [lamp("8", "chamber_light"), lamp("9", "chamber_light2")]
    );
}

#[test]
fn a_spool_without_a_chip_needs_two_messages() {
    let what = Do::SetSpool {
        at: Source::Slot(3),
        kind: "PETG".into(),
        colour: Rgb([0x34, 0x68, 0xB2]),
        grams: Some(300),
    };
    let context = Context {
        nozzle: Some(4),
        ..Context::default()
    };
    assert_eq!(
        sent(24, &what, &context),
        [
            json!({"print":{"sequence_id":"24","command":"ams_filament_setting","ams_id":0,"slot_id":2,"tray_id":2,"tray_info_idx":"GFG99",
            "setting_id":"","tray_color":"3468B2FF","nozzle_temp_min":220,"nozzle_temp_max":270,"tray_type":"PETG"}}),
            json!({"print":{"sequence_id":"25","command":"extrusion_cali_sel","ams_id":0,"slot_id":2,"tray_id":2,"cali_idx":-1,
            "filament_id":"GFG99","nozzle_diameter":"0.4"}}),
        ]
    );
}

#[test]
fn a_spool_that_was_taken_off_outside_leaves_nothing_there() {
    let what = Do::TakeOff { side: Side::Right };
    assert_eq!(
        sent(26, &what, &Context::default()),
        [
            json!({"print":{"sequence_id":"26","command":"ams_filament_setting","ams_id":255,"slot_id":0,"tray_id":254,"tray_info_idx":"",
            "setting_id":"","tray_color":"FFFFFFFF","nozzle_temp_min":0,"nozzle_temp_max":0,"tray_type":""}}),
        ]
    );
}

#[test]
fn a_printer_without_the_new_form_gets_the_old_one() {
    let old = Context {
        forms: Forms {
            bed: false,
            home: false,
            movement: false,
            fan: false,
        },
        ..Context::default()
    };
    let code = |what: Do| {
        sent(1, &what, &old)[0]["print"]["param"]
            .as_str()
            .expect("a line of code")
            .to_owned()
    };
    assert_eq!(
        code(Do::Heat {
            what: Heater::Bed,
            to: Some(60)
        }),
        "M140 S60\n"
    );
    assert_eq!(code(Do::Home), "G28 \n");
    assert_eq!(
        code(Do::Move {
            axis: Axis::X,
            mm: 10
        }),
        "M211 S \nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91 \nG1 X10.0 F3000\nM1002 pop_ref_mode\nM211 R\n"
    );
    assert!(
        code(Do::Move {
            axis: Axis::Z,
            mm: -1
        })
        .contains("G1 Z-1.0 F600\n")
    );
    assert_eq!(
        code(Do::Fan {
            which: Fan::Left,
            percent: 70
        }),
        "M106 P2 S179\n"
    );
}

#[test]
fn a_start_names_the_file_and_the_spools() {
    let line = Counter::new(1107).start(&Start {
        stick_name: "hinge-bracket.gcode.3mf",
        name: "hinge-bracket",
        plate: 1,
        spools: &[Some(Source::Slot(1)), Some(Source::Outside(Side::Right))],
        level_bed: true,
        flow_test: false,
        timelapse: true,
    });
    assert_eq!(line.sequence, 1107);
    let expected = json!({"print":{"sequence_id":"1107","command":"project_file","param":"Metadata/plate_1.gcode",
        "url":"ftp:///hinge-bracket.gcode.3mf","file":"","md5":"","subtask_name":"hinge-bracket","project_id":"0","profile_id":"0",
        "task_id":"0","subtask_id":"0","bed_type":"auto","bed_leveling":true,"bed_levelling":true,"flow_cali":false,
        "vibration_cali":false,"layer_inspect":false,"timelapse":true,"use_ams":true,"ams_mapping":[0,-1],
        "ams_mapping2":[{"ams_id":0,"slot_id":0},{"ams_id":255,"slot_id":0}]}});
    assert_eq!(
        serde_json::from_str::<Value>(&line.text).expect("JSON"),
        expected
    );
}

#[test]
fn filaments_that_a_plate_does_not_use_are_marked() {
    let line = Counter::new(1).start(&Start {
        stick_name: "x.gcode.3mf",
        name: "x",
        plate: 2,
        spools: &[
            None,
            Some(Source::Outside(Side::Left)),
            Some(Source::Slot(4)),
        ],
        level_bed: false,
        flow_test: false,
        timelapse: false,
    });
    let sent: Value = serde_json::from_str(&line.text).expect("JSON");
    assert_eq!(sent["print"]["ams_mapping"], json!([-1, -1, 3]));
    assert_eq!(
        sent["print"]["ams_mapping2"],
        json!([{"ams_id":255,"slot_id":255},{"ams_id":254,"slot_id":0},{"ams_id":0,"slot_id":3}])
    );
    assert_eq!(sent["print"]["param"], "Metadata/plate_2.gcode");
}

#[test]
fn the_two_questions_the_service_asks_by_itself() {
    let mut counter = Counter::new(1);
    let read = |text: &str| serde_json::from_str::<Value>(text).expect("JSON");
    assert_eq!(
        read(&counter.complete_report().text),
        json!({"pushing":{"sequence_id":"1","command":"pushall","version":1,"push_target":1}})
    );
    assert_eq!(
        read(&counter.version().text),
        json!({"info":{"sequence_id":"2","command":"get_version"}})
    );
}
