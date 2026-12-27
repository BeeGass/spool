//! From the printer's reports to what the app shows, with the example of docs/reference/printer-protocol.md.

use proptest::prelude::*;
use serde_json::{Value, json};
use spool_core::facts::{Facts, Phase};
use spool_core::report::{Reply, Report, Said};
use spool_core::view::{AirPath, Side, Source, Speed, Stick};

fn facts(reports: &[Value]) -> Facts {
    let mut report = Report::default();
    for value in reports {
        report.merge(&value.to_string()).expect("a report");
    }
    report.facts()
}

fn at_21_07() -> Value {
    json!({"print":{"gcode_state":"RUNNING","stg_cur":0,"mc_percent":87,"mc_remaining_time":27,"layer_num":431,
        "total_layer_num":500,"subtask_name":"globe-trophy","spd_lvl":2,
        "device":{"extruder":{"info":[{"id":0,"temp":38},{"id":1,"temp":14_418_140,"snow":1}]},
                  "bed":{"info":{"temp":3_932_220}},"ctc":{"info":{"temp":31}}}}})
}

#[test]
fn the_example_of_the_design_gives_its_numbers() {
    let seen = facts(&[at_21_07()]);
    assert_eq!(seen.phase, Some(Phase::Running));
    assert_eq!((seen.layer, seen.layers), (Some(431), Some(500)));
    assert_eq!((seen.percent, seen.left), (Some(87), Some(27)));
    assert_eq!(seen.name.as_deref(), Some("globe-trophy"));
    assert_eq!(seen.speed, Some(Speed::Standard));
    let warmth = |now, target| (Some(now), Some(target));
    assert_eq!(
        (seen.heat.left.now, seen.heat.left.target),
        warmth(220, 220)
    );
    assert_eq!((seen.heat.right.now, seen.heat.right.target), warmth(38, 0));
    assert_eq!((seen.heat.bed.now, seen.heat.bed.target), warmth(60, 60));
    assert_eq!(
        (seen.heat.chamber.now, seen.heat.chamber.target),
        warmth(31, 0)
    );
    assert_eq!(seen.nozzles.left.holds, Some(Source::Slot(2)));
    assert_eq!(seen.nozzles.right.holds, None);
}

#[test]
fn a_part_of_a_report_changes_only_its_own_fields() {
    let seen = facts(&[
        at_21_07(),
        json!({"print":{"layer_num":432,"device":{"extruder":{"info":[{"id":0,"temp":39}]}}}}),
    ]);
    assert_eq!(seen.layer, Some(432));
    assert_eq!(seen.percent, Some(87));
    assert_eq!(seen.heat.right.now, Some(39));
    assert_eq!(seen.heat.left.now, Some(220), "the other nozzle stays");
}

#[test]
fn lists_with_numbers_merge_and_other_lists_replace() {
    let seen = facts(&[
        json!({"print":{"s_obj":[187],"ams":{"tray_exist_bits":"3","ams":[{"id":"0","info":"2003","humidity_raw":"24","temp":"29.4",
            "tray":[{"id":"0","tray_type":"PLA","tray_sub_brands":"PLA Basic","tray_color":"161616FF","tray_uuid":"A1B2","remain":82,"tray_weight":"1000"},
                    {"id":"1","tray_type":"PLA","tray_sub_brands":"PLA Matte","tray_color":"FFFFFFFF","tray_uuid":"A1B3","remain":46,"tray_weight":"1000"}]}]}}}),
        json!({"print":{"s_obj":[187,203],"ams":{"ams":[{"id":"0","tray":[{"id":"1","remain":45}]}]}}}),
    ]);
    let ams = seen.ams.expect("a filament box");
    let slot = |n: usize| ams.slots[n].clone().expect("a spool");
    assert_eq!(slot(0).grams, Some(820));
    assert_eq!(slot(1).grams, Some(450));
    assert_eq!(slot(1).name.as_deref(), Some("PLA Matte"));
    assert!(ams.slots[2].is_none() && ams.slots[3].is_none());
    assert_eq!((ams.humidity, ams.warmth), (Some(24), Some(29)));
    assert_eq!(
        ams.side,
        Side::Right,
        "bits 8 to 11 of info name the nozzle, 0 is the right one"
    );
    assert_eq!(seen.skipped, vec![187, 203]);
}

