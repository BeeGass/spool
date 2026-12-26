//! What the systems that the service runs on do differently.

use std::fs::OpenOptions;
use std::io;
use std::path::Path;
use std::time::Duration;

use socket2::SockRef;
use tokio::net::TcpStream;

/// For a file that nobody but the service has to read. On Windows the folder that it is in belongs to one
/// person already.
pub fn private() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.create(true);
    options
}

/// How many bytes can still be written into this folder.
pub fn room(folder: &Path) -> io::Result<u64> {
    // Windows would answer for its disk, also if it is not there.
    folder.metadata()?;
    fs4::available_space(folder)
}

/// So much of what is sent may wait in the system. Everything works without it as well, only slower or less
/// exactly.
pub fn waits_at_most(connection: &TcpStream, bytes: usize) {
    SockRef::from(connection)
        .set_send_buffer_size(bytes)
        .unwrap_or_default();
}

/// Whether `gives_up` does anything here.
pub const GIVES_UP: bool = cfg!(target_os = "linux");

/// What is sent arrives within this time, or the system ends the connection. Otherwise it would go on trying
/// for minutes. Only Linux can do that, see `GIVES_UP`.
#[cfg(target_os = "linux")]
pub fn gives_up(connection: &TcpStream, after: Duration) -> io::Result<()> {
    SockRef::from(connection).set_tcp_user_timeout(Some(after))
}

#[cfg(not(target_os = "linux"))]
pub fn gives_up(_: &TcpStream, _: Duration) -> io::Result<()> {
    Ok(())
}

/// What a helper program has to know about this machine. It gets nothing else from the service.
pub const SURROUNDINGS: &[&str] = if cfg!(windows) {
    // Without the first one it cannot open a connection.
    &["SystemRoot", "PATH", "TEMP", "TMP"]
} else {
    &["PATH"]
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_room_somewhere() {
        let folder = tempfile::tempdir().expect("a folder");
        assert!(room(folder.path()).expect("a number") > 0);
        assert!(room(&folder.path().join("nowhere")).is_err());
    }
}
