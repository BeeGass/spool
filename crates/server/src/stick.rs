//! What goes to the printer's stick and comes from it. One transfer at a time, because the printer serves
//! one client at a time, and a file that somebody wants to print goes first.

use std::collections::VecDeque;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use spool_core::sliced;
use spool_core::time::{MINUTE, Moment, SECOND};
use spool_core::view::{self, FileId, Sliced, Timelapse, View};
use tokio::fs::File;
use tokio::select;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::clock::Clock;
use crate::desk::Desk;
use crate::door::Door;
use crate::ftps::{Error, Files, Listed};
use crate::keeper::Keeper;
use crate::mp4;
use crate::reel::{self, Reel};
use crate::shelf::Shelf;
use crate::still::Still;
use crate::store::{self, Copied, Film, OnStick, Store};
use crate::trouble::Trouble;

/// So many of the files that the service has copied stay on the stick.
const MOST_COPIES: usize = 20;

const VIDEOS: &str = "/timelapse";
const PICTURES: &str = "/timelapse/thumbnail";

/// The printer needs a while until the video of a print is written. Then it is looked for less and less
/// often, for a day.
const FIRST_LOOK: u64 = 20 * SECOND;
const NEXT_LOOK: (u64, u64) = (MINUTE, 30 * MINUTE);
const NO_VIDEO: u64 = 24 * 60 * MINUTE;
/// A video that has not grown within this time is complete.
const GROWS: u64 = 5 * SECOND;

/// After a transfer that did not work, everything that can wait does so for a while.
const REST: u64 = MINUTE;

/// How far a copy is, is told so often.
const TELL_EVERY: Duration = Duration::from_millis(200);

/// The printer may still be busy with the connection before.
const TRIES: u32 = 3;
const BETWEEN_TRIES: Duration = Duration::from_millis(700);

/// For finding out whether the stick can be written to.
const TEST: &str = "/spool-test.txt";
const TEST_CONTENT: &[u8] = b"This file can be deleted.\r\n";

enum Job {
    Copy { number: u64, file: FileId },
    StopCopying,
    Film(Film),
    RemoveCopy { name: String, fingerprint: String },
    RemoveVideo(String),
    Test,
}

/// How the others ask for a transfer.
#[derive(Clone, Debug)]
pub struct Stick(mpsc::UnboundedSender<Job>);

/// The other end of a `Stick`.
pub struct Jobs(mpsc::UnboundedReceiver<Job>);

pub struct Task {
    /// The port for files.
    pub port: u16,
    pub door: Door,
    pub keeper: Keeper,
    pub clock: Clock,
    pub store: Store,
    pub desk: Arc<Desk>,
    pub shelf: Arc<Shelf>,
    pub reel: Arc<Reel>,
    pub still: Arc<Still>,
    pub trouble: Trouble,
    /// Whether the printer has let the service in.
    pub is_in: watch::Receiver<bool>,
    pub known: OnStick,
}

struct Work {
    task: Task,
    jobs: mpsc::UnboundedReceiver<Job>,
    to_do: ToDo,
    /// Before that nothing is done that can wait.
    rests_until: Moment,
    /// When to look for the video of a print, and what was seen the last time.
    look_at: Moment,
    seen: Option<Listed>,
}

/// What was asked for and is not done yet. The rest stands in `OnStick`, because it outlives a restart.
#[derive(Default)]
struct ToDo {
    copies: VecDeque<(u64, FileId)>,
    test: bool,
    /// Came while a transfer was running.
    later: Vec<Job>,
}

/// How a copy has ended.
enum End {
    Done,
    /// Somebody has changed their mind.
    Stopped,
    /// After so many bytes.
    Broke(u64),
}

impl Stick {
    pub fn new() -> (Self, Jobs) {
        let (stick, jobs) = mpsc::unbounded_channel();
        (Self(stick), Jobs(jobs))
    }

    /// Copies a file for a print, and tells the console how it goes.
    pub fn copy(&self, number: u64, file: FileId) {
        self.add(Job::Copy { number, file });
    }

    pub fn stop_copying(&self) {
        self.add(Job::StopCopying);
    }

    /// Fetches the video of a print that is over.
    pub fn film(&self, film: Film) {
        self.add(Job::Film(film));
    }

    /// Deletes a file, if the service has copied it. If the printer is off, that happens once it is back.
    pub fn remove_copy(&self, name: &str, fingerprint: &str) {
        self.add(Job::RemoveCopy {
            name: name.to_owned(),
            fingerprint: fingerprint.to_owned(),
        });
    }

