//! Chrome without a window, driven over its own protocol.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

use crate::Trouble;

/// Before that nobody gives up waiting for the browser.
pub const PATIENCE: Duration = Duration::from_secs(20);

pub struct Chrome {
    line: Arc<Line>,
    /// Both end with the browser.
    child: Child,
    folder: TempDir,
}

/// The one connection that all tabs share.
struct Line {
    send: mpsc::UnboundedSender<String>,
    next: AtomicU64,
    open: Mutex<Open>,
}

#[derive(Default)]
struct Open {
    /// Calls that have no answer yet.
    calls: HashMap<u64, oneshot::Sender<Result<Value, String>>>,
    /// What each tab has complained about.
    complaints: HashMap<String, Vec<String>>,
}

/// One page.
pub struct Tab {
    line: Arc<Line>,
    session: String,
    /// The storage that belongs to it alone.
    context: Option<String>,
}

/// A screen of the phone, in the pixels of the pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    /// Android's own bar at the bottom lies over the page.
    pub below: u32,
    /// Half open on a table, with the crease in the middle of the height.
    pub is_folded: bool,
}

/// A place on the screen: so many pixels from the left, and so many from the top.
pub type Point = (f64, f64);

impl Line {
    fn open(&self) -> std::sync::MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn call(
        &self,
        session: Option<&str>,
        method: &str,
        what: Value,
    ) -> Result<Value, Trouble> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({"id": id, "method": method, "params": what});
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        let (tell, told) = oneshot::channel();
        self.open().calls.insert(id, tell);
        let failed = |why: String| Trouble::Browser(format!("{method}: {why}"));
        self.send
            .send(message.to_string())
            .map_err(|_| failed("the browser is gone".into()))?;
        match tokio::time::timeout(PATIENCE, told).await {
            Ok(Ok(answer)) => answer.map_err(failed),
            Ok(Err(_)) => Err(failed("the browser is gone".into())),
            Err(_) => Err(failed("no answer".into())),
        }
    }

    fn take(&self, message: &str) {
        let Ok(mut message) = serde_json::from_str::<Value>(message) else {
            return;
        };
        if let Some(id) = message["id"].as_u64() {
            let answer = match message.get("error") {
                Some(error) => Err(error["message"].as_str().unwrap_or("refused").to_owned()),
                None => Ok(message["result"].take()),
            };
            if let Some(tell) = self.open().calls.remove(&id) {
                // Nobody waits any more after a timeout.
                tell.send(answer).unwrap_or_default();
            }
            return;
        }
        let what = &message["params"];
        let complaint = match message["method"].as_str() {
            Some("Runtime.exceptionThrown") => {
                let details = &what["exceptionDetails"];
                let text = details["exception"]["description"].as_str();
                text.or_else(|| details["text"].as_str()).map(str::to_owned)
            }
            Some("Runtime.consoleAPICalled")
                if what["type"] == "error" || what["type"] == "warning" =>
            {
                let said = what["args"].as_array().into_iter().flatten();
                let said =
                    said.filter_map(|part| part["value"].as_str().or(part["description"].as_str()));
                Some(said.collect::<Vec<_>>().join(" "))
            }
            Some("Log.entryAdded") if what["entry"]["level"] == "error" => {
                let entry = &what["entry"];
                let [text, url] = ["text", "url"].map(|part| entry[part].as_str().unwrap_or(""));
                Some(format!("{text} {url}"))
            }
            _ => None,
        };
        if let (Some(complaint), Some(session)) = (complaint, message["sessionId"].as_str()) {
            let mut open = self.open();
            open.complaints
                .entry(session.to_owned())
                .or_default()
                .push(complaint);
        }
    }
}

impl Chrome {
    pub async fn start(program: &Path) -> Result<Self, Trouble> {
        Self::start_with(program, tempfile::tempdir()?).await
    }

