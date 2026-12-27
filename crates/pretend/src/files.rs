//! The port for files: FTP inside of TLS from the first byte, with the four habits of the real one. It is
//! encrypted before anybody says a word, the connection for the data has to continue the encryption of the
//! one for the commands, a transfer ends without a farewell, and there is room for one client only.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::HandshakeKind;
use spool_core::view::Stick;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::power::reuse_address;
use crate::shared::Shared;
use crate::stick::Date;

/// Where the connections for data arrive.
const DATA_PORTS: RangeInclusive<u16> = 50_000..=50_100;

/// So much waits in the system for a stick that is slow. With more, the other end would not notice that it
/// is.
const WAITS_IN_THE_SYSTEM: u32 = 64 * 1024;

/// So long the printer waits for the next command, and for a connection for data.
const PATIENCE: Duration = Duration::from_secs(300);
const FOR_DATA: Duration = Duration::from_secs(10);

/// What is read or written at once.
const PORTION: usize = 1 << 16;

/// Counts a client for as long as it is there.
struct Guest(Arc<Shared>);

impl Guest {
    /// Also says whether it is the only one.
    fn new(shared: Arc<Shared>) -> (Self, bool) {
        let is_alone = shared.transfer_begins();
        (Self(shared), is_alone)
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        self.0.transfer_ends();
    }
}

struct Session {
    shared: Arc<Shared>,
    acceptor: TlsAcceptor,
    control: BufReader<TlsStream<TcpStream>>,
    address: IpAddr,
    user: String,
    is_in: bool,
    folder: String,
    /// Where the next data connection arrives.
    data: Option<TcpListener>,
}

/// How a transfer ended.
enum End {
    Complete,
    /// The printer broke it off itself.
    Cut,
    Lost,
}

/// One client, from its first command to its last.
pub async fn serve(shared: Arc<Shared>, acceptor: TlsAcceptor, stream: TcpStream) -> Option<()> {
    let address = stream.local_addr().ok()?.ip();
    let stream = acceptor.accept(stream).await.ok()?;
    let (guest, is_alone) = Guest::new(Arc::clone(&shared));
    let mut session = Session {
        shared,
        acceptor,
        control: BufReader::new(stream),
        address,
        user: String::new(),
        is_in: false,
        folder: String::new(),
        data: None,
    };
    let end = if is_alone {
        session.talk().await
    } else {
        session.turn_away().await
    };
    drop(guest);
    end
}

/// On this computer several printers can be there at once, and they share the ports for data.
fn free_port(address: IpAddr) -> Option<(TcpListener, u16)> {
    DATA_PORTS.into_iter().find_map(|port| {
        let listener = listen(SocketAddr::new(address, port)).ok()?;
        Some((listener, port))
    })
}

fn listen(address: SocketAddr) -> io::Result<TcpListener> {
    let socket = match address {
        SocketAddr::V4(_) => TcpSocket::new_v4(),
        SocketAddr::V6(_) => TcpSocket::new_v6(),
    }?;
    reuse_address(&socket)?;
    socket.set_recv_buffer_size(WAITS_IN_THE_SYSTEM)?;
    socket.bind(address)?;
    socket.listen(1)
}

impl Session {
    /// There is room for one only.
    async fn turn_away(&mut self) -> Option<()> {
        self.say("421 There are too many connected users, please try later.")
            .await?;
        self.control.get_mut().shutdown().await.ok()
    }

    async fn talk(&mut self) -> Option<()> {
        self.say("220 The printer's files").await?;
        loop {
            let mut line = String::new();
            let length = timeout(PATIENCE, self.control.read_line(&mut line))
                .await
                .ok()?
                .ok()?;
            if length == 0 {
                return Some(());
            }
            let line = line.trim_end_matches(['\r', '\n']);
            let (command, about) = line.split_once(' ').unwrap_or((line, ""));
            let command = command.to_ascii_uppercase();
            if command == "QUIT" {
                self.say("221 Goodbye.").await?;
                return self.control.get_mut().shutdown().await.ok();
            }
            self.obey(&command, about).await?;
        }
    }

