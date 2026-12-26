//! Who may use the service. It listens on this machine alone. A program in front of it, such as Tailscale, lets
//! only the owner's own devices reach it and says who is asking. The rest is against web pages from elsewhere
//! that the owner's own browser might open.

use std::sync::{Arc, PoisonError, RwLock};

use axum::extract::{Request, State};
use axum::http::header::{self, HeaderName, HeaderValue};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};
use spool_core::api;

use super::Shared;
use super::uploads::hear_out;
use crate::desk::Desk;
use crate::store;

const PRESSED: HeaderName = HeaderName::from_static(api::HEADER);
const KEY: HeaderName = HeaderName::from_static("x-api-key");
/// Browsers say with it where a request comes from.
const FROM: HeaderName = HeaderName::from_static("sec-fetch-site");
const HOW: HeaderName = HeaderName::from_static("sec-fetch-mode");

/// Signs that somebody else's request was passed on to this machine.
const PASSED_ON: [HeaderName; 6] = [
    header::FORWARDED,
    header::VIA,
    HeaderName::from_static("x-forwarded-for"),
    HeaderName::from_static("x-forwarded-host"),
    HeaderName::from_static("x-real-ip"),
    HeaderName::from_static("tailscale-user-login"),
];

/// The login of whoever sits at this machine.
const HERE: &str = "this computer";

/// How the service knows who is asking.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Logins {
    /// Only the browser of this machine reaches it, and whoever sits there is the owner.
    #[default]
    Here,
    /// The program in front of the service says it in this header, and takes a forged one away.
    Header(HeaderName),
}

/// The pages load nothing from elsewhere, and nobody else can show them inside their own.
const POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; \
    img-src 'self' blob:; media-src 'self' blob:; font-src 'self'; connect-src 'self'; \
    worker-src 'self'; manifest-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; \
    frame-ancestors 'none'";

#[derive(Debug)]
pub struct Access {
    /// The address of the app without its scheme.
    host: String,
    /// The one person who may use the app. Nobody yet before First start, unless it was said from outside.
    owner: RwLock<Option<String>>,
    /// The key of OrcaSlicer. It is made when it is needed first.
    key: RwLock<Option<String>>,
    logins: Logins,
    desk: Arc<Desk>,
}

/// Why somebody is sent away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// Another name leads to this service. That is how a web page from elsewhere could try to look like
    /// the app.
    OtherName,
    /// The app belongs to somebody else, or nobody knows who is asking.
    OtherLogin,
    /// The request comes from another machine, but nobody has said how to know who is asking there.
    Elsewhere,
    OtherPage,
    /// OrcaSlicer's key is missing or wrong.
    WrongKey,
}

impl Logins {
    /// The program in front of the service says who is asking in the header with this name. `None` when no
    /// header can have it.
    pub fn in_header(name: &str) -> Option<Self> {
        HeaderName::try_from(name).ok().map(Self::Header)
    }
}

impl Access {
    /// `address` is the one that the phone uses.
    pub fn new(
        address: &str,
        owner: Option<String>,
        key: Option<String>,
        logins: Logins,
        desk: Arc<Desk>,
    ) -> Self {
        let owner = match &logins {
            Logins::Here => Some(HERE.to_owned()),
            Logins::Header(_) => owner,
        };
        Self {
            host: without_scheme(address).to_owned(),
            owner: RwLock::new(owner),
            key: RwLock::new(key),
            logins,
            desk,
        }
    }

