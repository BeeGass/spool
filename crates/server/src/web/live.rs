//! What the app shows, sent to every phone that has it open.

use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::response::Response;
use spool_core::api::SIGN_OF_LIFE;
use spool_core::patch::Sent;
use spool_core::wire;
use tokio::select;
use tokio::time::{Instant, interval, sleep_until, timeout};

use super::Shared;

/// At most twice a second. The eye does not see more, and it saves mobile data.
const PAUSE: Duration = Duration::from_millis(500);

/// A phone that takes nothing for this long is gone.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// The phone only says that it is there.
pub const LARGEST_QUESTION: usize = 1024;

/// Also the answer to a phone that wants to know how long the way is.
const NOTHING_NEW: Message = Message::Binary(Bytes::new());

pub async fn open(
    State(web): State<Shared>,
    headers: HeaderMap,
    socket: WebSocketUpgrade,
) -> Response {
    // Somebody has set the printer up at the machine itself, and lets other devices in since then.
    if web.keeper.view().reach.set_up {
        web.access.is_first(&headers);
    }
    socket
        .max_message_size(LARGEST_QUESTION)
        .on_upgrade(async move |socket| show(socket, &web).await)
}

async fn show(mut socket: WebSocket, web: &Shared) {
    let mut shown = web.keeper.shown();
    let mut sent = Sent::default();
    let mut presses = shown.borrow_and_update().presses;
    let mut last = Instant::now();
    // When the next change goes out. The first one does so at once.
    let mut due = Some(last);
    let mut sign_of_life = interval(Duration::from_secs(SIGN_OF_LIFE));
    if !send(&mut socket, Message::text(wire::VERSION)).await {
        return;
    }
    loop {
        let message = select! {
            () = web.stop.cancelled() => return,
            changed = shown.changed() => {
                if changed.is_err() {
                    return;
                }
                let before = std::mem::replace(&mut presses, shown.borrow_and_update().presses);
                // A finger waits for what became of a press. Everything else has time.
                let earliest = if before == presses { last + PAUSE } else { Instant::now() };
                due = Some(due.map_or(earliest, |due| due.min(earliest)));
                continue;
            }
            () = sleep_until(due.unwrap_or(last)), if due.is_some() => {
                due = None;
                let now = shown.borrow().clone();
                // Just after a start the phone knows more than the service does, so it hears nothing yet.
                if !now.settled {
                    continue;
                }
                match sent.next(&now.view) {
                    Ok(Some(changes)) => {
                        last = Instant::now();
                        Message::Binary(changes.into())
                    }
                    Ok(None) => continue,
                    Err(error) => {
                        web.trouble.say("what the app shows", error);
                        return;
                    }
                }
            }
            _ = sign_of_life.tick() => NOTHING_NEW,
            heard = socket.recv() => match heard {
                Some(Ok(Message::Text(_))) => NOTHING_NEW,
                Some(Ok(Message::Binary(_) | Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
            },
        };
        if !send(&mut socket, message).await {
            return;
        }
        sign_of_life.reset();
    }
}

/// Whether the phone has taken it.
async fn send(socket: &mut WebSocket, message: Message) -> bool {
    matches!(timeout(PATIENCE, socket.send(message)).await, Ok(Ok(())))
}
