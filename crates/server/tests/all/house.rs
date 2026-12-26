//! One printer made of software and one service next to it, with folders of their own.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use pretend::samples::Sample;
use pretend::{Pretend, Scene};
use serde_json::Value;
use spool_core::guard::Reading;
use spool_core::history::Event;
use spool_core::settings::Settings;
use spool_core::time::Timestamp;
use spool_core::view::Origin;
use spool_server::store::{Printer, Store};
use spool_server::{AlertsTo, Clock, Guarded, Logins, Options, Ports, Service};
use tempfile::TempDir;

use crate::phone::Phone;

pub const OWNER: &str = "owner@example.com";
pub const HOST: &str = "printer.example:8092";
/// What the phone types to open the app.
pub const ADDRESS: &str = "https://printer.example:8092";

/// 21:07 on the example evening.
pub const EVENING: Timestamp = Timestamp::from_seconds(1_798_250_820);

/// Before that nobody gives up waiting. The computer may have a lot to do, and Nix builds in the background
/// get what the others leave. It only ends what would never end by itself.
pub const PATIENCE: Duration = Duration::from_secs(120);

pub struct House {
    pub printer: Pretend,
    pub store: Store,
    pub clock: Clock,
    service: Option<Service>,
    options: Options,
    folder: TempDir,
}

/// How the evening begins.
pub struct Plan {
    pub scene: Scene,
    /// The printer's time passes so many times faster.
    pub speed: u32,
    /// The service's time passes so many times faster. `None` for the clock of the machine.
    pub factor: Option<u32>,
    /// What the service knows about the printer from the last time.
    pub known: Option<Printer>,
    pub owner: Option<&'static str>,
    /// Only this computer can open the app. Nothing stands in front of it and says who is asking.
    pub only_here: bool,
    /// The printer is in some other network, without a guard around it.
    pub alone: bool,
    /// The files that are on the server already, the newest last.
    pub files: Vec<&'static str>,
    pub settings: Settings,
    pub ntfy: Option<String>,
    /// Puts more into the folder of the state.
    pub more: fn(&Store),
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            scene: Scene::Ready,
            speed: 1,
            factor: None,
            known: Some(right_printer()),
            owner: Some(OWNER),
            only_here: false,
            alone: false,
            files: Vec::new(),
            settings: Settings::default(),
            ntfy: None,
            more: |_| {},
        }
    }
}

/// The code and the serial number that the pretended printer really has.
pub fn right_printer() -> Printer {
    let pretend::Options { code, serial, .. } = pretend::Options::default();
    Printer {
        serial,
        code,
        address: None,
        certificate: None,
        finished: true,
    }
}

/// The sliced files are only drawn once for all tests.
pub fn sample(name: &str) -> &'static Sample {
    static ALL: LazyLock<Vec<Sample>> = LazyLock::new(pretend::samples::all);
    let file = format!("{name}.gcode.3mf");
    let found = ALL.iter().find(|sample| sample.name == file);
    found.expect("there is a sample with this name")
}

fn program(variable: &str, usual: &str) -> PathBuf {
    std::env::var_os(variable).map_or_else(|| usual.into(), PathBuf::from)
}

impl House {
    /// Nothing prints, and everything is set up.
    pub async fn new() -> Self {
        Self::with(Plan::default()).await
    }

