//! What the ports share: the printer itself, who listens to it, and what has arrived so far.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use spool_core::view::Stick;
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedSender;

use crate::film::{self, Studio};
use crate::machine::job::{Order, Plan};
use crate::machine::{Answer, Machine, error};
use crate::report::{self, Surroundings};
use crate::stick::{Date, Files, VIDEOS};
use crate::{Habits, Options, Ports, Scene, reading};

/// The only name that the printer lets in.
pub const USER: &str = "bblp";

/// A changed value is reported so long after the answer to a command.
const SOON: Duration = Duration::from_millis(150);

/// Reports never follow each other faster than this.
const AT_MOST_EVERY: Duration = Duration::from_millis(50);

/// So long the printer looks at a file before it begins, in seconds.
const LOOKS_AT_A_FILE: f64 = 2.0;

pub struct Shared {
    pub options: Options,
    pub ports: Ports,
    pub studio: Studio,
    began: Instant,
    /// Something has changed that should be reported soon.
    changed: Notify,
    state: Mutex<State>,
}

struct State {
    machine: Machine,
    files: Files,
    /// The last report, as everybody knows it.
    said: Map<String, Value>,
    listeners: Vec<UnboundedSender<Arc<str>>>,
    received: Vec<Value>,
    passwords: usize,
    transfers: usize,
    most_transfers: usize,
    messages: u64,
    /// Counts the starts of a print, and the jumps into another state. A file takes a moment to read, and
    /// after that the print only begins if nothing else has happened.
    starts: u64,
}

