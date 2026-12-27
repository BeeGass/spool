//! What goes to the printer's stick, and what is taken away from it again.

use std::time::Duration;

use serde_json::json;
use spool_core::spools;
use spool_core::view::{Do, Failure, FileId, Screen, Side, Source, Step, View};
use spool_server::store::{Copied, OnStick};

use crate::house::{House, Plan, sample};
use crate::phone::{Page, Phone};

/// The knob is black, and black PLA is in slot 1.
fn start(file: FileId) -> Do {
    Do::Start {
        file,
        spools: vec![Source::Slot(1)],
        level_bed: false,
        flow_test: false,
        timelapse: false,
    }
}

/// Opens the app, looks at the bed, and starts the newest file.
async fn begin(phone: &Phone) -> (Page, u64, FileId) {
    let mut page = phone.open().await;
    let view = page
        .until("nothing", |view| {
            view.screen == Screen::Nothing && view.newest.is_some()
        })
        .await;
    let file = view.newest.expect("a file").id;
    phone
        .press(0, Do::BedIsClear { yes: true })
        .await
        .expect("nothing prints");
    page.until("the tick", |view| view.bed_clear.is_some())
        .await;
    let press = phone.press(0, start(file.clone())).await;
    (page, press.expect("everything is ready"), file)
}

