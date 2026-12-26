//! What the phone keeps for itself: the last state and the lists, so that the app has something to show at
//! once, and the settings that belong to the phone.

use leptos::prelude::window;
use serde::de::DeserializeOwned;
use spool_core::wire;
use web_sys::Storage;

fn storage() -> Option<Storage> {
    window().local_storage().ok().flatten()
}

pub fn read(name: &str) -> Option<String> {
    storage()?.get_item(name).ok().flatten()
}

/// When the phone has no room left, the app only opens a little later next time.
pub fn write(name: &str, text: &str) {
    if let Some(storage) = storage() {
        let kept = storage.set_item(name, text);
        if kept.is_err() {
            forget(name);
        }
    }
}

fn forget(name: &str) {
    if let Some(storage) = storage() {
        let gone = storage.remove_item(name);
        debug_assert!(gone.is_ok());
    }
}

/// Something from the service that was kept, the way it came.
pub fn kept(name: &str) -> Option<Vec<u8>> {
    unpack(&read(name)?)
}

/// Something from the service that was kept.
pub fn load<T: DeserializeOwned>(name: &str) -> Option<T> {
    let content = kept(name).and_then(|bytes| wire::read(&bytes).ok());
    if content.is_none() {
        // Another version of the app has kept it.
        forget(name);
    }
    content
}

/// Keeps something the way it came from the service.
pub fn keep(name: &str, bytes: &[u8]) {
    let text = pack(bytes);
    // To look is less work than to write.
    if read(name).as_ref() != Some(&text) {
        write(name, &text);
    }
}

/// The phone keeps only texts, so each byte becomes a letter.
fn pack(bytes: &[u8]) -> String {
    let letters = bytes.iter().map(|byte| char::from(*byte));
    wire::VERSION.chars().chain(letters).collect()
}

fn unpack(text: &str) -> Option<Vec<u8>> {
    let letters = text.strip_prefix(wire::VERSION)?.chars();
    letters.map(|letter| u8::try_from(letter).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_can_be_kept_as_a_letter() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(unpack(&pack(&all)), Some(all));
        assert_eq!(unpack(&pack(&[])), Some(Vec::new()));
        assert_eq!(unpack("0123456789abcdef!"), None, "of another version");
        assert_eq!(unpack(&format!("{}\u{100}", wire::VERSION)), None);
    }
}
