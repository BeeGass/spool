//! SPOOL with a printer made of software, at any time of one example evening. Nothing of it touches a real
//! printer.
//!
//! `spool try` shows it to people, and the program `look` checks every page with it.

pub mod bell;
pub mod evening;
pub mod house;

use std::io;

use spool_server::StartError;
use spool_server::store::NotKept;

pub use bell::Alert;
pub use evening::{Story, Things, at};
pub use house::{Evening, House, Plan, Programs};

/// Why the example does not run.
#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    #[error(transparent)]
    System(#[from] io::Error),
    #[error(transparent)]
    Start(#[from] StartError),
    #[error(transparent)]
    Kept(#[from] NotKept),
    #[error("something that ran next to it has ended")]
    Ended,
}