fn sizes(house: &House, name: &str) -> Option<u64> {
    let stick = house.printer.stick();
    stick
        .iter()
        .find(|(file, _)| file == name)
        .map(|(_, size)| *size)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_print_begins_once_its_file_is_on_the_stick() {
    let house = House::with(Plan {
        files: vec!["cable-clip", "knurled-knob"],
        speed: 20,
        ..Plan::default()
    })
    .await;
    // Slow enough to see it move. The printer never says farewell after a transfer, and that is fine.
    house
        .printer
        .habits(|habits| habits.transfer_rate = Some(1_000_000));
    let phone = house.phone();
    let (mut page, _, file) = begin(&phone).await;
    let view = page
        .until("the printer’s own word", |view| {
            matches!(
                view.screen,
                Screen::GettingReady {
                    step: Step::Heating,
                    ..
                }
            ) && view.doing.is_empty()
        })
        .await;
    let size = sample("knurled-knob").content.len() as u64;
    let copied: Vec<u64> = page
        .views
        .iter()
        .filter_map(|view| match &view.screen {
            Screen::GettingReady {
                step: Step::Copying,
                copied: Some(copied),
                ..
            } => {
                assert_eq!(copied.of, size);
                Some(copied.done)
            }
            _ => None,
        })
        .collect();
    assert!(copied.is_sorted());
    assert!(
        copied.iter().any(|&done| done > 0 && done < size),
        "{copied:?}"
    );
    assert_eq!(sizes(&house, "knurled-knob.gcode.3mf"), Some(size));
    let told = house.told();
    assert_eq!(told.len(), 1, "{told:#?}");
    let print = &told[0]["print"];
    assert_eq!(print["command"], "project_file");
    assert_eq!(print["url"], "ftp:///knurled-knob.gcode.3mf");
    assert_eq!(print["subtask_name"], "knurled-knob");
    assert_eq!(print["bed_leveling"], false);

    // Somebody has to look at the bed again before the next one, and the file is no longer new.
    assert_eq!(view.bed_clear, None);
    let job = view.job.expect("a print");
    assert_eq!((job.number, job.name.as_str()), (1, "knurled-knob"));
    assert!(job.started.is_some());
    let view = page
        .until("a file that is not new", |view| {
            view.newest.as_ref().is_some_and(|file| !file.fresh)
        })
        .await;
    assert_eq!(view.newest.map(|newest| newest.id), Some(file.clone()));

    // The second time the file is there already.
    phone.press(1, Do::Stop).await.expect("it prints");
    page.until("the end", |view| {
        matches!(view.screen, Screen::Stopped { .. })
    })
    .await;
    house
        .printer
        .habits(|habits| habits.transfer_rate = Some(1));
    phone
        .press(0, Do::BedIsClear { yes: true })
        .await
        .expect("nothing prints");
    phone
        .press(0, start(file))
        .await
        .expect("everything is ready");
    page.until("the second print", |view| {
        view.job.as_ref().is_some_and(|job| job.number == 2) && view.doing.is_empty()
    })
    .await;
    assert_eq!(house.commands(), ["project_file", "stop", "project_file"]);
    assert_eq!(house.printer.most_transfers(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_filament_box_it_prints_from_the_spool_outside() {
    let house = House::with(Plan {
        files: vec!["knurled-knob"],
        ..Plan::default()
    })
    .await;
    house.printer.without_box();
    let phone = house.phone();
    let mut page = phone.open().await;
    let view = page
        .until("no box", |view| {
            view.ams.is_none() && view.screen == Screen::Nothing && view.newest.is_some()
        })
        .await;
    // The black spool that hangs there is the one that the app proposes.
    let outside = Source::Outside(Side::Left);
    let file = view.newest.as_ref().expect("a file");
    assert_eq!(spools::propose_all(&view, file), [Some(outside)]);
    phone
        .press(0, Do::BedIsClear { yes: true })
        .await
        .expect("nothing prints");
    page.until("the tick", |view| view.bed_clear.is_some())
        .await;
    let mut start = start(file.id.clone());
    if let Do::Start { spools, .. } = &mut start {
        *spools = vec![outside];
    }
    phone.press(0, start).await.expect("everything is ready");
    page.until("the print", |view| {
        view.job.is_some() && view.doing.is_empty()
    })
    .await;
    let told = house.told();
    assert_eq!(told.len(), 1, "{told:#?}");
    let print = &told[0]["print"];
    assert_eq!(print["use_ams"], false);
    assert_eq!(
        print["ams_mapping2"],
        json!([{"ams_id": 254, "slot_id": 0}])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn half_a_file_is_never_printed() {
    let house = House::with(Plan {
        files: vec!["knurled-knob"],
        ..Plan::default()
    })
    .await;
    house
        .printer
        .habits(|habits| habits.cut_transfer_after = Some(1_000_000));
    let phone = house.phone();
    let (mut page, ..) = begin(&phone).await;
    let view = page
        .until("the failure", |view| view.failed().is_some())
        .await;
    let size = sample("knurled-knob").content.len() as u64;
    let (_, failure) = view.failed().expect("a failure");
    let Failure::CopyingStopped { done, of } = *failure else {
        panic!("{failure:?}");
    };
    assert_eq!(of, size);
    assert_eq!(done, 1_000_000, "what has arrived, not what was sent");
    assert_eq!(
        view.screen,
        Screen::Nothing,
        "it is as if nobody had pressed"
    );
    assert!(view.bed_clear.is_some(), "the bed is still clear");
    assert_eq!(house.commands(), [] as [&str; 0]);
    house
        .until("a clean stick", |house| house.printer.stick().is_empty())
        .await;

    // On the next try the printer hangs up just after the last byte and still says 426.
    house
        .printer
        .habits(|habits| habits.cut_transfer_after = Some(size));
    let file = view.newest.expect("a file").id;
    phone
        .press(0, start(file))
        .await
        .expect("everything is ready");
    page.until("the print", |view| {
        view.job.is_some() && view.doing.is_empty()
    })
    .await;
    assert_eq!(sizes(&house, "knurled-knob.gcode.3mf"), Some(size));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_copy_cannot_start_an_old_file_of_the_same_size() {
    check_replacement(true).await;
    check_replacement(false).await;
}

async fn check_replacement(refused: bool) {
    let house = House::with(Plan {
        files: vec!["knurled-knob"],
        ..Plan::default()
    })
    .await;
    let file = sample("knurled-knob");
    let size = file.content.len() as u64;
    house
        .printer
        .put_on_stick(file.name, &vec![0; file.content.len()]);
    house.printer.habits(|habits| {
        if refused {
            habits
                .refuse
                .insert("STOR".into(), pretend::Refusal::default());
        } else {
            // A 426 and an unchanged size could mean the old file is still there.
            habits.cut_transfer_after = Some(size);
        }
    });
    let phone = house.phone();
    let (mut page, ..) = begin(&phone).await;
    let view = page
        .until("the answer", |view| {
            view.failed().is_some() || (view.is_printing() && view.doing.is_empty())
        })
        .await;
    assert_eq!(
        view.failed().map(|(_, failure)| failure),
        Some(&Failure::CopyingStopped { done: 0, of: size })
    );
    assert!(house.commands().is_empty());
    assert_eq!(sizes(&house, file.name), Some(size));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_can_be_taken_back_while_it_copies() {
    let house = House::with(Plan {
        files: vec!["knurled-knob"],
        ..Plan::default()
    })
    .await;
    house
        .printer
        .habits(|habits| habits.transfer_rate = Some(500_000));
    let phone = house.phone();
    let (mut page, ..) = begin(&phone).await;
    let view = page
        .until("a part of the file", |view| {
            matches!(&view.screen, Screen::GettingReady { copied: Some(copied), .. } if copied.done > 0)
        })
        .await;
    let job = view.job.expect("a print").number;
    phone
        .press(job, Do::Stop)
        .await
        .expect("it is about to print");
    let view = page
        .until("nothing", |view| view.screen == Screen::Nothing)
        .await;
    assert_eq!((view.job, view.doing), (None, Vec::new()));
    house
        .until("a clean stick", |house| house.printer.stick().is_empty())
        .await;
    assert_eq!(
        house.commands(),
        [] as [&str; 0],
        "the printer never heard of it"
    );
    assert_eq!(house.printer.most_transfers(), 1);
}

/// 20 files of the service are on the stick, and one of somebody else.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn old_copies_make_room_and_nobody_elses() {
    let name = |number: u32| format!("old-{number:02}.gcode.3mf");
    let house = House::with(Plan {
        files: vec!["knurled-knob"],
        more: |store| {
            let copied = (1..=20).map(|number| Copied {
                name: format!("old-{number:02}.gcode.3mf"),
                fingerprint: format!("{number:016x}"),
                size: 3,
            });
            let known = OnStick {
                copied: copied.collect(),
                videos: Some(Vec::new()),
                ..OnStick::default()
            };
            store.keep_on_stick(&known).expect("written");
        },
        ..Plan::default()
    })
    .await;
    for number in 1..=20 {
        house.printer.put_on_stick(&name(number), b"old");
    }
    house.printer.put_on_stick("holiday.jpg", b"not ours");
    let phone = house.phone();
    let (mut page, ..) = begin(&phone).await;
    page.until("the print", |view| {
        view.job.is_some() && view.doing.is_empty()
    })
    .await;
    let stick = house.printer.stick();
    assert_eq!(stick.len(), 21, "{stick:?}");
    assert_eq!(sizes(&house, &name(1)), None);
    assert_eq!(sizes(&house, &name(2)), Some(3));
    assert_eq!(sizes(&house, "holiday.jpg"), Some(8));
    house
        .until("the list", |house| {
            let known = house.store.on_stick().ok().flatten();
            known.is_some_and(|known| {
                known.copied.len() == 20
                    && known
                        .copied
                        .last()
                        .is_some_and(|last| last.name.starts_with("knurled"))
            })
        })
        .await;
}

/// The file is deleted while something else is being copied, and the printer is off the next time.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_deletion_waits_until_the_stick_is_free() {
    let mut house = House::with(Plan {
        files: vec!["cable-clip", "knurled-knob"],
        factor: Some(20),
        more: |store| {
            let files = store.files().expect("the files");
            let clip = &files.last().expect("two files").sliced;
            let known = OnStick {
                copied: vec![Copied {
                    name: clip.on_stick.clone(),
                    fingerprint: clip.id.0.trim_end_matches("-1").to_owned(),
                    size: clip.size,
                }],
                ..OnStick::default()
            };
            store.keep_on_stick(&known).expect("written");
        },
        ..Plan::default()
    })
    .await;
    let clip = sample("cable-clip");
    house.printer.put_on_stick(clip.name, &clip.content);
    house
        .printer
        .habits(|habits| habits.transfer_rate = Some(2_000_000));
    let phone = house.phone();
    let (mut page, _, knob) = begin(&phone).await;
    page.until("a part of the file", |view| {
        matches!(&view.screen, Screen::GettingReady { copied: Some(copied), .. } if copied.done > 0)
    })
    .await;
    let old = phone.files().await.pop().expect("two files");
    assert_eq!(old.name, "cable-clip");
    let path = format!("/app/files/{}", old.id.0);
    assert_eq!(phone.change("DELETE", &path, b"").await.status, 200);
    assert_eq!(phone.get(&path).await.status, 404);
    assert!(sizes(&house, clip.name).is_some(), "the copy goes first");
    house
        .until("the deletion", |house| sizes(house, clip.name).is_none())
        .await;
    assert_eq!(house.printer.most_transfers(), 1);
    house.printer.habits(|habits| habits.transfer_rate = None);

    // The file that is being printed stays there until the print is over.
    page.until("the print", |view| {
        view.doing.is_empty() && view.is_printing()
    })
    .await;
    let path = format!("/app/files/{}", knob.0);
    assert_eq!(phone.change("DELETE", &path, b"").await.status, 200);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(sizes(&house, "knurled-knob.gcode.3mf").is_some());

    // Also when the printer comes back, before it has said that it still prints.
    house.printer.switch_off();
    page.until("no answer", |view| !view.answers()).await;
    house.printer.switch_on();
    page.until("the print again", View::is_printing).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(sizes(&house, "knurled-knob.gcode.3mf").is_some());

    // The service forgets nothing of that when it starts again, nor while the printer is off.
    house.stop().await;
    house.printer.switch_off();
    house.printer.go_to(pretend::Scene::Ready);
    house.start().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    house.printer.switch_on();
    house
        .until("a clean stick", |house| house.printer.stick().is_empty())
        .await;
}
