//! The three ports, and the switch at the back of the printer.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinSet;
use tokio_rustls::TlsAcceptor;

use crate::certificate::Identity;
use crate::shared::Shared;
use crate::{Ports, broker, camera, files};

/// Something that is done to the printer from outside, and who waits until it is done.
pub struct Order {
    pub what: Switch,
    pub done: std::sync::mpsc::Sender<()>,
}

#[derive(Clone, Copy, Debug)]
pub enum Switch {
    On,
    Off,
    NewCertificate,
}

/// The ports in the order commands, files, camera. They are taken, but nobody listens yet.
pub struct Doors([TcpSocket; 3]);

/// Lets the socket have a port that somebody has used a moment ago. On Windows it gets one anyway, and what has
/// the same name there would let two programs have one port at the same time.
pub fn reuse_address(socket: &TcpSocket) -> io::Result<()> {
    if cfg!(windows) {
        Ok(())
    } else {
        socket.set_reuseaddr(true)
    }
}

fn take(address: IpAddr, port: u16) -> io::Result<TcpSocket> {
    let socket = match address {
        IpAddr::V4(_) => TcpSocket::new_v4(),
        IpAddr::V6(_) => TcpSocket::new_v6(),
    }?;
    // Whoever asks for any free port must get one that nobody else has. If it might be used again, macOS
    // gives the same one to two programs, as long as neither of them listens.
    if port != 0 {
        reuse_address(&socket)?;
    }
    socket.bind(SocketAddr::new(address, port))?;
    reuse_address(&socket)?;
    Ok(socket)
}

