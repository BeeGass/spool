//! The service of SPOOL: talks to the 3D printer and hands out the app.
//!
//! `start` runs all of it inside the program that calls it: the program `spool`, or the tests and the try-out
//! with a printer made of software.

mod alerts;
mod camera;
mod clock;
mod desk;
mod door;
mod ftps;
mod guard;
mod keeper;
mod log;
mod mp4;
mod mqtt;
mod reel;
mod shelf;
mod stick;
mod still;
pub mod store;
mod system;
mod trouble;
mod trust;
mod web;

use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use spool_core::console::Console;
use spool_core::history::Memory;
use spool_core::messages::Messages;
use tokio::net::TcpListener;
use tokio::sync::{Notify, Semaphore, mpsc, watch};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use alerts::{Alerts, Sender, Topic};
use camera::{Camera, Program};
use desk::Desk;
use door::Door;
use guard::Guard;
use keeper::{Helpers, Keeper, Looked};
use log::Log;
use mqtt::Line;
use reel::Reel;
use shelf::Shelf;
use stick::Stick;
use still::Still;
use store::Store;
use trouble::Trouble;
use web::{Access, Pages, Web, Wifi};

pub use clock::Clock;
pub use web::Logins;

/// How the service is started. The flags of the binary have the same names.
#[derive(Clone, Debug)]
pub struct Options {
    /// On this machine only. 0 takes any port that is free.
    pub port: u16,
    /// Where everything is kept.
    pub state: PathBuf,
    /// For files that nobody needs after a restart. Best in memory.
    pub run: PathBuf,
    /// The app, as `pack` has made it.
    pub pages: PathBuf,
    /// The list with the printer's own texts. Without it the app shows the numbers.
    pub texts: Option<PathBuf>,
    /// Where the printer is, if that never changes. Otherwise somebody types it into the app.
    pub printer: Option<IpAddr>,
    pub ports: Ports,
    /// The printer's own Wi-Fi on this machine, with the guard around it. `None` when it is in some other
    /// network, where nobody stops it.
    pub guard: Option<Guarded>,
    pub alerts: Option<AlertsTo>,
    /// The address that the phone uses. Empty for the one on this machine.
    pub address: String,
    pub logins: Logins,
    /// Who may use the app. `None` for whoever connects the printer.
    pub owner: Option<String>,
    pub go2rtc: PathBuf,
    pub ffmpeg: PathBuf,
    pub clock: Clock,
}

/// A Wi-Fi of the printer's own, with the guard around it.
#[derive(Clone, Debug)]
pub struct Guarded {
    /// Where the watcher writes what it has counted.
    pub folder: PathBuf,
    /// The name of the Wi-Fi.
    pub network: String,
    /// The file with its password.
    pub password: PathBuf,
}

/// The message server that brings the alerts to the phone.
#[derive(Clone, Debug)]
pub struct AlertsTo {
    /// With the topic: `http://127.0.0.1:2586/printer`.
    pub address: String,
    /// A file with the token that the server wants to see, if it wants one.
    pub token: Option<PathBuf>,
}

/// Where the printer listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ports {
    pub commands: u16,
    pub files: u16,
    pub camera: u16,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("the folder for the state, {folder}: {error}")]
    State { folder: PathBuf, error: io::Error },
    #[error("the folder for the time it runs, {folder}: {error}")]
    Run { folder: PathBuf, error: io::Error },
    #[error("the pages in {folder}: {error}")]
    Pages { folder: PathBuf, error: io::Error },
    #[error("the printer’s texts in {file}: {error}")]
    Texts { file: PathBuf, error: io::Error },
    #[error("port {port}: {error}")]
    Listen { port: u16, error: io::Error },
    #[error(
        "“{0}” is not the address of a topic. It looks like https://ntfy.sh/a-name-nobody-guesses"
    )]
    Ntfy(String),
    #[error("the token for the alerts in {file}: {error}")]
    Token { file: PathBuf, error: io::Error },
    #[error(
        "the address {0} lets other devices in, so it has to be clear how they say who is asking"
    )]
    WhoAsks(String),
}

