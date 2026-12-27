//! Telling the phone when nobody has the app open. The messages go to a message server, `ntfy`, which brings
//! them to the phone. It runs on the same machine, or somewhere else behind `https`.

use std::fmt::Write as _;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::json;
use spool_core::api;
use spool_core::console::Alert;
use spool_core::time::{MINUTE, Moment, SECOND};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::select;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_util::sync::CancellationToken;

use crate::clock::Clock;
use crate::keeper::Keeper;
use crate::still::{Photo, Still};
use crate::trouble::Trouble;
use crate::trust;

/// An alert that does not get through is tried again for this long.
const TRIED_FOR: u64 = 10 * MINUTE;
/// Somebody who has pressed "Send a test alert" stands there and waits.
const TRIED_FOR_A_PRESS: u64 = 10 * SECOND;

/// How long the message server may take for one message.
const PATIENCE: Duration = Duration::from_secs(10);

/// How the others send an alert.
#[derive(Clone, Debug)]
pub struct Alerts(mpsc::UnboundedSender<(Alert, Option<u64>)>);

/// The other end of an `Alerts`.
pub struct Queue(mpsc::UnboundedReceiver<(Alert, Option<u64>)>);

/// Where the messages go: `http://127.0.0.1:2586/printer` or `https://ntfy.sh/a-name-nobody-guesses`.
pub struct Topic {
    host: String,
    path: String,
    /// `None` for one that is talked to in the open, which only makes sense on the same machine.
    encryption: Option<TlsConnector>,
    /// What the server wants to see before it takes a message.
    token: Option<String>,
}

#[derive(Clone)]
pub struct Sender {
    /// Without one the alerts cannot be sent.
    pub topic: Option<Arc<Topic>>,
    /// The address of the app, for the page that a tap opens.
    pub address: Arc<str>,
    pub still: Arc<Still>,
    pub keeper: Keeper,
    pub clock: Clock,
    pub trouble: Trouble,
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("the message server could not be reached: {0}")]
    Broke(#[from] io::Error),
    #[error("the message server took too long")]
    TooLong,
    #[error("the message server answered with {0}")]
    No(u16),
    #[error("there is no message server")]
    Nowhere,
}

impl Alerts {
    pub fn new() -> (Self, Queue) {
        let (alerts, queue) = mpsc::unbounded_channel();
        (Self(alerts), Queue(queue))
    }

    /// `press` is the press that asked for it, and hears whether it worked.
    pub fn send(&self, alert: Alert, press: Option<u64>) {
        // The other side only goes away when the service ends.
        self.0.send((alert, press)).unwrap_or_default();
    }
}

impl Topic {
    pub fn parse(address: &str, token: Option<&str>) -> Option<Self> {
        let (rest, encryption) = match address.strip_prefix("https://") {
            Some(rest) => (rest, Some(Arc::new(trust::known_to_everybody()).into())),
            None => (address.strip_prefix("http://")?, None),
        };
        let (host, path) = rest.trim_end_matches('/').split_once('/')?;
        let fits =
            |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic());
        let token = token.map(str::trim).filter(|token| !token.is_empty());
        (fits(host) && fits(path) && token.is_none_or(fits)).then(|| Self {
            host: host.to_owned(),
            path: format!("/{path}"),
            encryption,
            token: token.map(str::to_owned),
        })
    }

    /// What the phone subscribes to.
    pub fn name(&self) -> String {
        self.path.rsplit('/').next().unwrap_or_default().to_owned()
    }

    /// What a connection needs. The usual port does not have to stand there.
    fn socket(&self) -> String {
        match self.parts() {
            (_, Some(_)) => self.host.clone(),
            (_, None) if self.encryption.is_some() => format!("{}:443", self.host),
            (_, None) => format!("{}:80", self.host),
        }
    }

    /// The name of the server without its port, and the port if it stands there.
    fn parts(&self) -> (&str, Option<u16>) {
        let port = |(name, port): (_, &str)| Some((name, Some(port.parse().ok()?)));
        self.host
            .rsplit_once(':')
            .and_then(port)
            .unwrap_or((&self.host, None))
    }

    /// Sends it, and gives back the first line of the answer.
    async fn say(&self, head: &str, body: &[u8]) -> io::Result<String> {
        let server = TcpStream::connect(self.socket()).await?;
        match &self.encryption {
            None => talk(server, head, body).await,
            Some(encryption) => {
                let name = self.parts().0.trim_matches(['[', ']']).to_owned();
                let name = ServerName::try_from(name).map_err(io::Error::other)?;
                talk(encryption.connect(name, server).await?, head, body).await
            }
        }
    }
}

