//! The port for the camera: RTSP inside of TLS, with the pictures in between the words.

use std::fmt::Write as _;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::{Buf, BufMut, Bytes, BytesMut};
use md5::{Digest, Md5};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{Interval, MissedTickBehavior, interval, timeout};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::film::{Film, Frame, RATE, Viewer};
use crate::shared::{Shared, USER};

const REALM: &str = "printer";

/// So long a client may say nothing, and so long the first picture may take.
const PATIENCE: Duration = Duration::from_secs(60);
const FIRST_PICTURE: Duration = Duration::from_secs(30);

/// The most bytes of a picture in one packet.
const PACKET: usize = 1300;

/// H.264, as the description of the stream calls it.
const KIND: u8 = 96;

/// The clock of a video stream runs this much from one picture to the next.
const STEP: u32 = 90_000 / RATE;

/// How a client asks for something.
#[derive(Debug, PartialEq)]
struct Request {
    method: String,
    address: String,
    /// The names are in small letters.
    headers: Vec<(String, String)>,
}

impl Request {
    /// Takes one from the beginning of the bytes. `None` if it is not complete.
    fn take(bytes: &mut BytesMut) -> Option<Self> {
        loop {
            // Notes about lost packets come in between, in the same form as the pictures.
            if bytes.first() == Some(&b'$') {
                let length = usize::from(u16::from_be_bytes([*bytes.get(2)?, *bytes.get(3)?]));
                if bytes.len() < 4 + length {
                    return None;
                }
                bytes.advance(4 + length);
                continue;
            }
            let end = bytes.windows(4).position(|end| end == b"\r\n\r\n")?;
            let text = String::from_utf8_lossy(&bytes[..end]).into_owned();
            let mut lines = text.lines();
            let mut words = lines.next().unwrap_or("").split(' ');
            let request = Self {
                method: words.next().unwrap_or("").to_owned(),
                address: words.next().unwrap_or("").to_owned(),
                headers: lines
                    .filter_map(|line| line.split_once(':'))
                    .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
                    .collect(),
            };
            let body = request
                .header("content-length")
                .and_then(|length| length.parse().ok())
                .unwrap_or(0);
            if bytes.len() < end + 4 + body {
                return None;
            }
            bytes.advance(end + 4 + body);
            return Some(request);
        }
    }

    fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(known, _)| known == name);
        found.map(|(_, value)| value.as_str())
    }

    /// Whether it shows that the client knows the code. The code itself is never sent.
    fn is_allowed(&self, nonce: &str, code: &str) -> bool {
        let given = self
            .header("authorization")
            .and_then(|value| value.strip_prefix("Digest "));
        let part = |name: &str| {
            given?
                .split(',')
                .filter_map(|part| part.trim().split_once('='))
                .find(|(known, _)| *known == name)
                .map(|(_, value)| value.trim_matches('"'))
        };
        let address = part("uri").unwrap_or("");
        let who = digest(&format!("{USER}:{REALM}:{code}"));
        let what = digest(&format!("{}:{address}", self.method));
        part("username") == Some(USER)
            && part("nonce") == Some(nonce)
            && part("response") == Some(&digest(&format!("{who}:{nonce}:{what}")))
    }
}

fn digest(text: &str) -> String {
    Md5::digest(text)
        .iter()
        .fold(String::new(), |mut text, byte| {
            write!(text, "{byte:02x}").expect("a String takes everything");
            text
        })
}

struct Session {
    stream: TlsStream<TcpStream>,
    arrived: BytesMut,
    nonce: String,
    viewer: Viewer,
    channel: u8,
    is_set_up: bool,
    pump: Option<Pump>,
}

/// Sends the film, picture by picture.
struct Pump {
    film: Arc<Film>,
    next: usize,
    clock: Interval,
    packet: u16,
    time: u32,
}