    /// Starts it with what it has kept the last time.
    pub async fn start_with(program: &Path, folder: TempDir) -> Result<Self, Trouble> {
        let mut child = Command::new(program)
            .args([
                "--headless=new",
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-sync",
                "--hide-scrollbars",
                "--mute-audio",
                "--autoplay-policy=no-user-gesture-required",
                // Otherwise a window that lies behind another one is hidden, and its page stops drawing.
                "--disable-backgrounding-occluded-windows",
                "--disable-renderer-backgrounding",
                "--force-color-profile=srgb",
                "--enable-features=WebAppAutoResizeOnFold",
            ])
            .arg(format!("--user-data-dir={}", folder.path().display()))
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|why| Trouble::Browser(format!("{}: {why}", program.display())))?;
        let address = child.stderr.take().map(address).ok_or_else(gone)?;
        let address = tokio::time::timeout(PATIENCE, address)
            .await
            .map_err(|_| gone())?
            .ok_or_else(gone)?;
        let (socket, _) = tokio_tungstenite::connect_async(address)
            .await
            .map_err(|why| Trouble::Browser(why.to_string()))?;
        let (mut out, mut into) = socket.split();
        let (send, mut to_send) = mpsc::unbounded_channel::<String>();
        let line = Arc::new(Line {
            send,
            next: AtomicU64::new(1),
            open: Mutex::default(),
        });
        tokio::spawn(async move {
            while let Some(message) = to_send.recv().await {
                if out.send(Message::text(message)).await.is_err() {
                    return;
                }
            }
        });
        let listens = Arc::clone(&line);
        tokio::spawn(async move {
            while let Some(Ok(message)) = into.next().await {
                if let Ok(text) = message.to_text() {
                    listens.take(text);
                }
            }
            // Whoever still waits learns that nothing comes any more.
            listens.open().calls.clear();
        });
        Ok(Self {
            line,
            child,
            folder,
        })
    }

    /// A page with a storage of its own, so that none knows anything from another.
    pub async fn tab(&self) -> Result<Tab, Trouble> {
        let context = self
            .line
            .call(None, "Target.createBrowserContext", json!({}))
            .await?;
        self.tab_in(Some(text(&context, "browserContextId")?)).await
    }

    /// A page whose storage is kept when the browser closes.
    pub async fn usual_tab(&self) -> Result<Tab, Trouble> {
        self.tab_in(None).await
    }

    async fn tab_in(&self, context: Option<String>) -> Result<Tab, Trouble> {
        let line = Arc::clone(&self.line);
        let mut target = json!({"url": "about:blank"});
        if let Some(context) = &context {
            target["browserContextId"] = context.as_str().into();
        }
        let target = text(
            &line.call(None, "Target.createTarget", target).await?,
            "targetId",
        )?;
        let attach = json!({"targetId": target, "flatten": true});
        let session = line.call(None, "Target.attachToTarget", attach).await?;
        let tab = Tab {
            session: text(&session, "sessionId")?,
            line,
            context,
        };
        for part in ["Page", "Runtime", "Log", "Network"] {
            tab.call(&format!("{part}.enable"), json!({})).await?;
        }
        Ok(tab)
    }

    /// Closes it, and leaves nothing behind. Its helpers can still write something for a moment after it has
    /// gone.
    pub async fn end(self) -> Result<(), Trouble> {
        let folder = self.close().await?.keep();
        let gone = async {
            while tokio::fs::remove_dir_all(&folder).await.is_err() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(PATIENCE, gone)
            .await
            .map_err(|_| Trouble::Browser(format!("{} is still there", folder.display())))
    }

    /// Closes it the way somebody would, and hands over what it has kept.
    pub async fn close(mut self) -> Result<TempDir, Trouble> {
        self.line.call(None, "Browser.close", json!({})).await?;
        let closed = tokio::time::timeout(PATIENCE, self.child.wait()).await;
        closed.map_err(|_| Trouble::Browser("it did not close".into()))??;
        Ok(self.folder)
    }
}

fn gone() -> Trouble {
    Trouble::Browser("it did not start".into())
}

fn text(answer: &Value, name: &str) -> Result<String, Trouble> {
    let text = answer[name].as_str().map(str::to_owned);
    text.ok_or_else(|| Trouble::Browser(format!("an answer without {name}")))
}

/// The browser says on its error output where it listens.
async fn address(output: tokio::process::ChildStderr) -> Option<String> {
    let mut lines = BufReader::new(output).lines();
    let mut found = None;
    while found.is_none() {
        let line = lines.next_line().await.ok()??;
        found = line
            .strip_prefix("DevTools listening on ")
            .map(str::to_owned);
    }
    // It must be able to go on writing.
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    found
}

impl Tab {
    pub async fn call(&self, method: &str, what: Value) -> Result<Value, Trouble> {
        self.line.call(Some(&self.session), method, what).await
    }

    /// Runs a script in the page and waits for its value.
    pub async fn run(&self, script: &str) -> Result<Value, Trouble> {
        let what = json!({
            "expression": script, "awaitPromise": true, "returnByValue": true, "userGesture": true,
        });
        let answer = self.call("Runtime.evaluate", what).await;
        let mut answer = answer.map_err(|why| {
            // Which of many it was is not in the browser's own words.
            let begin: String = script.chars().take(60).collect();
            Trouble::Browser(format!("{why}, for {begin}"))
        })?;
        if let Some(details) = answer.get("exceptionDetails") {
            let why = details["exception"]["description"].as_str();
            return Err(Trouble::Browser(
                why.unwrap_or("a script failed").to_owned(),
            ));
        }
        Ok(answer["result"]["value"].take())
    }

