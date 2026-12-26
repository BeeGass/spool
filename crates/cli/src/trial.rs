//! `spool try`: the app with a printer made of software and one example evening.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use pretend::{Scene, control};
use spool_demo::{Evening, House, Plan, Programs, Story, Things, Trouble, at};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use crate::given::Given;
use crate::places::{self, Parts};
use crate::serve::Way;
use crate::{Error, ended, open};

#[derive(Debug)]
pub struct Wanted {
    programs: Programs,
    pages: PathBuf,
    texts: Option<PathBuf>,
    photo: Option<PathBuf>,
    port: u16,
    way: Way,
    scene: Scene,
    guarded: bool,
    opens: bool,
}

/// What somebody has typed while the app runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Typed {
    Alarm,
    /// So many minutes.
    Skip(u64),
}

/// The longest time that can pass at once, in minutes.
const DAY: u64 = 24 * 60;

impl Wanted {
    pub fn read(given: Vec<Given>) -> Result<Self, Error> {
        let parts = Parts::here();
        let mut pages = parts.pages;
        let mut wanted = Self {
            programs: Programs {
                go2rtc: parts.go2rtc.unwrap_or_else(|| "go2rtc".into()),
                ffmpeg: "ffmpeg".into(),
            },
            pages: PathBuf::new(),
            texts: parts.texts,
            photo: None,
            port: 8092,
            way: Way::default(),
            scene: Scene::Printing,
            guarded: true,
            opens: false,
        };
        for given in given {
            let Some(given) = wanted.way.takes(given)? else {
                continue;
            };
            match given.name.as_str() {
                "port" => wanted.port = given.parsed()?,
                "scene" => wanted.scene = given.parsed()?,
                "photo" => wanted.photo = Some(given.path()),
                "pages" => pages = Some(given.path()),
                "texts" => wanted.texts = Some(given.path()),
                "go2rtc" => wanted.programs.go2rtc = given.path(),
                "ffmpeg" => wanted.programs.ffmpeg = given.path(),
                "unguarded" => wanted.guarded = false,
                "open" => wanted.opens = true,
                _ => return Err(Error::Unknown(given.name)),
            }
        }
        wanted.pages = pages.ok_or(Error::Pages)?;
        Ok(wanted)
    }
}

pub async fn run(wanted: Wanted) -> Result<(), Error> {
    let things = Things::make(&wanted.programs.ffmpeg).await?;
    if !things.has_pictures() {
        println!("ffmpeg is not installed, so there are no pictures and no videos.");
    } else if !places::is_there(&wanted.programs.go2rtc) {
        println!("go2rtc is not installed, so there is no live picture.");
    }
    let (address, logins) = wanted.way.made()?;
    let plan = Plan {
        programs: wanted.programs,
        pages: wanted.pages,
        things,
        texts: wanted.texts,
        photo: wanted.photo,
        port: wanted.port,
        address,
        logins,
    };
    let evening = Evening {
        story: Story::Trophy,
        now: at(0, 21, 7),
        scene: wanted.scene,
        is_new: false,
        guarded: wanted.guarded,
    };
    let mut house = House::start(&plan, evening).await?;
    let panel = TcpListener::bind(("127.0.0.1", 0)).await?;
    let here = house.address();
    if plan.address.is_empty() {
        println!("The app      {here}");
    } else {
        println!("The app      {}, which has to lead to {here}", plan.address);
    }
    println!(
        "The printer  http://{}/ says what it can be told",
        panel.local_addr()?
    );
    println!("Type         `alarm`, or `skip 20` to let 20 minutes pass, or Ctrl-C to end it");
    if wanted.opens {
        open(if plan.address.is_empty() {
            &here
        } else {
            &plan.address
        });
    }
    let mut typed = keyboard();
    let mut rings = house.rings().ok_or(Trouble::Ended)?;
    let hears = async {
        while let Some(typed) = typed.recv().await {
            match typed {
                Typed::Alarm => house.alarm()?,
                Typed::Skip(minutes) => house.pass(minutes).await?,
            }
        }
        // Without a keyboard it goes on until it is stopped.
        std::future::pending::<Result<(), Trouble>>().await
    };
    let shows = async {
        while let Some(alert) = rings.recv().await {
            let with = if alert.has_picture {
                " (with a picture)"
            } else {
                ""
            };
            println!("On the phone {}: {}{with}", alert.title, alert.text);
        }
    };
    tokio::select! {
        result = control::run(Arc::clone(&house.printer), panel) => result?,
        result = ended() => result?,
        result = hears => result?,
        () = shows => {}
    }
    house.end().await?;
    Ok(())
}

fn typed(line: &str) -> Option<Typed> {
    let mut words = line.split_whitespace();
    match (words.next()?, words.next()) {
        ("alarm", None) => Some(Typed::Alarm),
        ("skip", Some(minutes)) => {
            let minutes = minutes.parse().ok().filter(|minutes| *minutes <= DAY)?;
            Some(Typed::Skip(minutes))
        }
        _ => None,
    }
}

/// Hands over each line that means something. The keyboard is read in a thread of its own, which ends with
/// the program.
fn keyboard() -> mpsc::Receiver<Typed> {
    let (tell, hear) = mpsc::channel(1);
    thread::spawn(move || {
        for line in io::stdin().lines().map_while(Result::ok) {
            match typed(&line) {
                Some(typed) => {
                    if tell.blocking_send(typed).is_err() {
                        return;
                    }
                }
                None if line.trim().is_empty() => {}
                None => println!("Only `alarm` and `skip <minutes>` mean something here."),
            }
        }
    });
    hear
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_words_mean_something() {
        assert_eq!(typed("alarm"), Some(Typed::Alarm));
        assert_eq!(typed("  skip 20 "), Some(Typed::Skip(20)));
        for other in ["", "skip", "skip soon", "skip 1441", "alarm now", "print"] {
            assert_eq!(typed(other), None, "{other}");
        }
    }
}
