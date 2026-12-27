//! How much memory the service needs. The real program runs in a process of its own next to the printer made of
//! software, two phones watch, and one hour of a print passes in about a minute.

use std::env::consts::{ARCH, OS};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use pretend::{Pretend, Scene};
use spool_demo::Plan;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::{Child, Command};
use tokio::time::{sleep, timeout};

use crate::Trouble;
use crate::chrome::{Chrome, PATIENCE, Tab};
use crate::numbers::Memory;
use crate::pages::{ASKS_WHERE, GREEN, RULES, SCREENS, Setup, TYPES_WHERE, begin};

/// The printer reports once a second.
const MINUTES: u32 = 60;
const REPORTS: u32 = 60;

/// Between two reports. The phones have to be able to follow.
const PAUSE: Duration = Duration::from_millis(10);

/// Megabytes that the service may have at any time.
pub const AT_MOST: f64 = 30.0;

/// The page shows what the printer does.
const PRINTS: &str = "document.querySelector('.state')?.innerText.includes('Getting ready')";

/// All lines are green, so the printer can be kept.
const MAY_FINISH: &str = "look.find('Finish')?.matches(':not([aria-disabled=true])')";

pub async fn measure(plan: &Plan, chrome: &Chrome, program: &Path) -> Result<Memory, Trouble> {
    let folder = tempfile::tempdir()?;
    let printer = Pretend::start(pretend::Options {
        picture: plan.photo.clone(),
        ffmpeg: plan.programs.ffmpeg.clone(),
        ..pretend::Options::default()
    })
    .await?;
    let ports = printer.ports();
    let mut service = Command::new(program);
    service
        .args(["--port", "0", "--state"])
        .arg(folder.path().join("state"))
        .arg("--run")
        .arg(folder.path().join("run"))
        .arg("--pages")
        .arg(std::path::absolute(&plan.pages)?)
        .arg("--go2rtc")
        .arg(&plan.programs.go2rtc)
        .arg("--ffmpeg")
        .arg(&plan.programs.ffmpeg);
    for (option, port) in [
        ("--commands-port", ports.commands),
        ("--files-port", ports.files),
        ("--camera-port", ports.camera),
    ] {
        service.arg(option).arg(port.to_string());
    }
    if let Some(texts) = &plan.texts {
        service.arg("--texts").arg(std::path::absolute(texts)?);
    }
    let mut service = service
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let address = timeout(PATIENCE, address(&mut service))
        .await
        .ok()
        .flatten()
        .ok_or(Trouble::Ended)?;
    let mut memory = Memory {
        on: format!("{OS}, {ARCH}"),
        alone: weigh(&service).await?.0,
        ..Memory::default()
    };

    // The first phone connects the printer, and the second one finds it connected.
    let [folded, unfolded] = [chrome.tab().await?, chrome.tab().await?];
    for (tab, screen) in [(&folded, SCREENS[0]), (&unfolded, SCREENS[2])] {
        begin(tab, screen, &Setup::default(), RULES).await?;
    }
    folded.open(&address).await?;
    folded.until(ASKS_WHERE).await?;
    folded.run(TYPES_WHERE).await?;
    folded.until(GREEN).await?;
    folded.until(MAY_FINISH).await?;
    folded.run("look.find('Finish').click()").await?;
    // Only now, because the stick is not tried out during a print.
    printer.go_to(Scene::Preparing);
    folded.until(PRINTS).await?;
    unfolded.open(&address).await?;
    unfolded.until(PRINTS).await?;
    sleep(Duration::from_secs(3)).await;

    for minute in 0..=MINUTES {
        let (spool, go2rtc) = weigh(&service).await?;
        memory.spool.push(spool);
        memory.go2rtc.push(go2rtc);
        if minute < MINUTES {
            for _ in 0..REPORTS {
                printer.pass(1.0);
                sleep(PAUSE).await;
            }
        }
    }
    let shown = [follows(&folded).await?, follows(&unfolded).await?];
    println!("  The phones show {} and {}", shown[0], shown[1]);
    for tab in [folded, unfolded] {
        tab.close().await?;
    }
    service.kill().await?;
    Ok(memory)
}

/// What stands on the page at the end, so that somebody can see that it has followed.
async fn follows(tab: &Tab) -> Result<String, Trouble> {
    let layer = "document.body.innerText.match(/\\d+ of \\d+/)?.[0] ?? 'no layer'";
    Ok(tab
        .run(layer)
        .await?
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

/// The program says where it can be opened.
async fn address(service: &mut Child) -> Option<String> {
    let mut lines = BufReader::new(service.stdout.take()?).lines();
    let address = loop {
        let line = lines.next_line().await.ok()??;
        if let Some(at) = line.find("http://127.0.0.1:") {
            let address: String = line[at..].chars().take_while(|c| *c != ' ').collect();
            break address.trim_end_matches('.').to_owned();
        }
    };
    // It must be able to go on writing.
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    Some(address)
}

/// Megabytes of the service and of its go2rtc, as the computer counts them.
async fn weigh(service: &Child) -> Result<(f64, f64), Trouble> {
    let service = service.id().ok_or(Trouble::Ended)?;
    let all = Command::new("ps")
        .args(["-axo", "pid=,ppid=,rss=,comm="])
        .output()
        .await?;
    Ok(weigh_in(&String::from_utf8_lossy(&all.stdout), service))
}

fn weigh_in(all: &str, service: u32) -> (f64, f64) {
    let (mut spool, mut go2rtc) = (0.0, 0.0);
    for line in all.lines() {
        let mut parts = line.split_whitespace();
        let mut number = || parts.next()?.parse::<u32>().ok();
        let (Some(id), Some(parent), Some(kibibytes)) = (number(), number(), number()) else {
            continue;
        };
        let megabytes = f64::from(kibibytes) * 1024.0 / 1e6;
        let tenths = (megabytes * 10.0).round() / 10.0;
        if id == service {
            spool = tenths;
        } else if parent == service && line.trim_end().ends_with("go2rtc") {
            go2rtc = tenths;
        }
    }
    (spool, go2rtc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_service_and_its_helper_are_weighed() {
        let all = "    1     0   9000 /sbin/launchd
  812     1  15000 /usr/bin/spool
  813   812  20000 /usr/local/bin/go2rtc
  814   812   7000 ffmpeg
  900     1  50000 go2rtc
";
        assert_eq!(weigh_in(all, 812), (15.4, 20.5));
        assert_eq!(weigh_in(all, 5), (0.0, 0.0));
    }
}
