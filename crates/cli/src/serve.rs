//! `spool`: the service with the real printer.

use std::io::ErrorKind;
use std::path::PathBuf;

use spool_server::{AlertsTo, Guarded, Logins, Options, StartError};

use crate::given::Given;
use crate::places::{self, Parts};
use crate::{Error, ended, open};

/// The one that Tailscale adds.
const LOGIN: &str = "Tailscale-User-Login";

#[derive(Debug)]
pub struct Wanted {
    options: Options,
    opens: bool,
}

/// How other devices get to the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Way {
    address: String,
    header: Option<String>,
}

impl Way {
    /// Whether the option was one of these. Otherwise it comes back.
    pub fn takes(&mut self, given: Given) -> Result<Option<Given>, Error> {
        match given.name.as_str() {
            "address" => self.address = given.text()?,
            "login-header" => self.header = Some(given.text()?),
            _ => return Ok(Some(given)),
        }
        Ok(None)
    }

    /// The address, and how to know who is asking. Without an address nobody but this computer gets in.
    pub fn made(self) -> Result<(String, Logins), Error> {
        if self.address.is_empty() && self.header.is_none() {
            return Ok((self.address, Logins::Here));
        }
        let header = self.header.unwrap_or_else(|| LOGIN.to_owned());
        let logins = Logins::in_header(&header).ok_or_else(|| Error::Value {
            name: "login-header".to_owned(),
            value: header,
            why: "no header can have this name".to_owned(),
        })?;
        Ok((self.address, logins))
    }
}

impl Wanted {
    pub fn read(given: Vec<Given>) -> Result<Self, Error> {
        let parts = Parts::here();
        let mut options = Options {
            texts: parts.texts,
            ..Options::default()
        };
        if let Some(go2rtc) = parts.go2rtc {
            options.go2rtc = go2rtc;
        }
        let mut pages = parts.pages;
        let (mut state, mut run) = (None, None);
        let mut way = Way::default();
        let (mut ntfy, mut token) = (None, None);
        let mut guard = None;
        let mut network = "printer-only".to_owned();
        let mut password = PathBuf::from("/var/lib/spool-wifi/password");
        let mut opens = false;
        for given in given {
            let Some(given) = way.takes(given)? else {
                continue;
            };
            match given.name.as_str() {
                "port" => options.port = given.parsed()?,
                "printer" => options.printer = Some(given.parsed()?),
                "owner" => options.owner = Some(given.text()?),
                "ntfy" => ntfy = Some(given.text()?),
                "ntfy-token" => token = Some(given.path()),
                "state" => state = Some(given.path()),
                "run" => run = Some(given.path()),
                "guard" => guard = Some(given.path()),
                "network" => network = given.text()?,
                "wifi-password" => password = given.path(),
                "pages" => pages = Some(given.path()),
                "texts" => options.texts = Some(given.path()),
                "go2rtc" => options.go2rtc = given.path(),
                "ffmpeg" => options.ffmpeg = given.path(),
                "commands-port" => options.ports.commands = given.parsed()?,
                "files-port" => options.ports.files = given.parsed()?,
                "camera-port" => options.ports.camera = given.parsed()?,
                "open" => opens = true,
                _ => return Err(Error::Unknown(given.name)),
            }
        }
        options.pages = pages.ok_or(Error::Pages)?;
        options.state = state.or_else(places::state).ok_or(Error::State)?;
        options.run = run.unwrap_or_else(|| places::run(&options.state));
        options.alerts = ntfy.map(|address| AlertsTo { address, token });
        options.guard = guard.map(|folder| Guarded {
            folder,
            network,
            password,
        });
        (options.address, options.logins) = way.made()?;
        Ok(Self { options, opens })
    }
}

pub async fn run(wanted: Wanted) -> Result<(), Error> {
    let Wanted { options, opens } = wanted;
    for (program, without) in [
        (&options.go2rtc, "there is no live picture"),
        (&options.ffmpeg, "there are no pictures in the alerts"),
    ] {
        if !places::is_there(program) {
            println!("{} is not installed, so {without}.", program.display());
        }
    }
    let address = options.address.clone();
    let service = match spool_server::start(options).await {
        Ok(service) => service,
        Err(StartError::Listen { port, error })
            if opens && error.kind() == ErrorKind::AddrInUse =>
        {
            println!(
                "Port {port} is taken. If SPOOL runs already, that is the one that opens now."
            );
            open(&if address.is_empty() {
                format!("http://127.0.0.1:{port}")
            } else {
                address
            });
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    let here = format!("http://127.0.0.1:{}", service.port());
    if address.is_empty() {
        println!("The app is at {here}. Only this computer can open it.");
        if opens {
            open(&here);
        }
    } else {
        println!(
            "The app is at {address}, and here at port {}.",
            service.port()
        );
        if opens {
            open(&address);
        }
    }
    let ended = ended().await;
    service.stop().await;
    Ok(ended?)
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::*;
    use crate::given::{Asked, read};

    fn wanted(line: &str) -> Result<Options, Error> {
        let words = ["spool", "--pages", "app", "--state", "state"];
        let words = words.into_iter().chain(line.split_whitespace());
        match read(words.map(Into::into))? {
            Asked::Run(None, given) => Ok(Wanted::read(given)?.options),
            other => panic!("not the service: {other:?}"),
        }
    }

    #[test]
    fn without_anything_only_this_computer_gets_in() {
        let options = wanted("").expect("options");
        assert_eq!(options.port, 8092);
        assert_eq!(
            (options.address.as_str(), options.logins),
            ("", Logins::Here)
        );
        assert!(options.printer.is_none() && options.guard.is_none() && options.alerts.is_none());
    }

    #[test]
    fn with_an_address_somebody_says_who_is_asking() {
        let logins = |line| wanted(line).expect("options").logins;
        let address = "--address https://printer.example";
        assert_eq!(logins(address), Logins::in_header(LOGIN).expect("a header"));
        assert_eq!(
            logins(&format!("{address} --login-header Remote-User")),
            Logins::in_header("Remote-User").expect("a header")
        );
        assert!(wanted("--login-header a:b").is_err());
    }

    #[test]
    fn the_guard_brings_its_own_places() {
        let options = wanted("--printer 10.77.0.2 --guard /run/spool-guard").expect("options");
        assert_eq!(options.printer, Some(IpAddr::from([10, 77, 0, 2])));
        let guard = options.guard.expect("a guard");
        assert_eq!(guard.network, "printer-only");
        assert_eq!(
            guard.password,
            PathBuf::from("/var/lib/spool-wifi/password")
        );
    }

    #[test]
    fn what_does_not_exist_is_named() {
        let said = |line| wanted(line).expect_err("wrong").to_string();
        assert_eq!(said("--prot 1"), "there is no option --prot");
        assert!(said("--port x").starts_with("--port x: "));
        assert!(said("--printer printer").starts_with("--printer printer: "));
    }
}
