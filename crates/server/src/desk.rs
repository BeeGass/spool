//! Writes to the card, one thing after the other. A write can take a while there, so it does not happen on
//! the tasks that talk to the phones and to the printer.

use std::io;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use crate::store::Store;
use crate::trouble::Trouble;

type Work = Box<dyn FnOnce(&Store) -> io::Result<()> + Send>;

#[derive(Debug)]
pub struct Desk {
    open: Mutex<Option<Open>>,
}

#[derive(Debug)]
struct Open {
    work: Sender<(&'static str, Work)>,
    hand: JoinHandle<()>,
}

impl Desk {
    pub fn open(store: Store, trouble: Trouble) -> io::Result<Self> {
        let (work, todo) = mpsc::channel::<(&'static str, Work)>();
        let hand = thread::Builder::new().name("desk".into()).spawn(move || {
            for (what, work) in todo {
                match work(&store) {
                    Ok(()) => trouble.over(what),
                    Err(error) => trouble.say(what, error),
                }
            }
        })?;
        Ok(Self {
            open: Mutex::new(Some(Open { work, hand })),
        })
    }

    /// Has it written soon. `what` stands in the journal if that does not work.
    pub fn write(
        &self,
        what: &'static str,
        work: impl FnOnce(&Store) -> io::Result<()> + Send + 'static,
    ) {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = &*open {
            // The other side only ends in `close`.
            open.work.send((what, Box::new(work))).unwrap_or_default();
        }
    }

    /// Comes back when everything is written. Blocks.
    pub fn close(&self) {
        let open = self
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(Open { work, hand }) = open {
            drop(work);
            hand.join().unwrap_or_default();
        }
    }
}