    pub fn remove_video(&self, name: &str) {
        self.add(Job::RemoveVideo(name.to_owned()));
    }

    /// Writes a small file, looks for it, and deletes it.
    pub fn test(&self) {
        self.add(Job::Test);
    }

    fn add(&self, job: Job) {
        // The other side only goes away when the service ends.
        self.0.send(job).unwrap_or_default();
    }
}

impl Task {
    pub async fn run(self, jobs: Jobs, stop: CancellationToken) {
        let mut work = Work {
            task: self,
            jobs: jobs.0,
            to_do: ToDo::default(),
            rests_until: Moment::default(),
            look_at: Moment::default(),
            seen: None,
        };
        loop {
            select! {
                () = stop.cancelled() => return,
                () = work.step() => {}
            }
        }
    }

    /// Opens a connection. The printer may need a moment after the one before.
    async fn open(&self) -> Result<Files, Error> {
        let printer = self.door.now().ok_or(Error::Unknown)?;
        let address = self.door.address(Some(&printer)).ok_or(Error::Unknown)?;
        let address = SocketAddr::new(address, self.port);
        let mut tries = 1;
        loop {
            match Files::open(address, &printer).await {
                // 421 says that somebody else is still there.
                Err(Error::Broke(_) | Error::TooLong | Error::No(421, _)) if tries < TRIES => {
                    tries += 1;
                    tokio::time::sleep(BETWEEN_TRIES).await;
                }
                files => return files,
            }
        }
    }
}

impl ToDo {
    /// Takes in what comes while a transfer is running.
    fn meanwhile(&mut self, job: Job) {
        match job {
            Job::Copy { number, file } => self.copies.push_back((number, file)),
            // The one that runs is stopped by whoever runs it.
            Job::StopCopying => self.copies.clear(),
            Job::Test => self.test = true,
            Job::Film(_) | Job::RemoveCopy { .. } | Job::RemoveVideo(_) => self.later.push(job),
        }
    }
}

impl Work {
    /// Does whatever comes first now, or waits until there is something to do.
    async fn step(&mut self) {
        for job in std::mem::take(&mut self.to_do.later) {
            self.take(job);
        }
        while let Ok(job) = self.jobs.try_recv() {
            self.take(job);
        }
        if let Some((number, file)) = self.to_do.copies.pop_front() {
            return self.copy(number, &file).await;
        }
        let now = self.task.clock.now().up;
        let ready = *self.task.is_in.borrow_and_update();
        if ready && self.to_do.test {
            self.to_do.test = false;
            return self.try_out().await;
        }
        let view = self.task.keeper.view();
        if ready
            && view.answers()
            && now >= self.rests_until
            && let Some(done) = self.do_what_can_wait(now, &view).await
        {
            if let Err(error) = done {
                self.rest(&error);
            }
            return;
        }
        let next = if self.task.known.films.is_empty() {
            MINUTE
        } else {
            self.look_at.since(now).clamp(SECOND, MINUTE)
        };
        let before = holds_up(&view);
        select! {
            Some(job) = self.jobs.recv() => self.take(job),
            Ok(()) = self.task.is_in.changed() => {}
            () = self.task.keeper.until(|view| holds_up(view) != before) => {}
            () = self.task.clock.sleep(next) => {}
        }
    }

    fn take(&mut self, job: Job) {
        match job {
            Job::Film(film) => {
                self.look_at = self.task.clock.now().up.plus(FIRST_LOOK);
                self.seen = None;
                self.change(|known| known.films.push(film));
            }
            Job::RemoveCopy { name, fingerprint } => self.change(|known| {
                // A file with this name that somebody else has put there is none of our business.
                let ours = |copy: &Copied| copy.name == name && copy.fingerprint == fingerprint;
                if known.copied.iter().any(ours) {
                    known.remove.push(format!("/{name}"));
                }
            }),
            Job::RemoveVideo(name) => self.change(|known| {
                known.remove.push(format!("{VIDEOS}/{name}"));
                known
                    .remove
                    .push(format!("{PICTURES}/{}", picture_of(&name)));
            }),
            job => self.to_do.meanwhile(job),
        }
    }