#[test]
fn a_spool_that_was_taken_out_is_gone() {
    let full = json!({"print":{"ams":{"tray_exist_bits":"4","ams":[{"id":"0","tray":[
        {"id":"2","tray_type":"PETG","tray_color":"3468B2FF","tray_uuid":"00000000000000000000000000000000","remain":-1}]}]}}});
    let seen = facts(std::slice::from_ref(&full));
    let spool = seen.ams.expect("a filament box").slots[2]
        .clone()
        .expect("a spool");
    assert!(!spool.chip);
    assert_eq!(spool.grams, None, "nobody knows its weight");
    let seen = facts(&[full, json!({"print":{"ams":{"tray_exist_bits":"0"}}})]);
    assert!(seen.ams.expect("a filament box").slots[2].is_none());
}

/// A list in a report has only what is new, so an empty one says nothing. The bits do.
#[test]
fn a_box_that_is_unplugged_is_gone() {
    let there = json!({"print":{"ams":{"ams_exist_bits":"1","tray_exist_bits":"1","ams":[
        {"id":"0","humidity_raw":"24","tray":[{"id":"0","tray_type":"PLA"}]}]}}});
    let gone = json!({"print":{"ams":{"ams_exist_bits":"0","tray_exist_bits":"0","ams":[]}}});
    assert!(facts(&[there.clone(), gone.clone()]).ams.is_none());
    let again = facts(&[there.clone(), gone, there]);
    assert_eq!(again.ams.and_then(|ams| ams.humidity), Some(24));
}

#[test]
fn numbers_written_as_flags_are_read() {
    let seen = facts(&[json!({"print":{
        "stat":"1800000","aux":"1000","cfg":"80000","fun":"0",
        "ipcam":{"rtsp_url":"rtsps://192.0.2.7:322/streaming/live/1"},
        "lights_report":[{"node":"chamber_light","mode":"on"},{"node":"work_light","mode":"flashing"}],
        "device":{"airduct":{"modeCur":0,"parts":[{"id":16,"state":100},{"id":32,"state":70},{"id":160,"state":70},{"id":48,"state":30}]},
                  "nozzle":{"info":[{"id":0,"diameter":0.4},{"id":1,"diameter":"0.6"}]}}}})]);
    assert_eq!((seen.door_open, seen.cover_open), (Some(true), Some(true)));
    assert_eq!(seen.stick, Stick::Good);
    assert_eq!(seen.stores_files, Some(true));
    assert_eq!(
        seen.developer,
        Some(true),
        "a clear bit means that it is on"
    );
    assert_eq!(seen.liveview, Some(true));
    assert_eq!(seen.light, Some(true));
    assert_eq!(seen.air.path, Some(AirPath::Cooling));
    assert_eq!(
        [
            seen.air.part,
            seen.air.left,
            seen.air.right,
            seen.air.exhaust
        ],
        [Some(100), Some(70), Some(70), Some(30)]
    );
    assert_eq!(
        (seen.nozzles.right.size, seen.nozzles.left.size),
        (Some(4), Some(6))
    );

    let off =
        facts(&[json!({"print":{"aux":"0","fun":"20000000","ipcam":{"rtsp_url":"disable"}}})]);
    assert_eq!(off.stick, Stick::None);
    assert_eq!((off.developer, off.liveview), (Some(false), Some(false)));
}

#[test]
fn messages_have_the_code_of_the_manual() {
    let seen = facts(&[
        json!({"print":{"gcode_state":"PAUSE","print_error":50_364_419,
        "hms":[{"attr":201_326_848,"code":196_616}]}}),
    ]);
    assert_eq!(seen.error.as_deref(), Some("0300 8003"));
    assert_eq!(seen.warnings.len(), 1);
    assert_eq!(seen.warnings[0].code, "0C00 0100 0003 0008");
    assert_eq!(seen.warnings[0].severity, 3);
    let calm = facts(&[json!({"print":{"print_error":0,"hms":[]}})]);
    assert_eq!((calm.error, calm.warnings.len()), (None, 0));
}

#[test]
fn a_reply_to_a_command_is_not_a_report() {
    let mut report = Report::default();
    report.merge(&at_21_07().to_string()).expect("a report");
    let paused = reply(
        &mut report,
        r#"{"print":{"command":"pause","sequence_id":"1042","result":"success","reason":"","param":"0"}}"#,
    );
    assert_eq!(
        (paused.command.as_str(), paused.sequence),
        ("pause", Some(1042))
    );
    assert!(paused.worked);
    assert_eq!(report.facts().layer, Some(431));

    let refused = reply(
        &mut report,
        r#"{"print":{"command":"set_ctt","sequence_id":"1043","result":"fail","errno":-2}}"#,
    );
    assert!(!refused.worked);
    assert_eq!(refused.errno, Some(-2));
}

fn reply(report: &mut Report, message: &str) -> Reply {
    match report.merge(message).expect("JSON") {
        Said::Reply(reply) => reply,
        other => panic!("this is no reply: {other:?}"),
    }
}