async fn talk(
    mut server: impl AsyncRead + AsyncWrite + Unpin,
    head: &str,
    body: &[u8],
) -> io::Result<String> {
    server.write_all(head.as_bytes()).await?;
    server.write_all(body).await?;
    server.flush().await?;
    let mut line = String::new();
    BufReader::new(server.take(1024))
        .read_line(&mut line)
        .await?;
    Ok(line)
}

impl Sender {
    pub async fn run(self, mut queue: Queue, stop: CancellationToken) {
        // Each one is on its way by itself, so one that waits does not hold up the others.
        let mut on_their_way = JoinSet::new();
        loop {
            select! {
                () = stop.cancelled() => return,
                Some((alert, press)) = queue.0.recv() => {
                    on_their_way.spawn(self.clone().bring(alert, press));
                }
                Some(_) = on_their_way.join_next() => {}
            }
        }
    }

    async fn bring(self, alert: Alert, press: Option<u64>) {
        let photo = if alert.picture {
            self.still.present().await
        } else {
            None
        };
        let worked = self.try_for_a_while(&alert, photo, press.is_some()).await;
        if let Some(press) = press {
            self.keeper
                .tell(move |console, now| console.alert_was_sent(now, press, worked))
                .await;
        }
    }

    async fn try_for_a_while(
        &self,
        alert: &Alert,
        mut photo: Option<Arc<Photo>>,
        somebody_waits: bool,
    ) -> bool {
        let (patience, mut pause) = if somebody_waits {
            (TRIED_FOR_A_PRESS, 3 * SECOND)
        } else {
            (TRIED_FOR, 5 * SECOND)
        };
        let began: Moment = self.clock.now().up;
        loop {
            match self.post(alert, photo.as_deref()).await {
                Ok(()) => {
                    self.trouble.over("alerts");
                    return true;
                }
                // It takes no pictures. The words matter more.
                Err(Error::No(400..=499)) if photo.is_some() => {
                    photo = None;
                    continue;
                }
                Err(error) => self.trouble.say("alerts", error),
            }
            if self.clock.now().up.plus(pause).since(began) >= patience || self.topic.is_none() {
                return false;
            }
            self.clock.sleep(pause).await;
            if !somebody_waits {
                pause = (pause * 2).min(MINUTE);
            }
        }
    }

    async fn post(&self, alert: &Alert, photo: Option<&Photo>) -> Result<(), Error> {
        let topic = self.topic.as_ref().ok_or(Error::Nowhere)?;
        let (head, body) = self.message(topic, alert, photo);
        let line = match timeout(PATIENCE, topic.say(&head, &body)).await {
            Ok(line) => line?,
            Err(_) => return Err(Error::TooLong),
        };
        // `HTTP/1.1 200 OK`
        let status = line.split(' ').nth(1).and_then(|code| code.parse().ok());
        match status {
            Some(200..=299) => Ok(()),
            Some(code) => Err(Error::No(code)),
            None => Err(io::Error::from(io::ErrorKind::InvalidData).into()),
        }
    }

