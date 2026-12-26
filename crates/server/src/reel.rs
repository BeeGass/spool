//! The videos on the server. They are copies: the originals stay on the printer's stick until the owner deletes
//! them.

use std::cmp::Reverse;
use std::sync::{Arc, PoisonError, RwLock};

use spool_core::view::Timelapse;

use crate::desk::Desk;

/// All copies together. Above that the oldest go.
pub const MOST: u64 = 500_000_000;

#[derive(Debug)]
pub struct Reel {
    desk: Arc<Desk>,
    /// The newest first.
    videos: RwLock<Vec<Timelapse>>,
}

impl Reel {
    pub fn new(desk: Arc<Desk>, videos: Vec<Timelapse>) -> Self {
        Self {
            desk,
            videos: RwLock::new(videos),
        }
    }

    pub fn all(&self) -> Vec<Timelapse> {
        self.videos
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn get(&self, name: &str) -> Option<Timelapse> {
        self.all().into_iter().find(|video| video.name == name)
    }

    /// Adds a video whose file is in its place already.
    pub fn add(&self, video: Timelapse) {
        self.change(|videos| {
            videos.retain(|old| old.name != video.name);
            videos.push(video);
            videos.sort_by_key(|video| Reverse(video.ended));
            let mut size = 0;
            let keep = videos
                .iter()
                .take_while(|video| {
                    size += video.size;
                    size <= MOST
                })
                .count();
            videos.split_off(keep)
        });
    }

    /// Says whether it was there.
    pub fn remove(&self, name: &str) -> bool {
        self.change(|videos| {
            let at = videos.iter().position(|video| video.name == name);
            at.map(|at| vec![videos.remove(at)]).unwrap_or_default()
        })
    }

    /// `change` answers with the videos that are gone, and their files go too.
    fn change(&self, change: impl FnOnce(&mut Vec<Timelapse>) -> Vec<Timelapse>) -> bool {
        let mut videos = self.videos.write().unwrap_or_else(PoisonError::into_inner);
        let gone = change(&mut videos);
        let some = !gone.is_empty();
        let left = videos.clone();
        self.desk.write("the videos", move |store| {
            store.keep_timelapses(&left)?;
            gone.iter()
                .try_for_each(|video| store.remove_video(&video.name))
        });
        some
    }
}
