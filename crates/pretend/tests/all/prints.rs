//! Prints from the file on the stick to the video of them, much faster than on a real printer.

use pretend::samples::{self, Sample};
use pretend::{Scene, Spool};
use spool_core::command::Start;
use spool_core::facts::Phase;
use spool_core::view::{Do, Side, Source, Speed, Stick};
use tokio::time::{Duration, sleep, timeout};

use crate::clients::{Ftp, Mqtt, PATIENCE, printer};

const KNOB: &str = "knurled-knob.gcode.3mf";

fn knob() -> Sample {
    let mut samples = samples::all().into_iter();
    samples
        .find(|sample| sample.name == KNOB)
        .expect("a knob among the samples")
}

/// Starts the knob with the black spool, as the service does it.
async fn start(line: &mut Mqtt) {
    let start = Start {
        stick_name: KNOB,
        name: "knurled-knob",
        plate: 1,
        spools: &[Some(Source::Slot(1))],
        level_bed: true,
        flow_test: false,
        timelapse: true,
    };
    let number = line.line(|counter| counter.start(&start)).await;
    assert_eq!(line.reply(number).await["result"], "success");
}

/// Adds a value if it is another one than the last.
fn note<T: PartialEq>(list: &mut Vec<T>, value: Option<T>) {
    if value.is_some() && list.last() != value.as_ref() {
        list.extend(value);
    }
}

/// Somebody who looks at an example does not want to wait for half an hour.
#[tokio::test]
async fn half_an_hour_can_pass_at_once() {
    let printer = printer(|options| {
        options.scene = Scene::Printing;
        options.speed = 0;
    })
    .await;
    let mut line = Mqtt::new(&printer).await;
    line.everything().await;
    line.shows(|facts| (facts.layer, facts.left) == (Some(431), Some(27)))
        .await;
    printer.pass(20.0 * 60.0);
    let facts = line.shows(|facts| facts.left == Some(7)).await;
    assert_eq!(facts.phase, Some(Phase::Running));
    printer.pass(10.0 * 60.0);
    let facts = line
        .shows(|facts| facts.phase == Some(Phase::Finished))
        .await;
    assert_eq!((facts.left, facts.layer), (Some(0), Some(500)));
}

