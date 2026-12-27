//! One printer made of software and one service next to it, at a time of the example evening.

use std::fs;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pretend::{Pretend, Scene};
use spool_core::guard::{Ask, Off};
use spool_core::time::Timestamp;
use spool_server::store::Store;
use spool_server::{AlertsTo, Clock, Guarded, Logins, Options, Ports, Service};
use tempfile::TempDir;
use tokio::net::TcpSocket;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::Trouble;
use crate::bell::{Alert, Bell};
use crate::evening::{self, Story, Things};

/// What runs next to the two.
#[derive(Clone, Debug)]
pub struct Programs {
    pub go2rtc: PathBuf,
    pub ffmpeg: PathBuf,
}

/// How a house begins.
#[derive(Clone, Copy, Debug)]
pub struct Evening {
    pub story: Story,
    pub now: Timestamp,
    pub scene: Scene,
    /// The printer has never been connected.
    pub is_new: bool,
    /// The printer has a Wi-Fi of its own with a guard around it. Otherwise it is somewhere in a network of
    /// the house.
    pub guarded: bool,
}

/// What stays the same for all houses of one run.
#[derive(Clone)]
pub struct Plan {
    pub programs: Programs,
    /// The packed pages.
    pub pages: PathBuf,
    pub things: Arc<Things>,
    /// The printer's own texts, if somebody has them at hand.
    pub texts: Option<PathBuf>,
    /// A photo for the camera, in place of the drawing.
    pub photo: Option<PathBuf>,
    /// 0 takes any port that is free.
    pub port: u16,
    /// Where the phone finds the app, if that is not this computer.
    pub address: String,
    pub logins: Logins,
}

pub struct House {
    pub printer: Arc<Pretend>,
    pub clock: Clock,
    rings: Option<mpsc::UnboundedReceiver<Alert>>,
    service: Option<Service>,
    port: u16,
    /// Keeps the port after the service is gone. Another house could get it, and the phone would talk to that.
    keeps: Option<TcpSocket>,
    guard: Arc<Guard>,
    /// The watcher, and the message server.
    helpers: [AbortHandle; 2],
    folder: TempDir,
}

/// Stands in for the watcher of the Wi-Fi, and for the helper that does what the service asks for.
struct Guard {
    folder: PathBuf,
    /// Where the service asks, with empty files.
    asks: PathBuf,
    clock: Clock,
    off: Mutex<Option<Off>>,
}

impl Guard {
    fn write(&self) -> Result<(), Trouble> {
        let off = *self.off.lock().unwrap_or_else(PoisonError::into_inner);
        let reading = evening::reading(self.clock.now().wall, off);
        // Nobody ever sees half of it.
        let [new, now] = ["new", "now.json"].map(|name| self.folder.join(name));
        fs::write(
            &new,
            serde_json::to_vec(&reading).map_err(std::io::Error::from)?,
        )?;
        fs::rename(new, now)?;
        Ok(())
    }

    fn turn(&self, off: Option<Off>) -> Result<(), Trouble> {
        *self.off.lock().unwrap_or_else(PoisonError::into_inner) = off;
        self.write()
    }

    /// Whether the service would like to have the Wi-Fi back. Who may join doesn't matter here.
    fn is_asked(&self) -> bool {
        let mut wifi = false;
        for ask in Ask::ALL {
            // It is there only when somebody has asked.
            let asked = fs::remove_file(self.asks.join(ask.name())).is_ok();
            wifi |= asked && ask == Ask::On;
        }
        wifi
    }
}

impl Drop for House {
    fn drop(&mut self) {
        for helper in &self.helpers {
            helper.abort();
        }
    }
}

