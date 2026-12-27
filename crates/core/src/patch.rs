//! Sending only the parts of the `View` that have changed. A print changes one or two of them twice a
//! second, and that adds up on mobile data.
//!
//! A message begins with one bit for every part of the `View`, in their order: whether it has changed. Then
//! follows the time, which is always there, and then the parts that have.

use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::view::View;
use crate::wire::{self, Error};

/// What one phone has been sent so far.
#[derive(Clone, Debug, Default)]
pub struct Sent {
    last: Option<Arc<View>>,
}

/// What a phone has received so far.
#[derive(Clone, Debug, Default)]
pub struct Received {
    last: Option<View>,
}

/// The parts of a message while it is being written.
#[derive(Default)]
struct Writing {
    changed: u32,
    count: u32,
    parts: Vec<u8>,
}

impl Writing {
    fn part<T>(&mut self, before: Option<&T>, now: &T) -> Result<(), Error>
    where
        T: PartialEq + Serialize,
    {
        if before != Some(now) {
            self.changed |= 1 << self.count;
            self.parts.extend(wire::write(now)?);
        }
        self.count += 1;
        Ok(())
    }
}

/// What is left to be read of a message.
struct Reading<'a> {
    changed: u32,
    parts: &'a [u8],
}

impl Reading<'_> {
    fn part<T: DeserializeOwned>(&mut self, part: &mut T) -> Result<(), Error> {
        if self.changed & 1 != 0 {
            (*part, self.parts) = wire::take(self.parts)?;
        }
        self.changed >>= 1;
        Ok(())
    }
}

/// Goes through the parts by name. It does not compile when the `View` has one more.
macro_rules! parts {
    ($($part:ident)+) => {
        const PARTS: usize = [$(stringify!($part)),+].len();

        impl Sent {
            /// The message that brings the phone up to date. `None` if nothing but the time has changed.
            pub fn next(&mut self, view: &Arc<View>) -> Result<Option<Vec<u8>>, Error> {
                let View { at, $($part),+ } = &**view;
                let last = self.last.as_deref();
                let mut writing = Writing::default();
                $(writing.part(last.map(|last| &last.$part), $part)?;)+
                if writing.changed == 0 {
                    return Ok(None);
                }
                let mut message = wire::write(&(writing.changed, at))?;
                message.append(&mut writing.parts);
                self.last = Some(Arc::clone(view));
                Ok(Some(message))
            }
        }

        impl Received {
            /// The `View` as it is now. A message that makes no sense changes nothing.
            pub fn take(&mut self, message: &[u8]) -> Result<View, Error> {
                let ((changed, time), parts) = wire::take::<(u32, _)>(message)?;
                if self.last.is_none() && changed.count_ones() as usize != PARTS {
                    return Err(Error::NotWhole);
                }
                let mut view = self.last.clone().unwrap_or_default();
                let mut reading = Reading { changed, parts };
                view.at = time;
                $(reading.part(&mut view.$part)?;)+
                if reading.changed != 0 || !reading.parts.is_empty() {
                    return Err(Error::TooLong);
                }
                self.last = Some(view.clone());
                Ok(view)
            }
        }
    };
}

parts! {
    heard reach screen job last heat heat_ends air light speed nozzles ams outside loading door_open
    cover_open stick bed_clear wishes doing guard still newest revisions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Timestamp;
    use crate::view::{Heat, Screen, Warmth};

    fn next(sent: &mut Sent, view: &View) -> Option<Vec<u8>> {
        sent.next(&Arc::new(view.clone())).expect("a message")
    }

    #[test]
    fn the_first_message_is_whole_and_the_next_ones_are_small() {
        let (mut sent, mut received) = (Sent::default(), Received::default());
        let mut view = View::default();
        let first = next(&mut sent, &view).expect("the whole view");
        assert_eq!(received.take(&first), Ok(view.clone()));

        view.at = Timestamp(5);
        assert_eq!(next(&mut sent, &view), None, "only the time has changed");

        view.heat = Heat {
            left: Warmth {
                now: Some(220),
                target: Some(220),
            },
            ..Heat::default()
        };
        view.screen = Screen::Printing;
        let second = next(&mut sent, &view).expect("a change");
        assert!(second.len() < 24, "{} bytes", second.len());
        assert_eq!(received.take(&second), Ok(view));
    }

    #[test]
    fn a_message_that_makes_no_sense_leaves_the_last_view_standing() {
        let mut sent = Sent::default();
        let mut received = Received::default();
        let mut view = View::default();
        let whole = next(&mut sent, &view).expect("a view");
        view.light = Some(true);
        let light = next(&mut sent, &view).expect("a change");
        assert_eq!(
            received.take(&light),
            Err(Error::NotWhole),
            "nothing came before it"
        );
        received.take(&whole).expect("a view");

        assert!(received.take(&whole[..whole.len() - 1]).is_err());
        assert!(received.take(&[&whole[..], &[0]].concat()).is_err());
        assert!(received.take(&[0xFF; 40]).is_err());
        assert!(received.take(&[]).is_err());
        assert_eq!(received.take(&light), Ok(view));
    }
}