#[tokio::test]
async fn a_print_goes_from_the_file_to_the_video() {
    let printer = printer(|options| options.speed = 1200).await;
    let mut client = Ftp::new(&printer).await;
    let answer = client.store(KNOB, &knob().content).await;
    assert!(answer.starts_with("226"), "{answer}");
    let mut line = Mqtt::new(&printer).await;
    line.everything().await;
    start(&mut line).await;

    let (mut phases, mut stages) = (Vec::new(), Vec::new());
    let (mut layers, mut percents, mut left) = (Vec::new(), Vec::new(), Vec::new());
    line.shows(|facts| {
        note(&mut phases, facts.phase);
        note(&mut stages, facts.stage);
        note(&mut layers, facts.layer);
        note(&mut percents, facts.percent);
        note(&mut left, facts.left);
        facts.phase == Some(Phase::Finished)
    })
    .await;
    let expected = [
        Phase::Idle,
        Phase::Preparing,
        Phase::Running,
        Phase::Finished,
    ];
    assert_eq!(phases, expected);
    // The order in which the maker's own sequence gets the printer ready, and how it ends.
    assert_eq!(
        stages,
        [
            -1, 29, 2, 13, 74, 11, 73, 4, 14, 54, 1, 3, 255, 51, 0, 66, -1
        ]
    );
    assert!(layers.len() > 10 && layers.is_sorted(), "{layers:?}");
    assert_eq!(layers.last(), Some(&72));
    assert!(percents.len() > 10 && percents.is_sorted(), "{percents:?}");
    assert_eq!(percents.last(), Some(&100));
    assert_eq!((left.iter().max(), left.last()), (Some(&36), Some(&0)));

    // 12 g of the black spool are used, and the bed gets cold.
    let facts = line
        .shows(|facts| facts.heat.bed.now.is_some_and(|bed| bed < 35))
        .await;
    let ams = facts.ams.expect("a filament box");
    let black = ams.slots[0].as_ref().expect("a black spool");
    assert_eq!(black.grams, Some(810));

    let video = async {
        while printer.stick().len() < 3 {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(PATIENCE, video).await.expect("a video in time");
    let names: Vec<String> = printer.stick().into_iter().map(|(name, _)| name).collect();
    let [file, small, video] = &names[..] else {
        panic!("{names:?}");
    };
    assert_eq!(file, KNOB);
    let title = video
        .strip_prefix("timelapse/")
        .and_then(|name| name.strip_suffix(".mp4"))
        .expect("a video");
    assert!(title.starts_with("video_20"), "{title}");
    assert_eq!(small, &format!("timelapse/thumbnail/{title}.jpg"));
    let film = client.fetch(&format!("RETR {video}")).await.content;
    assert_eq!(film.get(4..8), Some(&b"ftyp"[..]));
    let picture = client.fetch(&format!("RETR {small}")).await.content;
    assert!(picture.starts_with(&[0xFF, 0xD8, 0xFF]));
}

#[tokio::test]
async fn it_says_why_a_print_does_not_begin() {
    let printer = printer(|options| options.speed = 100).await;
    let mut line = Mqtt::new(&printer).await;
    line.everything().await;
    let failed = Some(Phase::Failed);
    let mut codes = Vec::new();
    for (stick, content) in [
        (Stick::Good, None),
        (Stick::Good, Some(&b"This is no sliced file."[..])),
        (Stick::None, None),
    ] {
        printer.go_to(Scene::Ready);
        line.shows(|facts| facts.phase == Some(Phase::Idle)).await;
        printer.habits(|habits| habits.stick = stick);
        if let Some(content) = content {
            printer.put_on_stick(KNOB, content);
        }
        start(&mut line).await;
        codes.extend(line.shows(|facts| facts.phase == failed).await.error);
    }
    assert_eq!(codes, ["0500 4002", "0500 4003", "0500 C010"]);
}

#[tokio::test]
async fn a_running_print_obeys() {
    let printer = printer(|options| options.scene = Scene::Parts).await;
    let mut line = Mqtt::new(&printer).await;
    line.everything().await;
    assert_eq!(line.try_to(Do::Skip { part: 219 }).await, Ok(()));
    line.shows(|facts| facts.skipped == [219]).await;
    assert!(line.try_to(Do::Skip { part: 7 }).await.is_err());
    let to = Speed::Ludicrous;
    assert_eq!(line.try_to(Do::Speed { to }).await, Ok(()));
    let facts = line.shows(|facts| facts.speed == Some(to)).await;
    // 26 minutes at the usual speed.
    assert_eq!(facts.left, Some(16));

    assert_eq!(line.try_to(Do::Pause).await, Ok(()));
    let facts = line.shows(|facts| facts.phase == Some(Phase::Paused)).await;
    assert_eq!(facts.error.as_deref(), Some("0300 8001"));
    assert!(line.try_to(Do::Pause).await.is_err());
    assert_eq!(line.try_to(Do::Resume).await, Ok(()));
    let facts = line
        .shows(|facts| facts.phase == Some(Phase::Running))
        .await;
    assert_eq!((facts.error, facts.stage), (None, Some(0)));

    assert_eq!(line.try_to(Do::Stop).await, Ok(()));
    let facts = line.shows(|facts| facts.phase == Some(Phase::Failed)).await;
    assert_eq!(facts.error.as_deref(), Some("0300 400C"));
    assert_eq!((facts.layer, facts.heat.bed.target), (Some(38), Some(0)));
    assert!(line.try_to(Do::Stop).await.is_err());
}

#[tokio::test]
async fn a_print_waits_for_a_new_spool_when_one_is_empty() {
    let printer = printer(|options| options.speed = 1200).await;
    let slot = Source::Slot(1);
    printer.put_in(slot, Spool::with_chip("PLA", "PLA Basic", "#161616", 3.0));
    printer.put_on_stick(KNOB, &knob().content);
    let mut line = Mqtt::new(&printer).await;
    line.everything().await;
    start(&mut line).await;
    let facts = line.shows(|facts| facts.phase == Some(Phase::Paused)).await;
    assert_eq!(facts.error.as_deref(), Some("0700 8011"));
    assert_eq!(facts.nozzles.get(Side::Left).holds, Some(slot));
    assert!(facts.ams.is_some_and(|ams| ams.slots[0].is_none()));
    let layer = facts.layer;
    let refused = line.try_to(Do::Resume).await;
    assert_eq!(refused, Err("there is no filament".into()));

    printer.put_in(slot, Spool::plain("PLA", "#161616"));
    assert_eq!(line.try_to(Do::Resume).await, Ok(()));
    let facts = line
        .shows(|facts| facts.phase == Some(Phase::Running))
        .await;
    // First the new filament has to come in.
    assert_eq!((facts.stage, facts.layer), (Some(4), layer));
    line.shows(|facts| facts.changing.is_some()).await;
    line.shows(|facts| facts.phase == Some(Phase::Finished))
        .await;
}
