//! Single pictures: for the alerts, for the pages without a connection, and for a phone on mobile data. The
//! last one stays in memory.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use spool_core::time::{MINUTE, Moment, SECOND, Timestamp};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::select;
use tokio::sync::{Notify, watch};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::camera::{Camera, Frame, command};
use crate::clock::Clock;
use crate::keeper::Keeper;
use crate::trouble::Trouble;

/// A picture that is not older counts as new.
const FRESH: u64 = 8 * SECOND;
/// The live picture has a whole one at least so often, or else it is waited for.
const LAST_WHOLE: u64 = 2 * SECOND;

/// Whoever waits for a new picture gets the old one after this time.
const PATIENCE: Duration = Duration::from_secs(6);
/// An alert is worth more with its picture. The camera program may have to be started for it.
const PATIENCE_OF_ALERTS: Duration = Duration::from_secs(12);
/// How long the printer may take to send one.
const TO_ARRIVE: Duration = Duration::from_secs(20);
/// How long making the picture may take.
const TO_MAKE: Duration = Duration::from_secs(15);

/// During a print there is a new one at least this often.
const EVERY: u64 = 5 * MINUTE;
const LOOK_EVERY: u64 = 10 * SECOND;

/// The pauses after a try without a picture, in seconds.
const PAUSES: [u64; 4] = [5, 10, 30, 60];

/// A picture has at most this many bytes.
const LARGEST: usize = 200_000;

/// Width in pixels and strength of the compression, until the picture is small enough.
const TRIES: [(u16, u8); 5] = [(1280, 4), (1280, 8), (960, 8), (640, 10), (480, 16)];

#[derive(Debug)]
pub struct Photo {
    pub at: Timestamp,
    taken: Moment,
    pub jpeg: Bytes,
}

#[derive(Debug)]
pub struct Still {
    camera: Arc<Camera>,
    clock: Clock,
    ffmpeg: PathBuf,
    trouble: Trouble,
    wanted: Notify,
    last: watch::Sender<Last>,
}

#[derive(Clone, Debug, Default)]
struct Last {
    photo: Option<Arc<Photo>>,
    /// Counts the tries that brought nothing.
    failed: u64,
}

impl Still {
    pub fn new(camera: Arc<Camera>, clock: Clock, ffmpeg: PathBuf, trouble: Trouble) -> Arc<Self> {
        Arc::new(Self {
            camera,
            clock,
            ffmpeg,
            trouble,
            wanted: Notify::new(),
            last: watch::Sender::default(),
        })
    }

    pub fn last(&self) -> Option<Arc<Photo>> {
        self.last.borrow().photo.clone()
    }

    /// Somebody would like a picture. Whoever asks meanwhile gets the same one.
    pub fn want(&self) {
        self.wanted.notify_one();
    }

    /// A picture that is new, if there is one in time, or else the last one. For a phone that asks again
    /// and again, so the camera program keeps running in between.
    pub async fn fresh(&self) -> Option<Arc<Photo>> {
        let watching = self.camera.watch();
        self.renew(PATIENCE).await;
        drop(watching);
        self.last()
    }

    /// The present picture for an alert. An old one would tell a wrong story.
    pub async fn present(&self) -> Option<Arc<Photo>> {
        self.renew(PATIENCE_OF_ALERTS).await;
        self.last().filter(|photo| self.age(photo) <= 4 * FRESH)
    }

    fn age(&self, photo: &Photo) -> u64 {
        self.clock.now().up.since(photo.taken)
    }

    /// Comes back when the last picture is new, or a try has failed, or the patience is over.
    async fn renew(&self, patience: Duration) {
        let mut last = self.last.subscribe();
        let failed = last.borrow().failed;
        let is_new = |last: &Last| last.photo.as_ref().is_some_and(|p| self.age(p) <= FRESH);
        if is_new(&last.borrow()) {
            return;
        }
        self.want();
        let done = last.wait_for(|last| last.failed != failed || is_new(last));
        // However it ends, the last picture is what there is.
        drop(timeout(patience, done).await);
    }