#[test]
fn the_printer_says_whether_a_report_is_complete() {
    let mut report = Report::default();
    let mut said = |content: Value| {
        let message = json!({ "print": content }).to_string();
        report.merge(&message).expect("a report")
    };
    let all = json!({"command": "push_status", "msg": 0, "layer_num": 431});
    assert_eq!(said(all), Said::Everything);
    let changes = json!({"command": "push_status", "msg": 1, "layer_num": 432});
    assert_eq!(said(changes), Said::Changes);
    // Whoever does not say so is not believed to have said everything.
    let unmarked = json!({"command": "push_status", "layer_num": 433});
    assert_eq!(said(unmarked), Said::Changes);
}

#[test]
fn only_success_is_success() {
    let worked = |answer: Value| {
        let mut content = json!({"command": "pause", "sequence_id": "1042"});
        content
            .as_object_mut()
            .expect("an object")
            .extend(answer.as_object().expect("an object").clone());
        let message = json!({ "print": content }).to_string();
        reply(&mut Report::default(), &message).worked
    };
    assert!(worked(json!({"result": "success"})));
    assert!(worked(json!({"result": "SUCCESS", "errno": 0})));
    assert!(worked(json!({})), "some answers only repeat the command");
    assert!(worked(json!({"result": ""})));
    // What a printer says without Developer Mode.
    let unsigned = json!({"result": "failed", "reason": "mqtt message verify failed"});
    assert!(!worked(unsigned));
    assert!(!worked(json!({"result": "fail"})));
    assert!(!worked(json!({"result": "success", "errno": -2})));
}

#[test]
fn the_printer_and_its_filament_box_have_plain_names() {
    let names = |printer: &str, ams: &str| {
        let version = json!({"info":{"command":"get_version","module":[
            {"name":"ota","product_name":printer},{"name":"mc","product_name":""},
            {"name":"n3f/0","product_name":ams}]}});
        let mut report = Report::default();
        report.merge(&version.to_string()).expect("a report");
        let names = report.names().clone();
        (names.printer.expect("a name"), names.ams.expect("a name"))
    };
    let (printer, ams) = names("Bambu Lab X2D", "AMS 2 Pro (1)");
    assert_eq!((printer.as_str(), ams.as_str()), ("X2D", "AMS 2 Pro"));
    let (printer, ams) = names("X2D", "AMS (new) (12)");
    assert_eq!((printer.as_str(), ams.as_str()), ("X2D", "AMS (new)"));
}

#[test]
fn what_is_not_a_report_is_an_error_and_changes_nothing() {
    let mut report = Report::default();
    report.merge(&at_21_07().to_string()).expect("a report");
    for wrong in [
        "",
        "{",
        "[1,2]",
        "\"x\"",
        "{\"print\":7}",
        "{\"print\":{\"layer_num\":4",
    ] {
        assert!(
            report.merge(wrong).is_err() || report.facts().layer == Some(431),
            "{wrong}"
        );
    }
    assert_eq!(report.facts().layer, Some(431));
}

fn anything() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        "[0-9a-fA-F. -]{0,12}".prop_map(Value::from),
        ".{0,8}".prop_map(Value::from),
    ];
    let key = prop_oneof![
        Just("ams"),
        Just("tray"),
        Just("info"),
        Just("parts"),
        Just("id"),
        Just("temp"),
        Just("device"),
        Just("extruder"),
        Just("airduct"),
        Just("bed"),
        Just("nozzle"),
        Just("snow"),
        Just("hms"),
        Just("attr"),
        Just("code"),
        Just("gcode_state"),
        Just("print_error"),
        Just("tray_exist_bits"),
        Just("stat"),
        Just("aux"),
        Just("fun"),
        Just("remain"),
        Just("tray_color"),
        Just("state"),
        Just("vir_slot"),
        Just("s_obj"),
        Just("lights_report"),
        Just("mode"),
        Just("node"),
        Just("ams_status"),
        Just("mc_percent"),
        Just("dry_setting"),
    ];
    leaf.prop_recursive(5, 64, 6, move |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::from),
            prop::collection::btree_map(key.clone(), inner, 0..6).prop_map(|map| Value::Object(
                map.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
            )),
        ]
    })
}

proptest! {
    #[test]
    fn nothing_a_printer_sends_stops_the_program(reports in prop::collection::vec(anything(), 1..5), cut in 0usize..40) {
        let mut report = Report::default();
        for value in reports {
            let text = json!({"print": value}).to_string();
            let _ = report.merge(&text);
            let _ = report.facts();
            let end = text.char_indices().map(|(at, _)| at).nth(cut).unwrap_or(text.len());
            let _ = report.merge(&text[..end]);
            let _ = report.facts();
        }
    }
}