/// The running service. It goes on until `stop`, or until the program ends.
#[derive(Debug)]
pub struct Service {
    port: u16,
    stop: CancellationToken,
    tasks: TaskTracker,
    guard: Arc<Guard>,
    desk: Arc<Desk>,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            commands: 8883,
            files: 990,
            camera: 322,
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            port: 8092,
            state: "state".into(),
            run: "run".into(),
            pages: "pages".into(),
            texts: None,
            printer: None,
            ports: Ports::default(),
            guard: None,
            alerts: None,
            address: String::new(),
            logins: Logins::default(),
            owner: None,
            go2rtc: "go2rtc".into(),
            ffmpeg: "ffmpeg".into(),
            clock: Clock::default(),
        }
    }
}

/// Starts the service. When this comes back, the app can be opened. The printer may be off.
pub async fn start(options: Options) -> Result<Service, StartError> {
    if options.logins == Logins::Here && !options.address.is_empty() {
        return Err(StartError::WhoAsks(options.address));
    }
    let Read {
        store,
        pages,
        messages,
        topic,
    } = read(&options)?;
    let listen = |error| StartError::Listen {
        port: options.port,
        error,
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, options.port))
        .await
        .map_err(listen)?;
    let port = listener.local_addr().map_err(listen)?.port();
    let address: Arc<str> = if options.address.is_empty() {
        format!("http://127.0.0.1:{port}").into()
    } else {
        options.address.trim_end_matches('/').into()
    };

    let trouble = Trouble::default();
    let state = |error| StartError::State {
        folder: options.state.clone(),
        error,
    };
    let desk = Arc::new(Desk::open(store.clone(), trouble.clone()).map_err(state)?);
    let clock = options.clock;
    let (stop, tasks) = (CancellationToken::new(), TaskTracker::new());

    // What was kept. If a file cannot be read, a line says so and the rest works.
    let printer = trouble.or_default("printer.json", store.printer().map(Some));
    let set_up = printer.as_ref().is_some_and(|printer| printer.finished);
    let known = trouble.or_default("stick.json", store.on_stick());
    let events = trouble.or_default("the log", store.events().map(Some));
    let files = trouble.or_default("the files", store.files().map(Some));
    let videos = trouble.or_default("the videos", store.timelapses().map(Some));
    let mut console = Console::new(
        Memory::read(&events),
        trouble.or_default("settings.json", store.settings()),
        trouble.or_default("spools.json", store.spools()),
        messages,
        clock.now(),
    );
    if options.guard.is_none() {
        console.unguarded();
    }
    let owner = options
        .owner
        .or_else(|| trouble.or_default("owner", store.owner().map(Some)));
    let access = Access::new(
        &address,
        owner,
        trouble.or_default("upload-key", store.key().map(Some)),
        options.logins,
        Arc::clone(&desk),
    );
    let (folder, wifi) = match options.guard {
        Some(Guarded {
            folder,
            network,
            password,
        }) => (Some(folder), Some(Wifi { network, password })),
        None => (None, None),
    };
    let guard = Arc::new(Guard::new(
        folder,
        options.run.join("ask"),
        trouble.or_default("guard.json", store.tally()),
        Arc::clone(&desk),
        trouble.clone(),
    ));

    let door = Door::new(printer, options.printer, Arc::clone(&desk));
    let shelf = Arc::new(Shelf::new(store.clone(), Arc::clone(&desk), files));
    let reel = Arc::new(Reel::new(Arc::clone(&desk), videos));
    let log = Arc::new(Log::new(store.clone(), events));
    let camera = Camera::new(clock.clone());
    let still = Still::new(
        Arc::clone(&camera),
        clock.clone(),
        options.ffmpeg,
        trouble.clone(),
    );
    let (stick, jobs) = Stick::new();
    let (alerts, queue) = Alerts::new();
    let (commands, to_send) = mpsc::unbounded_channel();
    let again = Arc::new(Notify::new());
    let is_in = watch::Sender::new(false);
    let looked = Looked::default();
    console.set_files(shelf.all());
    console.reach().set_up = set_up;
    let (keeper, keeping) = Keeper::new(console, clock.clone(), looked.clone());

    let helpers = Helpers {
        commands,
        again: Arc::clone(&again),
        stick: stick.clone(),
        still: Arc::clone(&still),
        alerts,
        guard: Arc::clone(&guard),
        log: Arc::clone(&log),
        shelf: Arc::clone(&shelf),
        desk: Arc::clone(&desk),
    };
    let program = Program {
        go2rtc: options.go2rtc,
        run: options.run,
        port: options.ports.camera,
        door: door.clone(),
        trouble: trouble.clone(),
        is_in: is_in.subscribe(),
    };
    let copying = stick::Task {
        port: options.ports.files,
        door: door.clone(),
        keeper: keeper.clone(),
        clock: clock.clone(),
        store: store.clone(),
        desk: Arc::clone(&desk),
        shelf: Arc::clone(&shelf),
        reel: Arc::clone(&reel),
        still: Arc::clone(&still),
        trouble: trouble.clone(),
        is_in: is_in.subscribe(),
        known,
    };
    let topic_name = topic.as_ref().map(Topic::name);
    let sender = Sender {
        topic: topic.map(Arc::new),
        address: Arc::clone(&address),
        still: Arc::clone(&still),
        keeper: keeper.clone(),
        clock: clock.clone(),
        trouble: trouble.clone(),
    };
    let line = Line {
        port: options.ports.commands,
        door: door.clone(),
        keeper: keeper.clone(),
        clock: clock.clone(),
        trouble: trouble.clone(),
        commands: to_send,
        again,
        is_in,
    };
    let web = Web {
        access,
        pages,
        address,
        keeper: keeper.clone(),
        looked,
        clock: clock.clone(),
        store,
        desk: Arc::clone(&desk),
        door,
        shelf,
        reel,
        stick,
        log,
        guard: Arc::clone(&guard),
        camera: Arc::clone(&camera),
        still: Arc::clone(&still),
        trouble: trouble.clone(),
        wifi,
        topic: topic_name,
        opened: AtomicU64::new(0),
        reading: Semaphore::new(1),
        stop: stop.clone(),
    };

    tasks.spawn(keeping.run(helpers, stop.clone()));
    tasks.spawn(line.run(stop.clone()));
    tasks.spawn(copying.run(jobs, stop.clone()));
    tasks.spawn(camera.run(program, stop.clone()));
    tasks.spawn(still.run(keeper.clone(), stop.clone()));
    tasks.spawn(sender.run(queue, stop.clone()));
    tasks.spawn(Arc::clone(&guard).run(keeper, clock, stop.clone()));
    tasks.spawn(web::serve(listener, web, trouble));
    tasks.close();
    Ok(Service {
        port,
        stop,
        tasks,
        guard,
        desk,
    })
}

