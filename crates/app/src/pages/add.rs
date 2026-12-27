//! How files get here: from this phone, from another app on it, and straight from the laptop.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use js_sys::{Promise, Uint8Array, decode_uri_component, encode_uri_component};
use leptos::prelude::*;
use spool_core::api::{self, LARGEST_FILE, Upload};
use spool_core::route::Route;
use spool_core::texts::{self, Text, text};
use spool_core::view::{Origin, Refused, Sliced};
use spool_core::{wire, words};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Blob, Cache, Event, HtmlInputElement, ProgressEvent, Response, XmlHttpRequest,
    XmlHttpRequestResponseType,
};

use crate::parts::{back_bar, icon, key, lines, notice, steps, touch, when};
use crate::press::no_answer;
use crate::scale::{Range, Scale};
use crate::signals::{Later, RwSignal, Signal, effect, memo};
use crate::state::{App, Ask};
use crate::{fetch, phone};

/// How long a key says that it has copied something.
const COPIED: Duration = Duration::from_millis(1800);

/// So many files are in the list of what arrived lately. The folded phone shows fewer of them.
const LATELY: usize = 3;

/// A file on its way from this phone to the service.
#[derive(Clone, Debug, PartialEq)]
pub struct Arriving {
    name: String,
    sent: u64,
    of: u64,
    stopped: Option<Stopped>,
}

/// Why it did not arrive.
#[derive(Clone, Debug, PartialEq)]
struct Stopped {
    why: Text,
    /// It could work when it is sent once more.
    again: bool,
}

/// The phone's list of files, and what is done when one is chosen.
type Chooser = (HtmlInputElement, Closure<dyn FnMut(Event)>);

/// What belongs to the file on its way and is no part of the page.
#[derive(Default)]
struct Hand {
    /// For as long as it may be open.
    chooser: Option<Chooser>,
    file: Option<Blob>,
    request: Option<XmlHttpRequest>,
}

thread_local! {
    static HAND: RefCell<Hand> = RefCell::default();
}

/// Opens the phone's own list of files.
fn choose(app: App) {
    let Ok(chooser) = document().create_element("input") else {
        return;
    };
    let chooser: HtmlInputElement = chooser.unchecked_into();
    chooser.set_type("file");
    let chosen = {
        let chooser = chooser.clone();
        Closure::<dyn FnMut(Event)>::new(move |_| {
            if let Some(file) = chooser.files().and_then(|files| files.get(0)) {
                take(app, file.name(), file.into());
            }
        })
    };
    chooser.set_onchange(Some(chosen.as_ref().unchecked_ref()));
    chooser.click();
    HAND.with_borrow_mut(|hand| hand.chooser = Some((chooser, chosen)));
}

/// What can be said about a file without sending it.
fn refuse(name: &str, size: u64) -> Option<Refused> {
    if !words::ends_with(name, ".3mf") {
        Some(Refused::NotSliced)
    } else if size > LARGEST_FILE {
        Some(Refused::TooBig)
    } else {
        None
    }
}

/// Sends a file to the service, and shows how far it is.
fn take(app: App, name: String, file: Blob) {
    let of = file.size() as u64;
    let refused = refuse(&name, of);
    app.arriving.set(Some(Arriving {
        name: name.clone(),
        sent: 0,
        of,
        stopped: refused.map(|refused| Stopped {
            why: texts::refused(&name, &refused),
            again: false,
        }),
    }));
    if app.route.with_untracked(|route| *route != Route::AddFile) {
        app.go(Route::AddFile);
    }
    if app
        .arriving
        .with_untracked(|file| file.as_ref().is_some_and(|file| file.stopped.is_none()))
    {
        HAND.with_borrow_mut(|hand| hand.file = Some(file.clone()));
        spawn_local(async move {
            let answer = send(app, &name, &file).await;
            HAND.with_borrow_mut(|hand| hand.request = None);
            // Somebody has stopped it.
            if app.arriving.with_untracked(Option::is_none) {
                return;
            }
            match answer {
                Ok(files) => arrived(app, files),
                Err(stopped) => app.arriving.update(|file| {
                    if let Some(file) = file {
                        file.stopped = Some(stopped);
                    }
                }),
            }
        });
    }
}

/// The connection broke, or the service has a problem of its own.
fn broke_off(app: App) -> Stopped {
    let detail = app.arriving.with_untracked(|file| match file {
        Some(file) if file.sent > 0 => format!(
            "The connection broke at {}.",
            words::part_of(file.sent, file.of)
        ),
        _ => "Your server can’t be reached.".to_owned(),
    });
    Stopped {
        why: text("The file didn’t arrive", detail),
        again: true,
    }
}

