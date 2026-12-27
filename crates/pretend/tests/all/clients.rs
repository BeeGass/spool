//! Ordinary clients for the ports. They have never heard of the program that they talk to.

use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pretend::{Options, Pretend};
use rumqttc::{AsyncClient, ConnectReturnCode, ConnectionError, Event, MqttOptions, Packet, QoS};
use rustls::client::Resumption;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use serde_json::Value;
use spool_core::command::{Context, Counter, Line};
use spool_core::facts::Facts;
use spool_core::report::Report;
use spool_core::view::Do;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

/// Before that nobody gives up waiting. The computer may have a lot to do, and Nix builds in the background
/// get what the others leave. It only ends what would never end by itself.
pub const PATIENCE: Duration = Duration::from_secs(120);

/// Long enough for something to arrive that should not.
pub const A_MOMENT: Duration = Duration::from_millis(300);

/// Takes every certificate, and writes down which ones it has seen.
#[derive(Debug)]
struct Anybody {
    crypto: Arc<CryptoProvider>,
    seen: Mutex<Vec<Vec<u8>>>,
}

impl ServerCertVerifier for Anybody {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let mut seen = self.seen.lock().expect("nobody has panicked");
        seen.push(certificate.to_vec());
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let known = &self.crypto.signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, certificate, signature, known)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let known = &self.crypto.signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, certificate, signature, known)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        let known = &self.crypto.signature_verification_algorithms;
        known.supported_schemes()
    }
}

/// Encrypted connections, which can continue each other.
#[derive(Clone)]
pub struct Tls {
    connector: TlsConnector,
    anybody: Arc<Anybody>,
}

impl Tls {
    pub fn new() -> Self {
        Self::with(Resumption::in_memory_sessions(16))
    }

    /// Every connection begins from the start.
    pub fn without_memory() -> Self {
        Self::with(Resumption::disabled())
    }

    fn with(resumption: Resumption) -> Self {
        let crypto = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let anybody = Arc::new(Anybody {
            crypto: Arc::clone(&crypto),
            seen: Mutex::new(Vec::new()),
        });
        let mut config = ClientConfig::builder_with_provider(crypto)
            .with_safe_default_protocol_versions()
            .expect("both versions of TLS")
            .dangerous()
            .with_custom_certificate_verifier(anybody.clone())
            .with_no_client_auth();
        config.resumption = resumption;
        Self {
            connector: TlsConnector::from(Arc::new(config)),
            anybody,
        }
    }

    pub async fn connect(&self, port: u16) -> io::Result<TlsStream<TcpStream>> {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
        self.encrypt(stream).await
    }

    async fn encrypt(&self, stream: TcpStream) -> io::Result<TlsStream<TcpStream>> {
        let name = ServerName::IpAddress(Ipv4Addr::LOCALHOST.into());
        self.connector.connect(name, stream).await
    }

    /// The certificates that were shown, the last one at the end.
    pub fn certificates(&self) -> Vec<Vec<u8>> {
        let seen = self.anybody.seen.lock().expect("nobody has panicked");
        seen.clone()
    }
}

/// A printer that stands still in a scene, or runs faster than a real one.
pub async fn printer(change: impl FnOnce(&mut Options)) -> Pretend {
    let mut options = Options {
        speed: 0,
        ..Options::default()
    };
    change(&mut options);
    Pretend::start(options).await.expect("three free ports")
}

/// One message from the printer.
#[derive(Clone, Debug)]
pub struct Message {
    pub length: usize,
    pub content: Value,
}

impl Message {
    pub fn text(&self) -> String {
        self.content.to_string()
    }

    /// A value inside of `print`.
    pub fn print(&self, key: &str) -> Option<&Value> {
        self.content.get("print")?.get(key)
    }
}

/// `rumqttc`, connected to the port for commands. It only speaks without encryption here, so somebody in
/// between does that part.
pub struct Mqtt {
    client: AsyncClient,
    messages: UnboundedReceiver<Message>,
    counter: Counter,
    serial: String,
    /// Everything the printer has said so far, as the service puts it together.
    pub report: Report,
}

/// Encrypts whatever arrives at the port that it answers with.
async fn encrypted(port: u16, tls: Tls) -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("a free port");
    let own = listener.local_addr().expect("an address").port();
    tokio::spawn(async move {
        while let Ok((mut plain, _)) = listener.accept().await {
            let tls = tls.clone();
            tokio::spawn(async move {
                if let Ok(mut stream) = tls.connect(port).await {
                    // It ends when one of the two leaves, and how does not matter here.
                    tokio::io::copy_bidirectional(&mut plain, &mut stream)
                        .await
                        .ok();
                }
            });
        }
    });
    own
}

