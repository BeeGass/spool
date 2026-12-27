//! Taking files from OrcaSlicer, which believes that it talks to OctoPrint.

use axum::Json;
use axum::extract::{Multipart, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use spool_core::texts;
use spool_core::view::Origin;

use super::Shared;
use super::uploads::{Arriving, NotTaken, receive, size_in};

/// It asks for this first, and wants a text that begins with the other program's name.
pub async fn version() -> impl IntoResponse {
    Json(json!({ "api": "0.1", "server": "1.10.0", "text": "OctoPrint 1.10.0" }))
}

/// Whatever the form says about printing, nothing starts. Whoever wants to print looks at the bed first.
pub async fn add(State(web): State<Shared>, headers: HeaderMap, mut form: Multipart) -> Response {
    let mut first = None;
    loop {
        let field = match form.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => return says(StatusCode::BAD_REQUEST, "There was no file in it"),
            Err(error) => return says(StatusCode::BAD_REQUEST, &error.body_text()),
        };
        match field.name() {
            Some("file") => {
                let name = field.file_name().unwrap_or("print.gcode.3mf").to_owned();
                let arriving = Arriving {
                    name: name.clone(),
                    size: size_in(&headers),
                    from: Origin::Laptop,
                    first,
                };
                return answer(&web, &name, receive(&web, field, arriving).await.map(drop));
            }
            // The plate that was on the screen. The file holds the others as well.
            Some("plateindex") => {
                let number = field.text().await.ok();
                first = number.and_then(|number| number.trim().parse().ok());
            }
            _ => {}
        }
    }
}

fn answer(web: &Shared, name: &str, taken: Result<(), NotTaken>) -> Response {
    match taken {
        Ok(()) => {
            let file = json!({ "name": name, "origin": "local" });
            let taken = json!({ "files": { "local": file }, "done": true });
            (StatusCode::CREATED, Json(taken)).into_response()
        }
        // OrcaSlicer shows the answer in its own window.
        Err(NotTaken::Refused(refused)) => {
            let text = texts::refused(name, &refused);
            let text = format!("{}. {}", text.title, text.detail);
            says(StatusCode::UNPROCESSABLE_ENTITY, &text)
        }
        Err(NotTaken::BrokeOff) => says(StatusCode::BAD_REQUEST, "The file did not arrive whole"),
        Err(NotTaken::Gone) => says(StatusCode::SERVICE_UNAVAILABLE, "The service is stopping"),
        Err(NotTaken::Failed(error)) => {
            web.trouble.say("a file that arrived", error);
            let text = "The server could not write the file";
            says(StatusCode::INTERNAL_SERVER_ERROR, text)
        }
    }
}

fn says(status: StatusCode, text: &str) -> Response {
    (status, text.to_owned()).into_response()
}
