//! Copying files to and from the printer's stick.
//!
//! The printer's file server has four habits that ordinary programs stumble over:
//!
//! 1. The connection is encrypted from the first byte.
//! 2. The connection for the data has to resume the encryption of the one for the commands.
//! 3. It ends a transfer without the farewell of the encryption. So the end of the connection is the end
//!    of the data, and the size decides whether everything is there.
//! 4. It serves one client at a time.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rustls::client::Resumption;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::mqtt::USER;
use crate::store::Printer;
use crate::system;
use crate::trust::{self, Check};

/// How long one step may take. Closing a large file on a slow stick takes the longest.
const PATIENCE: Duration = Duration::from_secs(10);
const LONG_PATIENCE: Duration = Duration::from_secs(60);

/// How much is sent or read at once.
const PIECE: usize = 128 * 1024;

/// So much of a file waits in the system for the printer. With more, a copy would seem to be done long
/// before it is. With less, it would take longer.
const WAITS_IN_THE_SYSTEM: usize = 256 * 1024;

/// No answer of a file server has lines as long as this, or as many.
const LONGEST_LINE: u64 = 4096;
const MOST_LINES: usize = 100;

/// One connection for commands. Meant for one transfer, and then closed.
pub struct Files {
    commands: BufReader<TlsStream<TcpStream>>,
    encryption: TlsConnector,
    address: SocketAddr,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the connection broke: {0}")]
    Broke(#[from] io::Error),
    #[error("the printer took too long")]
    TooLong,
    #[error("the printer said {0} {1}")]
    No(u16, String),
    #[error("the copy broke off after {0} bytes on the stick")]
    Incomplete(u64),
    #[error("the printer’s answer makes no sense")]
    Nonsense,
    #[error("nobody has logged in to this printer yet")]
    Unknown,
}

/// What stands in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub size: u64,
}

struct Reply {
    code: u16,
    text: String,
}

impl Files {
    /// Goes in with the access code. Only to the printer whose certificate is known.
    pub async fn open(address: SocketAddr, printer: &Printer) -> Result<Self, Error> {
        if printer.certificate.is_none() {
            return Err(Error::Unknown);
        }
        let tcp = in_time(PATIENCE, TcpStream::connect(address)).await?;
        tcp.set_nodelay(true)?;
        let mut config = trust::client(Check::new(printer));
        // Only for this connection, so that no other one can be resumed by mistake.
        config.resumption = Resumption::in_memory_sessions(8);
        let encryption = TlsConnector::from(Arc::new(config));
        let commands = encryption.connect(address.ip().into(), tcp);
        let mut files = Self {
            commands: BufReader::new(in_time(PATIENCE, commands).await?),
            encryption,
            address,
        };
        files.reply(PATIENCE).await?.expect(&[220])?;
        files
            .ask(&format!("USER {USER}"))
            .await?
            .expect(&[230, 331])?;
        files
            .ask(&format!("PASS {}", printer.code))
            .await?
            .expect(&[202, 230])?;
        for command in ["PBSZ 0", "PROT P", "TYPE I"] {
            files.ask(command).await?.expect(&[200])?;
        }
        Ok(files)
    }

    /// Writes a file to the stick. `done` counts the bytes on the way. The return value is how many arrived.
    pub async fn store(
        &mut self,
        path: &str,
        mut from: impl AsyncRead + Unpin,
        before: Option<u64>,
        done: &AtomicU64,
    ) -> Result<u64, Error> {
        let mut data = self.data(&format!("STOR {path}")).await?;
        // Without it `done` works as well, only less exactly.
        system::waits_at_most(data.get_ref().0, WAITS_IN_THE_SYSTEM);
        let mut piece = vec![0; PIECE];
        loop {
            let read = from.read(&mut piece).await?;
            let sent = if read == 0 {
                in_time(LONG_PATIENCE, data.shutdown()).await
            } else {
                in_time(LONG_PATIENCE, data.write_all(&piece[..read])).await
            };
            match sent {
                Ok(()) if read > 0 => {
                    done.fetch_add(read as u64, Ordering::Relaxed);
                }
                // A printer that cannot go on hangs up here, and still answers on the other connection.
                Ok(()) | Err(Error::Broke(_)) => break,
                Err(error) => return Err(error),
            }
        }
        let reply = self.reply(LONG_PATIENCE).await?.expect(&[226, 250, 426])?;
        // Not before: the printer has sent something of its encryption that nobody reads. To hang up on that
        // breaks the connection, and then the printer loses what it has not read yet.
        drop(data);
        let after = self.size(path).await?;
        // Some printers say 426 even after the last byte. If the size has not changed,
        // the file on the stick could still be the old one.
        if after == before {
            reply.expect(&[226, 250])?;
        }
        Ok(after.unwrap_or(0))
    }

