//! The connection to the printer that always stands: its reports come over it, and the commands go.

use std::collections::VecDeque;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures_util::FutureExt;
use rumqttc::mqttbytes::v4::{
    Connect, ConnectReturnCode, Packet, PingReq, Publish, Subscribe, SubscribeReasonCode,
};
use rumqttc::mqttbytes::{Error, QoS};
use spool_core::first::Login;
use spool_core::time::{MINUTE, SECOND};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::select;
use tokio::sync::{Notify, mpsc, watch};
use tokio::time::{Instant, interval_at, sleep_until, timeout};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_util::sync::CancellationToken;

use crate::clock::Clock;
use crate::door::{Door, Known, same_way};
use crate::keeper::Keeper;
use crate::store::Printer;
use crate::system;
use crate::trouble::Trouble;
use crate::trust::{self, Check, Verdict};

/// A complete report has some 20 KB. More than this is not one.
const LARGEST_MESSAGE: usize = 1024 * 1024;

/// How long each step of the way in may take.
const PATIENCE: Duration = Duration::from_secs(8);

/// Without a word from the service for longer, the printer would end the connection.
const SIGN_OF_LIFE: Duration = Duration::from_secs(30);

/// A command that has not arrived by then never does.
const SOON: Duration = Duration::from_secs(10);

/// The user name is the same for every printer of this maker.
pub const USER: &str = "bblp";

pub struct Line {
    /// The port for commands.
    pub port: u16,
    pub door: Door,
    pub keeper: Keeper,
    pub clock: Clock,
    pub trouble: Trouble,
    pub commands: mpsc::UnboundedReceiver<String>,
    /// Somebody wants a new connection now.
    pub again: Arc<Notify>,
    /// Whether the printer has let the service in.
    pub is_in: watch::Sender<bool>,
}

/// How a try to talk to the printer has ended.
enum End {
    /// Nothing at its address takes a connection.
    Nobody,
    /// It took one, and then it ended.
    Broke,
    /// The printer said no, or it is not the printer.
    No(Login),
    Again,
}

/// The encrypted connection, message by message.
struct Talk {
    stream: TlsStream<TcpStream>,
    arrived: BytesMut,
}

impl Line {
    pub async fn run(mut self, stop: CancellationToken) {
        let mut known = self.door.watch();
        loop {
            let end = select! {
                () = stop.cancelled() => return,
                end = self.talk(&mut known) => end,
            };
            let was_in = self.is_in.send_replace(false);
            if was_in {
                self.keeper.tell(|console, now| console.lost(now)).await;
            }
            let pause = match end {
                // It may only have been the Wi-Fi for a moment.
                End::Broke if was_in => SECOND,
                End::Nobody | End::Broke => 10 * SECOND,
                End::No(login) => {
                    self.keeper
                        .tell(move |console, _| console.reach().login = Some(login))
                        .await;
                    MINUTE
                }
                End::Again => continue,
            };
            select! {
                () = stop.cancelled() => return,
                () = self.clock.sleep(pause) => {}
                () = self.again.notified() => {}
                changed = known.changed() => if changed.is_err() { return },
            }
        }
    }

