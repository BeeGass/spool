//! The port for the camera, watched with ffmpeg.

use std::process::Stdio;
use std::time::{Duration, SystemTime};

use pretend::{Pretend, Scene};
use spool_core::view::Do;
use tokio::process::Command;
use tokio::time::{sleep, timeout};

use crate::clients::{Mqtt, PATIENCE, ffmpeg, printer};

const WIDTH: usize = 1280;
const HEIGHT: usize = 720;

/// The printer has signed its certificate itself. ffmpeg has to be told that this is fine since version 8.
/// Earlier ones never ask, and do not know the option.
async fn trusting() -> &'static [&'static str] {
    let help = Command::new(ffmpeg())
        .args(["-loglevel", "error", "-h", "demuxer=rtsp"])
        .stdin(Stdio::null())
        .output()
        .await
        .expect("ffmpeg is there");
    if String::from_utf8_lossy(&help.stdout).contains(" -tls_verify ") {
        &["-tls_verify", "0"]
    } else {
        &[]
    }
}

/// So many pictures in shades of grey, or the reason why there are none.
async fn watch(printer: &Pretend, code: &str, pictures: usize) -> Result<Vec<u8>, String> {
    let port = printer.ports().camera;
    let address = format!("rtsps://bblp:{code}@127.0.0.1:{port}/streaming/live/1");
    let run = Command::new(ffmpeg())
        .args(["-loglevel", "error"])
        .args(trusting().await)
        .args(["-rtsp_transport", "tcp", "-i", &address])
        .args(["-frames:v", &pictures.to_string()])
        .args(["-f", "rawvideo", "-pix_fmt", "gray", "pipe:1"])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = timeout(PATIENCE, run).await.expect("it ends in time");
    let output = output.expect("ffmpeg is there");
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// From 0 for black to 255 for white.
fn brightness(picture: &[u8]) -> u64 {
    let sum: u64 = picture.iter().map(|&point| u64::from(point)).sum();
    sum / picture.len() as u64
}

#[tokio::test]
async fn the_camera_shows_a_moving_picture() {
    let printer = printer(|options| options.scene = Scene::Printing).await;
    let film = watch(&printer, "12345678", 30).await.expect("pictures");
    let pictures: Vec<&[u8]> = film.chunks(WIDTH * HEIGHT).collect();
    assert_eq!((pictures.len(), pictures[29].len()), (30, WIDTH * HEIGHT));
    // The head has moved in more than a second.
    let changed = pictures[0]
        .iter()
        .zip(pictures[29])
        .filter(|(before, after)| before.abs_diff(**after) > 30)
        .count();
    assert!(changed > 1000, "{changed} points");
    // The access code itself is never sent on this way.
    assert_eq!(printer.passwords(), 0);
}

#[tokio::test]
async fn it_is_darker_without_the_light() {
    let with = async {
        let printer = printer(|_| {}).await;
        brightness(&watch(&printer, "12345678", 1).await.expect("a picture"))
    };
    let without = async {
        let printer = printer(|_| {}).await;
        let mut line = Mqtt::new(&printer).await;
        line.everything().await;
        line.press(Do::Light { on: false }).await;
        line.shows(|facts| facts.light == Some(false)).await;
        brightness(&watch(&printer, "12345678", 1).await.expect("a picture"))
    };
    let (with, without) = tokio::join!(with, without);
    assert!(without * 3 < with * 2, "{without} and {with}");
}

/// Whoever measures how late a picture arrives has to know when it was sent.
#[tokio::test]
async fn it_says_when_it_began_to_show_something_else() {
    let printer = printer(|_| {}).await;
    let mut line = Mqtt::new(&printer).await;
    line.everything().await;
    assert_eq!(printer.picture_changed(), None);
    let before = SystemTime::now();
    let changes = async {
        // The first switch can come before anybody watches.
        let mut on = true;
        while printer.picture_changed().is_none() {
            on = !on;
            line.press(Do::Light { on }).await;
            sleep(Duration::from_secs(2)).await;
        }
    };
    tokio::select! {
        film = watch(&printer, "12345678", 1000) => {
            panic!("{:?} pictures, and nothing has changed", film.map(|film| film.len()))
        }
        () = changes => {}
    }
    let changed = printer.picture_changed().expect("a time");
    assert!(changed > before && changed <= SystemTime::now());
}

#[tokio::test]
async fn nobody_sees_anything_with_a_wrong_code_or_without_liveview() {
    let printer = printer(|_| {}).await;
    let refused = watch(&printer, "87654321", 1).await.expect_err("nothing");
    assert!(refused.contains("401"), "{refused}");
    printer.habits(|habits| habits.liveview = false);
    assert!(watch(&printer, "12345678", 1).await.is_err());
}
