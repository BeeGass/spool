//! Films made with ffmpeg: a short one that runs in a circle for the camera, and the video of a print.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use spool_core::facts::Phase;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::{Mutex, Notify, mpsc, watch};

use crate::Options;
use crate::chamber::{Scenery, View};
use crate::machine::Machine;
use crate::machine::job::Plan;
use crate::shared::Shared;

pub const WIDTH: usize = 1280;
pub const HEIGHT: usize = 720;

/// Pictures in a second. Each second begins with a whole one, all others only say what has moved.
pub const RATE: u32 = 25;

/// So many pictures, and it begins again.
const LENGTH: usize = 4 * RATE as usize;

/// The camera's picture is made anew when the print has grown by this share.
const GROWS: f64 = 50.0;

/// How often somebody looks whether the camera should show something else.
const LOOKS: Duration = Duration::from_millis(250);

/// The films that were made last. Making one takes a while, so printers that show the same share it.
static MADE: Mutex<VecDeque<Made>> = Mutex::const_new(VecDeque::new());

/// So many of them are kept.
const KEPT: usize = 4;

struct Made {
    photo: Option<PathBuf>,
    view: View,
    film: Arc<Film>,
}

/// A film in the form in which it is sent.
#[derive(Debug)]
pub struct Film {
    /// The settings that a player needs before the first picture.
    pub settings: [Bytes; 2],
    pub frames: Vec<Frame>,
}

#[derive(Debug, Default)]
pub struct Frame {
    /// It can be shown without the ones before it.
    pub is_whole: bool,
    pub parts: Vec<Bytes>,
}

/// Makes the film for the camera, but only while somebody watches.
pub struct Studio {
    film: watch::Sender<Option<Arc<Film>>>,
    viewers: AtomicUsize,
    arrived: Notify,
    /// When somebody who was watching got the first picture of another film.
    pub changed: watch::Sender<Option<SystemTime>>,
}

impl Default for Studio {
    fn default() -> Self {
        Self {
            film: watch::Sender::new(None),
            viewers: AtomicUsize::new(0),
            arrived: Notify::new(),
            changed: watch::Sender::new(None),
        }
    }
}

/// Somebody who watches, until this is dropped.
pub struct Viewer {
    pub shared: Arc<Shared>,
    pub film: watch::Receiver<Option<Arc<Film>>>,
}