    /// `None` when there is nothing to do.
    async fn do_what_can_wait(&mut self, now: Moment, view: &View) -> Option<Result<(), Error>> {
        // The printer reads a print from the stick until it is over.
        let print = unfinished(view);
        let needed = print.map(|print| self.printed_from(print));
        let removable = |path: &&String| needed.as_ref() != Some(*path);
        let path = self.task.known.remove.iter().find(removable).cloned();
        if let Some(path) = path {
            return Some(self.remove(&path).await);
        }
        let waits = !self.task.known.films.is_empty();
        if waits && now >= self.look_at {
            return Some(self.fetch_video(now).await);
        }
        if !waits && self.task.known.videos.is_none() && print.is_none() {
            return Some(self.look().await);
        }
        None
    }

    /// The path of the file of a print.
    fn printed_from(&self, job: &view::Job) -> String {
        let file = job.file.as_ref().and_then(|file| self.task.shelf.get(file));
        let name = match file {
            Some(file) => file.sliced.on_stick.clone(),
            None => sliced::on_stick(&job.name),
        };
        format!("/{name}")
    }

    fn change(&mut self, change: impl FnOnce(&mut OnStick)) {
        let mut known = self.task.known.clone();
        change(&mut known);
        if known != self.task.known {
            self.task.known.clone_from(&known);
            self.task.desk.write("the list of the stick", move |store| {
                store.keep_on_stick(&known)
            });
        }
    }

    /// Something that can wait did not work, so it waits.
    fn rest(&mut self, error: &Error) {
        self.rests_until = self.task.clock.now().up.plus(REST);
        self.complain(error);
    }

    fn complain(&self, error: &Error) {
        // A printer that has been switched off is no trouble.
        if !matches!(error, Error::Broke(_) | Error::TooLong | Error::Unknown) {
            self.task.trouble.say("the stick", error);
        }
    }

    async fn copy(&mut self, number: u64, id: &FileId) {
        let end = match self.task.shelf.get(id) {
            Some(file) => self.copy_to_stick(number, &file.sliced).await,
            None => End::Broke(0),
        };
        let keeper = &self.task.keeper;
        match end {
            End::Done => {
                keeper
                    .tell(move |console, now| console.copied(now, number))
                    .await;
            }
            End::Stopped => {}
            End::Broke(done) => {
                keeper
                    .tell(move |console, now| console.copy_broke(now, number, done))
                    .await;
            }
        }
    }

    async fn copy_to_stick(&mut self, number: u64, file: &Sliced) -> End {
        let path = format!("/{}", file.on_stick);
        let done = AtomicU64::new(0);
        match self.try_to_copy(number, file, &path, &done).await {
            Ok(true) => End::Done,
            Ok(false) => {
                self.throw_away(path);
                End::Stopped
            }
            Err(Error::Incomplete(arrived)) => {
                self.throw_away(path);
                End::Broke(arrived.min(file.size))
            }
            Err(error) => {
                self.complain(&error);
                let sent = done.into_inner();
                // A refused copy or a failure before the first write can leave somebody else's file here.
                if matches!(error, Error::No(..)) || sent == 0 {
                    return End::Broke(0);
                }
                self.throw_away(path);
                End::Broke(sent.min(file.size))
            }
        }
    }

    /// Says no when somebody has stopped it.
    async fn try_to_copy(
        &mut self,
        number: u64,
        file: &Sliced,
        path: &str,
        done: &AtomicU64,
    ) -> Result<bool, Error> {
        let mut files = self.task.open().await?;
        let copied = self.copy_with(&mut files, number, file, path, done).await;
        files.close().await;
        copied
    }

    async fn copy_with(
        &mut self,
        files: &mut Files,
        number: u64,
        file: &Sliced,
        path: &str,
        done: &AtomicU64,
    ) -> Result<bool, Error> {
        let content = store::fingerprint(&file.id);
        let there = self.task.known.copied.iter().any(|copy| {
            (copy.name.as_str(), copy.fingerprint.as_str(), copy.size)
                == (file.on_stick.as_str(), content, file.size)
        });
        let before = files.size(path).await?;
        if there && before == Some(file.size) {
            self.change(|known| known.remove.retain(|remove| remove != path));
            return Ok(true);
        }
        self.change(|known| {
            known.copied.retain(|copy| copy.name != file.on_stick);
            known.remove.retain(|remove| remove != path);
        });
        while self.task.known.copied.len() >= MOST_COPIES {
            let oldest = self.task.known.copied[0].name.clone();
            files.delete(&format!("/{oldest}")).await?;
            self.change(|known| known.copied.retain(|copy| copy.name != oldest));
        }
        let from = File::open(self.task.store.file(&file.id)).await?;
        let mut tell = tokio::time::interval(TELL_EVERY);
        let copied = {
            let mut copying = std::pin::pin!(files.store(path, from, before, done));
            loop {
                select! {
                    copied = &mut copying => break Some(copied),
                    _ = tell.tick() => {
                        let done = done.load(Ordering::Relaxed);
                        self.task
                            .keeper
                            .tell(move |console, now| console.copying(now, number, done))
                            .await;
                    }
                    Some(job) = self.jobs.recv() => {
                        let stop = matches!(job, Job::StopCopying);
                        self.to_do.meanwhile(job);
                        if stop {
                            break None;
                        }
                    }
                }
            }
        };
        let Some(copied) = copied else {
            return Ok(false);
        };
        let arrived = copied?;
        if arrived != file.size || done.load(Ordering::Relaxed) != file.size {
            return Err(Error::Incomplete(arrived));
        }
        self.change(|known| {
            known.copied.push(Copied {
                name: file.on_stick.clone(),
                fingerprint: content.to_owned(),
                size: file.size,
            });
        });
        Ok(true)
    }