    fn judge(&self, method: &Method, path: &str, headers: &HeaderMap) -> Result<(), No> {
        let host = one(headers, &header::HOST).ok_or(No::OtherName)?;
        let from_here = self.logins == Logins::Here;
        if from_here && PASSED_ON.iter().any(|sign| headers.contains_key(sign)) {
            return Err(No::Elsewhere);
        }
        let by_another_name = from_here && is_this_machine(host);
        if !by_another_name && !host.eq_ignore_ascii_case(&self.host) {
            return Err(No::OtherName);
        }
        let login = self.login(headers).ok_or(No::OtherLogin)?;
        let owner = self.owner();
        if owner.as_ref().is_some_and(|owner| *owner != login) {
            return Err(No::OtherLogin);
        }
        let reads = matches!(*method, Method::GET | Method::HEAD);
        let speaks = headers.contains_key(header::UPGRADE);
        match one(headers, &header::ORIGIN) {
            Some(origin) if !without_scheme(origin).eq_ignore_ascii_case(host) => {
                return Err(No::OtherPage);
            }
            // Every browser says it for a WebSocket, and nothing else has a reason to open one.
            None if speaks || headers.contains_key(header::ORIGIN) => return Err(No::OtherPage),
            _ => {}
        }
        let from_here =
            one(headers, &FROM).is_none_or(|from| matches!(from, "same-origin" | "none"));
        let opens = reads && one(headers, &HOW) == Some("navigate");
        if !from_here && !opens {
            return Err(No::OtherPage);
        }
        if path.starts_with("/api/") {
            // OrcaSlicer cannot send the other header, so it has a key.
            return if owner.is_some() && self.has_key(headers) {
                Ok(())
            } else {
                Err(No::WrongKey)
            };
        }
        if !reads {
            if owner.is_none() {
                return Err(No::OtherLogin);
            }
            if one(headers, &PRESSED) != Some("1") {
                return Err(No::OtherPage);
            }
        }
        Ok(())
    }

    /// Who is asking.
    fn login(&self, headers: &HeaderMap) -> Option<String> {
        match &self.logins {
            Logins::Here => Some(HERE.to_owned()),
            Logins::Header(name) => one(headers, name)
                .filter(|login| !login.is_empty())
                .map(str::to_owned),
        }
    }

    /// The first one who opens Connect the printer is the owner from then on.
    pub fn is_first(&self, headers: &HeaderMap) {
        let Some(login) = self.login(headers) else {
            return;
        };
        let mut owner = self.owner.write().unwrap_or_else(PoisonError::into_inner);
        if owner.is_none() {
            *owner = Some(login.clone());
            self.desk
                .write("the owner", move |store| store.keep_owner(&login));
        }
    }

