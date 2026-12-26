//! `spool pretend`: the printer made of software by itself, for testing other programs with it.

use std::net::Ipv4Addr;
use std::sync::Arc;

use pretend::{Options, Pretend, control};
use tokio::net::TcpListener;

use crate::given::Given;
use crate::{Error, ended};

#[derive(Debug, Default)]
pub struct Wanted {
    options: Options,
    control: u16,
    samples: bool,
}

impl Wanted {
    pub fn read(given: Vec<Given>) -> Result<Self, Error> {
        let mut wanted = Self::default();
        let options = &mut wanted.options;
        for given in given {
            match given.name.as_str() {
                "scene" => options.scene = given.parsed()?,
                "speed" => options.speed = given.parsed()?,
                "code" => options.code = given.text()?,
                "serial" => options.serial = given.text()?,
                "listen" => options.address = given.parsed()?,
                "commands-port" => options.ports.commands = given.parsed()?,
                "files-port" => options.ports.files = given.parsed()?,
                "camera-port" => options.ports.camera = given.parsed()?,
                "photo" => options.picture = Some(given.path()),
                "ffmpeg" => options.ffmpeg = given.path(),
                "control-port" => wanted.control = given.parsed()?,
                "samples" => wanted.samples = true,
                _ => return Err(Error::Unknown(given.name)),
            }
        }
        Ok(wanted)
    }
}

pub async fn run(wanted: Wanted) -> Result<(), Error> {
    let Options {
        address,
        code,
        serial,
        ..
    } = wanted.options.clone();
    let panel = TcpListener::bind((Ipv4Addr::LOCALHOST, wanted.control)).await?;
    let printer = Arc::new(Pretend::start(wanted.options).await?);
    if wanted.samples {
        for sample in pretend::samples::all() {
            printer.put_on_stick(sample.name, &sample.content);
        }
    }
    let ports = printer.ports();
    println!("Serial number  {serial}");
    println!("Access code    {code}");
    println!("Commands       {address}:{}", ports.commands);
    println!("Files          {address}:{}", ports.files);
    println!(
        "Camera         rtsps://bblp:{code}@{address}:{}/streaming/live/1",
        ports.camera
    );
    println!("Control        http://{}/", panel.local_addr()?);
    tokio::select! {
        result = control::run(printer, panel) => result?,
        result = ended() => result?,
    }
    Ok(())
}