/// Takes a port that this program has just given up. A program that was started in the same moment, for
/// example the one that makes the film, still holds it until it really runs.
async fn take_again(address: IpAddr, port: u16) -> io::Result<TcpSocket> {
    const PATIENCE: Duration = Duration::from_secs(5);
    let begun = Instant::now();
    loop {
        match take(address, port) {
            Err(error)
                if error.kind() == io::ErrorKind::AddrInUse && begun.elapsed() < PATIENCE =>
            {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            result => return result,
        }
    }
}

impl Doors {
    pub fn take(address: IpAddr, ports: Ports) -> io::Result<Self> {
        Ok(Self([
            take(address, ports.commands)?,
            take(address, ports.files)?,
            take(address, ports.camera)?,
        ]))
    }

    async fn take_again(address: IpAddr, ports: Ports) -> io::Result<Self> {
        Ok(Self([
            take_again(address, ports.commands).await?,
            take_again(address, ports.files).await?,
            take_again(address, ports.camera).await?,
        ]))
    }

    pub fn ports(&self) -> io::Result<Ports> {
        let port = |n: usize| Ok::<_, io::Error>(self.0[n].local_addr()?.port());
        Ok(Ports {
            commands: port(0)?,
            files: port(1)?,
            camera: port(2)?,
        })
    }
}

/// The ports while the printer is off, so that nobody else gets them. Each is in use for a connection from
/// this program to itself. So whoever knocks is refused at once, as at a port that nobody has. A port that
/// is only taken would not do: some systems give no answer there at all.
struct Closed([[TcpStream; 2]; 3]);

impl Closed {
    async fn take(address: IpAddr, ports: Ports) -> io::Result<Self> {
        Ok(Self([
            occupy(address, ports.commands).await?,
            occupy(address, ports.files).await?,
            occupy(address, ports.camera).await?,
        ]))
    }

    /// Gives the ports back. The far end goes first, because the end that leaves first keeps its port for
    /// a while.
    fn free(self) {
        for [near, far] in self.0 {
            drop(far);
            drop(near);
        }
    }
}

/// Both ends of a connection that begins at this port.
async fn occupy(address: IpAddr, port: u16) -> io::Result<[TcpStream; 2]> {
    let home = match address {
        IpAddr::V4(any) if any.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(any) if any.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        address => address,
    };
    let other = TcpListener::bind((home, 0)).await?;
    let near = take_again(address, port)
        .await?
        .connect(other.local_addr()?);
    let (near, far) = tokio::try_join!(near, other.accept())?;
    Ok([near, far.0])
}

#[derive(Clone, Copy)]
enum Service {
    Commands,
    Files,
    Camera,
}

/// How many clients may wait to be let in.
const WAITING: u32 = 128;

pub struct Power {
    shared: Arc<Shared>,
    identity: Identity,
    /// Empty while it is off.
    services: JoinSet<()>,
    /// One for each client. When the last one is gone, all connections are closed.
    alive: Arc<()>,
}

impl Power {
    /// Switches the printer on for the first time.
    pub fn on(shared: Arc<Shared>, doors: Doors) -> io::Result<Self> {
        let identity = Identity::new(&shared.options.serial)?;
        let mut power = Self {
            shared,
            identity,
            services: JoinSet::new(),
            alive: Arc::new(()),
        };
        power.open(doors)?;
        Ok(power)
    }

    fn open(&mut self, doors: Doors) -> io::Result<()> {
        let services = [Service::Commands, Service::Files, Service::Camera];
        for (socket, service) in doors.0.into_iter().zip(services) {
            let acceptors = [
                self.identity.acceptor(false)?,
                self.identity.acceptor(true)?,
            ];
            self.services.spawn(welcome(
                Arc::clone(&self.shared),
                Arc::clone(&self.alive),
                socket.listen(WAITING)?,
                acceptors,
                service,
            ));
        }
        Ok(())
    }

    async fn open_again(&mut self, closed: Closed) -> io::Result<()> {
        closed.free();
        let doors = Doors::take_again(self.shared.options.address, self.shared.ports).await?;
        self.open(doors)
    }

    /// Closes all connections and stops listening, but keeps the ports.
    async fn close(&mut self) -> io::Result<Closed> {
        self.services.shutdown().await;
        self.shared.everybody_leaves();
        while Arc::strong_count(&self.alive) > 1 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        Closed::take(self.shared.options.address, self.shared.ports).await
    }

    pub async fn obey(mut self, mut orders: UnboundedReceiver<Order>) {
        let mut closed = None;
        while let Some(order) = orders.recv().await {
            let result = match (order.what, closed.take()) {
                (Switch::Off, None) => self.close().await.map(|ports| closed = Some(ports)),
                (Switch::Off, ports) => {
                    closed = ports;
                    Ok(())
                }
                (Switch::On, Some(ports)) => self.open_again(ports).await,
                (Switch::On, None) => Ok(()),
                (Switch::NewCertificate, ports) => {
                    let is_on = ports.is_none();
                    closed = ports;
                    self.renew(is_on).await
                }
            };
            if let Err(error) = result {
                eprintln!("The printer cannot {:?}: {error}", order.what);
            }
            // Nobody has to wait for it.
            order.done.send(()).ok();
        }
    }

    async fn renew(&mut self, is_on: bool) -> io::Result<()> {
        self.identity = Identity::new(&self.shared.options.serial)?;
        if is_on {
            let ports = self.close().await?;
            self.open_again(ports).await?;
        }
        Ok(())
    }
}

/// Lets clients in at one port, until it is stopped.
async fn welcome(
    shared: Arc<Shared>,
    alive: Arc<()>,
    listener: TcpListener,
    acceptors: [TlsAcceptor; 2],
    service: Service,
) {
    let mut clients = JoinSet::new();
    loop {
        tokio::select! {
            arrived = listener.accept() => {
                let Ok((stream, _)) = arrived else {
                    // Too many open files, for example. It gets better when somebody leaves.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                stream.set_nodelay(true).ok();
                let is_old = shared.habit(|habits| habits.old_encryption);
                let acceptor = acceptors[usize::from(is_old)].clone();
                let shared = Arc::clone(&shared);
                let alive = Arc::clone(&alive);
                clients.spawn(async move {
                    // How a client leaves does not matter to anybody.
                    match service {
                        Service::Commands => broker::serve(shared, acceptor, stream).await,
                        Service::Files => files::serve(shared, acceptor, stream).await,
                        Service::Camera => camera::serve(shared, acceptor, stream).await,
                    };
                    drop(alive);
                });
            }
            Some(_) = clients.join_next() => {}
        }
    }
}