impl Viewer {
    pub fn new(shared: Arc<Shared>) -> Self {
        let studio = &shared.studio;
        studio.viewers.fetch_add(1, Ordering::Relaxed);
        studio.arrived.notify_one();
        Self {
            film: studio.film.subscribe(),
            shared,
        }
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.shared.studio.viewers.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What the camera sees now.
fn view(machine: &Machine, has_photo: bool) -> View {
    let light = machine.light;
    let job = machine
        .job
        .as_ref()
        .filter(|job| !has_photo && job.done > 0.0);
    let Some(job) = job else {
        return View {
            print: None,
            colour: [0; 3],
            light,
            moves: false,
        };
    };
    let layers = f64::from(job.plan.course.layers().max(1));
    let grown = (f64::from(job.layer()) / layers * GROWS).ceil() / GROWS;
    let spool = job.spool(0).and_then(|source| machine.spool(source));
    View {
        print: Some((job.plan.shape.clone(), grown)),
        // Without a spool, the last one was blue: it is the one that runs out in the story.
        colour: spool.map_or([0x34, 0x68, 0xB2], |spool| visible(&spool.colour)),
        light,
        moves: machine.phase == Phase::Running && job.tasks.is_empty() && job.progress() < 1.0,
    }
}

/// The colour of a spool from the printer's own text, `161616FF`. Black is a little lighter, so that
/// something can be seen in a dark room.
fn visible(colour: &str) -> [u8; 3] {
    [0, 2, 4].map(|at| {
        colour
            .get(at..at + 2)
            .and_then(|part| u8::from_str_radix(part, 16).ok())
            .unwrap_or(0x80)
            .max(0x38)
    })
}

/// Makes the film that the camera would show now, and keeps it.
pub async fn prepare(shared: &Shared) -> io::Result<()> {
    let has_photo = shared.options.picture.is_some();
    let wanted = shared.look(|machine| view(machine, has_photo));
    film_of(&shared.options, &wanted).await.map(drop)
}

impl Studio {
    pub fn is_watched(&self) -> bool {
        self.viewers.load(Ordering::Relaxed) > 0
    }

    pub async fn run(shared: Arc<Shared>) {
        let studio = &shared.studio;
        let mut shown = None;
        loop {
            if !studio.is_watched() {
                studio.arrived.notified().await;
                continue;
            }
            let has_photo = shared.options.picture.is_some();
            let wanted = shared.look(|machine| view(machine, has_photo));
            if shown.as_ref() != Some(&wanted) {
                match film_of(&shared.options, &wanted).await {
                    Ok(film) => {
                        studio.film.send_replace(Some(film));
                    }
                    Err(error) => eprintln!("The camera has no picture: {error}"),
                }
                shown = Some(wanted);
            }
            tokio::time::sleep(LOOKS).await;
        }
    }
}

async fn film_of(options: &Options, view: &View) -> io::Result<Arc<Film>> {
    // Whoever wants the same film at the same time waits here until it is made.
    let mut made = MADE.lock().await;
    let known = made
        .iter()
        .find(|one| one.view == *view && one.photo == options.picture);
    if let Some(known) = known {
        return Ok(Arc::clone(&known.film));
    }
    let film = Arc::new(for_the_camera(options, view).await?);
    made.truncate(KEPT - 1);
    made.push_front(Made {
        photo: options.picture.clone(),
        view: view.clone(),
        film: Arc::clone(&film),
    });
    Ok(film)
}

async fn for_the_camera(options: &Options, view: &View) -> io::Result<Film> {
    let size = format!("{WIDTH}x{HEIGHT}");
    let rate = RATE.to_string();
    let mut command = Command::new(&options.ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error"]);
    let frames = match &options.picture {
        Some(photo) => {
            // The photo is a little larger than the picture and drifts in a circle.
            let light = if view.light {
                ""
            } else {
                ",eq=brightness=-0.32:contrast=0.6:saturation=0.3"
            };
            let filter = format!(
                "scale=1328:747:force_original_aspect_ratio=increase,\
                 crop={WIDTH}:{HEIGHT}:'24+20*sin(PI*t/2)':'13+10*cos(PI*t/2)'{light},format=yuv420p"
            );
            command
                .args(["-loop", "1", "-framerate", &rate, "-i"])
                .arg(photo)
                .args(["-frames:v", &LENGTH.to_string(), "-vf", &filter]);
            None
        }
        None => {
            command.args(["-f", "rawvideo", "-pix_fmt", "rgba", "-s", &size]);
            command.args(["-r", &rate, "-i", "pipe:0", "-pix_fmt", "yuv420p"]);
            let view = view.clone();
            Some(drawn(LENGTH, move || {
                let scenery = Scenery::new(&view, WIDTH, HEIGHT);
                move |n| scenery.frame(n as f64 / LENGTH as f64).pixels
            }))
        }
    };
    command.args(["-c:v", "libx264", "-preset", "ultrafast", "-crf", "25"]);
    command.args(["-profile:v", "baseline", "-g", &rate, "-keyint_min", &rate]);
    command.args(["-sc_threshold", "0", "-bf", "0"]);
    command.args([
        "-x264-params",
        "aud=1:repeat-headers=1",
        "-f",
        "h264",
        "pipe:1",
    ]);
    let stream = run(command, frames).await?;
    cut(&stream).ok_or_else(|| io::Error::other("ffmpeg made a film without pictures"))
}

type Pixels = Vec<[u8; 4]>;

/// Draws pictures one after the other on a few threads, while the first ones are used already. `prepare`
/// does what is the same for all of them.
fn drawn<Draw>(
    count: usize,
    prepare: impl FnOnce() -> Draw + Send + 'static,
) -> mpsc::Receiver<Pixels>
where
    Draw: Fn(usize) -> Pixels + Send + Sync + 'static,
{
    const AT_ONCE: usize = 4;
    let (sender, receiver) = mpsc::channel(AT_ONCE);
    tokio::task::spawn_blocking(move || {
        let draw = &prepare();
        for first in (0..count).step_by(AT_ONCE) {
            let pictures: Vec<Pixels> = std::thread::scope(|scope| {
                let threads: Vec<_> = (first..count.min(first + AT_ONCE))
                    .map(|n| scope.spawn(move || draw(n)))
                    .collect();
                threads
                    .into_iter()
                    .filter_map(|thread| thread.join().ok())
                    .collect()
            });
            for picture in pictures {
                if sender.blocking_send(picture).is_err() {
                    return;
                }
            }
        }
    });
    receiver
}

/// Runs ffmpeg and answers with what it writes.
async fn run(mut command: Command, frames: Option<mpsc::Receiver<Pixels>>) -> io::Result<Vec<u8>> {
    let input = if frames.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    let mut child = command
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdin = child.stdin.take();
    let write = async {
        if let (Some(mut stdin), Some(mut frames)) = (stdin, frames) {
            while let Some(picture) = frames.recv().await {
                // If ffmpeg has ended early, its own message says why.
                if stdin.write_all(picture.as_flattened()).await.is_err() {
                    return;
                }
            }
        }
    };
    let (mut stdout, mut stderr) = (child.stdout.take(), child.stderr.take());
    let (mut film, mut message) = (Vec::new(), String::new());
    let read = async {
        match &mut stdout {
            Some(stdout) => stdout.read_to_end(&mut film).await,
            None => Ok(0),
        }
    };
    let listen = async {
        match &mut stderr {
            Some(stderr) => stderr.read_to_string(&mut message).await,
            None => Ok(0),
        }
    };
    let ((), read, listen) = tokio::join!(write, read, listen);
    read.and(listen)?;
    if child.wait().await?.success() {
        Ok(film)
    } else {
        Err(io::Error::other(format!("ffmpeg: {}", message.trim())))
    }
}

/// Cuts the stream into pictures. A small mark stands before each of them.
fn cut(stream: &[u8]) -> Option<Film> {
    const MARK: u8 = 9;
    const WHOLE: u8 = 5;
    const NOTES: u8 = 6;
    const SETTINGS: [u8; 2] = [7, 8];
    let mut frames: Vec<Frame> = Vec::new();
    let mut settings = [None, None];
    for unit in units(stream) {
        let kind = unit.first()? & 0x1F;
        match kind {
            MARK => frames.push(Frame::default()),
            NOTES => {}
            _ => {
                let unit = Bytes::copy_from_slice(unit);
                if let Some(n) = SETTINGS.iter().position(|&known| known == kind) {
                    settings[n].get_or_insert(unit.clone());
                }
                let frame = frames.last_mut()?;
                frame.is_whole |= kind == WHOLE;
                frame.parts.push(unit);
            }
        }
    }
    let [first, second] = settings;
    frames.first().filter(|frame| frame.is_whole)?;
    Some(Film {
        settings: [first?, second?],
        frames,
    })
}

/// The units of a stream. A one after two or more zeros stands before each of them.
fn units(stream: &[u8]) -> Vec<&[u8]> {
    let next = |from: usize| {
        let at = stream[from..]
            .windows(3)
            .position(|bytes| bytes == [0, 0, 1]);
        at.map(|at| from + at)
    };
    let mut units = Vec::new();
    let mut start = next(0);
    while let Some(at) = start {
        let begin = at + 3;
        start = next(begin);
        let mut end = start.unwrap_or(stream.len());
        while end > begin && stream[end - 1] == 0 {
            end -= 1;
        }
        units.push(&stream[begin..end]);
    }
    units
}

/// The video of a print, and its small picture.
#[derive(Clone, Debug)]
pub struct Video {
    /// MP4.
    pub film: Vec<u8>,
    /// JPEG.
    pub picture: Vec<u8>,
}

/// The print grows from nothing, with three new pictures in each second.
pub async fn timelapse(ffmpeg: &Path, plan: Plan, seconds: u32) -> io::Result<Video> {
    const RATE: u32 = 3;
    let pictures = (RATE * seconds) as usize;
    let folder = tempfile::tempdir()?;
    let (video, picture) = (
        folder.path().join("video.mp4"),
        folder.path().join("small.jpg"),
    );
    let colour = match &plan.shape {
        crate::machine::job::Shape::Sample(name) => crate::samples::paint(name),
        crate::machine::job::Shape::Outlines(..) => None,
    };
    let frames = drawn(pictures, move || {
        move |n: usize| {
            let grown = (n + 1) as f64 / pictures as f64;
            let view = View {
                print: Some((plan.shape.clone(), grown)),
                colour: colour.unwrap_or([0x9A, 0x9F, 0xA3]),
                light: true,
                moves: true,
            };
            Scenery::new(&view, WIDTH / 2, HEIGHT / 2)
                .frame(grown)
                .pixels
        }
    });
    let mut command = Command::new(ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error", "-y"]);
    command.args(["-f", "rawvideo", "-pix_fmt", "rgba"]);
    command.args(["-s", &format!("{}x{}", WIDTH / 2, HEIGHT / 2)]);
    command.args(["-r", &RATE.to_string(), "-i", "pipe:0"]);
    command.args([
        "-map",
        "0:v",
        "-r",
        "24",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
    ]);
    command.args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"]);
    command.arg(&video);
    let last = format!("select=eq(n\\,{}),scale=320:-1", pictures.saturating_sub(1));
    command.args([
        "-map",
        "0:v",
        "-vf",
        &last,
        "-frames:v",
        "1",
        "-update",
        "1",
    ]);
    command.arg(&picture);
    run(command, Some(frames)).await?;
    let read = async |file: &Path| tokio::fs::read(file).await;
    Ok(Video {
        film: read(&video).await?,
        picture: read(&picture).await?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_is_cut_into_pictures() {
        let stream = [
            &[0, 0, 0, 1, 9, 16][..],
            &[0, 0, 0, 1, 0x67, 1, 2],
            &[0, 0, 0, 1, 0x68, 3],
            &[0, 0, 1, 0x65, 0, 3, 7],
            &[0, 0, 0, 1, 9, 48],
            &[0, 0, 1, 0x41, 5, 0, 0],
        ]
        .concat();
        let film = cut(&stream).expect("a film");
        assert_eq!(film.settings, [&[0x67, 1, 2][..], &[0x68, 3]]);
        assert_eq!(film.frames.len(), 2);
        assert!(film.frames[0].is_whole && !film.frames[1].is_whole);
        assert_eq!(film.frames[0].parts[2], &[0x65, 0, 3, 7][..]);
        assert_eq!(film.frames[1].parts, [&[0x41, 5][..]]);
        assert!(cut(&stream[13..]).is_none());
    }

    #[test]
    fn black_can_be_seen_in_the_dark() {
        assert_eq!(visible("161616FF"), [0x38; 3]);
        assert_eq!(visible("3468B2FF"), [0x38, 0x68, 0xB2]);
        assert_eq!(visible(""), [0x80; 3]);
    }
}
