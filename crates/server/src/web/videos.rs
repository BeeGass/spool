//! The timelapses. The phone asks for them in pieces, so that it can jump to any place in a video.

use std::ops::RangeInclusive;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use super::Shared;
use super::app::FOR_EVER;
use super::wire::fresh;

/// So much is read at once.
const PIECE: usize = 64 * 1024;

pub async fn all(State(web): State<Shared>) -> Response {
    fresh(web.reel.all())
}

pub async fn one(
    State(web): State<Shared>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    // Only names from the list, so nothing else on the card can be reached.
    let Some(video) = web.reel.get(&name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let range = headers.get(RANGE).and_then(|range| range.to_str().ok());
    let (status, part) = match range.map_or(Asked::Whole, |range| asked(range, video.size)) {
        Asked::Whole => (StatusCode::OK, 0..=video.size.saturating_sub(1)),
        Asked::Part(part) => (StatusCode::PARTIAL_CONTENT, part),
        Asked::Beyond => {
            let size = [(CONTENT_RANGE, format!("bytes */{}", video.size))];
            return (StatusCode::RANGE_NOT_SATISFIABLE, size).into_response();
        }
    };
    let opened = async {
        let mut file = File::open(web.store.video(&name)).await?;
        file.set_max_buf_size(PIECE);
        file.seek(std::io::SeekFrom::Start(*part.start())).await?;
        Ok::<_, std::io::Error>(file)
    };
    let file = match opened.await {
        Ok(file) => file,
        Err(error) => {
            web.trouble.say("a video", error);
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let length = (part.end() + 1).saturating_sub(*part.start());
    let headers = [
        (CONTENT_TYPE, "video/mp4".to_owned()),
        (ACCEPT_RANGES, "bytes".to_owned()),
        (CACHE_CONTROL, FOR_EVER.to_owned()),
        (CONTENT_LENGTH, length.to_string()),
    ];
    let body = Body::from_stream(ReaderStream::with_capacity(file.take(length), PIECE));
    let mut response = (status, headers, body).into_response();
    if status == StatusCode::PARTIAL_CONTENT {
        let which = format!("bytes {}-{}/{}", part.start(), part.end(), video.size);
        if let Ok(which) = which.parse() {
            response.headers_mut().insert(CONTENT_RANGE, which);
        }
    }
    response
}

pub async fn picture(State(web): State<Shared>, Path(name): Path<String>) -> Response {
    if web.reel.get(&name).is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(web.store.video_picture(&name)).await {
        Ok(picture) => {
            let headers = [(CONTENT_TYPE, "image/jpeg"), (CACHE_CONTROL, FOR_EVER)];
            (headers, picture).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Takes away the copy on the server and the one on the printer's stick.
pub async fn delete(State(web): State<Shared>, Path(name): Path<String>) -> Response {
    if !web.reel.remove(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    web.stick.remove_video(&name);
    web.keeper
        .tell(|console, _| console.timelapses_changed())
        .await;
    StatusCode::OK.into_response()
}

#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Whole,
    Part(RangeInclusive<u64>),
    Beyond,
}

/// Reads `bytes=0-99`, `bytes=100-` and `bytes=-100`. Whoever asks for several pieces at once gets the whole.
fn asked(range: &str, size: u64) -> Asked {
    let Some((from, to)) = range
        .strip_prefix("bytes=")
        .and_then(|range| range.split_once('-'))
    else {
        return Asked::Whole;
    };
    let number = |text: &str| text.trim().parse::<u64>();
    let part = match (number(from), number(to)) {
        (Ok(from), Ok(to)) if from <= to => from..=to.min(size.saturating_sub(1)),
        (Ok(from), Err(_)) if to.trim().is_empty() => from..=size.saturating_sub(1),
        (Err(_), Ok(last)) if from.trim().is_empty() => {
            size.saturating_sub(last)..=size.saturating_sub(1)
        }
        _ => return Asked::Whole,
    };
    if part.is_empty() || *part.start() >= size {
        Asked::Beyond
    } else {
        Asked::Part(part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_can_be_asked_for_in_pieces() {
        assert_eq!(asked("bytes=0-", 1000), Asked::Part(0..=999));
        assert_eq!(asked("bytes=0-99", 1000), Asked::Part(0..=99));
        assert_eq!(asked("bytes=900-5000", 1000), Asked::Part(900..=999));
        assert_eq!(asked("bytes=-100", 1000), Asked::Part(900..=999));
        assert_eq!(asked("bytes=-5000", 1000), Asked::Part(0..=999));
        assert_eq!(asked("bytes=1000-", 1000), Asked::Beyond);
        assert_eq!(asked("bytes=0-", 0), Asked::Beyond);
        assert_eq!(asked("bytes=-0", 1000), Asked::Beyond);
        for odd in [
            "",
            "bytes=",
            "bytes=-",
            "bytes=9-3",
            "bytes=0-1,5-6",
            "lines=1-2",
        ] {
            assert_eq!(asked(odd, 1000), Asked::Whole, "{odd}");
        }
    }
}