    fn owner(&self) -> Option<String> {
        self.owner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn has_key(&self, headers: &HeaderMap) -> bool {
        let known = self.key.read().unwrap_or_else(PoisonError::into_inner);
        // The digests are compared, so the time that it takes says nothing about the key.
        let digest = |key: &str| Sha256::digest(key.as_bytes());
        match (&*known, one(headers, &KEY)) {
            (Some(known), Some(key)) => digest(known) == digest(key),
            _ => false,
        }
    }

    /// The key for OrcaSlicer. `anew` makes the one before worthless.
    pub fn key(&self, anew: bool) -> String {
        let mut known = self.key.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(key) = known.as_ref().filter(|_| !anew) {
            return key.clone();
        }
        let key = store::secret();
        *known = Some(key.clone());
        let keep = key.clone();
        self.desk
            .write("the key for uploads", move |store| store.keep_key(&keep));
        key
    }
}

impl IntoResponse for No {
    fn into_response(self) -> Response {
        let (status, says) = match self {
            Self::OtherName => (
                StatusCode::MISDIRECTED_REQUEST,
                "This is not the address of the app",
            ),
            Self::OtherLogin => (StatusCode::FORBIDDEN, "This app belongs to somebody else"),
            Self::Elsewhere => (
                StatusCode::FORBIDDEN,
                "Only the computer that this runs on can open it. The option --address lets other devices in.",
            ),
            Self::OtherPage => (StatusCode::FORBIDDEN, "This did not come from the app"),
            Self::WrongKey => (
                StatusCode::FORBIDDEN,
                "The key is wrong. The right one is in the app, under Files, Add a file.",
            ),
        };
        (status, says).into_response()
    }
}

/// Stands in front of every address but `/health`.
pub async fn check(State(web): State<Shared>, request: Request, next: Next) -> Response {
    let judged = web
        .access
        .judge(request.method(), request.uri().path(), request.headers());
    match judged {
        Ok(()) => next.run(request).await,
        Err(no) => {
            // Whoever has asked first whether to send it still waits for the answer.
            if !request.headers().contains_key(header::EXPECT) {
                hear_out(request.into_body().into_data_stream()).await;
            }
            no.into_response()
        }
    }
}

/// What every answer tells the browser about itself.
pub async fn protect(mut response: Response) -> Response {
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (
            HeaderName::from_static("cross-origin-opener-policy"),
            "same-origin",
        ),
        (
            HeaderName::from_static("cross-origin-resource-policy"),
            "same-origin",
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

/// The value of a header that stands there exactly once.
fn one<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    values
        .next()
        .is_none()
        .then(|| value.to_str().ok())
        .flatten()
}

fn without_scheme(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest)
}

fn is_this_machine(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next(),
        None => host.split(':').next(),
    };
    matches!(name, Some("localhost" | "127.0.0.1" | "::1"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::trouble::Trouble;

    const HERE: &str = "printer.example:8092";
    const OWNER: &str = "owner@example.com";

    fn access(owner: Option<&str>, logins: Logins) -> (tempfile::TempDir, Access) {
        let folder = tempfile::tempdir().expect("a folder");
        let store = Store::open(folder.path()).expect("a store");
        let desk = Desk::open(store, Trouble::default()).expect("a desk");
        let access = Access::new(
            &format!("https://{HERE}"),
            owner.map(str::to_owned),
            Some("right".into()),
            logins,
            Arc::new(desk),
        );
        (folder, access)
    }

    fn tailscale() -> Logins {
        Logins::Header(HeaderName::from_static("tailscale-user-login"))
    }

    fn headers(list: &[(&str, &str)]) -> HeaderMap {
        list.iter()
            .map(|(name, value)| {
                let name: HeaderName = name.parse().expect("a name");
                (name, value.parse().expect("a value"))
            })
            .collect()
    }

    const FROM_THE_OWNER: [(&str, &str); 2] = [("host", HERE), ("tailscale-user-login", OWNER)];

    #[test]
    fn only_the_owner_gets_in() {
        let (_folder, access) = access(Some(OWNER), tailscale());
        let get = |list: &[(&str, &str)]| access.judge(&Method::GET, "/", &headers(list));
        assert_eq!(get(&FROM_THE_OWNER), Ok(()));
        assert_eq!(get(&[("host", HERE)]), Err(No::OtherLogin));
        let other = [("host", HERE), ("tailscale-user-login", "eve@example.com")];
        assert_eq!(get(&other), Err(No::OtherLogin));
        let mut twice = headers(&FROM_THE_OWNER);
        twice.append("tailscale-user-login", OWNER.parse().expect("a value"));
        assert_eq!(access.judge(&Method::GET, "/", &twice), Err(No::OtherLogin));
        let elsewhere = [("host", "evil.example"), ("tailscale-user-login", OWNER)];
        assert_eq!(get(&elsewhere), Err(No::OtherName));
        assert_eq!(get(&[("host", "127.0.0.1:8092")]), Err(No::OtherName));
    }

    #[test]
    fn a_page_from_elsewhere_cannot_press_keys() {
        let (_folder, access) = access(Some(OWNER), tailscale());
        let judge = |method: Method, more: &[(&str, &str)]| {
            let all = [&FROM_THE_OWNER[..], more].concat();
            access.judge(&method, "/app/do", &headers(&all))
        };
        assert_eq!(judge(Method::POST, &[]), Err(No::OtherPage));
        assert_eq!(judge(Method::POST, &[("x-printer", "1")]), Ok(()));
        let own = [
            ("x-printer", "1"),
            ("origin", "https://printer.example:8092"),
        ];
        assert_eq!(judge(Method::POST, &own), Ok(()));
        for origin in ["https://evil.example", "null", "https://printer.example"] {
            let foreign = [("x-printer", "1"), ("origin", origin)];
            assert_eq!(
                judge(Method::POST, &foreign),
                Err(No::OtherPage),
                "{origin}"
            );
        }
        let foreign = [
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "no-cors"),
        ];
        assert_eq!(judge(Method::GET, &foreign), Err(No::OtherPage));
        // A tap on an alert.
        let opened = [
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "navigate"),
        ];
        assert_eq!(judge(Method::GET, &opened), Ok(()));
    }