    async fn talk(&mut self, known: &mut watch::Receiver<Known>) -> End {
        // This is the new connection that somebody may have asked for.
        self.again.notified().now_or_never();
        let printer = known.borrow_and_update().clone();
        let address = self.door.address(printer.as_deref());
        let connected = match address {
            Some(address) => {
                let connecting = TcpStream::connect(SocketAddr::new(address, self.port));
                timeout(PATIENCE, connecting)
                    .await
                    .ok()
                    .and_then(Result::ok)
            }
            None => None,
        };
        let answers = connected.is_some();
        self.keeper
            .tell(move |console, _| console.reach().answers = answers)
            .await;
        // Without a code there is no more to find out than whether it is there.
        let (Some(tcp), Some(printer)) = (connected, printer) else {
            return End::Nobody;
        };
        let mut talk = match self.enter(tcp, &printer).await {
            Ok(talk) => talk,
            Err(end) => return end,
        };
        // Entering may have added the certificate to what is known. That is no reason to begin again.
        let entered = known.borrow_and_update().clone();
        // What was meant for the connection before is too old now.
        while self.commands.try_recv().is_ok() {}
        let topic = format!("device/{}/request", printer.serial);
        let begin = Instant::now() + SIGN_OF_LIFE;
        let mut sign_of_life = interval_at(begin, SIGN_OF_LIFE);
        // Where the system does not give up by itself, the printer is asked for a sign of life behind each
        // command. It takes everything in order, so its answer says that the command is there. These are the
        // times by which the answers have to come.
        let mut asked: VecDeque<Instant> = VecDeque::new();
        loop {
            let sent = select! {
                packet = talk.next() => match packet {
                    Ok(Packet::Publish(report)) => {
                        self.report(report.payload).await;
                        Ok(())
                    }
                    Ok(Packet::SubAck(ack))
                        if ack.return_codes.contains(&SubscribeReasonCode::Failure) =>
                    {
                        return End::Broke;
                    }
                    Ok(Packet::SubAck(_)) => {
                        self.is_in.send_replace(true);
                        self.keeper.tell(|console, now| console.connected(now)).await;
                        Ok(())
                    }
                    Ok(Packet::PingResp) => {
                        asked.pop_front();
                        Ok(())
                    }
                    Ok(_) => Ok(()),
                    Err(error) => Err(error),
                },
                Some(command) = self.commands.recv() => {
                    let command = Publish::new(&topic, QoS::AtMostOnce, command);
                    match talk.send(|bytes| command.write(bytes)).await {
                        Ok(()) if !system::GIVES_UP => talk.ask(&mut asked).await,
                        sent => sent,
                    }
                }
                () = is_late(&asked), if !system::GIVES_UP => return End::Broke,
                _ = sign_of_life.tick() => talk.ask(&mut asked).await,
                () = self.again.notified() => return End::Again,
                changed = known.changed() => {
                    let now = known.borrow_and_update();
                    if changed.is_err() || !same_way(entered.as_deref(), now.as_deref()) {
                        return End::Again;
                    }
                    Ok(())
                }
            };
            if sent.is_err() {
                return End::Broke;
            }
        }
    }

    /// Encryption, the look at the certificate, and the login. If it is not the printer, it learns nothing
    /// about the code.
    async fn enter(&self, tcp: TcpStream, printer: &Arc<Printer>) -> Result<Talk, End> {
        soon_or_never(&tcp).map_err(|_| End::Broke)?;
        let address = tcp.peer_addr().map_err(|_| End::Broke)?;
        let check = Check::new(printer);
        let config = Arc::new(trust::client(Arc::clone(&check)));
        let encrypted = TlsConnector::from(config).connect(address.ip().into(), tcp);
        let encrypted = timeout(PATIENCE, encrypted).await;
        let seen = check.seen();
        let stream = match (encrypted, seen) {
            (Ok(Ok(stream)), Some((certificate, Verdict::Right))) => {
                self.trouble.over("printer");
                (stream, certificate)
            }
            (_, Some((_, Verdict::WrongSerial))) => return Err(End::No(Login::WrongSerial)),
            (_, Some((_, Verdict::OtherCertificate))) => {
                self.trouble.say(
                    "printer",
                    "it shows another certificate than at First start, so nothing is sent to it",
                );
                return Err(End::No(Login::OtherCertificate));
            }
            (Ok(Err(error)), _) => {
                // Something that takes connections and does not speak the language. Worth knowing.
                if error.kind() == io::ErrorKind::InvalidData {
                    self.trouble.say("printer", error);
                }
                return Err(End::Broke);
            }
            (Ok(Ok(_)) | Err(_), _) => return Err(End::Broke),
        };
        let (stream, certificate) = stream;
        let mut talk = Talk {
            stream,
            arrived: BytesMut::new(),
        };
        let mut hello = Connect::new(format!("spool-{:08x}", rand::random::<u32>()));
        hello.keep_alive = SIGN_OF_LIFE.as_secs() as u16;
        hello.set_login(USER, &printer.code);
        let broke = |_: Error| End::Broke;
        talk.send(|bytes| hello.write(bytes)).await.map_err(broke)?;
        let answer = timeout(PATIENCE, talk.next()).await;
        let Ok(Ok(Packet::ConnAck(answer))) = answer else {
            return Err(End::Broke);
        };
        match answer.code {
            ConnectReturnCode::Success => {}
            ConnectReturnCode::BadUserNamePassword | ConnectReturnCode::NotAuthorized => {
                return Err(End::No(Login::WrongCode));
            }
            ConnectReturnCode::RefusedProtocolVersion
            | ConnectReturnCode::BadClientId
            | ConnectReturnCode::ServiceUnavailable => return Err(End::Broke),
        }
        if printer.certificate.is_none() {
            self.door.trust(printer, certificate);
        }
        self.keeper
            .tell(|console, _| console.reach().login = Some(Login::Works))
            .await;
        let mut reports =
            Subscribe::new(format!("device/{}/report", printer.serial), QoS::AtMostOnce);
        reports.pkid = 1;
        talk.send(|bytes| reports.write(bytes))
            .await
            .map_err(broke)?;
        Ok(talk)
    }