/// One viewer.
pub async fn serve(shared: Arc<Shared>, acceptor: TlsAcceptor, stream: TcpStream) -> Option<()> {
    if !shared.habit(|habits| habits.liveview) {
        return None;
    }
    let stream = acceptor.accept(stream).await.ok()?;
    let mut session = Session {
        stream,
        arrived: BytesMut::with_capacity(4096),
        nonce: format!("{:016x}", RandomState::new().build_hasher().finish()),
        viewer: Viewer::new(Arc::clone(&shared)),
        channel: 0,
        is_set_up: false,
        pump: None,
    };
    loop {
        while let Some(request) = Request::take(&mut session.arrived) {
            session.answer(&request).await?;
        }
        let Session {
            stream,
            arrived,
            pump,
            ..
        } = &mut session;
        // Whoever watches may be silent for as long as it wants.
        let patience = if pump.is_some() {
            Duration::MAX
        } else {
            PATIENCE
        };
        let next_picture = async {
            match pump {
                Some(pump) => pump.clock.tick().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            read = timeout(patience, stream.read_buf(arrived)) => if read.ok()?.ok()? == 0 {
                return None;
            },
            _ = next_picture => session.show().await?,
        }
    }
}

impl Session {
    /// The film, as soon as there is one.
    async fn film(&mut self) -> Option<Arc<Film>> {
        let film = self.viewer.film.wait_for(Option::is_some);
        let film = timeout(FIRST_PICTURE, film).await.ok()?.ok()?;
        film.clone()
    }

    async fn answer(&mut self, request: &Request) -> Option<()> {
        const OK: &str = "200 OK";
        let is_open = matches!(request.method.as_str(), "OPTIONS");
        if !is_open && !request.is_allowed(&self.nonce, &self.viewer.shared.options.code) {
            let ask = format!(
                "WWW-Authenticate: Digest realm=\"{REALM}\", nonce=\"{}\"\r\n",
                self.nonce
            );
            return self.say(request, "401 Unauthorized", &ask, "").await;
        }
        let (status, headers, body) = match request.method.as_str() {
            "OPTIONS" => {
                let methods =
                    "Public: OPTIONS, DESCRIBE, SETUP, TEARDOWN, PLAY, PAUSE, GET_PARAMETER\r\n";
                (OK, methods.to_owned(), String::new())
            }
            "DESCRIBE" if !request.address.contains("/streaming/live/1") => {
                ("404 Stream Not Found", String::new(), String::new())
            }
            "DESCRIBE" => match self.film().await {
                Some(film) => (
                    OK,
                    format!(
                        "Content-Base: {}/\r\nContent-Type: application/sdp\r\n",
                        request.address.trim_end_matches('/')
                    ),
                    description(&film),
                ),
                None => ("503 Service Unavailable", String::new(), String::new()),
            },
            "SETUP" => match channel(request.header("transport").unwrap_or("")) {
                Some(channel) => {
                    self.channel = channel;
                    self.is_set_up = true;
                    let transport = format!(
                        "Transport: RTP/AVP/TCP;unicast;interleaved={channel}-{}\r\n",
                        channel.wrapping_add(1)
                    );
                    (OK, transport, String::new())
                }
                None => ("461 Unsupported Transport", String::new(), String::new()),
            },
            "PLAY" if self.is_set_up => {
                let film = self.film().await?;
                let mut clock = interval(Duration::from_secs(1) / RATE);
                clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
                self.pump = Some(Pump {
                    film,
                    next: 0,
                    clock,
                    packet: 0,
                    time: 0,
                });
                (OK, "Range: npt=0.000-\r\n".to_owned(), String::new())
            }
            "PLAY" => (
                "455 Method Not Valid in This State",
                String::new(),
                String::new(),
            ),
            "PAUSE" => {
                self.pump = None;
                (OK, String::new(), String::new())
            }
            "GET_PARAMETER" | "SET_PARAMETER" | "TEARDOWN" => (OK, String::new(), String::new()),
            _ => ("501 Not Implemented", String::new(), String::new()),
        };
        self.say(request, status, &headers, &body).await?;
        if request.method == "TEARDOWN" {
            self.stream.shutdown().await.ok();
            return None;
        }
        Some(())
    }

    async fn say(
        &mut self,
        request: &Request,
        status: &str,
        headers: &str,
        body: &str,
    ) -> Option<()> {
        let number = request.header("cseq").unwrap_or("0");
        let mut text =
            format!("RTSP/1.0 {status}\r\nCSeq: {number}\r\nSession: 1;timeout=60\r\n{headers}");
        if !body.is_empty() {
            write!(text, "Content-Length: {}\r\n", body.len()).expect("a String takes everything");
        }
        text += "\r\n";
        text += body;
        self.stream.write_all(text.as_bytes()).await.ok()?;
        self.stream.flush().await.ok()
    }

    /// Sends the next picture. A new film begins where the old one has a whole picture too.
    async fn show(&mut self) -> Option<()> {
        let pump = self.pump.as_mut()?;
        let newest = self.viewer.film.borrow_and_update().clone();
        let mut is_new = false;
        if let Some(newest) = newest
            && pump.film.frames[pump.next].is_whole
            && !Arc::ptr_eq(&newest, &pump.film)
        {
            pump.film = newest;
            pump.next = 0;
            is_new = true;
        }
        let bytes = pump.packets(self.channel);
        self.stream.write_all(&bytes).await.ok()?;
        self.stream.flush().await.ok()?;
        if is_new {
            let changed = &self.viewer.shared.studio.changed;
            changed.send_replace(Some(SystemTime::now()));
        }
        Some(())
    }
}

/// The channel for the pictures. The one after it is for notes about them.
fn channel(transport: &str) -> Option<u8> {
    let way = transport.split(',').find(|way| way.contains("/TCP"))?;
    let channel = way
        .split(';')
        .find_map(|part| part.trim().strip_prefix("interleaved="))
        .and_then(|channels| channels.split('-').next()?.parse().ok());
    Some(channel.unwrap_or(0))
}

fn description(film: &Film) -> String {
    let [settings, more] = &film.settings;
    let profile = settings
        .get(1..4)
        .unwrap_or(&[0x42, 0xC0, 0x1F])
        .iter()
        .fold(String::new(), |mut text, byte| {
            write!(text, "{byte:02X}").expect("a String takes everything");
            text
        });
    format!(
        "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=streaming/live/1\r\nt=0 0\r\na=control:*\r\n\
         m=video 0 RTP/AVP {KIND}\r\nc=IN IP4 0.0.0.0\r\na=rtpmap:{KIND} H264/90000\r\n\
         a=fmtp:{KIND} packetization-mode=1;profile-level-id={profile};sprop-parameter-sets={},{}\r\n\
         a=framerate:{RATE}\r\na=control:track1\r\n",
        STANDARD.encode(settings),
        STANDARD.encode(more),
    )
}

impl Pump {
    /// The next picture in packets, each with its length in front.
    fn packets(&mut self, channel: u8) -> BytesMut {
        let film = Arc::clone(&self.film);
        let frame: &Frame = &film.frames[self.next];
        let mut bytes = BytesMut::new();
        let last = frame.parts.len().saturating_sub(1);
        for (n, unit) in frame.parts.iter().enumerate() {
            self.unit(&mut bytes, channel, unit, n == last);
        }
        self.next = (self.next + 1) % film.frames.len();
        self.time = self.time.wrapping_add(STEP);
        bytes
    }

    /// One unit of a picture, in several pieces if it is too long for one packet.
    fn unit(&mut self, bytes: &mut BytesMut, channel: u8, unit: &Bytes, is_last: bool) {
        const PIECE: u8 = 28;
        if unit.len() <= PACKET {
            self.packet(bytes, channel, &[], unit, is_last);
            return;
        }
        let (kind, content) = (unit[0], &unit[1..]);
        let count = content.len().div_ceil(PACKET);
        for (n, piece) in content.chunks(PACKET).enumerate() {
            let is_end = n + 1 == count;
            let place = u8::from(n == 0) << 7 | u8::from(is_end) << 6;
            let head = [kind & 0xE0 | PIECE, place | kind & 0x1F];
            self.packet(bytes, channel, &head, piece, is_last && is_end);
        }
    }

    fn packet(
        &mut self,
        bytes: &mut BytesMut,
        channel: u8,
        head: &[u8],
        content: &[u8],
        end: bool,
    ) {
        let length = 12 + head.len() + content.len();
        bytes.put_u8(b'$');
        bytes.put_u8(channel);
        bytes.put_u16(length as u16);
        bytes.put_u8(0x80);
        bytes.put_u8(u8::from(end) << 7 | KIND);
        bytes.put_u16(self.packet);
        bytes.put_u32(self.time);
        bytes.put_u32(0x5052_4E54);
        bytes.put_slice(head);
        bytes.put_slice(content);
        self.packet = self.packet.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_taken_one_by_one_with_notes_in_between() {
        let mut bytes = BytesMut::from(
            &b"$\x01\x00\x02abOPTIONS * RTSP/1.0\r\nCSeq: 1\r\n\r\nPLAY rtsps://a/b RTSP/1.0\r\nCSeq: 2\r\n"[..],
        );
        let first = Request::take(&mut bytes).expect("a request");
        assert_eq!(
            (first.method.as_str(), first.header("cseq")),
            ("OPTIONS", Some("1"))
        );
        assert_eq!(Request::take(&mut bytes), None);
        bytes.extend_from_slice(b"Content-Length: 3\r\n\r\nab");
        assert_eq!(Request::take(&mut bytes), None);
        bytes.extend_from_slice(b"c");
        assert_eq!(
            Request::take(&mut bytes).expect("a request").address,
            "rtsps://a/b"
        );
        assert!(bytes.is_empty());
    }

    #[test]
    fn only_the_right_code_gives_the_right_answer() {
        let ask = |code: &str| {
            let who = digest(&format!("bblp:{REALM}:{code}"));
            let what = digest("DESCRIBE:rtsps://a/b");
            let response = digest(&format!("{who}:17:{what}"));
            Request {
                method: "DESCRIBE".into(),
                address: "rtsps://a/b".into(),
                headers: vec![(
                    "authorization".into(),
                    format!(
                        "Digest username=\"bblp\", realm=\"{REALM}\", nonce=\"17\", uri=\"rtsps://a/b\", \
                         response=\"{response}\""
                    ),
                )],
            }
        };
        assert!(ask("12345678").is_allowed("17", "12345678"));
        assert!(!ask("12345679").is_allowed("17", "12345678"));
        assert!(!ask("12345678").is_allowed("18", "12345678"));
    }

    #[test]
    fn a_long_unit_is_sent_in_pieces() {
        let unit = Bytes::from([&[0x65][..], &[7; 2 * PACKET + 1]].concat());
        let film = Film {
            settings: [Bytes::new(), Bytes::new()],
            frames: vec![Frame {
                is_whole: true,
                parts: vec![unit],
            }],
        };
        let mut pump = Pump {
            film: Arc::new(film),
            next: 0,
            clock: {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("a runtime");
                runtime.block_on(async { interval(Duration::from_secs(1)) })
            },
            packet: 9,
            time: 0,
        };
        let bytes = pump.packets(0);
        let mut rest = &bytes[..];
        let mut seen = Vec::new();
        while !rest.is_empty() {
            let length = usize::from(u16::from_be_bytes([rest[2], rest[3]]));
            let packet = &rest[4..4 + length];
            seen.push((
                packet[1] >> 7,
                packet[3],
                packet[12],
                packet[13],
                packet.len() - 14,
            ));
            rest = &rest[4 + length..];
        }
        assert_eq!(
            seen,
            [
                (0, 9, 0x7C, 0x85, PACKET),
                (0, 10, 0x7C, 0x05, PACKET),
                (1, 11, 0x7C, 0x45, 1),
            ]
        );
    }
}