impl House {
    pub async fn start(plan: &Plan, evening: Evening) -> Result<Self, Trouble> {
        /// It looks for a wish so often, and writes at every fifth look.
        const LOOKS: Duration = Duration::from_secs(1);
        /// So long the rules would take to load, and the printer to join again.
        const TO_LOAD: Duration = Duration::from_secs(2);
        let folder = tempfile::tempdir()?;
        let inside = |name: &str| folder.path().join(name);
        fs::create_dir(inside("guard"))?;
        fs::write(inside("password"), "wkcrmhtzbqpdxvneysga\n")?;
        let store = Store::open(inside("state"))?;
        {
            let things = Arc::clone(&plan.things);
            let store = store.clone();
            tokio::task::spawn_blocking(move || evening::lay_out(&store, &evening, &things))
                .await
                .map_err(|_| Trouble::Ended)??;
        }
        let printer = Pretend::start(pretend::Options {
            scene: evening.scene,
            picture: plan.photo.clone(),
            ffmpeg: plan.programs.ffmpeg.clone(),
            ..pretend::Options::default()
        })
        .await?;
        if evening.is_new {
            fs::remove_file(inside("state/printer.json"))?;
        }
        let printer = Arc::new(printer);
        let clock = Clock::from(evening.now, 1);
        let guard = Arc::new(Guard {
            folder: inside("guard"),
            asks: inside("run/ask"),
            clock: clock.clone(),
            off: Mutex::default(),
        });
        guard.write()?;
        let writes = {
            let (guard, printer) = (Arc::clone(&guard), Arc::clone(&printer));
            tokio::spawn(async move {
                loop {
                    let mut done = Ok(());
                    for _ in 0..5 {
                        tokio::time::sleep(LOOKS).await;
                        if guard.is_asked() {
                            tokio::time::sleep(TO_LOAD).await;
                            printer.switch_on();
                            done = guard.turn(None);
                        }
                    }
                    if let Err(why) = done.and_then(|()| guard.write()) {
                        eprintln!("The guard cannot write: {why}");
                    }
                }
            })
            .abort_handle()
        };
        let ports = printer.ports();
        let Bell {
            topic,
            rings,
            listens,
        } = Bell::start().await?;
        // In a Wi-Fi of its own the printer is always at the same place.
        let (fixed, guarded) = if evening.guarded {
            let guarded = Guarded {
                folder: inside("guard"),
                network: "printer-only".into(),
                password: inside("password"),
            };
            (Some(Ipv4Addr::LOCALHOST.into()), Some(guarded))
        } else {
            (None, None)
        };
        let service = spool_server::start(Options {
            port: plan.port,
            state: inside("state"),
            run: inside("run"),
            pages: plan.pages.clone(),
            texts: plan.texts.clone(),
            printer: fixed,
            ports: Ports {
                commands: ports.commands,
                files: ports.files,
                camera: ports.camera,
            },
            guard: guarded,
            alerts: Some(AlertsTo {
                address: topic,
                token: None,
            }),
            address: plan.address.clone(),
            logins: plan.logins.clone(),
            go2rtc: plan.programs.go2rtc.clone(),
            ffmpeg: plan.programs.ffmpeg.clone(),
            clock: clock.clone(),
            ..Options::default()
        })
        .await?;
        Ok(Self {
            printer,
            clock,
            rings: Some(rings),
            port: service.port(),
            service: Some(service),
            keeps: None,
            guard,
            helpers: [writes, listens],
            folder,
        })
    }

    /// Where the app is on this computer.
    pub fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Only the console's clock jumps. The printer knows nothing of it.
    pub fn skip(&self, minutes: u64) -> Result<(), Trouble> {
        self.clock.skip(minutes * 60_000);
        self.guard.write()
    }

    /// Lets time pass for everybody, quickly and one step after the other. So the pages follow as in a film.
    pub async fn pass(&self, minutes: u64) -> Result<(), Trouble> {
        /// In seconds. The console asks a printer that says nothing for this long.
        const STEP: u32 = 10;
        const TAKES: Duration = Duration::from_millis(10);
        for _ in 0..minutes * 60 / u64::from(STEP) {
            self.clock.skip(u64::from(STEP) * 1000);
            self.printer.pass(f64::from(STEP));
            tokio::time::sleep(TAKES).await;
        }
        self.guard.write()
    }

    /// What would arrive on the phone. Whoever asks first hears all of it.
    pub fn rings(&mut self) -> Option<mpsc::UnboundedReceiver<Alert>> {
        self.rings.take()
    }

    /// The printer has got past the first wall, and the Wi-Fi was switched off.
    pub fn alarm(&self) -> Result<(), Trouble> {
        let off = Off {
            at: self.clock.now().wall,
            packets: 3,
            home: 3,
            internet: 0,
        };
        self.printer.switch_off();
        self.guard.turn(Some(off))
    }

    /// The service is gone, and the phone doesn't reach it any more.
    pub async fn stop_service(&mut self) -> Result<(), Trouble> {
        let service = self.service.take();
        if service.is_some() {
            stop(service).await;
            // Nobody listens there, so every call is refused.
            let socket = TcpSocket::new_v4()?;
            pretend::reuse_address(&socket)?;
            socket.bind(SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)))?;
            self.keeps = Some(socket);
        }
        Ok(())
    }

    pub async fn end(mut self) -> Result<(), Trouble> {
        stop(self.service.take()).await;
        for helper in &self.helpers {
            helper.abort();
        }
        // What was written last goes with the folder.
        let folder = self.folder.path().to_owned();
        drop(self);
        remove(&folder)
    }
}

async fn stop(service: Option<Service>) {
    if let Some(service) = service {
        service.stop().await;
    }
}

fn remove(folder: &Path) -> Result<(), Trouble> {
    match fs::remove_dir_all(folder) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why.into()),
        _ => Ok(()),
    }
}