    async fn report(&self, report: Bytes) {
        let trouble = self.trouble.clone();
        self.keeper
            .tell(move |console, now| {
                let read = str::from_utf8(&report)
                    .ok()
                    .and_then(|report| console.report(now, report).ok());
                if read.is_none() {
                    trouble.say("printer", "a message from it makes no sense");
                }
            })
            .await;
    }
}

/// What is sent arrives within ten seconds, or not at all. Otherwise the system would go on trying for
/// minutes while the Wi-Fi is away, even after this connection was given up, and the printer could begin with
/// something long after the app has said that it did not work.
fn soon_or_never(tcp: &TcpStream) -> io::Result<()> {
    tcp.set_nodelay(true)?;
    // What has not arrived when the connection ends is thrown away with it.
    tcp.set_zero_linger()?;
    system::gives_up(tcp, SOON)
}

/// Comes back when the printer should have answered by now.
async fn is_late(asked: &VecDeque<Instant>) {
    match asked.front() {
        Some(until) => sleep_until(*until).await,
        None => std::future::pending().await,
    }
}

impl Talk {
    /// Asks for a sign of life.
    async fn ask(&mut self, asked: &mut VecDeque<Instant>) -> Result<(), Error> {
        if !system::GIVES_UP {
            asked.push_back(Instant::now() + SOON);
        }
        self.send(|bytes| PingReq.write(bytes)).await
    }

    async fn next(&mut self) -> Result<Packet, Error> {
        loop {
            match Packet::read(&mut self.arrived, LARGEST_MESSAGE) {
                Err(Error::InsufficientBytes(_)) => {}
                packet => return packet,
            }
            if self.stream.read_buf(&mut self.arrived).await? == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
        }
    }

    async fn send(
        &mut self,
        write: impl FnOnce(&mut BytesMut) -> Result<usize, Error>,
    ) -> Result<(), Error> {
        let mut bytes = BytesMut::new();
        write(&mut bytes)?;
        let sent = async {
            self.stream.write_all(&bytes).await?;
            self.stream.flush().await
        };
        match timeout(PATIENCE, sent).await {
            Ok(sent) => Ok(sent?),
            Err(_) => Err(io::Error::from(io::ErrorKind::TimedOut).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn a_connection_takes_along_what_it_has_not_delivered() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (ours, printer) = tokio::join!(TcpStream::connect(address), listener.accept());
        let (ours, (mut printer, _)) = (ours.unwrap(), printer.unwrap());
        soon_or_never(&ours).unwrap();
        #[cfg(target_os = "linux")]
        assert_eq!(
            socket2::SockRef::from(&ours).tcp_user_timeout().unwrap(),
            Some(SOON)
        );
        drop(ours);
        // A connection that ends in the usual way would first deliver everything, and then just be over.
        let end = printer.read(&mut [0]).await.map_err(|error| error.kind());
        assert_eq!(end, Err(io::ErrorKind::ConnectionReset));
    }
}
