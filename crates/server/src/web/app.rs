//! The smaller addresses of the app: presses, files, the log and the settings.

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::extract::{Path, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderName};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use spool_core::api::{Accepted, Entrance, Facts, FirstStart, TAKEN, Upload, Wifi};
use spool_core::first::{self, Login};
use spool_core::guard::Ask;
use spool_core::history::{What, Who};
use spool_core::settings::Settings;
use spool_core::time::{MINUTE, Moment, Timestamp};
use spool_core::view::{Do, FileId, Press};
use spool_core::wire;

use super::Shared;
use super::wire::{Wire, fresh};
use crate::door::{Entered, Typed};
use crate::store::{Picture, fingerprint};

/// What stands at an address with the number of a file never changes.
pub const FOR_EVER: &str = "private, max-age=31536000, immutable";

/// The guard lets a new printer into the Wi-Fi for this long after it was asked.
const STAYS_OPEN: u64 = 15 * MINUTE;

/// The service is about to end.
const GONE: StatusCode = StatusCode::SERVICE_UNAVAILABLE;

pub async fn press(State(web): State<Shared>, Wire(press): Wire<Press>) -> Response {
    let pressed = web
        .keeper
        .ask(move |console, now| console.press(now, press))
        .await;
    match pressed {
        Some(Ok(id)) => (StatusCode::ACCEPTED, fresh(Accepted { id })).into_response(),
        Some(Err(lock)) => (StatusCode::CONFLICT, fresh(lock)).into_response(),
        None => GONE.into_response(),
    }
}

/// The key in an alert. The app of the message server presses it, and that knows nothing about types.
pub async fn pause(web: State<Shared>, Path(job): Path<u64>) -> Response {
    let what = Do::Pause;
    press(web, Wire(Press { job, what })).await
}

#[derive(Deserialize)]
pub struct Which {
    fresh: Option<u8>,
    at: Option<i64>,
}

pub async fn still(State(web): State<Shared>, Query(which): Query<Which>) -> Response {
    let photo = match which.fresh {
        Some(1) => web.still.fresh().await,
        _ => web.still.last(),
    };
    let Some(photo) = photo else {
        // No mistake, only too early. A browser would write a 404 down as one.
        return (StatusCode::NO_CONTENT, [(CACHE_CONTROL, "no-store")]).into_response();
    };
    let keep = if which.at == Some(photo.at.0) {
        "private, max-age=86400, immutable"
    } else {
        "no-store"
    };
    let headers = [
        (CONTENT_TYPE, "image/jpeg"),
        (CACHE_CONTROL, keep),
        (HeaderName::from_static(TAKEN), &photo.at.0.to_string()),
    ];
    (headers, photo.jpeg.clone()).into_response()
}

pub async fn files(State(web): State<Shared>) -> Response {
    let files = web.shelf.all();
    fresh(files.iter().map(Arc::as_ref).collect::<Vec<_>>())
}

