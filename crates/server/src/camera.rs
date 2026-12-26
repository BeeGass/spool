//! The live picture. The camera program fetches it from the printer, unchanged, and runs only while
//! somebody watches. The printer sends it once, however many watch.
//!
//! The service keeps what has come since the last whole picture. So a second phone, or one that comes back,
//! sees something at once. A phone on a slow line loses pictures, and never holds up anybody else.

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use spool_core::time::{Now, SECOND};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::select;
use tokio::sync::{broadcast, watch};
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_util::sync::CancellationToken;

use crate::clock::Clock;
use crate::door::Door;
use crate::mp4;
use crate::mqtt::USER;
use crate::store;
use crate::system;
use crate::trouble::Trouble;

/// After the last one has left, somebody may come back a moment later.
const STAYS: u64 = 30 * SECOND;

/// Every kind of picture that Chrome on the phone can show. The printer's is one of them.
const KINDS: &str = "avc1.640029,avc1.64002A,avc1.640033,hvc1.1.6.L153.B0";

/// How long the program may take to start, the printer to send its first picture, and each one after that.
const TO_START: Duration = Duration::from_secs(5);
const TO_BEGIN: Duration = Duration::from_secs(15);
const TO_GO_ON: Duration = Duration::from_secs(10);

/// The pauses between the tries, in seconds.
const PAUSES: [u64; 4] = [5, 10, 30, 60];

/// So many pieces wait for a viewer. One that falls behind further loses the oldest.
const QUEUE: usize = 128;

/// More than this is not kept for those who come later. They then wait for the next whole picture.
const LARGEST_GROUP: usize = 4 * 1024 * 1024;

/// One message for those who watch. `number` counts the streams, so that nobody mixes up two of them.
#[derive(Clone, Debug)]
pub enum Piece {
    /// `kind` has to be told to the phone, and `beginning` stands in front of all pictures.
    Starts {
        number: u64,
        kind: Arc<str>,
        beginning: Bytes,
    },
    Picture {
        number: u64,
        /// It can be shown without the ones before it.
        whole: bool,
        bytes: Bytes,
    },
    Nothing,
}

/// What a single picture is made from.
#[derive(Clone, Debug)]
pub struct Frame {
    pub beginning: Bytes,
    pub picture: Bytes,
    pub at: Now,
}

#[derive(Debug)]
pub struct Camera {
    clock: Clock,
    head: Mutex<Head>,
    pieces: broadcast::Sender<Piece>,
    viewers: watch::Sender<Viewers>,
}

#[derive(Debug, Default)]
struct Head {
    number: u64,
    state: State,
    /// Everything since the last whole picture, which stands first.
    group: Vec<Bytes>,
    size: usize,
    whole_at: Option<Now>,
}

#[derive(Debug, Default)]
enum State {
    /// Nobody watches, or the first picture is still on its way.
    #[default]
    Waits,
    /// The last try has brought no picture.
    Nothing,
    Runs {
        kind: Arc<str>,
        beginning: Bytes,
    },
}

#[derive(Clone, Copy, Debug, Default)]
struct Viewers {
    now: usize,
    /// The program keeps running until then, although nobody watches.
    until: Option<Instant>,
}

/// Somebody who watches. The camera program runs as long as there is one.
#[derive(Debug)]
pub struct Watching {
    camera: Arc<Camera>,
    /// They may come back.
    stays: bool,
}

