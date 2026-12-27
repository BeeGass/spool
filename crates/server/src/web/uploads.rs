//! Taking in a sliced file. It goes to the card while it arrives, and only a small piece of it is ever in
//! memory.

use std::io;
use std::pin::pin;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::header::CONTENT_LENGTH;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::{Stream, StreamExt};
use serde::Deserialize;
use spool_core::api::LARGEST_FILE;
use spool_core::history::What;
use spool_core::view::{Origin, Refused, Sliced};
use spool_core::words::title;
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use super::Shared;
use super::wire::fresh;
use crate::store::{Kept, NotKept};

/// So many pieces wait for the card.
const QUEUE: usize = 4;

/// What stands around the file in a form.
const AROUND_IT: u64 = 64 * 1024;

/// What is known about a file before it is there.
pub struct Arriving {
    pub name: String,
    /// What the sender says about its size.
    pub size: Option<u64>,
    pub from: Origin,
    /// The plate that comes first in the list.
    pub first: Option<u8>,
}

/// Why a file is not there now.
pub enum NotTaken {
    Refused(Refused),
    /// The sender has gone away in the middle of it.
    BrokeOff,
    /// The service stopped before it could confirm the change.
    Gone,
    Failed(io::Error),
}

enum Piece {
    Next(Bytes),
    /// That was all of it.
    End,
}

#[derive(Deserialize)]
pub struct Named {
    name: String,
}

pub async fn from_the_app(
    State(web): State<Shared>,
    Query(named): Query<Named>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let arriving = Arriving {
        name: named.name,
        size: size_in(&headers),
        from: Origin::Phone,
        first: None,
    };
    match receive(&web, body.into_data_stream(), arriving).await {
        Ok(files) => (StatusCode::CREATED, fresh(files)).into_response(),
        Err(NotTaken::Refused(refused)) => {
            (StatusCode::UNPROCESSABLE_ENTITY, fresh(refused)).into_response()
        }
        Err(NotTaken::BrokeOff) => StatusCode::BAD_REQUEST.into_response(),
        Err(NotTaken::Gone) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Err(NotTaken::Failed(error)) => {
            web.trouble.say("a file that arrived", error);
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub fn size_in(headers: &HeaderMap) -> Option<u64> {
    headers.get(CONTENT_LENGTH)?.to_str().ok()?.parse().ok()
}

/// Listens to the rest of what somebody sends, before the answer that nobody wants it. Many senders only
/// listen once they have sent everything. And Windows throws an answer away if the connection ends while
/// something is still on its way.
pub async fn hear_out<E>(pieces: impl Stream<Item = Result<Bytes, E>>) {
    const MOST: u64 = 16 * 1024 * 1024;
    const LONGEST: Duration = Duration::from_secs(3);
    let mut pieces = pin!(pieces);
    let rest = async {
        let mut read = 0;
        while let Some(Ok(piece)) = pieces.next().await
            && read < MOST
        {
            read += piece.len() as u64;
        }
    };
    timeout(LONGEST, rest).await.unwrap_or_default();
}

/// Takes the whole file, reads it and puts it at the top of the list.
pub async fn receive<E>(
    web: &Shared,
    pieces: impl Stream<Item = Result<Bytes, E>>,
    arriving: Arriving,
) -> Result<Vec<Sliced>, NotTaken> {
    let mut pieces = pin!(pieces);
    let taken = take(web, &mut pieces, &arriving).await;
    if matches!(taken, Err(NotTaken::Refused(_))) {
        hear_out(pieces).await;
    }
    let kept = taken?;
    web.shelf.add(&kept);
    let (name, from) = (title(&arriving.name), arriving.from);
    web.keeper
        .file_changed(What::Arrived { name, from })
        .await
        .ok_or(NotTaken::Gone)?;
    Ok(kept.into_iter().map(|kept| kept.sliced).collect())
}

async fn take<E>(
    web: &Shared,
    pieces: &mut (impl Stream<Item = Result<Bytes, E>> + Unpin),
    arriving: &Arriving,
) -> Result<Vec<Kept>, NotTaken> {
    let room = web.store.room()?;
    let fits = |size: u64| match size {
        _ if size > LARGEST_FILE => Err(NotTaken::Refused(Refused::TooBig)),
        _ if size > room => Err(NotTaken::Refused(Refused::NoRoom)),
        _ => Ok(()),
    };
    fits(arriving.size.unwrap_or(0).saturating_sub(AROUND_IT))?;
    let (give, mut take) = mpsc::channel(QUEUE);
    let store = web.store.clone();
    let (name, from, first) = (arriving.name.clone(), arriving.from, arriving.first);
    let clock = web.clock.clone();
    let writing = spawn_blocking(move || -> Result<Option<Vec<Kept>>, NotKept> {
        let mut incoming = store.receive()?;
        while let Some(piece) = take.blocking_recv() {
            match piece {
                Piece::Next(bytes) => incoming.add(&bytes)?,
                Piece::End => {
                    let at = clock.now().wall;
                    return incoming.finish(&name, from, at, first).map(Some);
                }
            }
        }
        Ok(None)
    });
    let mut size = 0;
    while let Some(piece) = pieces.next().await {
        let piece = piece.map_err(|_| NotTaken::BrokeOff)?;
        size += piece.len() as u64;
        fits(size)?;
        if give.send(Piece::Next(piece)).await.is_err() {
            // The other side has given up, and says below why.
            break;
        }
    }
    let one_at_a_time = web.reading.acquire().await;
    // If the other side has given up, nobody needs this either.
    give.send(Piece::End).await.unwrap_or_default();
    let written = writing.await;
    drop(one_at_a_time);
    match written {
        Ok(Ok(Some(kept))) => Ok(kept),
        Ok(Ok(None)) => Err(NotTaken::BrokeOff),
        Ok(Err(NotKept::Refused(refused))) => Err(NotTaken::Refused(refused)),
        Ok(Err(NotKept::Failed(error))) => Err(NotTaken::Failed(error)),
        Err(ended) => Err(NotTaken::Failed(ended.into())),
    }
}

impl From<io::Error> for NotTaken {
    fn from(error: io::Error) -> Self {
        Self::Failed(error)
    }
}
