//! Lines on standard error, which end up in the journal. On a small server each one is a write to its card, so there is
//! a line only when something is wrong, and the same one only once.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone, Debug, Default)]
pub struct Trouble(Arc<Mutex<HashMap<&'static str, String>>>);

impl Trouble {
    /// Writes a line, unless it is the last one about the same thing.
    pub fn say(&self, about: &'static str, what: impl Display) {
        let line = format!("{about}: {what}");
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if last.get(about) != Some(&line) {
            eprintln!("{line}");
            last.insert(about, line);
        }
    }

    /// It works again, so the next line about it is worth writing.
    pub fn over(&self, about: &'static str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(about);
    }

    /// The value, or the usual one and a line that says why.
    pub fn or_default<T: Default, E: Display>(
        &self,
        about: &'static str,
        value: Result<Option<T>, E>,
    ) -> T {
        match value {
            Ok(value) => value.unwrap_or_default(),
            Err(error) => {
                self.say(about, error);
                T::default()
            }
        }
    }
}
