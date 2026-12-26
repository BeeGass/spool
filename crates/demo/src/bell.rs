//! Stands in for the message server: whatever would arrive on the phone can be read here.

use std::io;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;

/// An alert, as the phone would show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub text: String,
    pub has_picture: bool,
}

pub struct Bell {
    /// Where the service sends its alerts.
    pub topic: String,
    pub rings: mpsc::UnboundedReceiver<Alert>,
    /// Ends it.
    pub listens: AbortHandle,
}

impl Bell {
    pub async fn start() -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let topic = format!("http://{}/printer", listener.local_addr()?);
        let (ring, rings) = mpsc::unbounded_channel();
        let listens = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let ring = ring.clone();
                tokio::spawn(async move {
                    // Whoever breaks off has sent no alert.
                    if let Ok(alert) = take(stream).await {
                        ring.send(alert).unwrap_or_default();
                    }
                });
            }
        });
        Ok(Self {
            topic,
            rings,
            listens: listens.abort_handle(),
        })
    }
}

async fn take(stream: TcpStream) -> io::Result<Alert> {
    /// No picture in an alert is larger.
    const LARGEST: usize = 8 * 1024 * 1024;
    let mut stream = BufReader::new(stream);
    let mut alert = Alert::default();
    let mut length = 0;
    let mut said = None;
    loop {
        let mut line = String::new();
        stream.read_line(&mut line).await?;
        let Some((name, value)) = line.trim_end().split_once(": ") else {
            if line.trim_end().is_empty() {
                break;
            }
            continue;
        };
        match name.to_ascii_lowercase().as_str() {
            "title" => alert.title = unpacked(value),
            // With a picture the words stand here, and the picture is the body.
            "message" => said = Some(unpacked(value)),
            "content-length" => length = value.parse().map_err(io::Error::other)?,
            _ => {}
        }
    }
    let mut body = vec![0; std::cmp::min(length, LARGEST)];
    stream.read_exact(&mut body).await?;
    alert.has_picture = said.is_some();
    alert.text = said.unwrap_or_else(|| String::from_utf8_lossy(&body).into_owned());
    let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    stream.write_all(answer).await?;
    Ok(alert)
}

/// A header as it was meant, see RFC 2047.
fn unpacked(value: &str) -> String {
    let word = |word: &str| {
        let packed = word.strip_prefix("=?UTF-8?B?")?.strip_suffix("?=")?;
        String::from_utf8(BASE64_STANDARD.decode(packed).ok()?).ok()
    };
    let words: Option<String> = value.split(' ').map(word).collect();
    words.unwrap_or_else(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn send(bell: &Bell, head: &str, body: &[u8]) {
        let host = bell
            .topic
            .strip_prefix("http://")
            .and_then(|at| at.strip_suffix("/printer"));
        let mut stream = TcpStream::connect(host.expect("a host"))
            .await
            .expect("it listens");
        let head = format!(
            "POST /printer HTTP/1.1\r\n{head}Content-Length: {}\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await.expect("sent");
        stream.write_all(body).await.expect("sent");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.expect("an answer");
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    }

    #[tokio::test]
    async fn it_says_what_would_be_on_the_phone() {
        let mut bell = Bell::start().await.expect("it starts");
        send(&bell, "Title: The bed is cool\r\n", "41° now".as_bytes()).await;
        let plain = Alert {
            title: "The bed is cool".into(),
            text: "41° now".into(),
            has_picture: false,
        };
        assert_eq!(bell.rings.recv().await, Some(plain));
        send(
            &bell,
            "Title: Done\r\nMessage: =?UTF-8?B?NDHCsA==?=\r\n",
            b"\xFF\xD8",
        )
        .await;
        let pictured = Alert {
            title: "Done".into(),
            text: "41°".into(),
            has_picture: true,
        };
        assert_eq!(bell.rings.recv().await, Some(pictured));
    }
}