impl Mqtt {
    /// Connects with the right code, and listens.
    pub async fn new(printer: &Pretend) -> Self {
        Self::with(printer, "bblp", &Options::default().code, &Tls::new())
            .await
            .expect("the printer lets it in")
    }

    pub async fn with(
        printer: &Pretend,
        user: &str,
        code: &str,
        tls: &Tls,
    ) -> Result<Self, ConnectReturnCode> {
        let port = encrypted(printer.ports().commands, tls.clone()).await;
        let mut options = MqttOptions::new("somebody", "127.0.0.1", port);
        options
            .set_credentials(user, code)
            .set_keep_alive(Duration::from_secs(5))
            .set_max_packet_size(1 << 20, 1 << 20);
        let (client, mut events) = AsyncClient::new(options, 100);
        loop {
            match timeout(PATIENCE, events.poll())
                .await
                .expect("an answer in time")
            {
                Ok(Event::Incoming(Packet::ConnAck(_))) => break,
                Ok(_) => {}
                Err(ConnectionError::ConnectionRefused(code)) => return Err(code),
                Err(error) => panic!("{error}"),
            }
        }
        let (sender, messages) = unbounded_channel();
        tokio::spawn(async move {
            // The first problem ends it, so that a test notices when the printer is gone.
            while let Ok(event) = events.poll().await {
                if let Event::Incoming(Packet::Publish(publish)) = event {
                    let message = Message {
                        length: publish.payload.len(),
                        content: serde_json::from_slice(&publish.payload).expect("JSON"),
                    };
                    if sender.send(message).is_err() {
                        return;
                    }
                }
            }
        });
        let line = Self {
            client,
            messages,
            counter: Counter::new(100),
            serial: Options::default().serial,
            report: Report::default(),
        };
        line.listen(&line.serial).await;
        Ok(line)
    }

    pub async fn listen(&self, serial: &str) {
        let topic = format!("device/{serial}/report");
        let result = self.client.subscribe(topic, QoS::AtMostOnce).await;
        result.expect("the client runs");
    }

    pub async fn send(&self, serial: &str, text: &str) {
        let topic = format!("device/{serial}/request");
        let result = self.client.publish(topic, QoS::AtMostOnce, false, text);
        result.await.expect("the client runs");
    }

    /// Sends one message of the service, and answers with its number.
    pub async fn line(&mut self, line: impl FnOnce(&mut Counter) -> Line) -> u64 {
        let line = line(&mut self.counter);
        self.send(&self.serial, &line.text).await;
        line.sequence
    }

    /// Presses a key of the app: sends what the service sends for it, and answers with the last number.
    pub async fn press(&mut self, what: Do) -> u64 {
        let facts = self.report.facts();
        let context = Context {
            forms: facts.forms,
            error: facts.error,
            job_id: facts.job_id,
            kind: Some("PLA".into()),
            ..Context::default()
        };
        let lines = self.counter.lines(&what, &context);
        let last = lines.last().expect("a press sends something").sequence;
        for line in lines {
            self.send(&self.serial, &line.text).await;
        }
        last
    }

    /// The next message. `None` when the connection is over.
    pub async fn next(&mut self) -> Option<Message> {
        let message = timeout(PATIENCE, self.messages.recv())
            .await
            .expect("a message in time")?;
        self.report
            .merge(&message.text())
            .expect("the service can read it");
        Some(message)
    }

    /// Reads on until this is true. The printer says something all the time, so it needs an end of its own.
    pub async fn until(&mut self, mut is_it: impl FnMut(&Message) -> bool) -> Message {
        let search = async {
            loop {
                let message = self.next().await.expect("the printer is there");
                if is_it(&message) {
                    return message;
                }
            }
        };
        timeout(PATIENCE, search).await.expect("it comes in time")
    }

    /// Reads on until everything that was said so far adds up to this.
    pub async fn shows(&mut self, mut is_it: impl FnMut(&Facts) -> bool) -> Facts {
        let search = async {
            loop {
                let facts = self.report.facts();
                if is_it(&facts) {
                    return facts;
                }
                self.next().await.expect("the printer is there");
            }
        };
        timeout(PATIENCE, search).await.expect("it shows in time")
    }

    /// Presses a key of the app. Answers with whether the printer says that it worked, and why not.
    pub async fn try_to(&mut self, what: Do) -> Result<(), String> {
        let number = self.press(what).await;
        let reply = self.reply(number).await;
        if reply["result"] == "success" {
            Ok(())
        } else {
            Err(reply["reason"].as_str().unwrap_or("").to_owned())
        }
    }