    #[test]
    fn a_websocket_says_which_page_it_is_for() {
        let (_folder, access) = access(Some(OWNER), tailscale());
        let open = |more: &[(&str, &str)]| {
            let all = [&FROM_THE_OWNER[..], &[("upgrade", "websocket")], more].concat();
            access.judge(&Method::GET, "/app/live", &headers(&all))
        };
        assert_eq!(open(&[]), Err(No::OtherPage));
        assert_eq!(
            open(&[("origin", "https://evil.example")]),
            Err(No::OtherPage)
        );
        assert_eq!(open(&[("origin", "https://printer.example:8092")]), Ok(()));
    }

    #[test]
    fn the_key_only_opens_the_addresses_of_the_slicer() {
        let (_folder, access) = access(Some(OWNER), tailscale());
        let judge = |method: Method, path: &str, key: &str| {
            let all = [&FROM_THE_OWNER[..], &[("x-api-key", key)]].concat();
            access.judge(&method, path, &headers(&all))
        };
        assert_eq!(judge(Method::POST, "/api/files/local", "right"), Ok(()));
        for wrong in ["", "wrong", "righ", "right2"] {
            assert_eq!(
                judge(Method::GET, "/api/version", wrong),
                Err(No::WrongKey),
                "{wrong}"
            );
        }
        assert_eq!(judge(Method::POST, "/app/do", "right"), Err(No::OtherPage));
        let key = access.key(false);
        assert_eq!(key, "right");
        let key = access.key(true);
        assert_eq!(key.len(), 32);
        assert_eq!(
            judge(Method::POST, "/api/files/local", "right"),
            Err(No::WrongKey)
        );
        assert_eq!(judge(Method::POST, "/api/files/local", &key), Ok(()));
    }

    #[test]
    fn the_first_one_to_connect_the_printer_is_the_owner() {
        let (_folder, access) = access(None, tailscale());
        let first = headers(&FROM_THE_OWNER);
        let other = headers(&[("host", HERE), ("tailscale-user-login", "eve@example.com")]);
        assert_eq!(access.judge(&Method::GET, "/", &other), Ok(()));
        let mut press = first.clone();
        press.append("x-printer", HeaderValue::from_static("1"));
        assert_eq!(
            access.judge(&Method::POST, "/app/do", &press),
            Err(No::OtherLogin),
            "nothing can be changed before there is an owner"
        );
        access.is_first(&first);
        access.is_first(&other);
        assert_eq!(access.judge(&Method::POST, "/app/do", &press), Ok(()));
        assert_eq!(access.judge(&Method::GET, "/", &other), Err(No::OtherLogin));
    }

    #[test]
    fn without_a_program_in_front_only_this_computer_gets_in() {
        let (_folder, access) = access(None, Logins::Here);
        for host in ["127.0.0.1:4000", "localhost:4000", "[::1]:4000"] {
            let judged = access.judge(&Method::GET, "/", &headers(&[("host", host)]));
            assert_eq!(judged, Ok(()), "{host}");
            let origin = format!("http://{host}");
            let press = [("host", host), ("origin", &origin), ("x-printer", "1")];
            let judged = access.judge(&Method::POST, "/app/do", &headers(&press));
            assert_eq!(judged, Ok(()), "{host}");
        }
        let judged = access.judge(&Method::GET, "/", &headers(&[("host", "evil.example")]));
        assert_eq!(judged, Err(No::OtherName));
        // A page of some other program on this computer.
        let other = [
            ("host", "localhost:4000"),
            ("origin", "http://localhost:3000"),
        ];
        let judged = access.judge(&Method::GET, "/", &headers(&other));
        assert_eq!(judged, Err(No::OtherPage));
        for sign in PASSED_ON {
            let mut passed_on = headers(&[("host", "127.0.0.1:4000")]);
            passed_on.append(sign, HeaderValue::from_static("192.168.1.7"));
            let judged = access.judge(&Method::GET, "/", &passed_on);
            assert_eq!(judged, Err(No::Elsewhere));
        }
    }
}