    async fn say(&mut self, line: &str) -> Option<()> {
        let stream = self.control.get_mut();
        stream
            .write_all(format!("{line}\r\n").as_bytes())
            .await
            .ok()?;
        stream.flush().await.ok()
    }

    async fn obey(&mut self, command: &str, about: &str) -> Option<()> {
        let known = match command {
            "USER" => {
                self.user = about.to_owned();
                self.is_in = false;
                "331 Please specify the password."
            }
            "PASS" => {
                self.is_in = self.shared.lets_in(&self.user, about);
                if self.is_in {
                    "230 Login successful."
                } else {
                    "530 Login incorrect."
                }
            }
            "FEAT" => {
                "211-Features:\r\n EPSV\r\n PASV\r\n PBSZ\r\n PROT\r\n SIZE\r\n UTF8\r\n211 End"
            }
            "SYST" => "215 UNIX Type: L8",
            "PBSZ" => "200 PBSZ set to 0.",
            "PROT" if about.eq_ignore_ascii_case("P") => "200 PROT now Private.",
            "PROT" => "536 Only the private way is possible.",
            "NOOP" => "200 NOOP ok.",
            _ if !self.is_in => "530 Please login with USER and PASS.",
            "OPTS" => "200 Always in UTF8 mode.",
            "TYPE" => "200 Switching to Binary mode.",
            "PWD" => return self.say(&format!("257 \"/{}\"", self.folder)).await,
            "CWD" => {
                let folder = self.path(about);
                let is_there =
                    self.has_stick() && self.shared.files(|files| files.is_folder(&folder));
                if is_there {
                    self.folder = folder;
                    "250 Directory successfully changed."
                } else {
                    "550 Failed to change directory."
                }
            }
            "PASV" | "EPSV" => return self.listen(command == "EPSV").await,
            "LIST" => return self.list(about).await,
            "SIZE" => {
                let name = self.path(about);
                match self
                    .shared
                    .files(|files| Some(files.get(&name)?.content.len()))
                {
                    Some(size) if self.has_stick() => {
                        return self.say(&format!("213 {size}")).await;
                    }
                    _ => "550 Could not get file size.",
                }
            }
            "MDTM" => {
                let name = self.path(about);
                match self
                    .shared
                    .files(|files| Some(Date::of(files.get(&name)?.at)))
                {
                    Some(at) if self.has_stick() => {
                        let digits: String = at
                            .in_a_name()
                            .chars()
                            .filter(char::is_ascii_digit)
                            .collect();
                        return self.say(&format!("213 {digits}")).await;
                    }
                    _ => "550 Could not get file modification time.",
                }
            }
            "DELE" => {
                let name = self.path(about);
                if self.can_write() && self.shared.files(|files| files.delete(&name)) {
                    "250 Delete operation successful."
                } else {
                    "550 Delete operation failed."
                }
            }
            "RETR" => return self.fetch(about).await,
            "STOR" => return self.store(about).await,
            _ => "500 Unknown command.",
        };
        self.say(known).await
    }