async fn send(app: App, name: &str, file: &Blob) -> Result<Vec<Sliced>, Stopped> {
    // `fetch` cannot say how much has been sent.
    let (status, content) = match request(app, name, file).await {
        Ok(answer) => answer,
        Err(_) => return Err(broke_off(app)),
    };
    let stopped = |refused: &Refused| Stopped {
        why: texts::refused(name, refused),
        again: false,
    };
    match status {
        201 => wire::read(&content).map_err(|_| broke_off(app)),
        413 => Err(stopped(&Refused::TooBig)),
        422 => Err(match wire::read(&content) {
            Ok(refused) => stopped(&refused),
            Err(_) => broke_off(app),
        }),
        0 | 400 => Err(broke_off(app)),
        _ => Err(Stopped {
            why: text("Your server couldn’t do that", "Its log says why."),
            again: true,
        }),
    }
}

/// The number and the content of the answer. The number is 0 when there was none.
async fn request(app: App, name: &str, file: &Blob) -> Result<(u16, Vec<u8>), JsValue> {
    let request = XmlHttpRequest::new()?;
    let address = format!("/app/files?name={}", encode_uri_component(name));
    request.open("POST", &address)?;
    request.set_request_header(api::HEADER, "1")?;
    request.set_response_type(XmlHttpRequestResponseType::Arraybuffer);
    let progress = Closure::<dyn FnMut(ProgressEvent)>::new(move |event: ProgressEvent| {
        app.arriving.update(|file| {
            if let Some(file) = file {
                file.sent = (event.loaded() as u64).min(file.of);
            }
        });
    });
    request
        .upload()?
        .set_onprogress(Some(progress.as_ref().unchecked_ref()));
    // Comes at the end in any case: with an answer, without one, and when it was stopped.
    let over = Promise::new(&mut |done, _| request.set_onloadend(Some(&done)));
    request.send_with_opt_blob(Some(file))?;
    HAND.with_borrow_mut(|hand| hand.request = Some(request.clone()));
    JsFuture::from(over).await?;
    let status = request.status()?;
    let kind = request.get_response_header("content-type")?;
    if status != 0 && kind.as_deref() != Some(wire::KIND) {
        if status < 300 {
            phone::renew();
        }
        return Ok((status, Vec::new()));
    }
    let content = request.response()?;
    let content = if content.is_null() {
        Vec::new()
    } else {
        Uint8Array::new(&content).to_vec()
    };
    Ok((status, content))
}

/// Shows the file that has just arrived. The list comes from the service a moment later and says the same.
fn arrived(app: App, files: Vec<Sliced>) {
    app.arriving.set(None);
    HAND.with_borrow_mut(|hand| hand.file = None);
    let Some(first) = files.first().cloned() else {
        return;
    };
    let several = files.len() > 1;
    app.files.update(|list| {
        let mut all = files;
        let old = list.iter().flat_map(|old| old.iter());
        let old: Vec<Sliced> = old
            .filter(|old| all.iter().all(|new| new.id != old.id))
            .cloned()
            .collect();
        all.extend(old);
        *list = Some(Arc::new(all));
    });
    if app.route.with_untracked(|route| *route == Route::AddFile) {
        app.go(if several {
            Route::Files
        } else {
            Route::File(first.id)
        });
    } else {
        app.say_with(
            "check",
            text(
                format!("{} arrived", first.name),
                "It is at the top of your files.",
            ),
        );
    }
}

fn stop(app: App) {
    app.arriving.set(None);
    let request = HAND.with_borrow_mut(|hand| {
        hand.file = None;
        hand.request.take()
    });
    if let Some(request) = request {
        let stopped = request.abort();
        debug_assert!(stopped.is_ok());
    }
}

fn again(app: App) {
    let file = HAND.with_borrow_mut(|hand| hand.file.take());
    let name = app
        .arriving
        .with_untracked(|arriving| arriving.as_ref().map(|arriving| arriving.name.clone()));
    if let (Some(file), Some(name)) = (file, name) {
        take(app, name, file);
    }
}

/// Another app has shared a file with this one. `static/sw.js` has put it aside and opened this page.
pub async fn take_shared(app: App) {
    let shared: Result<(String, Blob), JsValue> = async {
        let cache: Cache = fetch::wait(window().caches()?.open("shared")).await?;
        let kept: Response = fetch::wait(cache.match_with_str("/shared")).await?;
        let name = kept.headers().get("x-name")?.unwrap_or_default();
        let name = String::from(decode_uri_component(&name)?);
        let file = fetch::wait(kept.blob()?).await?;
        JsFuture::from(cache.delete_with_str("/shared")).await?;
        Ok((name, file))
    }
    .await;
    // Without one the page was only opened again, for example after a restart.
    if let Ok((name, file)) = shared {
        take(app, name, file);
    }
}

