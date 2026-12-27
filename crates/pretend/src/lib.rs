//! A 3D printer made of software, for the tests and for trying the console out.
//!
//! It speaks the three encrypted protocols of the real one, with the same habits, and it behaves like a
//! printer: heat takes time, a print goes from layer to layer, filament has to be loaded. It can also be
//! told to do things wrong.

mod broker;
mod camera;
mod certificate;
mod chamber;
pub mod control;
mod draw;
mod files;
mod film;
mod machine;
mod power;
mod reading;
mod report;
pub mod samples;
mod shapes;
mod shared;
mod stick;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use std::time::SystemTime;

use serde_json::Value;
use spool_core::view::{Source, Stick};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use film::Studio;
pub use machine::filament::Spool;
pub use power::reuse_address;
use power::{Doors, Order, Power, Switch};
use shared::Shared;

#[derive(Clone, Debug)]
pub struct Options {
    /// How many times faster than a real one it is. With 0 time stands still, and commands still work.
    pub speed: u32,
    pub code: String,
    pub serial: String,
    pub scene: Scene,
    pub address: IpAddr,
    /// 0 takes any port that is free.
    pub ports: Ports,
    /// A photo for the camera. Without one the program draws the inside of a printer itself.
    pub picture: Option<PathBuf>,
    pub ffmpeg: PathBuf,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ports {
    /// MQTT, 8883 on the real one.
    pub commands: u16,
    /// FTPS, 990 on the real one.
    pub files: u16,
    /// RTSP, 322 on the real one.
    pub camera: u16,
}

/// A state to jump into. The numbers are those of the example evening.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scene {
    /// Nothing prints.
    #[default]
    Ready,
    /// `hinge-bracket`, three minutes after the start.
    Preparing,
    /// `globe-trophy`, layer 431 of 500.
    Printing,
    /// `cable-clip`, six on one plate, layer 38 of 90.
    Parts,
    /// `globe-trophy`, paused by hand.
    Paused,
    /// `globe-trophy`, paused by the printer because of loose strands.
    Look,
    /// The same with `cable-clip`.
    LookParts,
    /// `cable-clip`, slot 3 is empty at layer 61.
    RanOut,
    /// `globe-trophy` is done, and the bed is still warm.
    Finished,
    /// `globe-trophy`, stopped by hand.
    Stopped,
    /// Slot 1 is on its way to the left nozzle.
    Loading,
    /// The printer wants to know whether filament comes out of the right nozzle.
    Asks,
    /// The filament of slot 1 is stuck on its way.
    Stuck,
    Drying,
}

/// How the printer refuses a command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refusal {
    pub errno: i64,
    pub reason: String,
}

/// What it does differently from a printer in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Habits {
    /// Commands that it answers with success, and then does nothing.
    pub ignore: BTreeSet<String>,
    /// Commands that it answers with a refusal.
    pub refuse: BTreeMap<String, Refusal>,
    /// It keeps its connections and says nothing at all.
    pub silent: bool,
    pub developer_mode: bool,
    pub liveview: bool,
    pub stick: Stick,
    /// The switch "Store sent files on external storage".
    pub stores_files: bool,
    /// A transfer breaks off after so many bytes, in both directions.
    pub cut_transfer_after: Option<u64>,
    /// It ends a transfer without the farewell of TLS. The real one always does that.
    pub no_farewell: bool,
    /// The most bytes a second in a transfer. Without a number it is as fast as the computer.
    pub transfer_rate: Option<u64>,
    /// It only knows TLS 1.2.
    pub old_encryption: bool,
    pub door_open: bool,
    pub cover_open: bool,
}

/// The running printer. It ends when this is dropped.
pub struct Pretend {
    shared: Arc<Shared>,
    /// For the task that opens and closes the ports.
    switch: UnboundedSender<Order>,
    /// Its own threads, so that it runs also when a test holds its own ones up.
    runtime: Option<Runtime>,
}

impl Drop for Pretend {
    fn drop(&mut self) {
        // It stops in the background, because it may be dropped inside of another one.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            speed: 1,
            code: "12345678".into(),
            serial: "20P9AA000000001".into(),
            scene: Scene::Ready,
            address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            ports: Ports::default(),
            picture: None,
            ffmpeg: std::env::var_os("FFMPEG").map_or_else(|| "ffmpeg".into(), PathBuf::from),
        }
    }
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            ignore: BTreeSet::new(),
            refuse: BTreeMap::new(),
            silent: false,
            developer_mode: true,
            liveview: true,
            stick: Stick::Good,
            stores_files: true,
            cut_transfer_after: None,
            no_farewell: true,
            transfer_rate: None,
            old_encryption: false,
            door_open: false,
            cover_open: false,
        }
    }
}

impl Scene {
    pub const ALL: [Self; 14] = [
        Self::Ready,
        Self::Preparing,
        Self::Printing,
        Self::Parts,
        Self::Paused,
        Self::Look,
        Self::LookParts,
        Self::RanOut,
        Self::Finished,
        Self::Stopped,
        Self::Loading,
        Self::Asks,
        Self::Stuck,
        Self::Drying,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Preparing => "preparing",
            Self::Printing => "printing",
            Self::Parts => "parts",
            Self::Paused => "paused",
            Self::Look => "look",
            Self::LookParts => "look-parts",
            Self::RanOut => "ran-out",
            Self::Finished => "finished",
            Self::Stopped => "stopped",
            Self::Loading => "loading",
            Self::Asks => "asks",
            Self::Stuck => "stuck",
            Self::Drying => "drying",
        }
    }

    /// All names in one line, for the help.
    pub fn names() -> String {
        Self::ALL.map(Self::name).join(", ")
    }
}

