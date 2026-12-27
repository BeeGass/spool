//! Questions to the service.

use js_sys::{Promise, Uint8Array};
use leptos::prelude::window;
use serde::Serialize;
use serde::de::DeserializeOwned;
use spool_core::{api, wire};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortSignal, Blob, Headers, RequestInit, Response};

use crate::{borrowed, phone};

/// Longer than the slowest answer, a fresh picture, may take.
const PATIENCE: u32 = 10_000;

/// What the service says to a page that was built from other sources than itself.
const OTHER_VERSION: u16 = 415;

/// What it says as long as there is no picture.
const NOTHING_YET: u16 = 204;

/// Why there is no answer that can be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The service cannot be reached.
    Gone,
    /// It said no, with this number and this reason.
    No(u16, Vec<u8>),
}

impl From<JsValue> for Trouble {
    fn from(_: JsValue) -> Self {
        Self::Gone
    }
}

impl From<wire::Error> for Trouble {
    fn from(_: wire::Error) -> Self {
        Self::Gone
    }
}

pub async fn wait<T: JsCast>(promise: Promise) -> Result<T, JsValue> {
    JsFuture::from(promise).await?.dyn_into()
}

async fn ask(method: &str, path: &str, body: Option<&[u8]>) -> Result<Response, Trouble> {
    let headers = Headers::new()?;
    if method != "GET" {
        headers.set(api::HEADER, "1")?;
    }
    let init = RequestInit::new();
    init.set_method(method);
    init.set_headers(&headers);
    init.set_signal(Some(&AbortSignal::timeout_with_u32(PATIENCE)));
    if let Some(body) = body {
        headers.set("content-type", wire::KIND)?;
        init.set_body(&Uint8Array::from(body));
    }
    let answer: Response = wait(window().fetch_with_str_and_init(path, &init)).await?;
    if answer.ok() {
        return Ok(answer);
    }
    if answer.status() == OTHER_VERSION {
        phone::renew();
    }
    Err(Trouble::No(answer.status(), content(&answer).await?))
}

/// What the service says, or nothing when it says that in another form than this page expects.
async fn content(answer: &Response) -> Result<Vec<u8>, Trouble> {
    if answer.headers().get("content-type")?.as_deref() != Some(wire::KIND) {
        return Ok(Vec::new());
    }
    let bytes = JsFuture::from(answer.array_buffer()?).await?;
    Ok(Uint8Array::new(&bytes).to_vec())
}

/// The bytes of an answer that is never empty.
pub async fn get_bytes(path: &str) -> Result<Vec<u8>, Trouble> {
    let bytes = content(&ask("GET", path, None).await?).await?;
    if bytes.is_empty() {
        phone::renew();
        return Err(Trouble::Gone);
    }
    Ok(bytes)
}

pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, Trouble> {
    Ok(wire::read(&get_bytes(path).await?)?)
}

/// Asks for something to be changed, and gives back what the service says to it.
pub async fn send(method: &str, path: &str, what: &impl Serialize) -> Result<Vec<u8>, Trouble> {
    let body = wire::write(what)?;
    content(&ask(method, path, Some(&body)).await?).await
}

/// The same without anything to say.
pub async fn tell(method: &str, path: &str) -> Result<Vec<u8>, Trouble> {
    content(&ask(method, path, None).await?).await
}

/// A picture, and when it was taken. Empty as long as the service has none.
pub async fn picture(path: &str) -> Result<Option<(Blob, Option<f64>)>, Trouble> {
    let answer = ask("GET", path, None).await?;
    if answer.status() == NOTHING_YET {
        return Ok(None);
    }
    let taken = taken(&answer);
    Ok(Some((wait(answer.blob()?).await?, taken)))
}

pub fn taken(answer: &Response) -> Option<f64> {
    borrowed::number(&answer.headers().get(api::TAKEN).ok()??)
}
