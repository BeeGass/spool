use std::io;
use std::path::PathBuf;

use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{path}: {source}", path = path.display())]
    File {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("{program} did not start: {source}")]
    Start {
        program: &'static str,
        #[source]
        source: io::Error,
    },

    #[error("`{command}` failed: {said}")]
    Failed { command: String, said: String },

    #[error("nft printed something that is not a list of rules: {0}")]
    Listing(#[from] serde_json::Error),

    #[error("{0} does not say who may join the printer's Wi-Fi")]
    Keys(PathBuf),

    #[error("systemd could not be told that the guard is watching: {0}")]
    Systemd(#[source] io::Error),

    /// What keeps this computer from having a Wi-Fi for the printer.
    #[error("{0}")]
    Setup(String),

    /// Everything goes on after this, but somebody should look at it.
    #[error(
        "the console of the printer tried to go somewhere it may not, and the rules stopped it (packets: {0})"
    )]
    ServiceOut(u64),
}

impl Error {
    pub fn file(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::File {
            path: path.into(),
            source,
        }
    }
}