    /// The answer to a command, as the printer gives it.
    pub async fn reply(&mut self, sequence: u64) -> Value {
        let number = Value::String(sequence.to_string());
        let is_reply = |content: &Value| {
            let is_a_report = content.get("command") == Some(&"push_status".into());
            content.get("sequence_id") == Some(&number) && !is_a_report
        };
        let find = |message: &Message| {
            let parts = message.content.as_object()?;
            parts.values().find(|content| is_reply(content)).cloned()
        };
        let message = self.until(|message| find(message).is_some()).await;
        find(&message).expect("it was there a moment ago")
    }

    /// Asks for the complete report.
    pub async fn everything(&mut self) -> Message {
        self.line(Counter::complete_report).await;
        self.until(|message| message.print("msg") == Some(&0.into()))
            .await
    }

    /// What arrives within a moment.
    pub async fn soon(&mut self) -> Vec<Message> {
        let mut messages = Vec::new();
        while let Ok(Some(message)) = timeout(A_MOMENT, self.messages.recv()).await {
            self.report
                .merge(&message.text())
                .expect("the service can read it");
            messages.push(message);
        }
        messages
    }
}

/// A client for the files that does what is in the old standards, and nothing else.
pub struct Ftp {
    tls: Tls,
    control: BufReader<TlsStream<TcpStream>>,
    pub greeting: String,
}

/// What came over a connection for data.
pub struct Fetched {
    pub content: Vec<u8>,
    /// The other side has said that this was all.
    pub farewell: bool,
    /// The printer's words after it.
    pub answer: String,
}

impl Ftp {
    pub async fn connect(printer: &Pretend, tls: Tls) -> Self {
        let stream = tls.connect(printer.ports().files).await;
        let mut client = Self {
            tls,
            control: BufReader::new(stream.expect("a connection")),
            greeting: String::new(),
        };
        client.greeting = client.hear().await;
        client
    }

    /// Connects with the right code.
    pub async fn new(printer: &Pretend) -> Self {
        let mut client = Self::connect(printer, Tls::new()).await;
        assert_eq!(client.log_in(&Options::default().code).await, "230");
        client
    }

    /// Answers with the number that the printer gives.
    pub async fn log_in(&mut self, code: &str) -> String {
        self.ask("USER bblp").await;
        let answer = self.ask(&format!("PASS {code}")).await;
        answer[..3].to_owned()
    }

    /// One answer, without the end of its line.
    async fn hear(&mut self) -> String {
        let mut line = String::new();
        let read = self.control.read_line(&mut line);
        let read = timeout(PATIENCE, read).await.expect("an answer in time");
        // The end of the connection is an empty line.
        read.map_or_else(|_| String::new(), |_| line.trim_end().to_owned())
    }

    pub async fn ask(&mut self, command: &str) -> String {
        let line = format!("{command}\r\n");
        let written = self.control.get_mut().write_all(line.as_bytes()).await;
        written.expect("the connection is there");
        self.hear().await
    }

    /// Opens a connection for data and says what it is for. Answers with the printer's words if it wants
    /// none.
    async fn data(&mut self, command: &str) -> Result<TlsStream<TcpStream>, String> {
        let place = self.ask("PASV").await;
        let numbers: Vec<u16> = place
            .split(['(', ')', ','])
            .filter_map(|number| number.parse().ok())
            .collect();
        let port = numbers[4] << 8 | numbers[5];
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await;
        // The printer first says whether it wants the connection, and then it begins to encrypt.
        let answer = self.ask(command).await;
        if answer.starts_with('1') {
            let stream = self.tls.encrypt(stream.expect("a connection")).await;
            Ok(stream.expect("the printer encrypts"))
        } else {
            Err(answer)
        }
    }

    pub async fn fetch(&mut self, command: &str) -> Fetched {
        let mut fetched = Fetched {
            content: Vec::new(),
            farewell: false,
            answer: String::new(),
        };
        match self.data(command).await {
            Ok(mut stream) => {
                let read = stream.read_to_end(&mut fetched.content);
                let read = timeout(PATIENCE, read).await.expect("an end in time");
                fetched.farewell = read.is_ok();
                stream.shutdown().await.ok();
                fetched.answer = self.hear().await;
            }
            Err(answer) => fetched.answer = answer,
        }
        fetched
    }

    /// Answers with the printer's words.
    pub async fn store(&mut self, name: &str, content: &[u8]) -> String {
        match self.data(&format!("STOR {name}")).await {
            Ok(mut stream) => {
                // The printer may break it off, and says so afterwards.
                stream.write_all(content).await.ok();
                stream.shutdown().await.ok();
                self.hear().await
            }
            Err(answer) => answer,
        }
    }
}

pub fn ffmpeg() -> PathBuf {
    Options::default().ffmpeg
}
