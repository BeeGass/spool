//! What goes between the app and the service, in the form that `spool_core::wire` describes.

use axum::body::Bytes;
use axum::extract::{FromRequest, Request};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use spool_core::wire;

pub struct Wire<T>(pub T);

impl<T: Serialize> IntoResponse for Wire<T> {
    fn into_response(self) -> Response {
        match wire::write(&self.0) {
            Ok(content) => ([(CONTENT_TYPE, wire::KIND)], content).into_response(),
            Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
        }
    }
}

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Wire<T> {
    type Rejection = StatusCode;

    async fn from_request(request: Request, state: &S) -> Result<Self, StatusCode> {
        let kind = request.headers().get(CONTENT_TYPE);
        if kind.is_none_or(|kind| kind != wire::KIND) {
            // The pages on this phone are older than the service. They fetch the new ones when they read this.
            return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        let content = Bytes::from_request(request, state)
            .await
            .map_err(|refused| refused.status())?;
        match wire::read(&content) {
            Ok(content) => Ok(Self(content)),
            Err(_) => Err(StatusCode::BAD_REQUEST),
        }
    }
}

/// The phone must not keep it, because the next answer may be another one.
pub fn fresh<T: Serialize>(content: T) -> Response {
    ([(CACHE_CONTROL, "no-store")], Wire(content)).into_response()
}
