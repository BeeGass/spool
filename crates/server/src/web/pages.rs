//! The app itself: pages, script, fonts and icons. They are read into memory at the start, together with a
//! packed copy of each.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::header::{
    ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, ETAG, IF_NONE_MATCH, VARY,
};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use spool_core::route::Route;

use super::Shared;
use crate::trust::hash;

const INDEX: &str = "index.html";
const PACKED: &str = "br";

#[derive(Debug)]
pub struct Pages(HashMap<String, File>);

#[derive(Debug)]
struct File {
    kind: &'static str,
    plain: Bytes,
    packed: Option<Bytes>,
    /// Changes with the content, so the phone can ask whether it has the right one.
    tag: String,
}

impl Pages {
    /// Reads a folder that `pack` has made.
    pub fn read(folder: &Path) -> io::Result<Self> {
        let mut contents = HashMap::new();
        read_folder(folder, "", &mut contents)?;
        let mut packed = HashMap::new();
        contents.retain(|name, content: &mut Bytes| {
            let plain = name.strip_suffix(".br");
            if let Some(plain) = plain {
                packed.insert(plain.to_owned(), content.clone());
            }
            plain.is_none()
        });
        if !contents.contains_key(INDEX) {
            let missing = format!("there is no {INDEX} in it");
            return Err(io::Error::new(io::ErrorKind::NotFound, missing));
        }
        let file = |(name, plain): (String, Bytes)| {
            let file = File {
                kind: kind(&name),
                packed: packed.remove(&name),
                tag: format!("W/\"{:.16}\"", hash(&plain)),
                plain,
            };
            (name, file)
        };
        Ok(Self(contents.into_iter().map(file).collect()))
    }

    /// The file at an address. All pages of the app are the same file, which then shows the right one.
    fn find(&self, path: &str) -> Option<&File> {
        let name = path.strip_prefix('/')?;
        self.0.get(name).or_else(|| {
            Route::parse(path)?;
            self.0.get(INDEX)
        })
    }
}

fn read_folder(
    folder: &Path,
    before: &str,
    contents: &mut HashMap<String, Bytes>,
) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let name = format!("{before}{name}");
        let path = entry.path();
        // A folder may be a link, as they are with Nix.
        if fs::metadata(&path)?.is_dir() {
            read_folder(&path, &format!("{name}/"), contents)?;
        } else {
            contents.insert(name, fs::read(path)?.into());
        }
    }
    Ok(())
}

/// Everything that is no address of the service.
pub async fn page(State(web): State<Shared>, request: Request) -> Response {
    let path = request.uri().path();
    let service = path.starts_with("/app/") || path.starts_with("/api/");
    let file = web.pages.find(path).filter(|_| !service);
    match (request.method(), file) {
        (&Method::GET | &Method::HEAD, Some(file)) => {
            // Its name holds a digest of its content, so what is there never changes.
            let for_ever = path.starts_with("/a/");
            file.answer(request.headers(), for_ever)
        }
        _ => (StatusCode::NOT_FOUND, "There is nothing here").into_response(),
    }
}

impl File {
    fn answer(&self, asked: &HeaderMap, for_ever: bool) -> Response {
        let keep = if for_ever {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        let about = [
            (CACHE_CONTROL, keep),
            (ETAG, &self.tag),
            (VARY, "Accept-Encoding"),
        ];
        let has = |name, wanted: &str| {
            let values = asked.get_all(name).iter();
            values
                .filter_map(|value| value.to_str().ok())
                .flat_map(|value| value.split(','))
                .any(|value| value.split(';').next().unwrap_or(value).trim() == wanted)
        };
        if has(IF_NONE_MATCH, &self.tag) {
            return (StatusCode::NOT_MODIFIED, about).into_response();
        }
        let kind = [(CONTENT_TYPE, self.kind)];
        match &self.packed {
            Some(packed) if has(ACCEPT_ENCODING, PACKED) => {
                let packing = [(CONTENT_ENCODING, PACKED)];
                (about, kind, packing, packed.clone()).into_response()
            }
            _ => (about, kind, self.plain.clone()).into_response(),
        }
    }
}

fn kind(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_the_same_file_and_nothing_else_is_found() {
        let folder = tempfile::tempdir().expect("a folder");
        let write = |name: &str, content: &[u8]| {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
            fs::write(path, content).expect("written");
        };
        assert!(Pages::read(folder.path()).is_err(), "nothing is there yet");
        write("index.html", b"<p>");
        write("a/app.123.js", b"plain");
        write("a/app.123.js.br", b"packed");
        write(".hidden", b"no");
        let pages = Pages::read(folder.path()).expect("pages");
        for path in ["/", "/files", "/files/9f2c61ab03d4e5f6-1", "/log/settings"] {
            assert_eq!(pages.find(path).expect(path).plain, "<p>");
        }
        let script = pages.find("/a/app.123.js").expect("a script");
        assert_eq!(script.packed.as_deref(), Some(&b"packed"[..]));
        for path in [
            "/a/app.123.js.br",
            "/.hidden",
            "/../secret",
            "/a",
            "/nowhere",
        ] {
            assert!(pages.find(path).is_none(), "{path}");
        }
    }

    #[test]
    fn the_phone_gets_what_it_can_read_and_does_not_have() {
        let file = File {
            kind: "text/html",
            plain: "plain".into(),
            packed: Some("packed".into()),
            tag: "W/\"1\"".into(),
        };
        let answer = |name: &'static str, value: &str| {
            let mut asked = HeaderMap::new();
            asked.insert(name, value.parse().expect("a value"));
            file.answer(&asked, false)
        };
        let packing = |response: &Response| response.headers().get(CONTENT_ENCODING).cloned();
        let packed = answer("accept-encoding", "gzip, deflate, br, zstd");
        assert_eq!(packing(&packed).expect("packed"), "br");
        assert!(packing(&answer("accept-encoding", "gzip")).is_none());
        let known = answer("if-none-match", "W/\"0\", W/\"1\"");
        assert_eq!(known.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(answer("if-none-match", "W/\"2\"").status(), StatusCode::OK);
    }
}
