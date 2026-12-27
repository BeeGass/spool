//! The server that brings the alerts to the phone, as far as the service talks to it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::house::PATIENCE;

pub struct Messages {
    pub topic: String,
    /// What it answers to a message with a picture, and to one without.
    pub with_picture: Arc<AtomicU16>,
    pub without: Arc<AtomicU16>,
    arrived: mpsc::UnboundedReceiver<Sent>,
}

/// One message that it has taken.
#[derive(Clone, Debug)]
pub struct Sent {
    pub line: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Messages {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let (with_picture, without) = (Arc::new(200.into()), Arc::new(200.into()));
        let answers: [Arc<AtomicU16>; 2] = [Arc::clone(&with_picture), Arc::clone(&without)];
        let (add, arrived) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (add, answers) = (add.clone(), answers.clone());
                tokio::spawn(async move { take(stream, &add, &answers).await });
            }
        });
        Self {
            topic: format!("http://127.0.0.1:{port}/printer"),
            with_picture,
            without,
            arrived,
        }
    }

    pub async fn next(&mut self) -> Sent {
        let next = timeout(PATIENCE, self.arrived.recv()).await;
        next.expect("a message in time").expect("the server runs")
    }

    /// Fails when a message comes within this time.
    pub async fn is_quiet_for(&mut self, time: Duration) {
        if let Ok(sent) = timeout(time, self.arrived.recv()).await {
            panic!("one message too many: {sent:#?}");
        }
    }
}

async fn take(
    mut stream: TcpStream,
    add: &mpsc::UnboundedSender<Sent>,
    answers: &[Arc<AtomicU16>; 2],
) -> Option<()> {
    let mut whole = Vec::new();
    let end = loop {
        if let Some(end) = whole.windows(4).position(|end| end == b"\r\n\r\n") {
            break end;
        }
        if stream.read_buf(&mut whole).await.ok()? == 0 {
            return None;
        }
    };
    let head = String::from_utf8(whole[..end].to_vec()).ok()?;
    let mut lines = head.lines();
    let line = lines.next()?.to_owned();
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let mut sent = Sent {
        line,
        headers,
        body: whole[end + 4..].to_vec(),
    };
    let length: usize = sent.raw("content-length")?.parse().ok()?;
    while sent.body.len() < length {
        if stream.read_buf(&mut sent.body).await.ok()? == 0 {
            return None;
        }
    }
    let has_picture = usize::from(sent.raw("filename").is_none());
    let status = answers[has_picture].load(Ordering::Relaxed);
    if status == 200 {
        add.send(sent).ok()?;
    }
    let answer = format!("HTTP/1.1 {status} So\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    stream.write_all(answer.as_bytes()).await.ok()
}

impl Sent {
    /// A header as it came over the line.
    pub fn raw(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(known, _)| known == name);
        found.map(|(_, value)| value.as_str())
    }

    /// A header as the phone shows it, unpacked as RFC 2047 says.
    pub fn header(&self, name: &str) -> String {
        let raw = self.raw(name).unwrap_or_default();
        let unpacked = |word: &str| {
            let packed = word.strip_prefix("=?UTF-8?B?")?.strip_suffix("?=")?;
            String::from_utf8(BASE64_STANDARD.decode(packed).ok()?).ok()
        };
        let words: Option<String> = raw.split(' ').map(unpacked).collect();
        words.unwrap_or_else(|| raw.to_owned())
    }
}