/// Makes the key anew with which OrcaSlicer sends files.
pub fn renew_key(app: App) {
    spawn_local(async move {
        let answer = fetch::tell("POST", "/app/key").await;
        match answer.and_then(|bytes| Ok(wire::read::<Upload>(&bytes)?)) {
            Ok(upload) => {
                app.upload.set(Some(upload));
                app.say_with(
                    "check",
                    text("There is a new key", "Copy it into OrcaSlicer."),
                );
            }
            Err(why) => app.say(no_answer(&why)),
        }
    });
}

pub fn choose_key(app: App) -> AnyView {
    let busy = memo(move || {
        app.arriving.with(|file| {
            let file = file.as_ref().filter(|file| file.stopped.is_none())?;
            Some(text(
                format!("{} is still on its way", words::title(&file.name)),
                "Send the next one when it is there.",
            ))
        })
    });
    key(app, "Choose a file on this phone")
        .sign("phone")
        .main()
        .class("big choose")
        .locked(busy)
        .on(move || choose(app))
        .view()
}

pub fn sharing() -> AnyView {
    view! {
        <p class="s">
            "You can also share a file to this app from another app. It has to be sliced: the name ends in .gcode.3mf."
        </p>
    }
    .into_any()
}

/// OrcaSlicer can start a print by itself. Nobody has looked at the bed then.
pub fn waits() -> AnyView {
    view! {
        <p class="s">
            "If OrcaSlicer asks to print right away, the app waits until you say here that the bed is clear."
        </p>
    }
    .into_any()
}

pub fn page(app: App) -> AnyView {
    let sends = memo(move || app.arriving.with(Option::is_some));
    view! {
        <div class="pane whole adds">
            {back_bar(app, "Add a file", ().into_any())}
            <div class="body halves">
                <div class="half">
                    <div class="stack g14">{choose_key(app)}{sharing()}</div>
                    {when(sends, move || card(app))}
                    <div class="folded">{laptop(app)}</div>
                    {lately(app)}
                </div>
                <div class="half">
                    <div class="unfolded stack">{laptop(app)}</div>
                    <div class="unfolded">{waits()}</div>
                </div>
            </div>
        </div>
    }
    .into_any()
}

/// The file on its way: how much of it is there, or why it did not arrive.
fn card(app: App) -> AnyView {
    let see = move |look: fn(&Arriving) -> String| {
        memo(move || {
            app.arriving
                .with(|file| file.as_ref().map(look).unwrap_or_default())
        })
    };
    let name = see(|file| words::title(&file.name));
    let small = see(|file| {
        if file.sent < file.of {
            words::part_of(file.sent, file.of)
        } else {
            "Checking the file".to_owned()
        }
    });
    let is_sent = memo(move || {
        let all = |file: &Arriving| file.sent >= file.of;
        app.arriving.with(|file| file.as_ref().is_none_or(all))
    });
    let percent = memo(move || {
        app.arriving.with(|file| {
            let file = file.as_ref()?;
            Some(file.sent as f64 / file.of.max(1) as f64 * 100.0)
        })
    });
    let stopped = memo(move || app.arriving.with(|file| file.as_ref()?.stopped.clone()));
    crate::parts::each(memo(move || stopped.with(Option::is_some)), move |is| {
        if !is {
            let scale = Scale {
                range: Signal::stored(Range::new(0, 100, [2, 10, 50])),
                value: percent,
                mark: None,
                zone: None,
                name: small,
                unit: "%",
            };
            return view! {
                <div class="arriving">
                    <div class="row g14">
                        {icon("upload")}
                        <span class="grow stack">
                            <span class="b cut">{name}</span>
                            <span class="s">
                                {small}
                                <span class="folded" hidden=is_sent>", from this phone"</span>
                            </span>
                        </span>
                        {touch("close", "Stop sending", move || stop(app))}
                    </div>
                    {scale.view()}
                </div>
            }
            .into_any();
        }
        let why = move |pick: fn(Text) -> String| {
            memo(move || {
                stopped
                    .get()
                    .map(|stopped| pick(stopped.why))
                    .unwrap_or_default()
            })
        };
        let can = memo(move || {
            stopped.with(|stopped| stopped.as_ref().is_some_and(|stopped| stopped.again))
        });
        view! {
            <div class="stack g12">
                {notice("alert".into(), why(|text| text.title), why(|text| text.detail))}
                <div class="keys">
                    {when(can, move || {
                        key(app, "Try again").sign("retry").class("quiet").on(move || again(app)).view()
                    })}
                    {key(app, "All right").class("quiet").on(move || stop(app)).view()}
                </div>
            </div>
        }
        .into_any()
    })
}

