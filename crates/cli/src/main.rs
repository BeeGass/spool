//! The program `spool`: the service, a way to try it out, and the printer made of software by itself.

mod given;
mod places;
mod pretended;
mod serve;
mod trial;

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use pretend::Scene;

use given::{Asked, Given};

const HELP: &str = "\
SPOOL: Secure Printer Operations, Off-Line.
A private console for a Bambu Lab printer: no account, no cloud, on your own hardware.

  spool [options]            Runs the service. The app is at http://127.0.0.1:8092 then
  spool try [options]        Shows the app with a printer made of software. Nothing of it is real
  spool pretend [options]    Runs only that printer, for testing other programs with it

For the service:
  --config <file>            Reads options from a file first. A line in it looks like: port = 8092
                             Without it, it looks for spool.conf in the folder where everything is kept
  --open                     Opens the app in the browser
  --port <number>            Where it listens on this computer, 8092
  --printer <address>        Where the printer is, if that never changes. Otherwise the app asks for it
  --address <https://...>    Where the phone finds the app, through a program such as Tailscale
  --login-header <name>      The header in which that program says who is asking, Tailscale-User-Login
  --owner <login>            Who may use the app. Otherwise it is whoever connects the printer
  --ntfy <address>           Where the alerts go, such as https://ntfy.sh/a-name-nobody-guesses
  --ntfy-token <file>        A file with the token for it, if it wants one
  --state <folder>           Where everything is kept
  --run <folder>             For files that nobody needs after a restart

With the guard, which gives the printer a Wi-Fi of its own:
  --guard <folder>           Where the guard writes, such as /run/spool-guard
  --network <name>           The name of that Wi-Fi, printer-only
  --wifi-password <file>     The file with its password, /var/lib/spool-wifi/password

Where to find what came with it, if it is not next to the program:
  --pages <folder>           The app
  --texts <file>             The printer's own texts
  --go2rtc <program>         For the live picture
  --ffmpeg <program>         For single pictures

Other ports of the printer than 8883, 990 and 322:
  --commands-port <number>   --files-port <number>   --camera-port <number>

For `spool try`, next to --open, --port, --address, --login-header and the four above:
  --scene <name>             What the printer is doing
  --photo <file>             A photo for its camera
  --unguarded                Without the guard, as on most computers

For `spool pretend`, next to --scene, --photo and --ffmpeg:
  --listen <address>         Where it listens, 127.0.0.1
  --commands-port, --files-port, --camera-port, --control-port <number>
                             Any port that is free, if they are not given. The last one is for this
                             computer, and its first page says what the printer can be told
  --speed <times>            How many times faster than a real one it is. 0 lets time stand still
  --code <code>              Its access code
  --serial <number>          Its serial number
  --samples                  Puts some sliced files on its stick

  --version, --help
";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Flags(#[from] lexopt::Error),
    #[error("there is no option --{0}")]
    Unknown(String),
    #[error("there is no `spool {0}`")]
    Command(String),
    #[error("--{name} {value}: {why}")]
    Value {
        name: String,
        value: String,
        why: String,
    },
    #[error("the settings in {file}: {error}")]
    File { file: PathBuf, error: io::Error },
    #[error("{file}, line {line}: it should look like `port = 8092`")]
    Line { file: PathBuf, line: usize },
    #[error("{file}: `{name}` only works on the command line")]
    Switch { file: PathBuf, name: String },
    #[error("the app is not next to the program. --pages <folder> says where it is")]
    Pages,
    #[error("this system does not say where to keep things. --state <folder> does")]
    State,
    #[error(transparent)]
    Start(#[from] spool_server::StartError),
    #[error(transparent)]
    Trial(#[from] spool_demo::Trouble),
    #[error("the system does not let it run: {0}")]
    System(#[from] io::Error),
}

impl Error {
    /// Whether the help would help.
    fn is_about_the_words(&self) -> bool {
        match self {
            Self::Flags(_) | Self::Unknown(_) | Self::Command(_) | Self::Value { .. } => true,
            Self::File { .. }
            | Self::Line { .. }
            | Self::Switch { .. }
            | Self::Pages
            | Self::State
            | Self::Start(_)
            | Self::Trial(_)
            | Self::System(_) => false,
        }
    }
}

fn main() -> ExitCode {
    let done = given::read(std::env::args_os()).and_then(|asked| match asked {
        Asked::Help => {
            println!("{HELP}\nScenes: {}", Scene::names());
            Ok(())
        }
        Asked::Version => {
            println!("spool {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Asked::Run(command, given) => run(command.as_deref(), given),
    });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.is_about_the_words() => {
            eprintln!("spool: {error}. `spool --help` has all of them");
            ExitCode::from(2)
        }
        Err(error) => {
            eprintln!("spool: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Option<&str>, given: Vec<Given>) -> Result<(), Error> {
    match command {
        None => {
            let wanted = serve::Wanted::read(given)?;
            runtime(2)?.block_on(serve::run(wanted))
        }
        Some("try") => {
            let wanted = trial::Wanted::read(given)?;
            runtime(4)?.block_on(trial::run(wanted))
        }
        Some("pretend") => {
            let wanted = pretended::Wanted::read(given)?;
            runtime(2)?.block_on(pretended::run(wanted))
        }
        Some(other) => Err(Error::Command(other.to_owned())),
    }
}

/// The computer has other things to do as well.
fn runtime(threads: usize) -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads)
        .max_blocking_threads(16)
        .enable_all()
        .build()
}

/// Waits until somebody ends the program: with Ctrl-C, from elsewhere, or because the computer goes off.
async fn ended() -> io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut from_elsewhere = signal(SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = from_elsewhere.recv() => Ok(()),
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_break, ctrl_close, ctrl_shutdown};
        let (mut breaks, mut closes, mut goes_off) =
            (ctrl_break()?, ctrl_close()?, ctrl_shutdown()?);
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = breaks.recv() => Ok(()),
            _ = closes.recv() => Ok(()),
            _ = goes_off.recv() => Ok(()),
        }
    }
}

/// Shows an address in the browser. If there is none, the address stands on the screen anyway.
fn open(address: &str) {
    use std::process::{Command, Stdio};
    let mut command = if cfg!(windows) {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else if cfg!(target_os = "macos") {
        Command::new("open")
    } else {
        Command::new("xdg-open")
    };
    let opened = command
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Err(error) = opened {
        eprintln!("The browser could not be opened: {error}");
    }
}