    /// Half a file is of no use to anybody. It is the next thing that is removed, or as soon as the printer
    /// is back.
    fn throw_away(&mut self, path: String) {
        self.rests_until = Moment::default();
        self.change(|known| known.remove.insert(0, path));
    }

    async fn remove(&mut self, path: &str) -> Result<(), Error> {
        let mut files = self.task.open().await?;
        let deleted = files.delete(path).await;
        files.close().await;
        deleted?;
        self.change(|known| {
            known.remove.retain(|remove| remove != path);
            known
                .copied
                .retain(|copy| path.strip_prefix('/') != Some(copy.name.as_str()));
        });
        Ok(())
    }

    /// Remembers which videos are there, so that the next one is seen to be new.
    async fn look(&mut self) -> Result<(), Error> {
        let videos = self.videos().await?;
        self.change(|known| known.videos = Some(names(&videos)));
        Ok(())
    }

    async fn videos(&self) -> Result<Vec<Listed>, Error> {
        let mut files = self.task.open().await?;
        let videos = files.list(VIDEOS).await;
        files.close().await;
        let mut videos = videos?;
        videos.retain(|video| is_video(&video.name));
        // Their names begin with the date. The clock may be wrong, but it does not run backwards.
        videos.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(videos)
    }

    /// Looks for the video of the last print, and fetches it once it does not grow any more.
    async fn fetch_video(&mut self, now: Moment) -> Result<(), Error> {
        let Some(film) = self.task.known.films.last().cloned() else {
            return Ok(());
        };
        let past = self.task.clock.now().wall.0 - film.ended.0;
        let past = u64::try_from(past).unwrap_or(0);
        if past > NO_VIDEO {
            self.change(|known| known.films.clear());
            return Ok(());
        }
        let (soon, late) = NEXT_LOOK;
        self.look_at = now.plus((past / 4).clamp(soon, late));
        let videos = self.videos().await?;
        let before = self.task.known.videos.clone().unwrap_or_default();
        let new = videos.iter().rfind(|video| !before.contains(&video.name));
        let Some(video) = new.filter(|video| video.size > 0).cloned() else {
            return Ok(());
        };
        if self.seen.as_ref() != Some(&video) {
            self.seen = Some(video);
            self.look_at = now.plus(GROWS);
            return Ok(());
        }
        if !self.bring(&film, &video).await? {
            // Something more important came. It goes on after that.
            self.look_at = now;
            return Ok(());
        }
        self.change(|known| {
            known.videos = Some(names(&videos));
            // The printer prints one after the other, so if an older one had a video, it is there too, and
            // nobody can say any more which one it is.
            known.films.clear();
        });
        Ok(())
    }