    pub async fn run(self: Arc<Self>, keeper: Keeper, stop: CancellationToken) {
        let taking = async {
            let mut failed = 0;
            loop {
                select! {
                    () = self.wanted.notified() => {}
                    () = self.clock.sleep(LOOK_EVERY) => {
                        let old = self.last().is_none_or(|last| self.age(&last) >= EVERY);
                        if !old || !keeper.view().is_printing() {
                            continue;
                        }
                    }
                }
                if self.last().is_some_and(|last| self.age(&last) < LAST_WHOLE) {
                    continue;
                }
                if let Some(photo) = self.take().await {
                    failed = 0;
                    let at = photo.at;
                    self.last
                        .send_modify(|last| last.photo = Some(Arc::new(photo)));
                    keeper
                        .tell(move |console, _| console.took_picture(at))
                        .await;
                } else {
                    self.last.send_modify(|last| last.failed += 1);
                    self.clock.sleep(PAUSES[failed] * SECOND).await;
                    failed = (failed + 1).min(PAUSES.len() - 1);
                }
            }
        };
        select! {
            () = stop.cancelled() => {}
            () = taking => {}
        }
    }

    async fn take(&self) -> Option<Photo> {
        let glance = self.camera.glance();
        let frame = timeout(TO_ARRIVE, self.camera.frame(LAST_WHOLE)).await;
        drop(glance);
        let Frame {
            beginning,
            picture,
            at,
        } = frame.ok()??;
        let from = ["-f", "mp4", "-i", "pipe:0"].map(OsStr::new);
        let jpeg = self.small_enough(&from, &[beginning, picture]).await?;
        Some(Photo {
            at: at.wall,
            taken: at.up,
            jpeg,
        })
    }

    /// The end of a video on the server, for the list of the videos: the finished part on the bed.
    pub async fn of_video(&self, video: &Path) -> Option<Bytes> {
        let [last, second, input] = ["-sseof", "-1", "-i"].map(OsStr::new);
        let video = video.as_os_str();
        let picture = self.small_enough(&[last, second, input, video], &[]).await;
        match picture {
            Some(picture) => Some(picture),
            // It may be shorter than a second.
            None => self.small_enough(&[input, video], &[]).await,
        }
    }

    /// A JPEG that is not too large. `from` says where the video is, and `video` is written to the program.
    async fn small_enough(&self, from: &[&OsStr], video: &[Bytes]) -> Option<Bytes> {
        for size in TRIES {
            match timeout(TO_MAKE, self.jpeg(from, video, size)).await {
                Ok(Ok(jpeg)) if jpeg.len() > LARGEST => {}
                Ok(Ok(jpeg)) => {
                    self.trouble.over("making a picture");
                    // If nothing came out, it would not with other numbers either.
                    return (!jpeg.is_empty()).then(|| jpeg.into());
                }
                Ok(Err(error)) => {
                    self.trouble.say("making a picture", error);
                    return None;
                }
                Err(_) => {
                    self.trouble.say("making a picture", "it took too long");
                    return None;
                }
            }
        }
        None
    }

    /// One run of `ffmpeg`.
    async fn jpeg(
        &self,
        from: &[&OsStr],
        video: &[Bytes],
        (width, strength): (u16, u8),
    ) -> io::Result<Vec<u8>> {
        /// More would be too large anyway.
        const MOST: u64 = 8 * 1024 * 1024;
        let smaller = format!("scale='min({width},iw)':-2");
        let mut child = command(&self.ffmpeg)
            // One picture does not get faster with more threads, but each of them takes memory.
            .args(["-hide_banner", "-loglevel", "quiet", "-threads", "1"])
            .args(from)
            .args(["-an", "-frames:v", "1", "-vf", &smaller])
            .args(["-c:v", "mjpeg", "-q:v", &strength.to_string()])
            .args(["-threads", "1", "-f", "image2pipe", "pipe:1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let feed = async {
            if let Some(mut input) = input {
                for piece in video {
                    // It may have seen enough before the end.
                    if input.write_all(piece).await.is_err() {
                        break;
                    }
                }
            }
        };
        let read = async {
            let mut jpeg = Vec::new();
            if let Some(output) = output {
                output.take(MOST).read_to_end(&mut jpeg).await?;
            }
            Ok(jpeg)
        };
        let ((), jpeg) = tokio::join!(feed, read);
        child.wait().await?;
        jpeg
    }
}
