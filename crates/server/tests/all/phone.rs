//! Whoever talks to the service: the phone, the laptop, and those who should not. Every request arrives the
//! way Tailscale passes it on.

use std::net::SocketAddr;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use spool_core::api::Accepted;
use spool_core::locks::Lock;
use spool_core::patch::Received;
use spool_core::view::{Do, Press, Sliced, View};
use spool_core::wire;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::house::{ADDRESS, HOST, PATIENCE};

#[derive(Clone, Debug)]
pub struct Phone {
    service: SocketAddr,
    /// The page that the browser has open.
    origin: String,
    /// What stands in every request.
    always: Vec<(&'static str, String)>,
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub status: u16,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// The app while it is open.
pub struct Page {
    socket: WebSocketStream<TcpStream>,
    received: Received,
    /// Everything it has shown so far.
    pub views: Vec<View>,
}

impl Answer {
    fn parse(whole: &[u8]) -> Self {
        let end = whole.windows(4).position(|end| end == b"\r\n\r\n");
        let end = end.expect("an answer has a head");
        let head = String::from_utf8(whole[..end].to_vec()).expect("text");
        let mut lines = head.lines();
        let status = lines.next().and_then(|line| line.split(' ').nth(1));
        Self {
            status: status
                .and_then(|status| status.parse().ok())
                .expect("a number"),
            headers: lines
                .filter_map(|line| line.split_once(':'))
                .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
                .collect(),
            body: whole[end + 4..].to_vec(),
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(known, _)| known == name);
        found.map(|(_, value)| value.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// What the service says to the app.
    #[track_caller]
    pub fn read<T: DeserializeOwned>(&self) -> T {
        let (status, text) = (self.status, self.text());
        assert_eq!(
            self.header("content-type"),
            Some(wire::KIND),
            "{status} {text}"
        );
        wire::read(&self.body).unwrap_or_else(|error| panic!("{error} in {status} {text}"))
    }
}

impl Phone {
    pub fn new(service: SocketAddr, login: Option<&str>) -> Self {
        let mut always = vec![("Host", HOST.to_owned())];
        always.extend(login.map(|login| ("Tailscale-User-Login", login.to_owned())));
        Self {
            service,
            origin: ADDRESS.to_owned(),
            always,
        }
    }

    /// The browser of the machine itself.
    pub fn here(service: SocketAddr) -> Self {
        Self {
            service,
            origin: format!("http://{service}"),
            always: vec![("Host", service.to_string())],
        }
    }

    /// The same one, with something more in every request.
    pub fn with(&self, name: &'static str, value: &str) -> Self {
        let mut other = self.clone();
        other.always.push((name, value.to_owned()));
        other
    }

    pub async fn ask(&self, method: &str, path: &str, body: &[u8]) -> Answer {
        let mut head = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
        for (name, value) in &self.always {
            head += &format!("{name}: {value}\r\n");
        }
        head += &format!("Content-Length: {}\r\n\r\n", body.len());
        self.say(head.as_bytes(), body).await
    }

    /// Sends bytes as they are. The service may answer, and leave, before it has read all of them.
    pub async fn say(&self, head: &[u8], body: &[u8]) -> Answer {
        let stream = TcpStream::connect(self.service).await;
        let (mut from, mut to) = stream.expect("the service listens").into_split();
        let send = async {
            if to.write_all(head).await.is_ok() {
                to.write_all(body).await.unwrap_or_default();
            }
        };
        let mut whole = Vec::new();
        let read = async {
            // After an answer that came early the rest of the line may break.
            from.read_to_end(&mut whole).await.unwrap_or_default();
        };
        let both = async { tokio::join!(send, read) };
        timeout(PATIENCE, both).await.expect("an answer in time");
        Answer::parse(&whole)
    }

    pub async fn get(&self, path: &str) -> Answer {
        self.ask("GET", path, b"").await
    }

    /// As the app does it.
    pub async fn change(&self, method: &str, path: &str, body: &[u8]) -> Answer {
        self.with("X-Printer", "1")
            .with("Content-Type", wire::KIND)
            .ask(method, path, body)
            .await
    }

    /// Says something to the service in the form that it understands.
    pub async fn tell(&self, method: &str, path: &str, what: &impl Serialize) -> Answer {
        let body = wire::write(what).expect("bytes");
        self.change(method, path, &body).await
    }

    /// Presses a key on the page of this print, 0 for none.
    pub async fn press(&self, job: u64, what: Do) -> Result<u64, Lock> {
        let answer = self.tell("POST", "/app/do", &Press { job, what }).await;
        match answer.status {
            202 => Ok(answer.read::<Accepted>().id),
            409 => Err(answer.read()),
            other => panic!("{other}: {}", answer.text()),
        }
    }

    /// Sends a file from the app.
    pub async fn send_file(&self, name: &str, content: &[u8]) -> Answer {
        let name: String = name
            .bytes()
            .map(|byte| match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' => {
                    char::from(byte).to_string()
                }
                _ => format!("%{byte:02X}"),
            })
            .collect();
        self.change("POST", &format!("/app/files?name={name}"), content)
            .await
    }

    /// Sends a file the way OrcaSlicer does it, and asks to print it at once.
    pub async fn slice(&self, key: &str, name: &str, content: &[u8]) -> Answer {
        const LINE: &str = "------------------------3f8a1c";
        let field = |name: &str, value: &str| {
            format!(
                "--{LINE}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
        };
        let file = format!(
            "--{LINE}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        );
        let mut body = [
            field("print", "true"),
            field("path", ""),
            field("plateindex", "0"),
            file,
        ]
        .concat()
        .into_bytes();
        body.extend(content);
        body.extend(format!("\r\n--{LINE}--\r\n").bytes());
        self.with("X-Api-Key", key)
            .with(
                "Content-Type",
                &format!("multipart/form-data; boundary={LINE}"),
            )
            .ask("POST", "/api/files/local", &body)
            .await
    }

    pub async fn files(&self) -> Vec<Sliced> {
        self.get("/app/files").await.read()
    }

    /// Opens the app.
    pub async fn open(&self) -> Page {
        let mut socket = self.talk("/app/live").await.expect("the page is live");
        match socket.next().await {
            Some(Ok(Message::Text(version))) => assert_eq!(version, wire::VERSION),
            other => panic!("the page does not know the version: {other:?}"),
        }
        Page {
            socket,
            received: Received::default(),
            views: Vec::new(),
        }
    }

    pub async fn talk(&self, path: &str) -> Result<WebSocketStream<TcpStream>, tungstenite::Error> {
        self.with("Origin", &self.origin).talk_as_it_is(path).await
    }

    /// A WebSocket without the word where it comes from.
    pub async fn talk_as_it_is(
        &self,
        path: &str,
    ) -> Result<WebSocketStream<TcpStream>, tungstenite::Error> {
        let mut request = format!("ws://{HOST}{path}").into_client_request()?;
        for (name, value) in &self.always {
            let value = HeaderValue::from_str(value).expect("a value");
            request.headers_mut().insert(*name, value);
        }
        let stream = TcpStream::connect(self.service).await?;
        let (socket, _) = tokio_tungstenite::client_async(request, stream).await?;
        Ok(socket)
    }
}

impl Page {
    pub fn last(&self) -> &View {
        self.views.last().expect("something is shown")
    }

    /// The next message, which is empty when there is nothing new.
    pub async fn next(&mut self) -> Bytes {
        match self.socket.next().await {
            Some(Ok(Message::Binary(message))) => message,
            other => panic!("the page has ended: {other:?}"),
        }
    }

    pub async fn say(&mut self, text: &str) {
        let sent = self.socket.send(Message::text(text)).await;
        sent.expect("the service takes it");
    }

    /// Takes in what comes until the page shows this.
    pub async fn until(&mut self, what: &str, fits: impl Fn(&View) -> bool) -> View {
        let shown = async {
            while !self.views.last().is_some_and(&fits) {
                self.show_next().await;
            }
        };
        if timeout(PATIENCE, shown).await.is_err() {
            panic!("{what}: that never came. The last page: {:#?}", self.last());
        }
        self.last().clone()
    }

    /// Goes on showing for a while.
    pub async fn stay(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while timeout_at(end, self.show_next()).await.is_ok() {}
    }

    async fn show_next(&mut self) {
        let message = self.next().await;
        if !message.is_empty() {
            let view = self.received.take(&message).expect("a view");
            self.views.push(view);
        }
    }
}