pub async fn file(State(web): State<Shared>, Path(id): Path<FileId>) -> Response {
    match web.shelf.get(&id) {
        Some(kept) => fresh(&kept.sliced),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub async fn delete_file(State(web): State<Shared>, Path(id): Path<FileId>) -> Response {
    let Some(removed) = web.shelf.remove(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let file = &removed.kept.sliced;
    if removed.whole {
        web.stick.remove_copy(&file.on_stick, fingerprint(&id));
    }
    let files = web.shelf.all();
    let name = file.name.clone();
    web.keeper
        .tell(move |console, now| {
            console.set_files(files);
            console.note(now, Who::You, What::Deleted { name });
        })
        .await;
    fresh(file)
}

pub async fn plate(State(web): State<Shared>, Path(id): Path<FileId>) -> Response {
    picture(&web, id, Picture::Front).await
}

pub async fn above(State(web): State<Shared>, Path(id): Path<FileId>) -> Response {
    picture(&web, id, Picture::Above).await
}

async fn picture(web: &Shared, id: FileId, which: Picture) -> Response {
    match web.shelf.picture(id, which).await {
        Some(picture) => {
            let headers = [(CONTENT_TYPE, "image/png"), (CACHE_CONTROL, FOR_EVER)];
            (headers, picture).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
pub struct Written {
    form: Option<String>,
}

pub async fn parts(
    State(web): State<Shared>,
    Path(id): Path<FileId>,
    Query(written): Query<Written>,
) -> Response {
    match web.shelf.get(&id) {
        // The parts stay the same, but a later version of the app reads them in another form.
        Some(kept) if written.form.as_deref() == Some(wire::VERSION) => {
            ([(CACHE_CONTROL, FOR_EVER)], Wire(&kept.parts)).into_response()
        }
        Some(kept) => fresh(&kept.parts),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
pub struct Older {
    before: Option<i64>,
}

pub async fn log(State(web): State<Shared>, Query(older): Query<Older>) -> Response {
    let log = Arc::clone(&web.log);
    let before = older.before.map(Timestamp);
    match tokio::task::spawn_blocking(move || log.before(before)).await {
        Ok(events) => fresh(events),
        Err(_) => GONE.into_response(),
    }
}

pub async fn guard(State(web): State<Shared>) -> Response {
    fresh(web.guard.stopped(web.clock.now().wall))
}

pub async fn settings(State(web): State<Shared>) -> Response {
    let topic = web.topic.clone();
    let facts = web
        .keeper
        .ask(move |console, _| Facts {
            settings: *console.settings(),
            printer: console.names().printer.clone(),
            ams: console.names().ams.clone(),
            topic,
        })
        .await;
    match facts {
        Some(facts) => fresh(facts),
        None => GONE.into_response(),
    }
}

pub async fn set_settings(State(web): State<Shared>, Wire(settings): Wire<Settings>) -> Response {
    let settings = settings.sound();
    web.desk
        .write("the settings", move |store| store.keep_settings(&settings));
    web.keeper
        .tell(move |console, _| console.set_settings(settings))
        .await;
    fresh(settings)
}

pub async fn first_start(State(web): State<Shared>, headers: HeaderMap) -> Response {
    web.access.is_first(&headers);
    let now = web.clock.now();
    web.looked.now(now);
    let view = web.keeper.view();
    if view.reach.set_up && view.guard.joined == Some(false) {
        // Perhaps it has a new part in it and does not get into its Wi-Fi any more.
        let last = web.opened.load(Ordering::Relaxed);
        if last == 0 || now.up.since(Moment(last)) >= STAYS_OPEN {
            web.opened.store(now.up.0.max(1), Ordering::Relaxed);
            web.guard.ask(Ask::Open);
        }
    }
    let wifi = match &web.wifi {
        Some(wifi) => {
            let password = tokio::fs::read_to_string(&wifi.password).await;
            let password = password.map(|text| text.trim().to_owned()).ok();
            Some(Wifi {
                name: wifi.network.clone(),
                password: password.filter(|password| !password.is_empty()),
            })
        }
        None => None,
    };
    let printer = web.door.now();
    let address = printer.as_ref().and_then(|printer| printer.address);
    fresh(FirstStart {
        wifi,
        wants_address: web.door.wants_address(),
        address: address.map(|address| address.to_string()),
        serial: printer.as_ref().map(|printer| printer.serial.clone()),
        has_code: printer.is_some(),
    })
}

/// The code, the serial number and perhaps the address from the printer's own screen.
pub async fn enter(State(web): State<Shared>, Wire(entrance): Wire<Entrance>) -> Response {
    const LONGEST: usize = 64;
    let Entrance {
        code,
        serial,
        address,
    } = entrance;
    let (code, serial) = (code.trim(), serial.trim().to_uppercase());
    // Both become parts of what is sent to the printer.
    let plain = code.bytes().all(|byte| byte.is_ascii_graphic())
        && serial.bytes().all(|byte| byte.is_ascii_alphanumeric());
    if !plain || code.len().max(serial.len()) > LONGEST {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    }
    let address = match address.trim() {
        "" => None,
        typed => match typed.parse().ok().filter(is_near) {
            Some(address) => Some(address),
            None => return StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        },
    };
    let (door, code) = (web.door.clone(), code.to_owned());
    // Whatever comes of it is told to the console later than this.
    let entered = web
        .keeper
        .ask(move |console, _| {
            let reach = console.reach();
            // Whoever types it again after the printer has shown another certificate trusts the new one.
            let anew = reach.login == Some(Login::OtherCertificate);
            let typed = Typed {
                code: &code,
                serial: &serial,
                address,
            };
            let entered = door.enter(typed, anew);
            let is_in = entered == Entered::AsBefore && reach.login == Some(Login::Works);
            if entered != Entered::NotEnough && !is_in {
                reach.login = None;
                reach.picture = false;
                reach.stick_works = None;
            }
            entered
        })
        .await;
    match entered {
        Some(Entered::AsBefore | Entered::New) => {
            web.looked.now(web.clock.now());
            StatusCode::ACCEPTED.into_response()
        }
        Some(Entered::NotEnough) => StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        None => GONE.into_response(),
    }
}

/// Whether an address is in a network of somebody's own. The code goes nowhere else, whatever was typed.
fn is_near(address: &IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            let [first, second, ..] = address.octets();
            // The third are the addresses that a VPN such as Tailscale hands out.
            address.is_private()
                || address.is_link_local()
                || (first == 100 && (64..128).contains(&second))
                || address.is_loopback()
        }
        IpAddr::V6(address) => {
            address.is_unique_local() || address.is_unicast_link_local() || address.is_loopback()
        }
    }
}

/// All five lines are green. From now on only this printer gets into its Wi-Fi.
pub async fn finish(State(web): State<Shared>) -> Response {
    let finished = web
        .keeper
        .ask(|console, now| {
            let all = first::lines(&console.view()).iter().all(|line| line.done);
            if all {
                console.reach().set_up = true;
                console.note(now, Who::You, What::Connected);
            }
            all
        })
        .await;
    match finished {
        Some(true) => {
            web.door.finish();
            web.guard.ask(Ask::Pin);
            StatusCode::OK.into_response()
        }
        Some(false) => StatusCode::CONFLICT.into_response(),
        None => GONE.into_response(),
    }
}

pub async fn key(State(web): State<Shared>) -> Response {
    fresh(upload(&web, false))
}

pub async fn new_key(State(web): State<Shared>) -> Response {
    fresh(upload(&web, true))
}

fn upload(web: &Shared, anew: bool) -> Upload {
    Upload {
        address: web.address.to_string(),
        key: web.access.key(anew),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_only_goes_to_a_network_of_ones_own() {
        let near = |address: &str| is_near(&address.parse().expect("an address"));
        for address in [
            "192.168.1.40",
            "10.77.0.2",
            "172.20.3.4",
            "169.254.8.1",
            "100.101.102.103",
            "127.0.0.1",
            "fd12::7",
            "fe80::1",
        ] {
            assert!(near(address), "{address}");
        }
        for address in [
            "8.8.8.8",
            "100.128.0.1",
            "172.32.0.1",
            "0.0.0.0",
            "2606:4700::1111",
        ] {
            assert!(!near(address), "{address}");
        }
    }
}
