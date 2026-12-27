//! A small control panel on this computer, for trying things out by hand: each address does one thing to
//! the printer.

use std::io;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use spool_core::view::{Source, Stick};
use tokio::net::TcpListener;

use crate::machine::filament::Spool;
use crate::{Habits, Pretend, Scene};

/// What can be asked for, as the first page shows it.
const HELP: &str = "\
POST /scene/<name>             jump into a state: ready, preparing, printing, parts, paused, look,
                               look-parts, ran-out, finished, stopped, loading, asks, stuck, drying
POST /habit/<name>/on|off      silent, developer-mode, liveview, stores-files, no-farewell,
                               old-encryption, door-open, cover-open
POST /stick/<state>            good, none, faulty, read-only
POST /ignore/<command>/on|off  answer a command with success and do nothing, for example pause
POST /refuse/<command>/on|off  refuse a command
POST /slot/<1-4>/take-out      take the spool out, as after it has run out
POST /slot/<1-4>/put-in        put a new blue PETG spool in
POST /without-box              take the filament box away, as the printer is also sold
POST /off, POST /on            the switch at the back
POST /new-certificate          as after a reset
GET  /received                 every command so far
";

type Answer = Result<&'static str, StatusCode>;

const DONE: &str = "Done.\n";

/// Runs until the program ends.
pub async fn run(printer: Arc<Pretend>, listener: TcpListener) -> io::Result<()> {
    let app = Router::new()
        .route("/", get(async || HELP))
        .route("/scene/{name}", post(scene))
        .route("/habit/{name}/{state}", post(habit))
        .route("/stick/{state}", post(stick))
        .route("/ignore/{command}/{state}", post(ignore))
        .route("/refuse/{command}/{state}", post(refuse))
        .route("/slot/{slot}/{what}", post(slot))
        .route("/without-box", post(without_box))
        .route("/off", post(off))
        .route("/on", post(on))
        .route("/new-certificate", post(new_certificate))
        .route("/received", get(received))
        .with_state(printer);
    axum::serve(listener, app).await
}

type Printer = State<Arc<Pretend>>;

fn is_on(state: &str) -> Result<bool, StatusCode> {
    match state {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(StatusCode::NOT_FOUND),
    }
}

async fn scene(State(printer): Printer, Path(name): Path<String>) -> Answer {
    printer.go_to(name.parse::<Scene>().map_err(|_| StatusCode::NOT_FOUND)?);
    Ok(DONE)
}

async fn habit(State(printer): Printer, Path((name, state)): Path<(String, String)>) -> Answer {
    let is_on = is_on(&state)?;
    let which: fn(&mut Habits) -> &mut bool = match name.as_str() {
        "silent" => |habits| &mut habits.silent,
        "developer-mode" => |habits| &mut habits.developer_mode,
        "liveview" => |habits| &mut habits.liveview,
        "stores-files" => |habits| &mut habits.stores_files,
        "no-farewell" => |habits| &mut habits.no_farewell,
        "old-encryption" => |habits| &mut habits.old_encryption,
        "door-open" => |habits| &mut habits.door_open,
        "cover-open" => |habits| &mut habits.cover_open,
        _ => return Err(StatusCode::NOT_FOUND),
    };
    printer.habits(|habits| *which(habits) = is_on);
    Ok(DONE)
}

async fn stick(State(printer): Printer, Path(state): Path<String>) -> Answer {
    let state = match state.as_str() {
        "good" => Stick::Good,
        "none" => Stick::None,
        "faulty" => Stick::Faulty,
        "read-only" => Stick::ReadOnly,
        _ => return Err(StatusCode::NOT_FOUND),
    };
    printer.habits(|habits| habits.stick = state);
    Ok(DONE)
}

async fn ignore(State(printer): Printer, Path((command, state)): Path<(String, String)>) -> Answer {
    let is_on = is_on(&state)?;
    printer.habits(|habits| {
        if is_on {
            habits.ignore.insert(command);
        } else {
            habits.ignore.remove(&command);
        }
    });
    Ok(DONE)
}

async fn refuse(State(printer): Printer, Path((command, state)): Path<(String, String)>) -> Answer {
    let is_on = is_on(&state)?;
    printer.habits(|habits| {
        if is_on {
            let refusal = crate::Refusal {
                errno: -1,
                reason: "not now".into(),
            };
            habits.refuse.insert(command, refusal);
        } else {
            habits.refuse.remove(&command);
        }
    });
    Ok(DONE)
}

async fn slot(State(printer): Printer, Path((slot, what)): Path<(u8, String)>) -> Answer {
    if !(1..=4).contains(&slot) {
        return Err(StatusCode::NOT_FOUND);
    }
    let at = Source::Slot(slot);
    match what.as_str() {
        "take-out" => printer.take_out(at),
        "put-in" => printer.put_in(at, Spool::plain("PETG", "#3468B2")),
        _ => return Err(StatusCode::NOT_FOUND),
    }
    Ok(DONE)
}

async fn without_box(State(printer): Printer) -> &'static str {
    printer.without_box();
    DONE
}

async fn off(State(printer): Printer) -> &'static str {
    printer.switch_off();
    DONE
}

async fn on(State(printer): Printer) -> &'static str {
    printer.switch_on();
    DONE
}

async fn new_certificate(State(printer): Printer) -> &'static str {
    printer.new_certificate();
    DONE
}

async fn received(State(printer): Printer) -> String {
    let commands = printer.received();
    commands
        .iter()
        .map(|command| format!("{command}\n"))
        .collect()
}
