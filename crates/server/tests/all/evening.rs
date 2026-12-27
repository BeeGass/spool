//! One print from the laptop to the video, the way an evening goes.

use std::time::Duration;

use spool_core::api::Upload;
use spool_core::history::What;
use spool_core::view::{Do, Origin, Screen, Source, Step, Timelapse, Wish};

use crate::house::{ADDRESS, House, Plan, sample};
use crate::messages::{Messages, Sent};

fn is_picture(jpeg: &[u8]) -> bool {
    jpeg.starts_with(b"\xFF\xD8") && jpeg.len() <= 200_000
}

/// What the page showed, one after the other and each only once.
fn titles<'a>(screens: impl Iterator<Item = &'a Screen>) -> Vec<&'static str> {
    let mut titles: Vec<_> = screens
        .map(|screen| match screen {
            Screen::NoAnswer { .. } => "no answer",
            Screen::Nothing => "nothing",
            Screen::GettingReady { step, .. } => match step {
                Step::Copying => "copying",
                Step::Heating | Step::Levelling | Step::FirstLayer => "getting ready",
            },
            Screen::Printing => "printing",
            Screen::Finished { .. } => "finished",
            Screen::Guard { .. }
            | Screen::RanOut { .. }
            | Screen::Paused { .. }
            | Screen::NeedsLook { .. }
            | Screen::Stopped { .. } => "something wrong",
        })
        .collect();
    titles.dedup();
    titles
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn from_the_laptop_to_the_video() {
    let mut messages = Messages::start().await;
    let house = House::with(Plan {
        speed: 600,
        factor: Some(10),
        ntfy: Some(messages.topic.clone()),
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut page = phone.open().await;
    page.until("nothing", |view| {
        view.screen == Screen::Nothing && view.heard.is_some()
    })
    .await;

    // The file comes from the laptop.
    let Upload { key, .. } = phone.get("/app/key").await.read();
    let clip = sample("cable-clip");
    assert_eq!(
        phone.slice(&key, clip.name, &clip.content).await.status,
        201
    );
    let view = page
        .until("the new file", |view| view.newest.is_some())
        .await;
    let file = view.newest.expect("a file");
    assert!(file.fresh && file.from == Origin::Laptop);

    // The bed is empty, and the clips are blue, which is in slot 3.
    let tick = Do::BedIsClear { yes: true };
    phone.press(0, tick).await.expect("nothing prints");
    let start = Do::Start {
        file: file.id.clone(),
        spools: vec![Source::Slot(3)],
        level_bed: true,
        flow_test: false,
        timelapse: true,
    };
    phone.press(0, start).await.expect("everything is ready");
    let view = page
        .until("printing", |view| view.screen == Screen::Printing)
        .await;
    let job = view.job.expect("a print");
    assert_eq!((job.name.as_str(), job.layers), ("cable-clip", Some(90)));

    // One of the six clips does not stick. And somebody wants to know when the others come off.
    let second = file.parts[1];
    phone
        .press(job.number, Do::Skip { part: second })
        .await
        .expect("there are five others");
    let wish = Do::TellMe {
        about: Wish::BedCool,
        on: true,
    };
    phone.press(job.number, wish).await.expect("it can be told");
    page.until("five clips and a wish", |view| {
        view.job.as_ref().is_some_and(|job| job.skipped == [second])
            && view.wishes == [Wish::BedCool]
    })
    .await;
    let view = page
        .until("the end", |view| {
            matches!(view.screen, Screen::Finished { .. })
        })
        .await;
    assert_eq!(
        titles(page.views.iter().map(|view| &view.screen)).as_slice(),
        [
            "nothing",
            "copying",
            "getting ready",
            "printing",
            "finished"
        ]
    );
    let ended = view.job.expect("a print").ended;

    // Two messages reach the phone. The one with the picture may take a little longer.
    let two = [messages.next().await, messages.next().await];
    let about = |title: &str| -> &Sent {
        let sent = two.iter().find(|sent| sent.header("title") == title);
        sent.unwrap_or_else(|| panic!("{title}: {two:#?}"))
    };
    let finished = about("cable-clip is finished");
    assert_eq!(finished.header("priority"), "3");
    assert_eq!(finished.header("click"), format!("{ADDRESS}/"));
    let text = finished.header("message");
    assert!(text.contains(" g. The bed is still "), "{text}");
    assert!(is_picture(&finished.body), "{} bytes", finished.body.len());
    assert_eq!(finished.raw("actions"), None);
    let cool = about("The bed is cool");
    assert_eq!(cool.header("priority"), "3");
    assert_eq!(cool.raw("filename"), None);
    assert_eq!(cool.body, "cable-clip comes off now.".as_bytes());
    let view = page
        .until("a cool bed", |view| {
            matches!(view.screen, Screen::Finished { cool: true, .. })
        })
        .await;
    assert_eq!(view.wishes, []);

    // The printer has written its video, and the service fetches it.
    page.until("the video", |view| view.revisions.timelapses > 0)
        .await;
    let videos: Vec<Timelapse> = phone.get("/app/timelapses").await.read();
    let [video] = videos.as_slice() else {
        panic!("{videos:#?}");
    };
    assert_eq!(video.title, "cable-clip");
    assert_eq!(
        (video.file.as_ref(), video.layers),
        (Some(&file.id), Some(90))
    );
    assert!(video.seconds.is_some_and(|seconds| seconds > 0));
    assert_eq!(Some(video.ended), ended);
    let path = format!("/app/timelapses/{}", video.name);
    let whole = phone.get(&path).await;
    assert_eq!((whole.status, whole.body.len() as u64), (200, video.size));
    let part = phone.with("Range", "bytes=0-99").get(&path).await;
    assert_eq!(
        (part.status, part.body.as_slice()),
        (206, &whole.body[..100])
    );
    let range = format!("bytes 0-99/{}", video.size);
    assert_eq!(part.header("content-range"), Some(range.as_str()));
    assert_eq!(part.header("content-type"), Some("video/mp4"));
    assert_eq!(&part.body[4..8], b"ftyp");
    let picture = phone.get(&format!("{path}/picture")).await;
    assert!(picture.status == 200 && is_picture(&picture.body));

    // Deleting it clears the printer's stick as well.
    let on_stick = |house: &House| {
        let stick = house.printer.stick();
        stick
            .iter()
            .filter(|(name, _)| name.starts_with("timelapse/"))
            .count()
    };
    assert_eq!(on_stick(&house), 2);
    assert_eq!(phone.change("DELETE", &path, b"").await.status, 200);
    for gone in [path.clone(), format!("{path}/picture")] {
        assert_eq!(phone.get(&gone).await.status, 404);
    }
    house
        .until("a stick without videos", |house| on_stick(house) == 0)
        .await;

    messages.is_quiet_for(Duration::from_millis(300)).await;
    let mut log = Vec::new();
    for event in house.events() {
        match event.what {
            What::Arrived { name, .. } => log.push(format!("{name} arrived")),
            What::BedClear => log.push("bed clear".into()),
            What::Started { number, .. } => log.push(format!("{number} started")),
            What::Printing { number, .. } => log.push(format!("{number} prints")),
            What::Skipped { number, part } => log.push(format!("{number} without part {part}")),
            What::Finished { number, .. } => log.push(format!("{number} finished")),
            other => assert!(matches!(other, What::SpoolPut { .. }), "{other:?}"),
        }
    }
    assert_eq!(
        log,
        [
            "cable-clip arrived",
            "bed clear",
            "1 started",
            "1 prints",
            "1 without part 2",
            "1 finished"
        ]
    );
}