    /// Fetches a video. Says no if it had to make way for a copy.
    async fn bring(&mut self, film: &Film, video: &Listed) -> Result<bool, Error> {
        if video.size > reel::MOST.min(self.task.store.room()?) {
            return Ok(true);
        }
        let into = File::from_std(self.task.store.receive_video()?);
        let mut files = self.task.open().await?;
        let path = format!("{VIDEOS}/{}", video.name);
        let fetched = {
            let mut fetching = std::pin::pin!(files.fetch(&path, into));
            loop {
                select! {
                    fetched = &mut fetching => break Some(fetched),
                    Some(job) = self.jobs.recv() => {
                        let first = matches!(job, Job::Copy { .. });
                        self.to_do.meanwhile(job);
                        if first {
                            break None;
                        }
                    }
                }
            }
        };
        files.close().await;
        let Some(fetched) = fetched else {
            return Ok(false);
        };
        if fetched? != video.size {
            return Err(Error::Broke(io::ErrorKind::UnexpectedEof.into()));
        }
        self.task.store.finish_video(&video.name)?;
        self.bring_picture(video).await?;
        let place = self.task.store.video(&video.name);
        let seconds = tokio::task::spawn_blocking(move || length(&place)).await;
        self.task.reel.add(Timelapse {
            name: video.name.clone(),
            title: film.title.clone(),
            seconds: seconds.unwrap_or_default(),
            size: video.size,
            started: film.started,
            ended: film.ended,
            layers: film.layers,
            file: film.file.clone(),
        });
        self.task
            .keeper
            .tell(|console, _| console.timelapses_changed())
            .await;
        Ok(true)
    }

    /// The printer makes a small picture for each video. If there is none, the service makes one.
    async fn bring_picture(&self, video: &Listed) -> Result<(), Error> {
        let path = format!("{PICTURES}/{}", picture_of(&video.name));
        let mut files = self.task.open().await?;
        let found = small_picture(&mut files, &path).await;
        files.close().await;
        let picture = match found? {
            Some(picture) => picture.into(),
            None => {
                let video = self.task.store.video(&video.name);
                match self.task.still.of_video(&video).await {
                    Some(picture) => picture,
                    None => return Ok(()),
                }
            }
        };
        self.task.store.keep_video_picture(&video.name, &picture)?;
        Ok(())
    }

    /// The last line of Connect the printer: can a file be written, found and deleted?
    async fn try_out(&mut self) {
        let works = match self.write_and_delete().await {
            Ok(works) => works,
            Err(error) => {
                self.complain(&error);
                false
            }
        };
        self.task
            .keeper
            .tell(move |console, _| console.reach().stick_works = Some(works))
            .await;
    }

    async fn write_and_delete(&self) -> Result<bool, Error> {
        let mut files = self.task.open().await?;
        let works = leaves_no_trace(&mut files).await;
        files.close().await;
        works
    }
}

/// The print whose file the printer still needs, also while it does not answer.
fn unfinished(view: &View) -> Option<&view::Job> {
    view.job.as_ref().filter(|job| job.ended.is_none())
}

/// What decides whether something on the stick has to wait: whether the printer answers, and the print that
/// needs its file there.
fn holds_up(view: &View) -> (bool, Option<u64>) {
    (view.answers(), unfinished(view).map(|job| job.number))
}

/// Whether a small file can be written, found and deleted.
async fn leaves_no_trace(files: &mut Files) -> Result<bool, Error> {
    let before = files.size(TEST).await?;
    let sent = AtomicU64::new(0);
    let arrived = files.store(TEST, TEST_CONTENT, before, &sent).await?;
    let written = arrived == TEST_CONTENT.len() as u64 && sent.into_inner() == arrived;
    Ok(files.delete(TEST).await? && written)
}

/// The small picture of a video, if it is there and is one.
async fn small_picture(files: &mut Files, path: &str) -> Result<Option<Vec<u8>>, Error> {
    let Some(size) = files.size(path).await? else {
        return Ok(None);
    };
    let mut picture = Vec::new();
    let whole = files.fetch(path, &mut picture).await? == size;
    Ok(Some(picture).filter(|picture| whole && picture.starts_with(b"\xFF\xD8")))
}

fn names(videos: &[Listed]) -> Vec<String> {
    videos.iter().map(|video| video.name.clone()).collect()
}

/// Only plain names become names of files here. Videos of another kind cannot be played by the phone.
fn is_video(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    name.chars().all(plain) && !name.starts_with('.') && name.ends_with(".mp4")
}

fn picture_of(video: &str) -> String {
    format!("{}.jpg", video.strip_suffix(".mp4").unwrap_or(video))
}

fn length(video: &Path) -> Option<u16> {
    let file = std::fs::File::open(video).ok()?;
    mp4::seconds(&mut io::BufReader::new(file)).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_names_of_videos_are_taken_from_the_stick() {
        assert!(is_video("video_2026-12-25_18-07-22.mp4"));
        for wrong in [
            "../x.mp4",
            ".new.mp4",
            "a/b.mp4",
            "video.avi",
            "a b.mp4",
            "",
        ] {
            assert!(!is_video(wrong), "{wrong}");
        }
        assert_eq!(picture_of("video_1.mp4"), "video_1.jpg");
    }
}