/// How to run the camera program.
#[derive(Clone, Debug)]
pub struct Program {
    pub go2rtc: PathBuf,
    /// A folder in memory that only the service can read.
    pub run: PathBuf,
    /// Where the printer sends its picture from.
    pub port: u16,
    pub door: Door,
    pub trouble: Trouble,
    /// Whether the printer has shown the right certificate and let the service in. The camera program cannot
    /// check that, so it does not get to know the code before.
    pub is_in: watch::Receiver<bool>,
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("the camera program could not be run: {0}")]
    Program(#[from] io::Error),
    #[error("the camera program did not answer: {0}")]
    Talk(#[from] tungstenite::Error),
    #[error("the printer sent no picture")]
    NoPicture,
}

/// What the camera program says in between.
#[derive(Deserialize)]
struct Said {
    #[serde(rename = "type")]
    about: String,
    #[serde(default)]
    value: String,
}

/// The program while it runs. Its files go away with it.
struct Running {
    child: Child,
    config: PathBuf,
    listens: Listens,
}

/// Where the camera program can be reached, and by nobody but this service.
enum Listens {
    /// A socket in a folder of the service's own.
    #[cfg(unix)]
    Socket(PathBuf),
    /// A port of this machine. Other programs here could open it, so it wants a password.
    Port { port: u16, password: String },
}

/// What the camera program is talked to through.
trait Way: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Way for T {}

type Talk = WebSocketStream<Box<dyn Way>>;

impl Camera {
    pub fn new(clock: Clock) -> Arc<Self> {
        Arc::new(Self {
            clock,
            head: Mutex::default(),
            pieces: broadcast::Sender::new(QUEUE),
            viewers: watch::Sender::default(),
        })
    }

    /// For a phone. The program goes on for a while after the last one has left.
    pub fn watch(self: &Arc<Self>) -> Watching {
        self.look(true)
    }

    /// For a single picture that nobody waits for.
    pub fn glance(self: &Arc<Self>) -> Watching {
        self.look(false)
    }

    fn look(self: &Arc<Self>, stays: bool) -> Watching {
        self.viewers.send_modify(|viewers| viewers.now += 1);
        Watching {
            camera: Arc::clone(self),
            stays,
        }
    }

    /// What a new viewer gets first, and where the rest comes from.
    pub fn join(&self) -> (Vec<Piece>, broadcast::Receiver<Piece>) {
        let head = self.head();
        let rest = self.pieces.subscribe();
        let first = match &head.state {
            State::Waits => Vec::new(),
            State::Nothing => vec![Piece::Nothing],
            State::Runs { kind, beginning } => {
                let starts = Piece::Starts {
                    number: head.number,
                    kind: Arc::clone(kind),
                    beginning: beginning.clone(),
                };
                let group = head.group.iter().enumerate();
                let pictures = group.map(|(at, bytes)| Piece::Picture {
                    number: head.number,
                    whole: at == 0,
                    bytes: bytes.clone(),
                });
                [starts].into_iter().chain(pictures).collect()
            }
        };
        (first, rest)
    }

    /// A whole picture that is at most so old, in milliseconds. Waits for the next one if need be. `None`
    /// when the camera shows nothing.
    pub async fn frame(&self, age: u64) -> Option<Frame> {
        let mut rest = {
            let head = self.head();
            if matches!(head.state, State::Nothing) {
                return None;
            }
            if let (State::Runs { beginning, .. }, Some(at), Some(picture)) =
                (&head.state, head.whole_at, head.group.first())
                && self.clock.now().up.since(at.up) <= age
            {
                return Some(Frame {
                    beginning: beginning.clone(),
                    picture: picture.clone(),
                    at,
                });
            }
            self.pieces.subscribe()
        };
        loop {
            match rest.recv().await {
                Ok(Piece::Picture { whole: true, .. }) => {
                    let head = self.head();
                    if let (State::Runs { beginning, .. }, Some(at), Some(picture)) =
                        (&head.state, head.whole_at, head.group.first())
                    {
                        return Some(Frame {
                            beginning: beginning.clone(),
                            picture: picture.clone(),
                            at,
                        });
                    }
                }
                Ok(Piece::Nothing) | Err(broadcast::error::RecvError::Closed) => return None,
                Ok(Piece::Starts { .. } | Piece::Picture { .. })
                | Err(broadcast::error::RecvError::Lagged(_)) => {}
            }
        }
    }

    pub async fn run(self: Arc<Self>, mut program: Program, stop: CancellationToken) {
        let watching = async {
            loop {
                self.is_watched().await;
                select! {
                    () = self.show(&mut program) => {}
                    () = self.is_left() => {}
                }
                let mut head = self.head();
                *head = Head {
                    number: head.number,
                    ..Head::default()
                };
            }
        };
        select! {
            () = stop.cancelled() => {}
            () = watching => {}
        }
    }

    /// Shows the picture, and tries again when there is none.
    async fn show(&self, program: &mut Program) {
        let mut failed = 0;
        loop {
            while !*program.is_in.borrow_and_update() {
                self.has_nothing();
                if program.is_in.changed().await.is_err() {
                    return std::future::pending().await;
                }
            }
            let mut showed = false;
            let ended = self.pass_on(program, &mut showed).await;
            self.has_nothing();
            if showed {
                failed = 0;
                self.clock.sleep(SECOND).await;
                continue;
            }
            // That the printer sends no picture is no trouble. It may be off.
            if let Err(Error::Program(error)) = ended {
                program.trouble.say("the camera program", error);
            }
            self.clock.sleep(PAUSES[failed] * SECOND).await;
            failed = (failed + 1).min(PAUSES.len() - 1);
        }
    }

    /// Runs the program and passes its pictures on until they end. `showed` says that there were some.
    async fn pass_on(&self, program: &Program, showed: &mut bool) -> Result<(), Error> {
        let mut running = program.start().await?;
        let mut talk = running.talk().await?;
        let ask = json!({ "type": "mse", "value": KINDS }).to_string();
        talk.send(Message::text(ask)).await?;
        let kind = loop {
            match next(&mut talk, TO_BEGIN).await? {
                Message::Text(text) => {
                    let said: Said = serde_json::from_str(&text).map_err(|_| Error::NoPicture)?;
                    match said.about.as_str() {
                        "mse" => break said.value,
                        "error" => return Err(Error::NoPicture),
                        _ => {}
                    }
                }
                Message::Close(_) => return Ok(()),
                _ => {}
            }
        };
        let mut begun = false;
        let mut patience = TO_BEGIN;
        loop {
            match next(&mut talk, patience).await? {
                Message::Binary(beginning) if !begun => {
                    begun = true;
                    self.begins(kind.trim().into(), beginning);
                }
                Message::Binary(picture) => {
                    self.goes_on(picture);
                    *showed = true;
                    patience = TO_GO_ON;
                }
                Message::Close(_) => return Ok(()),
                _ => {}
            }
        }
    }

    fn begins(&self, kind: Arc<str>, beginning: Bytes) {
        let mut head = self.head();
        head.number += 1;
        head.group.clear();
        head.size = 0;
        head.whole_at = None;
        head.state = State::Runs {
            kind: Arc::clone(&kind),
            beginning: beginning.clone(),
        };
        self.send(Piece::Starts {
            number: head.number,
            kind,
            beginning,
        });
    }

    fn goes_on(&self, bytes: Bytes) {
        let mut head = self.head();
        // The program always begins with a whole picture.
        let first = head.whole_at.is_none();
        let whole = first || mp4::starts_anew(&bytes);
        if whole {
            head.group.clear();
            head.size = 0;
            head.whole_at = Some(self.clock.now());
        }
        if whole || !head.group.is_empty() {
            head.size += bytes.len();
            head.group.push(bytes.clone());
            if head.size > LARGEST_GROUP {
                head.group = Vec::new();
            }
        }
        self.send(Piece::Picture {
            number: head.number,
            whole,
            bytes,
        });
    }

    fn has_nothing(&self) {
        let mut head = self.head();
        if !matches!(head.state, State::Nothing) {
            head.state = State::Nothing;
            head.group = Vec::new();
            head.whole_at = None;
            self.send(Piece::Nothing);
        }
    }

    /// With the head locked, so that nobody who joins misses a piece or gets one twice.
    fn send(&self, piece: Piece) {
        // Without a receiver it is only for those who come later.
        self.pieces.send(piece).unwrap_or_default();
    }

    fn head(&self) -> MutexGuard<'_, Head> {
        self.head.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn is_watched(&self) {
        let mut viewers = self.viewers.subscribe();
        // The sender is part of `self`, so it cannot be gone.
        drop(viewers.wait_for(|viewers| viewers.now > 0).await);
    }

    /// Nobody watches any more, and the time after that is over too.
    async fn is_left(&self) {
        let mut viewers = self.viewers.subscribe();
        loop {
            let Viewers { now, until } = *viewers.borrow_and_update();
            let over = async {
                match until {
                    _ if now > 0 => std::future::pending().await,
                    Some(until) => sleep_until(until).await,
                    None => {}
                }
            };
            select! {
                () = over => return,
                changed = viewers.changed() => if changed.is_err() { return },
            }
        }
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        let until = Instant::now() + self.camera.clock.takes(STAYS);
        self.camera.viewers.send_modify(|viewers| {
            viewers.now -= 1;
            if self.stays {
                viewers.until = Some(until);
            }
        });
    }
}

impl Program {
    async fn start(&self) -> Result<Running, Error> {
        let printer = self.door.now().ok_or(Error::NoPicture)?;
        let address = self.door.address(Some(&printer)).ok_or(Error::NoPicture)?;
        let config = self.run.join("camera.json");
        let listens = Listens::somewhere(&self.run)?;
        let from = format!(
            "rtspx://{USER}:{}@{}/streaming/live/1",
            encoded(&printer.code),
            SocketAddr::new(address, self.port)
        );
        // Nothing else is open, and there it answers nothing but the question for the picture.
        let mut api = listens.told();
        api["allow_paths"] = json!(["/api/ws"]);
        let content = json!({
            "app": { "modules": ["api", "ws", "mp4", "rtsp", "streams"] },
            "api": api,
            "rtsp": { "listen": "" },
            "webrtc": { "listen": "" },
            "streams": { "printer": from },
        });
        store::create(&config)?.write_all(content.to_string().as_bytes())?;
        let child = command(&self.go2rtc)
            .arg("-config")
            .arg(&config)
            // It keeps its memory small, because the unit has a limit for all of it together.
            .env("GOMEMLIMIT", "48MiB")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match child {
            Ok(child) => Ok(Running {
                child,
                config,
                listens,
            }),
            Err(error) => {
                store::remove_if_there(&config)?;
                Err(error.into())
            }
        }
    }
}

impl Listens {
    fn somewhere(run: &Path) -> io::Result<Self> {
        if let Some(socket) = Self::socket(run)? {
            return Ok(socket);
        }
        // Free now, and hardly taken in the moment until the program starts.
        let free = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        Ok(Self::Port {
            port: free.local_addr()?.port(),
            password: store::secret(),
        })
    }

    /// `None` where its name would be too long.
    #[cfg(unix)]
    fn socket(run: &Path) -> io::Result<Option<Self>> {
        // The system cuts longer ones off, at 104 or at 108 bytes.
        const LONGEST: usize = 100;
        let socket = run.join("camera");
        if socket.as_os_str().len() > LONGEST {
            return Ok(None);
        }
        store::remove_if_there(&socket)?;
        Ok(Some(Self::Socket(socket)))
    }

    /// The camera program has none there.
    #[cfg(not(unix))]
    fn socket(_: &Path) -> io::Result<Option<Self>> {
        Ok(None)
    }

    /// The part of the program's own settings about this.
    fn told(&self) -> serde_json::Value {
        match self {
            #[cfg(unix)]
            Self::Socket(socket) => json!({ "listen": "", "unix_listen": socket }),
            Self::Port { port, password } => json!({
                "listen": SocketAddr::from((Ipv4Addr::LOCALHOST, *port)).to_string(),
                "username": USER,
                "password": password,
                "local_auth": true,
            }),
        }
    }

    async fn open(&self) -> io::Result<Box<dyn Way>> {
        Ok(match self {
            #[cfg(unix)]
            Self::Socket(socket) => Box::new(tokio::net::UnixStream::connect(socket).await?),
            Self::Port { port, .. } => {
                Box::new(TcpStream::connect((Ipv4Addr::LOCALHOST, *port)).await?)
            }
        })
    }

    /// What has to stand in the question, if anything.
    fn password(&self) -> Option<HeaderValue> {
        match self {
            #[cfg(unix)]
            Self::Socket(_) => None,
            Self::Port { password, .. } => {
                let login = BASE64_STANDARD.encode(format!("{USER}:{password}"));
                HeaderValue::try_from(format!("Basic {login}")).ok()
            }
        }
    }
}

impl Running {
    /// Waits until the program listens, and opens the line that brings the pictures.
    async fn talk(&mut self) -> Result<Talk, Error> {
        let connected = async {
            loop {
                if let Ok(stream) = self.listens.open().await {
                    return Ok(stream);
                }
                if let Some(status) = self.child.try_wait()? {
                    return Err(io::Error::other(format!("it ended at once, {status}")));
                }
                sleep(Duration::from_millis(10)).await;
            }
        };
        let stream = match timeout(TO_START, connected).await {
            Ok(stream) => stream?,
            Err(_) => return Err(io::Error::from(io::ErrorKind::TimedOut).into()),
        };
        // It has read the access code by now, so the file does not have to be there any longer.
        store::remove_if_there(&self.config)?;
        let mut question = "ws://localhost/api/ws?src=printer".into_client_request()?;
        if let Some(password) = self.listens.password() {
            question.headers_mut().insert(AUTHORIZATION, password);
        }
        let (talk, _) = tokio_tungstenite::client_async(question, stream).await?;
        Ok(talk)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // The program itself is ended by the library when `child` goes away. What cannot be removed here is
        // removed before the next start.
        store::remove_if_there(&self.config).unwrap_or_default();
        #[cfg(unix)]
        if let Listens::Socket(socket) = &self.listens {
            store::remove_if_there(socket).unwrap_or_default();
        }
    }
}

async fn next(talk: &mut Talk, patience: Duration) -> Result<Message, Error> {
    match timeout(patience, talk.next()).await {
        Ok(Some(message)) => Ok(message?),
        Ok(None) | Err(_) => Err(Error::NoPicture),
    }
}

/// A helper program. It learns nothing of what the service was started with, and ends with whoever has
/// started it.
pub fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_clear().kill_on_drop(true);
    for name in system::SURROUNDINGS {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    // Otherwise a black window would open for each of them.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    command
}

/// For the place in an address where the password stands.
fn encoded(text: &str) -> String {
    text.bytes().fold(String::new(), |mut encoded, byte| {
        if byte.is_ascii_alphanumeric() {
            encoded.push(char::from(byte));
        } else {
            write!(encoded, "%{byte:02X}").expect("a String takes everything");
        }
        encoded
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(whole: bool, content: u8) -> Bytes {
        mp4::tests::picture(whole, &[content]).into()
    }

    fn contents(pieces: &[Piece]) -> Vec<(u64, bool, u8)> {
        let content = |piece: &Piece| match piece {
            Piece::Starts { number, .. } => (*number, false, b'S'),
            Piece::Picture {
                number,
                whole,
                bytes,
            } => (*number, *whole, bytes[bytes.len() - 1]),
            Piece::Nothing => (0, false, b'-'),
        };
        pieces.iter().map(content).collect()
    }

    #[tokio::test]
    async fn whoever_comes_later_begins_with_the_last_whole_picture() {
        let camera = Camera::new(Clock::of_the_machine());
        assert!(camera.join().0.is_empty());
        camera.begins("video/mp4".into(), Bytes::from_static(b"head"));
        for (whole, content) in [(true, 1), (false, 2), (true, 3), (false, 4)] {
            camera.goes_on(picture(whole, content));
        }
        let (first, mut rest) = camera.join();
        assert_eq!(
            contents(&first),
            [(1, false, b'S'), (1, true, 3), (1, false, 4)]
        );
        camera.goes_on(picture(false, 5));
        let next = rest.recv().await.expect("a piece");
        assert_eq!(contents(&[next]), [(1, false, 5)]);
        camera.has_nothing();
        assert_eq!(contents(&camera.join().0), [(0, false, b'-')]);
        camera.begins("video/mp4".into(), Bytes::from_static(b"head"));
        assert_eq!(contents(&camera.join().0), [(2, false, b'S')]);
    }

    #[tokio::test]
    async fn a_single_picture_is_new_enough_or_waits_for_the_next() {
        let camera = Camera::new(Clock::of_the_machine());
        camera.begins("video/mp4".into(), Bytes::from_static(b"head"));
        camera.goes_on(picture(true, 1));
        camera.goes_on(picture(false, 2));
        let frame = camera.frame(5000).await.expect("a picture");
        assert_eq!(frame.picture.last(), Some(&1));
        assert_eq!(&frame.beginning[..], b"head");

        tokio::time::sleep(Duration::from_millis(5)).await;
        let other = Arc::clone(&camera);
        let waits = tokio::spawn(async move { other.frame(1).await });
        tokio::time::sleep(Duration::from_millis(5)).await;
        camera.goes_on(picture(false, 3));
        camera.goes_on(picture(true, 4));
        let frame = waits.await.expect("no panic").expect("a picture");
        assert_eq!(frame.picture.last(), Some(&4));

        camera.has_nothing();
        assert!(camera.frame(5000).await.is_none());
    }

    #[tokio::test]
    async fn the_program_stays_for_a_while_after_the_last_viewer() {
        // 30 seconds are 60 milliseconds.
        let camera = Camera::new(Clock::from(Default::default(), 500));
        let glance = camera.glance();
        camera.is_watched().await;
        drop(glance);
        let left = timeout(Duration::from_millis(20), camera.is_left()).await;
        assert!(left.is_ok(), "a glance does not keep it");
        drop(camera.watch());
        let left = timeout(Duration::from_millis(20), camera.is_left()).await;
        assert!(left.is_err(), "a viewer may come back");
        let left = timeout(Duration::from_millis(200), camera.is_left()).await;
        assert!(left.is_ok(), "but not for ever");
    }

    #[test]
    fn a_code_cannot_change_the_address() {
        assert_eq!(encoded("12345678"), "12345678");
        assert_eq!(encoded("a@b/c:ü"), "a%40b%2Fc%3A%C3%BC");
    }

    #[test]
    fn a_port_wants_a_password_and_a_socket_none() {
        let folder = tempfile::tempdir().expect("a folder");
        let far = folder.path().join("a".repeat(100));
        let port = Listens::somewhere(&far).expect("a port");
        let told = port.told();
        assert_eq!(told["local_auth"], true);
        assert!(
            told["password"]
                .as_str()
                .is_some_and(|word| word.len() >= 32)
        );
        assert!(
            told["listen"]
                .as_str()
                .is_some_and(|at| at.starts_with("127.0.0.1:"))
        );
        assert!(port.password().is_some());
        #[cfg(unix)]
        {
            let socket = Listens::Socket("camera".into());
            assert_eq!(socket.told()["listen"], "");
            assert!(socket.password().is_none());
        }
    }
}