    /// Reads a file from the stick, and says how many bytes it was.
    pub async fn fetch(
        &mut self,
        path: &str,
        mut into: impl AsyncWrite + Unpin,
    ) -> Result<u64, Error> {
        let mut data = self.data(&format!("RETR {path}")).await?;
        let mut piece = vec![0; PIECE];
        let mut all = 0;
        loop {
            let read = match in_time(LONG_PATIENCE, data.read(&mut piece)).await {
                Ok(0) => break,
                Ok(read) => read,
                // There was no farewell. The printer never says one.
                Err(Error::Broke(error)) if error.kind() == io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error),
            };
            into.write_all(&piece[..read]).await?;
            all += read as u64;
        }
        into.flush().await?;
        drop(data);
        self.reply(PATIENCE).await?;
        Ok(all)
    }

    pub async fn list(&mut self, folder: &str) -> Result<Vec<Listed>, Error> {
        let mut lines = Vec::new();
        match self.fetch_list(folder, &mut lines).await {
            Err(Error::No(450 | 550, _)) => Ok(Vec::new()),
            Err(error) => Err(error),
            Ok(()) => Ok(String::from_utf8_lossy(&lines)
                .lines()
                .filter_map(listed)
                .collect()),
        }
    }

    async fn fetch_list(&mut self, folder: &str, into: &mut Vec<u8>) -> Result<(), Error> {
        let mut data = self.data(&format!("LIST {folder}")).await?;
        let read = in_time(PATIENCE, data.read_to_end(into)).await;
        match read {
            Ok(_) => {}
            Err(Error::Broke(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {}
            Err(error) => return Err(error),
        }
        drop(data);
        self.reply(PATIENCE).await?;
        Ok(())
    }

    /// How large a file on the stick is. `None` if it is not there.
    pub async fn size(&mut self, path: &str) -> Result<Option<u64>, Error> {
        let reply = self.ask(&format!("SIZE {path}")).await?;
        match reply.code {
            213 => reply.text.trim().parse().map(Some).or(Err(Error::Nonsense)),
            550 => Ok(None),
            // It does not know the question. The list of the folder says it too.
            500..=504 => {
                let (folder, name) = path.rsplit_once('/').ok_or(Error::Nonsense)?;
                let folder = if folder.is_empty() { "/" } else { folder };
                let files = self.list(folder).await?;
                Ok(files
                    .into_iter()
                    .find(|file| file.name == name)
                    .map(|file| file.size))
            }
            code => Err(Error::No(code, reply.text)),
        }
    }

    /// Whether there was a file with this name.
    pub async fn delete(&mut self, path: &str) -> Result<bool, Error> {
        let reply = self.ask(&format!("DELE {path}")).await?;
        match reply.code {
            200 | 250 => Ok(true),
            550 => Ok(false),
            code => Err(Error::No(code, reply.text)),
        }
    }

    /// Says goodbye and waits until the printer has hung up, so that it is ready for the next connection.
    pub async fn close(mut self) {
        const MOMENT: Duration = Duration::from_secs(1);
        let goodbye = async {
            self.commands.write_all(b"QUIT\r\n").await?;
            self.commands.shutdown().await?;
            let mut rest = Vec::new();
            self.commands
                .take(LONGEST_LINE)
                .read_to_end(&mut rest)
                .await
        };
        // Everything that mattered is done, and a printer that has hung up already is just as well.
        drop(timeout(MOMENT, goodbye).await);
    }

    /// Opens the connection for the data of a command. The order of the steps is the one that the printer
    /// expects.
    async fn data(&mut self, command: &str) -> Result<TlsStream<TcpStream>, Error> {
        let reply = self.ask("PASV").await?.expect(&[227])?;
        let port = port_in(&reply.text).ok_or(Error::Nonsense)?;
        // The printer may name any address. The data is where the commands are.
        let address = SocketAddr::new(self.address.ip(), port);
        let tcp = in_time(PATIENCE, TcpStream::connect(address)).await?;
        tcp.set_nodelay(true)?;
        self.ask(command).await?.expect(&[125, 150])?;
        let encrypted = self.encryption.connect(self.address.ip().into(), tcp);
        in_time(PATIENCE, encrypted).await
    }

    async fn ask(&mut self, command: &str) -> Result<Reply, Error> {
        let line = format!("{command}\r\n");
        in_time(PATIENCE, self.commands.write_all(line.as_bytes())).await?;
        in_time(PATIENCE, self.commands.flush()).await?;
        self.reply(PATIENCE).await
    }

    /// One answer. It may have several lines, and the last one has a space behind the number.
    async fn reply(&mut self, patience: Duration) -> Result<Reply, Error> {
        for _ in 0..MOST_LINES {
            let mut line = String::new();
            let mut limited = (&mut self.commands).take(LONGEST_LINE);
            if in_time(patience, limited.read_line(&mut line)).await? == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
            let Some((code, rest)) = line.split_at_checked(3) else {
                continue;
            };
            if let (Ok(code), Some(text)) = (code.parse(), rest.strip_prefix(' ')) {
                let text = text.trim().to_owned();
                return Ok(Reply { code, text });
            }
        }
        Err(Error::Nonsense)
    }
}

impl Reply {
    fn expect(self, codes: &[u16]) -> Result<Self, Error> {
        if codes.contains(&self.code) {
            Ok(self)
        } else {
            Err(Error::No(self.code, self.text))
        }
    }
}

async fn in_time<T>(
    patience: Duration,
    work: impl Future<Output = io::Result<T>>,
) -> Result<T, Error> {
    match timeout(patience, work).await {
        Ok(done) => Ok(done?),
        Err(_) => Err(Error::TooLong),
    }
}

/// The port in `Entering Passive Mode (h1,h2,h3,h4,p1,p2)`.
fn port_in(text: &str) -> Option<u16> {
    let numbers = text.split_once('(')?.1.split_once(')')?.0;
    let mut numbers = numbers.split(',').skip(4).map(|n| n.trim().parse::<u8>());
    let (high, low) = (numbers.next()?.ok()?, numbers.next()?.ok()?);
    Some(u16::from_be_bytes([high, low]))
}

/// A line such as `-rw-rw-rw-   1 root  root   1234567 Nov 16 12:00 globe trophy.mp4`. Folders are left
/// out.
fn listed(line: &str) -> Option<Listed> {
    if !line.starts_with('-') {
        return None;
    }
    let mut rest = line;
    let mut size = None;
    for column in 0..8 {
        rest = rest.trim_start();
        let (word, behind) = rest.split_once(' ')?;
        if column == 4 {
            size = word.parse().ok();
        }
        rest = behind;
    }
    let name = rest.trim().to_owned();
    (!name.is_empty()).then_some(Listed { name, size: size? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_a_folder_has_a_name_and_a_size() {
        let line = "-rw-rw-rw-   1 root  root   1234567 Nov 16 12:00 globe trophy.mp4\r";
        let expected = Listed {
            name: "globe trophy.mp4".into(),
            size: 1_234_567,
        };
        assert_eq!(listed(line), Some(expected));
        assert_eq!(
            listed("drwxr-xr-x 2 root root 4096 Nov 16 12:00 thumbnail"),
            None
        );
        assert_eq!(listed("total 12"), None);
        assert_eq!(listed("-rw-rw-rw- 1 root"), None);
        assert_eq!(listed(""), None);
    }

    #[test]
    fn the_port_stands_in_the_last_two_numbers() {
        let text = "Entering Passive Mode (192,0,2,2,195,80).";
        assert_eq!(port_in(text), Some(50_000));
        assert_eq!(port_in("Entering Passive Mode"), None);
        assert_eq!(port_in("(1,2,3,4,999,1)"), None);
    }
}