impl Service {
    /// The port that it listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Ends everything that it does, and comes back when all of it is written.
    pub async fn stop(self) {
        const PATIENCE: Duration = Duration::from_secs(2);
        self.stop.cancel();
        // A phone that does not take its last answer is not waited for.
        timeout(PATIENCE, self.tasks.wait())
            .await
            .unwrap_or_default();
        self.guard.keep();
        let desk = self.desk;
        tokio::task::spawn_blocking(move || desk.close())
            .await
            .unwrap_or_default();
    }
}

/// What has to be there for the service to make sense.
struct Read {
    store: Store,
    pages: Pages,
    messages: Arc<Messages>,
    topic: Option<Topic>,
}

fn read(options: &Options) -> Result<Read, StartError> {
    let store = Store::open(&options.state).map_err(|error| StartError::State {
        folder: options.state.clone(),
        error,
    })?;
    std::fs::create_dir_all(options.run.join("ask")).map_err(|error| StartError::Run {
        folder: options.run.clone(),
        error,
    })?;
    let pages = Pages::read(&options.pages).map_err(|error| StartError::Pages {
        folder: options.pages.clone(),
        error,
    })?;
    let messages = match &options.texts {
        Some(file) => std::fs::read_to_string(file)
            .and_then(|texts| Ok(Messages::read(&texts)?))
            .map_err(|error| StartError::Texts {
                file: file.clone(),
                error,
            })?,
        None => Messages::default(),
    };
    let topic = match &options.alerts {
        Some(AlertsTo { address, token }) => {
            let token = match token {
                Some(file) => {
                    Some(
                        std::fs::read_to_string(file).map_err(|error| StartError::Token {
                            file: file.clone(),
                            error,
                        })?,
                    )
                }
                None => None,
            };
            let topic = Topic::parse(address, token.as_deref());
            Some(topic.ok_or_else(|| StartError::Ntfy(address.clone()))?)
        }
        None => None,
    };
    Ok(Read {
        store,
        pages,
        messages: Arc::new(messages),
        topic,
    })
}