    /// Waits until something is so in the page.
    pub async fn until(&self, what: &str) -> Result<(), Trouble> {
        let began = tokio::time::Instant::now();
        while began.elapsed() < PATIENCE {
            if self.run(&format!("Boolean({what})")).await? == true {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        let shown = self.run("document.body.innerText.slice(0, 400)").await?;
        Err(Trouble::Browser(format!(
            "this never came: {what}. The page says: {shown}"
        )))
    }

    pub async fn open(&self, address: &str) -> Result<(), Trouble> {
        self.call("Page.navigate", json!({"url": address})).await?;
        Ok(())
    }

    /// Every answer from the net takes at least so many milliseconds, and it takes only so many bytes in a
    /// second from the page.
    pub async fn net(&self, latency: u32, takes: Option<u32>) -> Result<(), Trouble> {
        let takes = takes.map_or(-1, i64::from);
        let net = json!({
            "offline": false, "latency": latency, "downloadThroughput": -1, "uploadThroughput": takes,
        });
        self.call("Network.emulateNetworkConditions", net).await?;
        Ok(())
    }

    pub async fn screen(&self, screen: Screen, sharp: f64) -> Result<(), Trouble> {
        let Screen { width, height, .. } = screen;
        let mut metrics = json!({
            "width": width, "height": height, "deviceScaleFactor": sharp, "mobile": true,
            "screenOrientation": if width > height {
                json!({"type": "landscapePrimary", "angle": 90})
            } else {
                json!({"type": "portraitPrimary", "angle": 0})
            },
        });
        if screen.is_folded {
            // The page only learns of the crease when it comes together with the size.
            metrics["displayFeature"] =
                json!({"orientation": "horizontal", "offset": height / 2, "maskLength": 0});
            metrics["devicePosture"] = json!({"type": "folded"});
        }
        self.call("Emulation.setDeviceMetricsOverride", metrics)
            .await?;
        let insets = json!({"insets": {"bottom": screen.below, "bottomMax": screen.below}});
        self.call("Emulation.setSafeAreaInsetsOverride", insets)
            .await?;
        let touch = json!({"enabled": true, "maxTouchPoints": 5});
        self.call("Emulation.setTouchEmulationEnabled", touch)
            .await?;
        Ok(())
    }

    /// Fingers come down, move, or are lifted. `at` is where the ones are that lie on the glass now.
    pub async fn touch(&self, kind: &str, at: &[Point]) -> Result<(), Trouble> {
        let points = at.iter().enumerate();
        let points: Vec<Value> = points
            .map(|(id, (x, y))| json!({"x": x, "y": y, "id": id}))
            .collect();
        let touch = json!({"type": kind, "touchPoints": points});
        self.call("Input.dispatchTouchEvent", touch).await?;
        Ok(())
    }

    /// PNG.
    pub async fn picture(&self) -> Result<Vec<u8>, Trouble> {
        self.capture(json!({"format": "png", "optimizeForSpeed": true}))
            .await
    }

    /// As small as it gets, for the documents: `webp` or `png`. Where the page has no background, there is none.
    pub async fn picture_as(&self, kind: &str) -> Result<Vec<u8>, Trouble> {
        let nothing = json!({"color": {"r": 0, "g": 0, "b": 0, "a": 0}});
        self.call("Emulation.setDefaultBackgroundColorOverride", nothing)
            .await?;
        let mut what = json!({"format": kind});
        if kind != "png" {
            what["quality"] = 88.into();
        }
        self.capture(what).await
    }

    async fn capture(&self, what: Value) -> Result<Vec<u8>, Trouble> {
        let answer = self.call("Page.captureScreenshot", what).await?;
        let picture = STANDARD.decode(text(&answer, "data")?);
        picture.map_err(|why| Trouble::Browser(why.to_string()))
    }

    /// Everything that went into the console as a mistake since the last time.
    pub fn complaints(&self) -> Vec<String> {
        self.line
            .open()
            .complaints
            .remove(&self.session)
            .unwrap_or_default()
    }

    pub async fn close(self) -> Result<(), Trouble> {
        if let Some(context) = &self.context {
            let what = json!({"browserContextId": context});
            let method = "Target.disposeBrowserContext";
            self.line.call(None, method, what).await?;
        }
        Ok(())
    }
}