    /// Everything about the alert stands in the head. The body is the text, or the picture.
    fn message(&self, topic: &Topic, alert: &Alert, photo: Option<&Photo>) -> (String, Vec<u8>) {
        let mut head = format!("POST {} HTTP/1.1\r\n", topic.path);
        let mut add = |name: &str, value: &str| {
            write!(head, "{name}: {value}\r\n").expect("a String takes everything");
        };
        add("Host", &topic.host);
        add("Connection", "close");
        if let Some(token) = &topic.token {
            add("Authorization", &format!("Bearer {token}"));
        }
        add("Title", &for_a_header(&alert.title));
        add("Priority", &alert.priority.to_string());
        add("Click", &format!("{}{}", self.address, alert.opens.path()));
        if let Some(job) = alert.pause {
            add("Actions", &self.pause_key(job));
        }
        let body = if let Some(photo) = photo {
            add("Message", &for_a_header(&alert.text));
            add("Filename", "printer.jpg");
            photo.jpeg.to_vec()
        } else {
            alert.text.clone().into_bytes()
        };
        add("Content-Length", &body.len().to_string());
        head.push_str("\r\n");
        (head, body)
    }

    /// The key does the same as the one in the app. It carries the number of the print, so an old alert
    /// cannot pause a later one.
    fn pause_key(&self, job: u64) -> String {
        json!([{
            "action": "http",
            "label": "Pause",
            "url": format!("{}/app/pause/{job}", self.address),
            "method": "POST",
            "headers": { api::HEADER: "1" },
            "clear": true,
        }])
        .to_string()
    }
}

/// A header can only hold plain letters. The rest is packed the way mail does it, RFC 2047, in words of at
/// most 75 characters.
fn for_a_header(text: &str) -> String {
    const LONGEST: usize = 45;
    if text.bytes().all(|byte| (b' '..=b'~').contains(&byte)) && !text.contains("=?") {
        return text.to_owned();
    }
    let mut words: Vec<String> = Vec::new();
    for c in text.chars() {
        match words.last_mut() {
            Some(word) if word.len() + c.len_utf8() <= LONGEST => word.push(c),
            _ => words.push(c.into()),
        }
    }
    let packed = |word: &String| format!("=?UTF-8?B?{}?=", BASE64_STANDARD.encode(word));
    words.iter().map(packed).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_holds_only_plain_letters() {
        assert_eq!(for_a_header("The bed is cool"), "The bed is cool");
        assert_eq!(for_a_header("41°"), "=?UTF-8?B?NDHCsA==?=");
        assert_eq!(for_a_header("a\r\nX: 1"), "=?UTF-8?B?YQ0KWDogMQ==?=");
        let long = for_a_header(&"°".repeat(100));
        for word in long.split(' ') {
            assert!(word.len() <= 75, "{word}");
            let inside = word
                .strip_prefix("=?UTF-8?B?")
                .and_then(|word| word.strip_suffix("?="))
                .expect("a packed word");
            let bytes = BASE64_STANDARD.decode(inside).expect("base64");
            assert!(String::from_utf8(bytes).is_ok(), "no letter is cut in two");
        }
    }

    #[test]
    fn the_address_of_the_message_server_has_a_topic() {
        for (address, socket) in [
            ("http://127.0.0.1:2586/printer", "127.0.0.1:2586"),
            ("http://messages/printer", "messages:80"),
            ("https://ntfy.sh/printer", "ntfy.sh:443"),
            (
                "https://messages.example:8443/printer/",
                "messages.example:8443",
            ),
        ] {
            let topic = Topic::parse(address, None).expect("a topic");
            assert_eq!(topic.socket(), socket);
            assert_eq!(topic.path, "/printer");
            assert_eq!(topic.name(), "printer");
            assert_eq!(topic.encryption.is_some(), address.starts_with("https"));
        }
        for wrong in [
            "",
            "http://",
            "http://host",
            "http://host/",
            "ftp://host/printer",
            "http://h/a b",
        ] {
            assert!(Topic::parse(wrong, None).is_none(), "{wrong}");
        }
    }

    #[test]
    fn a_token_is_one_word() {
        let token = |token| Topic::parse("https://ntfy.sh/printer", Some(token));
        let topic = token("tk_1234\n").expect("a topic");
        assert_eq!(topic.token.as_deref(), Some("tk_1234"));
        assert!(token("\n").expect("a topic").token.is_none());
        assert!(token("tk\r\nX: 1").is_none());
    }
}