impl Shared {
    pub fn new(options: Options, ports: Ports) -> Self {
        let machine = Machine::in_scene(options.scene, Habits::default());
        Self {
            studio: Studio::default(),
            began: Instant::now(),
            changed: Notify::new(),
            state: Mutex::new(State {
                machine,
                files: Files::default(),
                said: Map::new(),
                listeners: Vec::new(),
                received: Vec::new(),
                passwords: 0,
                transfers: 0,
                most_transfers: 0,
                messages: 0,
                starts: 0,
            }),
            options,
            ports,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn surroundings(&self) -> Surroundings {
        let turns = self.began.elapsed().as_secs() / 2 % 3;
        Surroundings {
            camera: format!(
                "rtsps://{}/streaming/live/1",
                std::net::SocketAddr::new(self.options.address, self.ports.camera)
            ),
            signal: -47 - turns as i32,
        }
    }

    /// Lets the time run, as fast as the options say, and tells everybody what changes.
    pub async fn run(self: Arc<Self>) {
        let speed = f64::from(self.options.speed);
        let every = Duration::from_secs_f64(1.0 / speed.max(1.0)).max(AT_MOST_EVERY);
        let mut last = Instant::now();
        loop {
            tokio::select! {
                () = tokio::time::sleep(every) => {}
                () = self.changed.notified() => {
                    tokio::time::sleep(every.min(SOON)).await;
                    // What a command has done is told before the time goes on. Otherwise it could be over
                    // already when the time runs fast.
                    self.state().tell_changes(&self.surroundings());
                }
            }
            let now = Instant::now();
            self.pass((now - last).as_secs_f64() * speed);
            last = now;
        }
    }

    fn pass(self: &Arc<Self>, mut seconds: f64) {
        loop {
            let videos = {
                let mut state = self.state();
                seconds = state.machine.pass(seconds);
                state.tell_changes(&self.surroundings());
                std::mem::take(&mut state.machine.videos)
            };
            for plan in videos {
                self.make_video(plan);
            }
            if seconds <= 0.0 {
                return;
            }
        }
    }

    /// Puts the video of a print on the stick, with its small picture.
    fn make_video(self: &Arc<Self>, plan: Plan) {
        let shared = Arc::clone(self);
        tokio::spawn(async move {
            let name = format!(
                "video_{}",
                Date::of(std::time::SystemTime::now()).in_a_name()
            );
            match film::timelapse(&shared.options.ffmpeg, plan, 4).await {
                Ok(film::Video { film, picture }) => {
                    let mut state = shared.state();
                    let small = format!("{VIDEOS}/thumbnail/{name}.jpg");
                    state.files.put(&small, picture);
                    state.files.put(&format!("{VIDEOS}/{name}.mp4"), film);
                }
                Err(error) => eprintln!("There is no video of the print: {error}"),
            }
        });
    }

    pub fn listen(&self, listener: UnboundedSender<Arc<str>>) {
        self.state().listeners.push(listener);
    }

    pub fn everybody_leaves(&self) {
        self.state().listeners.clear();
    }

    /// One message on the topic for commands.
    pub fn obey(self: &Arc<Self>, message: &[u8]) {
        let Ok(Value::Object(message)) = serde_json::from_slice(message) else {
            return;
        };
        let mut state = self.state();
        state.received.push(Value::Object(message.clone()));
        for (group, content) in message {
            let Value::Object(content) = content else {
                continue;
            };
            let answer = state.machine.command(&group, &content);
            let reply = match &answer {
                Answer::Nothing => continue,
                Answer::Everything => {
                    state.tell_everything(&self.surroundings());
                    continue;
                }
                Answer::Version => json!({
                    "module": report::version(&self.options.serial, state.machine.filament.is_there),
                    "result": "success", "reason": "",
                }),
                Answer::Worked | Answer::Print(_) => {
                    json!({"result": "success", "reason": "success"})
                }
                Answer::Refused(refusal) => {
                    json!({"result": "fail", "reason": refusal.reason, "errno": refusal.errno})
                }
                Answer::NotVerified => json!({
                    "result": "failed", "reason": "mqtt message verify failed", "err_code": 0x0502_4007,
                }),
            };
            state.reply(&group, content, reply);
            if let Answer::Print(order) = answer {
                state.starts += 1;
                self.look_at(order, state.starts);
            }
        }
        drop(state);
        self.changed.notify_one();
    }

    /// Reads the file of a print and begins with it.
    fn look_at(self: &Arc<Self>, order: Order, start: u64) {
        let shared = Arc::clone(self);
        tokio::spawn(async move {
            let speed = f64::from(shared.options.speed.max(1));
            tokio::time::sleep(Duration::from_secs_f64(LOOKS_AT_A_FILE / speed)).await;
            let (content, stick) = {
                let state = shared.state();
                let file = state.files.get(&order.file);
                (
                    file.map(|file| Arc::clone(&file.content)),
                    state.machine.habits.stick,
                )
            };
            let plan = match (stick, content) {
                (Stick::None | Stick::Faulty, _) => Err(error::STICK_FAILS),
                (_, None) => Err(error::FILE_IS_MISSING),
                (_, Some(content)) => {
                    let plate = order.plate;
                    let reading =
                        tokio::task::spawn_blocking(move || reading::read(&content, plate));
                    reading.await.ok().flatten().ok_or(error::FILE_IS_BROKEN)
                }
            };
            let mut state = shared.state();
            if state.starts == start && state.machine.waits_for_a_file() {
                // Everybody has heard that it prepares before anything else happens.
                state.tell_changes(&shared.surroundings());
                match plan {
                    Ok(plan) => state.machine.begin(order, plan),
                    Err(message) => state.machine.fail(message),
                }
            }
            drop(state);
            shared.changed.notify_one();
        });
    }

    pub fn go_to(&self, scene: Scene) {
        let mut state = self.state();
        let habits = state.machine.habits.clone();
        state.machine = Machine::in_scene(scene, habits);
        state.starts += 1;
        state.tell_everything(&self.surroundings());
    }

    pub fn leap(self: &Arc<Self>, seconds: f64) {
        self.pass(seconds);
        self.state().tell_everything(&self.surroundings());
    }

    /// Something is done to the printer itself, by hand.
    pub fn touch(&self, change: impl FnOnce(&mut Machine)) {
        change(&mut self.state().machine);
        self.changed.notify_one();
    }

    pub fn look<T>(&self, at: impl FnOnce(&Machine) -> T) -> T {
        at(&self.state().machine)
    }

    pub fn habit<T>(&self, which: impl FnOnce(&Habits) -> T) -> T {
        which(&self.state().machine.habits)
    }

    pub fn files<T>(&self, change: impl FnOnce(&mut Files) -> T) -> T {
        change(&mut self.state().files)
    }

    pub fn say(&self, report: &Value) {
        self.state().send(report);
    }

    pub fn received(&self) -> Vec<Value> {
        self.state().received.clone()
    }

    pub fn forget(&self) {
        self.state().received.clear();
    }

    pub fn count_password(&self) {
        self.state().passwords += 1;
    }

    pub fn passwords(&self) -> usize {
        self.state().passwords
    }

    pub fn lets_in(&self, user: &str, code: &str) -> bool {
        self.count_password();
        user == USER && code == self.options.code
    }

    /// Answers with whether there is no other one.
    pub fn transfer_begins(&self) -> bool {
        let mut state = self.state();
        state.transfers += 1;
        state.most_transfers = state.most_transfers.max(state.transfers);
        state.transfers == 1
    }

    pub fn transfer_ends(&self) {
        self.state().transfers -= 1;
    }

    pub fn most_transfers(&self) -> usize {
        self.state().most_transfers
    }
}

impl State {
    /// The real one writes its messages with line breaks and spaces, so they are long.
    fn send(&mut self, message: &Value) {
        let text: Arc<str> = format!("{message:#}").into();
        self.listeners
            .retain(|listener| listener.send(Arc::clone(&text)).is_ok());
    }

    fn reply(&mut self, group: &str, mut content: Map<String, Value>, more: Value) {
        if self.machine.habits.silent {
            return;
        }
        if let Value::Object(more) = more {
            content.extend(more);
        }
        self.send(&json!({ group: content }));
    }

    fn tell(&mut self, mut content: Map<String, Value>, kind: u8) {
        self.messages += 1;
        content.insert("command".into(), "push_status".into());
        content.insert("msg".into(), kind.into());
        content.insert("sequence_id".into(), self.messages.to_string().into());
        self.send(&json!({ "print": content }));
    }

    fn tell_everything(&mut self, around: &Surroundings) {
        if !self.machine.habits.silent {
            self.said = report::complete(&self.machine, around);
            self.tell(self.said.clone(), 0);
        }
    }

    fn tell_changes(&mut self, around: &Surroundings) {
        if self.machine.habits.silent || self.listeners.is_empty() {
            return;
        }
        let now = report::complete(&self.machine, around);
        let changes = report::changes(&self.said, &now);
        if !changes.is_empty() {
            self.said = now;
            self.tell(changes, 1);
        }
    }
}