impl FromStr for Scene {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|scene| scene.name() == name)
            .ok_or_else(|| {
                format!(
                    "There is no scene {name}. These are there: {}",
                    Self::names()
                )
            })
    }
}

impl Pretend {
    /// Switches it on. When this comes back, all three ports are open.
    pub async fn start(options: Options) -> io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("pretend")
            .enable_all()
            .build()?;
        // Sockets belong to the threads that they are opened on.
        let begin = async move {
            let doors = Doors::take(options.address, options.ports)?;
            let ports = doors.ports()?;
            let shared = Arc::new(Shared::new(options, ports));
            let power = Power::on(Arc::clone(&shared), doors)?;
            let (switch, orders) = unbounded_channel();
            tokio::spawn(power.obey(orders));
            tokio::spawn(Arc::clone(&shared).run());
            tokio::spawn(Studio::run(Arc::clone(&shared)));
            Ok::<_, io::Error>((shared, switch))
        };
        let begun = runtime.spawn(begin).await.map_err(io::Error::other);
        match begun.and_then(|begun| begun) {
            Ok((shared, switch)) => Ok(Self {
                shared,
                switch,
                runtime: Some(runtime),
            }),
            Err(error) => {
                runtime.shutdown_background();
                Err(error)
            }
        }
    }

    pub fn ports(&self) -> Ports {
        self.shared.ports
    }

    /// Lets so many seconds pass at once, and tells everybody how things stand then, with a complete report.
    pub fn pass(&self, seconds: f64) {
        self.shared.leap(seconds);
    }

    /// Jumps into a state and tells everybody about it with a complete report.
    pub fn go_to(&self, scene: Scene) {
        self.shared.go_to(scene);
    }

    /// Changes what it does wrong from now on.
    pub fn habits(&self, change: impl FnOnce(&mut Habits)) {
        self.shared.touch(|machine| change(&mut machine.habits));
    }

    /// Every command that has arrived, in order.
    pub fn received(&self) -> Vec<Value> {
        self.shared.received()
    }

    /// Empties `received`.
    pub fn forget(&self) {
        self.shared.forget();
    }

    /// How often somebody has sent an access code, right or wrong. The camera's port is not counted: there
    /// the code itself is never sent.
    pub fn passwords(&self) -> usize {
        self.shared.passwords()
    }

    /// All connections end and nothing listens any more. A print goes on, as it does on the real one when
    /// its Wi-Fi is gone.
    pub fn switch_off(&self) {
        self.order(Switch::Off);
    }

    /// The same ports are open again when this comes back.
    pub fn switch_on(&self) {
        self.order(Switch::On);
    }

    /// Shows another certificate from now on, as after a reset. All connections end.
    pub fn new_certificate(&self) {
        self.order(Switch::NewCertificate);
    }

    fn order(&self, what: Switch) {
        let (done, wait) = std::sync::mpsc::channel();
        if self.switch.send(Order { what, done }).is_ok() {
            // It fails only when the printer has already ended, and then there is nothing to wait for.
            wait.recv().ok();
        }
    }

    /// The files on the USB stick, with their sizes. Videos are below `timelapse/`.
    pub fn stick(&self) -> Vec<(String, u64)> {
        self.shared.files(|files| files.sizes())
    }

    pub fn put_on_stick(&self, name: &str, content: &[u8]) {
        self.shared.files(|files| files.put(name, content.to_vec()));
    }

    /// The most file connections that were open at the same time.
    pub fn most_transfers(&self) -> usize {
        self.shared.most_transfers()
    }

    /// Sends any report, as it is.
    pub fn say(&self, report: Value) {
        self.shared.say(&report);
    }

    /// Makes the film of the camera now. Otherwise it is made when somebody begins to watch, which is late
    /// for whoever measures how long that takes.
    pub async fn prepare_picture(&self) -> io::Result<()> {
        film::prepare(&self.shared).await
    }

    /// When the camera began to show something else to whoever was watching: a darker room after the light
    /// went off, for example.
    pub fn picture_changed(&self) -> Option<SystemTime> {
        *self.shared.studio.changed.borrow()
    }

    /// Whether somebody has the camera's picture open.
    pub fn is_watched(&self) -> bool {
        self.shared.studio.is_watched()
    }

    /// Puts a spool into a slot, or hangs one up outside.
    pub fn put_in(&self, at: Source, spool: Spool) {
        self.shared.touch(|machine| machine.put_in(at, spool));
    }

    pub fn take_out(&self, at: Source) {
        self.shared.touch(|machine| machine.take_out(at));
    }

    /// Takes the filament box away. What was in slot 1 hangs outside, for the left nozzle.
    pub fn without_box(&self) {
        self.shared.touch(|machine| machine.without_box());
    }
}