/// Sending files from OrcaSlicer, without the way over the phone.
pub fn laptop(app: App) -> AnyView {
    effect(move || {
        if app.connected.get() > 0 && app.upload.with_untracked(Option::is_none) {
            spawn_local(async move {
                if let Ok(upload) = fetch::get("/app/key").await {
                    app.upload.set(Some(upload));
                }
            });
        }
    });
    let anew = touch("retry", "Make a new key", move || {
        app.asks.set(Some(Ask::NewKey))
    });
    view! {
        <div class="stack g12">
            <h2 class="t2">"Straight from the laptop"</h2>
            {steps(vec![
                "In OrcaSlicer, open the printer’s settings and tick “Use 3rd-party print host”.".into(),
                "Choose OctoPrint, then paste the address and the key from here.".into(),
                "Press Upload. The file shows up in this app.".into(),
            ])}
            <div class="secrets">
                {secret(app, "Address", "this app’s own address", |upload| upload.address, ().into_any())}
                {secret(app, "Key", "••••••••••••••••", |upload| upload.key, anew)}
            </div>
        </div>
    }
    .into_any()
}

/// Something to be pasted into OrcaSlicer. It is not shown, only copied.
fn secret(
    app: App,
    name: &'static str,
    instead: &'static str,
    pick: fn(Upload) -> String,
    more: AnyView,
) -> AnyView {
    let copied = RwSignal::new(false);
    let back = Later::new();
    let words = memo(move || if copied.get() { "Copied" } else { "Copy" });
    let locked = memo(move || {
        app.upload
            .with(Option::is_none)
            .then(crate::press::unreachable)
    });
    let copy = move || {
        let Some(upload) = app.upload.get_untracked() else {
            return;
        };
        let written = window().navigator().clipboard().write_text(&pick(upload));
        spawn_local(async move {
            if JsFuture::from(written).await.is_err() {
                app.say(text("It could not be copied", "Tap Copy once more."));
            } else if !copied.is_gone() {
                copied.set(true);
                back.start(COPIED, move || copied.set(false));
            }
        });
    };
    view! {
        <div class="secret">
            <span class="grow stack"><span class="b">{name}</span><span class="s cut">{instead}</span></span>
            {more}
            {key(app, words)
                .class("short copy")
                .name(memo(move || format!("{} the {}", words.get(), name.to_ascii_lowercase())))
                .locked(locked)
                .on(copy)
                .view()}
        </div>
    }
    .into_any()
}

fn lately(app: App) -> AnyView {
    let files = memo(move || {
        app.files.with(|files| {
            let files = files.iter().flat_map(|files| files.iter());
            files.take(LATELY).cloned().collect::<Vec<Sliced>>()
        })
    });
    let none = memo(move || files.with(Vec::is_empty));
    view! {
        <section class="lately" hidden=none>
            <h2 class="t2">"Arrived lately"</h2>
            <div class="stack">{lines(files, move |file, _| late(app, &file))}</div>
        </section>
    }
    .into_any()
}

fn late(app: App, file: &Sliced) -> AnyView {
    let arrived = file.arrived;
    let time = memo(move || {
        let now = app.now.get();
        if crate::when::day(arrived) == crate::when::day(now) {
            crate::when::clock(arrived)
        } else {
            crate::when::date(arrived)
        }
    });
    let from = match file.from {
        Origin::Laptop => "from the laptop",
        Origin::Phone => "from this phone",
    };
    view! {
        <a class="event line" href=Route::File(file.id.clone()).path()>
            <span class="n">{time}</span>
            <span class="grow stack">
                <span class="title cut">{file.name.clone()}</span>
                <span class="s cut">{format!("{from}, {}", words::size(file.size))}</span>
            </span>
        </a>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_cannot_be_right_is_not_sent_at_all() {
        assert_eq!(refuse("cube.stl", 1000), Some(Refused::NotSliced));
        assert_eq!(refuse("cube.gcode.3mf", 2 << 30), Some(Refused::TooBig));
        assert_eq!(refuse("cube.gcode.3MF", 1000), None);
        assert_eq!(refuse("cube.3mf", 1000), None, "the service has a look");
    }
}
