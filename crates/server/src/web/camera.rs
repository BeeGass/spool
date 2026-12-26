//! The live picture, for one phone each.

use std::collections::VecDeque;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use spool_core::api::Stream;
use tokio::select;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::time::timeout;

use super::Shared;
use super::live::{LARGEST_QUESTION, PATIENCE};
use crate::camera::{Camera, Piece};

/// A phone that has so many pictures still to come, about a second and a half, is too slow for all of them.
const BEHIND: usize = 45;

pub async fn open(State(web): State<Shared>, socket: WebSocketUpgrade) -> Response {
    socket
        .max_message_size(LARGEST_QUESTION)
        .on_upgrade(async move |socket| show(socket, &web).await)
}

async fn show(mut socket: WebSocket, web: &Shared) {
    let watching = web.camera.watch();
    let mut viewer = Viewer::new(&web.camera);
    loop {
        let piece = select! {
            () = web.stop.cancelled() => break,
            piece = viewer.next(&web.camera) => match piece {
                Some(piece) => piece,
                None => break,
            },
            heard = socket.recv() => match heard {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => continue,
            },
        };
        let sent = timeout(PATIENCE, send(&mut socket, piece)).await;
        if !matches!(sent, Ok(Ok(()))) {
            break;
        }
    }
    drop(watching);
}

async fn send(socket: &mut WebSocket, piece: Piece) -> Result<(), axum::Error> {
    let say = |stream: &Stream| {
        serde_json::to_string(stream)
            .map(Message::text)
            .map_err(axum::Error::new)
    };
    match piece {
        Piece::Starts {
            kind, beginning, ..
        } => {
            let starts = Stream::Starts {
                kind: kind.as_ref().to_owned(),
            };
            socket.send(say(&starts)?).await?;
            socket.send(Message::Binary(beginning)).await
        }
        Piece::Picture { bytes, .. } => socket.send(Message::Binary(bytes)).await,
        Piece::Nothing => socket.send(say(&Stream::Nothing)?).await,
    }
}

/// Picks what one phone gets. If it cannot keep up, it loses pictures up to the next whole one.
struct Viewer {
    first: VecDeque<Piece>,
    rest: broadcast::Receiver<Piece>,
    /// The stream whose beginning the phone has.
    stream: Option<u64>,
    /// The next picture has to be a whole one.
    lost: bool,
}

impl Viewer {
    fn new(camera: &Camera) -> Self {
        let (first, rest) = camera.join();
        Self {
            first: first.into(),
            rest,
            stream: None,
            lost: false,
        }
    }

    async fn next(&mut self, camera: &Camera) -> Option<Piece> {
        loop {
            let piece = match self.first.pop_front() {
                Some(piece) => piece,
                None => match self.rest.recv().await {
                    Ok(piece) => piece,
                    Err(RecvError::Lagged(_)) => {
                        self.lost = true;
                        continue;
                    }
                    Err(RecvError::Closed) => return None,
                },
            };
            match &piece {
                Piece::Starts { number, .. } => {
                    self.stream = Some(*number);
                    self.lost = true;
                    return Some(piece);
                }
                Piece::Nothing => {
                    self.stream = None;
                    return Some(piece);
                }
                Piece::Picture { number, whole, .. } => {
                    if self.stream != Some(*number) {
                        // Its beginning was among what was lost.
                        *self = Self::new(camera);
                        continue;
                    }
                    self.lost |= self.first.is_empty() && self.rest.len() > BEHIND;
                    if self.lost && !whole {
                        continue;
                    }
                    self.lost = false;
                    return Some(piece);
                }
            }
        }
    }
}
