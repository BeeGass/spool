//! What the phone and the laptop talk to.

mod access;
mod app;
mod camera;
mod live;
mod orca;
mod pages;
mod uploads;
mod videos;
mod wire;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::middleware;
use axum::routing::{get, post};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::camera::Camera;
use crate::clock::Clock;
use crate::desk::Desk;
use crate::door::Door;
use crate::guard::Guard;
use crate::keeper::{Keeper, Looked};
use crate::log::Log;
use crate::reel::Reel;
use crate::shelf::Shelf;
use crate::stick::Stick;
use crate::still::Still;
use crate::store::Store;
use crate::system;
use crate::trouble::Trouble;

pub use access::{Access, Logins};
pub use pages::Pages;

/// Everything but files is small.
const LARGEST_BODY: usize = 64 * 1024;

/// So much of an answer waits in the system for a slow phone. With more, the live picture would lag behind
/// by all of it.
const WAITS_IN_THE_SYSTEM: usize = 256 * 1024;

/// What the addresses need.
pub struct Web {
    pub access: Access,
    pub pages: Pages,
    /// Where the phone and the laptop find the service.
    pub address: Arc<str>,
    pub keeper: Keeper,
    pub looked: Looked,
    pub clock: Clock,
    pub store: Store,
    pub desk: Arc<Desk>,
    pub door: Door,
    pub shelf: Arc<Shelf>,
    pub reel: Arc<Reel>,
    pub stick: Stick,
    pub log: Arc<Log>,
    pub guard: Arc<Guard>,
    pub camera: Arc<Camera>,
    pub still: Arc<Still>,
    pub trouble: Trouble,
    /// The printer's own Wi-Fi, if there is a guard.
    pub wifi: Option<Wifi>,
    /// Where the alerts go, as the phone has to know it.
    pub topic: Option<String>,
    /// When the guard was asked last to let a new printer into the Wi-Fi.
    pub opened: AtomicU64,
    /// Reading a file takes memory, so it happens one after the other.
    pub reading: Semaphore,
    pub stop: CancellationToken,
}

type Shared = Arc<Web>;

/// Its name, and where its password stands.
pub struct Wifi {
    pub network: String,
    pub password: PathBuf,
}

/// Answers until `stop`, and then until the last answer is out.
pub async fn serve(listener: TcpListener, web: Web, trouble: Trouble) {
    use axum::serve::ListenerExt;
    let stop = web.stop.clone();
    let listener = listener.tap_io(|connection: &mut TcpStream| {
        // Both only make it faster. Without them it works as well.
        connection.set_nodelay(true).unwrap_or_default();
        system::waits_at_most(connection, WAITS_IN_THE_SYSTEM);
    });
    let served = axum::serve(listener, router(Arc::new(web)))
        .with_graceful_shutdown(stop.cancelled_owned())
        .await;
    if let Err(error) = served {
        trouble.say("the web server", error);
    }
}

fn router(web: Shared) -> Router {
    let files = Router::new()
        .route("/app/files", get(app::files).post(uploads::from_the_app))
        .route("/api/files/local", post(orca::add))
        // These two have a limit of their own, and nothing of them stays in memory.
        .layer(DefaultBodyLimit::disable());
    let small = Router::new()
        .route("/app/live", get(live::open))
        .route("/app/camera", get(camera::open))
        .route("/app/do", post(app::press))
        .route("/app/pause/{number}", post(app::pause))
        .route("/app/still", get(app::still))
        .route("/app/files/{id}", get(app::file).delete(app::delete_file))
        .route("/app/files/{id}/plate.png", get(app::plate))
        .route("/app/files/{id}/above.png", get(app::above))
        .route("/app/files/{id}/parts", get(app::parts))
        .route("/app/timelapses", get(videos::all))
        .route(
            "/app/timelapses/{name}",
            get(videos::one).delete(videos::delete),
        )
        .route("/app/timelapses/{name}/picture", get(videos::picture))
        .route("/app/log", get(app::log))
        .route("/app/guard", get(app::guard))
        .route("/app/settings", get(app::settings).put(app::set_settings))
        .route("/app/first-start", get(app::first_start).post(app::enter))
        .route("/app/first-start/finish", post(app::finish))
        .route("/app/key", get(app::key).post(app::new_key))
        .route("/api/version", get(orca::version))
        .fallback(pages::page)
        .layer(DefaultBodyLimit::max(LARGEST_BODY));
    files
        .merge(small)
        .layer(middleware::from_fn_with_state(
            Arc::clone(&web),
            access::check,
        ))
        // The check of the machine itself comes without a login. It learns only that the service works.
        .route("/health", get(async || StatusCode::OK))
        .layer(middleware::map_response(access::protect))
        .with_state(web)
}