    /// The name on the stick, without a slash at the beginning.
    fn path(&self, about: &str) -> String {
        let whole = if about.starts_with('/') || self.folder.is_empty() {
            about.to_owned()
        } else {
            format!("{}/{about}", self.folder)
        };
        let mut parts: Vec<&str> = Vec::new();
        for part in whole.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                part => parts.push(part),
            }
        }
        parts.join("/")
    }

    fn has_stick(&self) -> bool {
        match self.shared.habit(|habits| habits.stick) {
            Stick::Good | Stick::ReadOnly | Stick::Unknown => true,
            Stick::None | Stick::Faulty => false,
        }
    }

    fn can_write(&self) -> bool {
        self.has_stick() && self.shared.habit(|habits| habits.stick) != Stick::ReadOnly
    }

    async fn listen(&mut self, is_new_form: bool) -> Option<()> {
        let (listener, port) = free_port(self.address)?;
        self.data = Some(listener);
        let line = match self.address {
            IpAddr::V4(address) if !is_new_form => {
                let [a, b, c, d] = address.octets();
                format!(
                    "227 Entering Passive Mode ({a},{b},{c},{d},{},{}).",
                    port >> 8,
                    port & 0xFF
                )
            }
            _ => format!("229 Entering Extended Passive Mode (|||{port}|)"),
        };
        self.say(&line).await
    }

    /// Waits for the connection for the data. It has to continue the encryption of this one.
    async fn data(&mut self, says: &str) -> Option<Result<TlsStream<TcpStream>, &'static str>> {
        const NOT_THERE: &str = "425 Failed to establish connection.";
        let Some(listener) = self.data.take() else {
            return Some(Err("425 Use PORT or PASV first."));
        };
        let Ok(Ok((stream, _))) = timeout(FOR_DATA, listener.accept()).await else {
            return Some(Err(NOT_THERE));
        };
        stream.set_nodelay(true).ok()?;
        self.say(says).await?;
        let Ok(Ok(stream)) = timeout(FOR_DATA, self.acceptor.accept(stream)).await else {
            return Some(Err(NOT_THERE));
        };
        if stream.get_ref().1.handshake_kind() == Some(HandshakeKind::Resumed) {
            Some(Ok(stream))
        } else {
            Some(Err(
                "522 SSL connection failed; session reuse required: see require_ssl_reuse option",
            ))
        }
    }

    async fn list(&mut self, about: &str) -> Option<()> {
        // Some clients ask for hidden files or for a long list. It is always the same one.
        let about = if about.starts_with('-') { "" } else { about };
        let folder = self.path(about);
        let text = if self.has_stick() {
            self.shared.files(|files| files.list(&folder))
        } else {
            String::new()
        };
        match self.data("150 Here comes the directory listing.").await? {
            Ok(stream) => {
                let end = self.give(stream, text.as_bytes(), None).await;
                self.answer(&end, "226 Directory send OK.").await
            }
            Err(problem) => self.say(problem).await,
        }
    }

    async fn fetch(&mut self, about: &str) -> Option<()> {
        let name = self.path(about);
        let content = self
            .shared
            .files(|files| files.get(&name).map(|file| Arc::clone(&file.content)));
        let Some(content) = content.filter(|_| self.has_stick()) else {
            return self.say("550 Failed to open file.").await;
        };
        let says = format!(
            "150 Opening BINARY mode data connection ({} bytes).",
            content.len()
        );
        match self.data(&says).await? {
            Ok(stream) => {
                let cut = self.shared.habit(|habits| habits.cut_transfer_after);
                let end = self.give(stream, &content, cut).await;
                self.answer(&end, "226 Transfer complete.").await
            }
            Err(problem) => self.say(problem).await,
        }
    }

    async fn answer(&mut self, end: &End, complete: &str) -> Option<()> {
        match end {
            End::Complete => self.say(complete).await,
            End::Cut => self.say("426 Connection closed; transfer aborted.").await,
            End::Lost => self.say("426 Failure writing network stream.").await,
        }
    }

    /// Sends bytes to the client, and ends as the printer does: the connection is simply over.
    async fn give(
        &mut self,
        mut stream: TlsStream<TcpStream>,
        content: &[u8],
        cut: Option<u64>,
    ) -> End {
        let whole = content.len();
        let length = cut.map_or(whole, |cut| {
            usize::try_from(cut).unwrap_or(whole).min(whole)
        });
        let mut pace = Pace::new(&self.shared);
        for part in content[..length].chunks(PORTION) {
            let is_written = stream.write_all(part).await.is_ok();
            if !is_written || !self.holds_back(pace.after(part.len())).await {
                return End::Lost;
            }
        }
        if self.close(stream).await.is_err() {
            End::Lost
        } else if length < whole {
            End::Cut
        } else {
            End::Complete
        }
    }

    async fn close(&self, mut stream: TlsStream<TcpStream>) -> io::Result<()> {
        stream.flush().await?;
        if self.shared.habit(|habits| habits.no_farewell) {
            // Only the network connection ends, and the encryption never hears of it.
            stream.get_mut().0.shutdown().await?;
        } else {
            stream.shutdown().await?;
        }
        // What the client still says is read, or else it would lose the last bytes.
        let mut rest = [0; 256];
        let quiet = async { while matches!(stream.read(&mut rest).await, Ok(1..)) {} };
        timeout(Duration::from_secs(1), quiet).await.ok();
        Ok(())
    }

    async fn store(&mut self, about: &str) -> Option<()> {
        let name = self.path(about);
        if name.is_empty() || !self.can_write() {
            return self.say("553 Could not create file.").await;
        }
        let mut stream = match self.data("150 Ok to send data.").await? {
            Ok(stream) => stream,
            Err(problem) => return self.say(problem).await,
        };
        let cut = self
            .shared
            .habit(|habits| habits.cut_transfer_after)
            .and_then(|cut| usize::try_from(cut).ok());
        let mut content = Vec::new();
        let mut portion = vec![0; PORTION];
        let mut pace = Pace::new(&self.shared);
        let end = loop {
            match stream.read(&mut portion).await {
                Ok(0) => break End::Complete,
                Ok(length) => {
                    content.extend_from_slice(&portion[..length]);
                    if let Some(cut) = cut.filter(|&cut| content.len() >= cut) {
                        content.truncate(cut);
                        break End::Cut;
                    }
                    if !self.holds_back(pace.after(length)).await {
                        break End::Lost;
                    }
                }
                // The client has no farewell either. For the printer the file is complete.
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => break End::Complete,
                Err(_) => break End::Lost,
            }
        };
        if matches!(end, End::Complete) && !self.shared.habit(|habits| habits.no_farewell) {
            stream.shutdown().await.ok();
        }
        drop(stream);
        // A stick may refuse the new file even after it has taken every byte.
        if self
            .shared
            .habit(|habits| habits.refuse.contains_key("STOR"))
        {
            return self.say("553 Could not create file.").await;
        }
        self.shared.files(|files| files.put(&name, content));
        self.answer(&end, "226 Transfer complete.").await
    }

    /// Lets the transfer wait for a slow stick. Answers with false if the client has left meanwhile, so that
    /// the place is free for the next one at once.
    async fn holds_back(&mut self, time: Option<Duration>) -> bool {
        let Some(time) = time else {
            return true;
        };
        let leaves = async {
            // A command that arrives now stays where it is until the transfer is over.
            if let Ok([_, ..]) = self.control.fill_buf().await {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            () = tokio::time::sleep(time) => true,
            () = leaves => false,
        }
    }
}

/// Holds a transfer back when the stick is supposed to be slow.
struct Pace {
    /// Bytes in a second.
    rate: Option<u64>,
    since: Instant,
    bytes: u64,
}

impl Pace {
    fn new(shared: &Shared) -> Self {
        Self {
            rate: shared.habit(|habits| habits.transfer_rate),
            since: Instant::now(),
            bytes: 0,
        }
    }

    /// How long the transfer has to wait after so many more bytes, if the stick is slow at all.
    fn after(&mut self, bytes: usize) -> Option<Duration> {
        self.bytes += bytes as u64;
        let rate = self.rate.filter(|&rate| rate > 0)?;
        let due = Duration::from_secs_f64(self.bytes as f64 / rate as f64);
        Some(due.saturating_sub(self.since.elapsed()))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::net::Ipv4Addr;

    use super::*;

    #[tokio::test]
    async fn two_printers_never_get_the_same_port() {
        let here = Ipv4Addr::LOCALHOST.into();
        let doors = [free_port(here), free_port(here), free_port(here)];
        let ports: BTreeSet<u16> = doors.iter().flatten().map(|(_, port)| *port).collect();
        assert_eq!(ports.len(), 3, "{ports:?}");
    }
}
