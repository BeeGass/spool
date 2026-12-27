//! The sliced files on the server. The list and the outlines are in memory, and so are the pictures that
//! somebody looked at lately.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use bytes::Bytes;
use spool_core::view::{FileId, Sliced};
use tokio::task::spawn_blocking;

use crate::desk::Desk;
use crate::store::{self, Kept, Picture, Store};

/// The pictures in memory take up at most this much. The phone keeps those that it has loaded, so each one
/// is asked for once.
const MOST_PICTURES: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub struct Shelf {
    store: Store,
    desk: Arc<Desk>,
    /// The newest first.
    files: RwLock<Vec<Arc<Kept>>>,
    pictures: Mutex<Pictures>,
}

#[derive(Debug, Default)]
struct Pictures {
    /// The one that was looked at last stands at the end.
    latest: VecDeque<(FileId, Picture, Bytes)>,
    size: usize,
}

/// What was taken away.
#[derive(Clone, Debug)]
pub struct Removed {
    pub kept: Arc<Kept>,
    /// No other plate of the same file is left.
    pub whole: bool,
}

impl Shelf {
    pub fn new(store: Store, desk: Arc<Desk>, files: Vec<Kept>) -> Self {
        Self {
            store,
            desk,
            files: RwLock::new(files.into_iter().map(Arc::new).collect()),
            pictures: Mutex::default(),
        }
    }

    pub fn all(&self) -> Vec<Arc<Sliced>> {
        let sliced = |kept: &Arc<Kept>| Arc::new(kept.sliced.clone());
        self.read(|files| files.iter().map(sliced).collect())
    }

    pub fn get(&self, id: &FileId) -> Option<Arc<Kept>> {
        self.read(|files| files.iter().find(|kept| kept.sliced.id == *id).cloned())
    }

    /// Puts the plates of a file that has just arrived at the top. If the same file was there before, it
    /// moves up.
    pub fn add(&self, plates: &[Kept]) {
        let Some(first) = plates.first() else {
            return;
        };
        let content = store::fingerprint(&first.sliced.id).to_owned();
        self.change(|files| {
            files.retain(|kept| store::fingerprint(&kept.sliced.id) != content);
            files.splice(0..0, plates.iter().cloned().map(Arc::new));
        });
    }

    /// Takes a plate away. The file itself goes with the last one of its plates.
    pub fn remove(&self, id: &FileId) -> Option<Removed> {
        let kept = self.change(|files| {
            let at = files.iter().position(|kept| kept.sliced.id == *id)?;
            Some(files.remove(at))
        })?;
        let left = self.keep(store::fingerprint(id));
        self.pictures().forget(id);
        Some(Removed {
            kept,
            whole: left == 0,
        })
    }

    /// Somebody has printed it, so it is not new any more. Says whether it was.
    pub fn was_started(&self, id: &FileId) -> bool {
        let changed = self.change(|files| {
            let kept = files
                .iter_mut()
                .find(|kept| kept.sliced.id == *id && kept.sliced.fresh);
            kept.map(|kept| Arc::make_mut(kept).sliced.fresh = false)
                .is_some()
        });
        if changed {
            self.keep(store::fingerprint(id));
        }
        changed
    }

    /// From memory, or else from the card.
    pub async fn picture(&self, id: FileId, which: Picture) -> Option<Bytes> {
        if let Some(picture) = self.pictures().find(&id, which) {
            return Some(picture);
        }
        // Only for files from the list, so nothing else on the card can be reached.
        self.get(&id)?;
        let store = self.store.clone();
        let read = spawn_blocking(move || (store.picture(&id, which), id));
        let (picture, id) = read.await.ok()?;
        let picture = Bytes::from(picture.ok()?);
        self.pictures().add(id, which, picture.clone());
        Some(picture)
    }

    /// Writes down what is left of a file, and says how many plates that are.
    fn keep(&self, content: &str) -> usize {
        let plates: Vec<Kept> = self.read(|files| {
            files
                .iter()
                .filter(|kept| store::fingerprint(&kept.sliced.id) == content)
                .map(|kept| (**kept).clone())
                .collect()
        });
        let left = plates.len();
        let content = content.to_owned();
        self.desk.write("the list of files", move |store| {
            store.keep_plates(&content, &plates)
        });
        left
    }

    fn read<T>(&self, read: impl FnOnce(&[Arc<Kept>]) -> T) -> T {
        read(&self.files.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn change<T>(&self, change: impl FnOnce(&mut Vec<Arc<Kept>>) -> T) -> T {
        change(&mut self.files.write().unwrap_or_else(PoisonError::into_inner))
    }

    fn pictures(&self) -> MutexGuard<'_, Pictures> {
        self.pictures.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Pictures {
    fn find(&mut self, id: &FileId, which: Picture) -> Option<Bytes> {
        let at = self
            .latest
            .iter()
            .position(|(file, picture, _)| file == id && *picture == which)?;
        let found = self.latest.remove(at)?;
        let picture = found.2.clone();
        self.latest.push_back(found);
        Some(picture)
    }

    fn add(&mut self, id: FileId, which: Picture, picture: Bytes) {
        self.size += picture.len();
        self.latest.push_back((id, which, picture));
        while self.size > MOST_PICTURES
            && let Some((_, _, old)) = self.latest.pop_front()
        {
            self.size -= old.len();
        }
    }

    fn forget(&mut self, id: &FileId) {
        self.latest.retain(|(file, _, _)| file != id);
        self.size = self
            .latest
            .iter()
            .map(|(_, _, picture)| picture.len())
            .sum();
    }
}
