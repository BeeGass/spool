//! The form in which the app and the service talk to each other, and in which the phone keeps what it has
//! seen: only the values, one after the other. A whole `View` takes a few hundred bytes instead of 3 KB,
//! and the part of the app that reads it a quarter of what reading JSON takes.
//!
//! Such a message does not say what it holds. Both sides have to be built from the same sources, and
//! `VERSION` tells whether they are. An app that is older or newer than the service reads nothing, and
//! fetches the pages that belong to it.

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Another one after every change of this crate.
pub const VERSION: &str = env!("PRINTER_CORE");

/// The content type of everything in this form.
pub const KIND: &str = concat!("application/x-printer; version=", env!("PRINTER_CORE"));

/// These are not the bytes that were expected.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not in the expected form: {0}")]
    Form(#[from] postcard::Error),
    #[error("something follows after the end")]
    TooLong,
    #[error("the first message is not whole")]
    NotWhole,
}

pub fn write<T: Serialize + ?Sized>(content: &T) -> Result<Vec<u8>, Error> {
    Ok(postcard::to_allocvec(content)?)
}

/// Reads all of it.
pub fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    match take(bytes)? {
        (content, []) => Ok(content),
        _ => Err(Error::TooLong),
    }
}

/// Reads what stands first, and gives back the rest.
pub fn take<T: DeserializeOwned>(bytes: &[u8]) -> Result<(T, &[u8]), Error> {
    Ok(postcard::take_from_bytes(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Event, What, Who};
    use crate::time::Timestamp;
    use crate::tint::Rgb;
    use crate::view::{Do, Press, Side, Source};

    #[test]
    fn what_is_written_can_be_read_again() {
        let press = Press {
            job: 41,
            what: Do::SetSpool {
                at: Source::Outside(Side::Right),
                kind: "PETG".into(),
                colour: Rgb([0x34, 0x68, 0xB2]),
                grams: Some(1000),
            },
        };
        let bytes = write(&press).expect("a press");
        assert!(bytes.len() < 24, "{} bytes", bytes.len());
        assert_eq!(read::<Press>(&bytes), Ok(press));
        // The log is kept as JSON, where an empty field may be missing. Here it must not be.
        let event = Event {
            at: Timestamp(1_766_689_620_000),
            by: Who::You,
            what: What::Started {
                number: 41,
                name: "globe-trophy".into(),
                file: None,
                level_bed: true,
                flow_test: false,
                timelapse: None,
                spools: Vec::new(),
            },
        };
        let bytes = write(&vec![event.clone(), event.clone()]).expect("events");
        assert_eq!(read(&bytes), Ok(vec![event.clone(), event]));
    }

    #[test]
    fn a_message_that_is_too_short_or_too_long_is_none() {
        let bytes = write(&(7_u64, "seven")).expect("bytes");
        for end in 0..bytes.len() {
            assert!(read::<(u64, String)>(&bytes[..end]).is_err(), "{end}");
        }
        let longer = [&bytes[..], &[0]].concat();
        assert_eq!(read::<(u64, String)>(&longer), Err(Error::TooLong));
    }

    #[test]
    fn the_content_type_says_the_version() {
        assert_eq!(VERSION.len(), 16);
        assert!(KIND.ends_with(VERSION));
    }
}