    pub async fn with(plan: Plan) -> Self {
        let printer = Pretend::start(pretend::Options {
            scene: plan.scene,
            speed: plan.speed,
            ffmpeg: program("FFMPEG", "ffmpeg"),
            ..pretend::Options::default()
        })
        .await
        .expect("the printer is on");
        let folder = tempfile::tempdir().expect("a folder");
        let inside = |name: &str| folder.path().join(name);
        for name in ["pages", "guard"] {
            std::fs::create_dir(inside(name)).expect("a folder");
        }
        std::fs::write(inside("pages/index.html"), "<title>Printer</title>").expect("a page");
        std::fs::write(inside("password"), "a long password\n").expect("a password");

        let store = Store::open(inside("state")).expect("a state");
        if let Some(printer) = &plan.known {
            store.keep_printer(printer).expect("written");
        }
        if let Some(owner) = plan.owner {
            store.keep_owner(owner).expect("written");
        }
        store.keep_settings(&plan.settings).expect("written");
        for (name, minutes) in plan.files.iter().zip(1..) {
            let sample = sample(name);
            let at = EVENING.plus_minutes(minutes - 180);
            store
                .add_file(sample.name, &sample.content[..], Origin::Laptop, at)
                .expect("a sliced file");
        }
        (plan.more)(&store);

        let ports = printer.ports();
        let clock = plan
            .factor
            .map_or_else(Clock::default, |factor| Clock::from(EVENING, factor));
        let guard = Guarded {
            folder: inside("guard"),
            network: "printer-only".into(),
            password: inside("password"),
        };
        let options = Options {
            port: 0,
            state: inside("state"),
            run: inside("run"),
            pages: inside("pages"),
            printer: (!plan.alone).then(|| Ipv4Addr::LOCALHOST.into()),
            ports: Ports {
                commands: ports.commands,
                files: ports.files,
                camera: ports.camera,
            },
            guard: (!plan.alone).then_some(guard),
            alerts: plan.ntfy.map(|address| AlertsTo {
                address,
                token: None,
            }),
            go2rtc: program("GO2RTC", "go2rtc"),
            ffmpeg: program("FFMPEG", "ffmpeg"),
            clock: clock.clone(),
            ..Options::default()
        };
        let mut house = Self {
            printer,
            store,
            clock,
            service: None,
            options,
            folder,
        };
        if !plan.only_here {
            house.let_others_in();
        }
        house.start().await;
        house
    }

    /// From the next start on the phone gets in as well, through a program that says who is asking.
    pub fn let_others_in(&mut self) {
        self.options.address = ADDRESS.into();
        self.options.logins = Logins::in_header("Tailscale-User-Login").expect("a header");
    }

    pub async fn start(&mut self) {
        let service = spool_server::start(self.options.clone()).await;
        self.service = Some(service.expect("the service starts"));
    }

    pub async fn stop(&mut self) {
        if let Some(service) = self.service.take() {
            service.stop().await;
        }
    }

    pub async fn restart(&mut self) {
        self.stop().await;
        self.start().await;
    }

    /// Where the service listens on this machine.
    pub fn at(&self) -> SocketAddr {
        let port = self.service.as_ref().map(Service::port);
        (Ipv4Addr::LOCALHOST, port.expect("the service runs")).into()
    }

    /// The owner's phone.
    pub fn phone(&self) -> Phone {
        Phone::new(self.at(), Some(OWNER))
    }

    /// The log as it stands on the card, the oldest first.
    pub fn events(&self) -> Vec<Event> {
        self.store.events().expect("the log")
    }

    /// What the watcher of the Wi-Fi writes.
    pub fn guard_says(&self, reading: &Reading) {
        let text = serde_json::to_vec(reading).expect("a reading");
        // Nobody ever sees half of it.
        let folder = self.folder.path().join("guard");
        let (new, now) = (folder.join("new"), folder.join("now.json"));
        std::fs::write(&new, text).expect("written");
        std::fs::rename(new, now).expect("in its place");
    }

    /// Whether the service has asked the guard for this.
    pub fn has_asked_for(&self, what: &str) -> bool {
        self.run().join("ask").join(what).exists()
    }

    pub fn run(&self) -> &Path {
        &self.options.run
    }

    pub fn state(&self) -> PathBuf {
        self.folder.path().join("state")
    }

    /// Everything the printer was told, without the questions that change nothing.
    pub fn told(&self) -> Vec<Value> {
        let question = |command: &Value| {
            ["/info/command", "/pushing/command"]
                .iter()
                .any(|question| command.pointer(question).is_some())
        };
        let mut told = self.printer.received();
        told.retain(|command| !question(command));
        told
    }

    /// The names of the commands among them.
    pub fn commands(&self) -> Vec<String> {
        let name = |command: &Value| {
            let content = command.as_object()?.values().next()?;
            Some(content.get("command")?.as_str()?.to_owned())
        };
        self.told().iter().filter_map(name).collect()
    }

    /// Waits until something about the house is so.
    pub async fn until(&self, what: &str, fits: impl Fn(&Self) -> bool) {
        let waited = async {
            while !fits(self) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        if tokio::time::timeout(PATIENCE, waited).await.is_err() {
            panic!(
                "{what}: that never came. The printer was told {:#?}. On the stick: {:?}",
                self.told(),
                self.printer.stick(),
            );
        }
    }
}
