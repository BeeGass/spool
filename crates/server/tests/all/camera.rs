//! The live picture and single ones, from the pretended camera through `go2rtc` and `ffmpeg`.

use std::time::{Duration, Instant};

use futures_util::StreamExt;
use spool_core::api::Stream;
use spool_core::time::Timestamp;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

use crate::house::{House, PATIENCE, Plan};
use crate::phone::Phone;

/// A phone with the picture open.
struct Watcher(WebSocketStream<TcpStream>);

enum Shown {
    Said(Stream),
    /// Four letters that say what it is, and how long it is.
    Piece([u8; 4], usize),
}

impl Watcher {
    async fn new(phone: &Phone) -> Self {
        Self(phone.talk("/app/camera").await.expect("the picture opens"))
    }

    async fn next(&mut self) -> Shown {
        let next = timeout(PATIENCE, self.0.next()).await;
        match next.expect("something in time") {
            Some(Ok(Message::Text(text))) => {
                Shown::Said(serde_json::from_str(&text).expect("a word about the stream"))
            }
            Some(Ok(Message::Binary(piece))) => {
                let kind = piece[4..8].try_into().expect("four letters");
                Shown::Piece(kind, piece.len())
            }
            other => panic!("the picture has ended: {other:?}"),
        }
    }

    /// Waits until the pictures begin, and takes the first ones.
    async fn sees_pictures(&mut self) {
        let kind = loop {
            match self.next().await {
                Shown::Said(Stream::Starts { kind }) => break kind,
                // Pictures of the stream before, or none yet.
                Shown::Said(Stream::Nothing) | Shown::Piece(..) => {}
            }
        };
        assert!(kind.starts_with("video/mp4; codecs=\"avc1."), "{kind}");
        let Shown::Piece(beginning, _) = self.next().await else {
            panic!("the beginning is missing");
        };
        assert_eq!(&beginning, b"ftyp");
        for _ in 0..3 {
            let Shown::Piece(picture, size) = self.next().await else {
                panic!("no picture came");
            };
            assert_eq!(&picture, b"moof");
            assert!(size > 100, "{size}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn everybody_sees_the_picture_and_the_last_one_stays() {
    let house = House::new().await;
    let phone = house.phone();
    let mut page = phone.open().await;
    page.until("the printer", |view| view.heard.is_some()).await;
    let nothing = phone.get("/app/still").await;
    assert_eq!((nothing.status, nothing.body.len()), (204, 0));
    assert_eq!(nothing.header("cache-control"), Some("no-store"));

    let mut first = Watcher::new(&phone).await;
    first.sees_pictures().await;
    // Whoever comes later does not wait for the camera.
    let opened = Instant::now();
    let mut second = Watcher::new(&phone).await;
    second.sees_pictures().await;
    assert!(
        opened.elapsed() < Duration::from_secs(1),
        "{:?}",
        opened.elapsed()
    );
    drop(second);

    // Three pages ask at the same time, and get the same picture.
    let ask = || phone.get("/app/still?fresh=1");
    let (one, two, three) = tokio::join!(ask(), ask(), ask());
    assert_eq!(one.status, 200);
    assert_eq!(one.header("content-type"), Some("image/jpeg"));
    assert_eq!(one.header("cache-control"), Some("no-store"));
    assert!(one.body.starts_with(b"\xFF\xD8") && one.body.len() <= 200_000);
    let taken = one.header("x-taken").expect("a time");
    for other in [&two, &three, &phone.get("/app/still").await] {
        assert_eq!(other.header("x-taken"), Some(taken));
        assert_eq!(other.body, one.body);
    }
    let at: i64 = taken.parse().expect("milliseconds");
    let view = page.until("the picture", |view| view.still.is_some()).await;
    assert_eq!(view.still, Some(Timestamp(at)));
    let keep = |at: i64| {
        let phone = &phone;
        async move {
            let answer = phone.get(&format!("/app/still?at={at}")).await;
            answer.header("cache-control").map(str::to_owned)
        }
    };
    let forever = keep(at).await.expect("a word about keeping it");
    assert!(
        forever.starts_with("private") && forever.ends_with("immutable"),
        "{forever}"
    );
    assert_eq!(keep(at - 1).await.as_deref(), Some("no-store"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_picture_that_ends_begins_again_by_itself() {
    let house = House::with(Plan {
        factor: Some(20),
        ..Plan::default()
    })
    .await;
    let phone = house.phone();
    let mut watcher = Watcher::new(&phone).await;
    watcher.sees_pictures().await;
    house.printer.switch_off();
    while !matches!(watcher.next().await, Shown::Said(Stream::Nothing)) {}
    house.printer.switch_on();
    watcher.sees_pictures().await;

    // Nobody is left, so the camera program ends, and nothing of the access code is left behind.
    assert!(house.printer.is_watched());
    assert!(!house.run().join("camera.json").exists());
    drop(watcher);
    house
        .until("the end of the program", |house| {
            !house.printer.is_watched()
        })
        .await;
    let left = ["camera", "camera.json"].map(|name| house.run().join(name).exists());
    assert_eq!(left, [false, false]);
}
