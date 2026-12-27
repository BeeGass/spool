//! The port for commands: MQTT 3.1.1 inside of TLS.

use std::sync::Arc;
use std::time::Duration;

use bytes::BytesMut;
use rumqttc::mqttbytes::v4::{
    ConnAck, ConnectReturnCode, Packet, PubAck, Publish, SubAck, SubscribeReasonCode, UnsubAck,
};
use rumqttc::mqttbytes::{self, QoS, matches};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::shared::{Shared, USER};

/// Larger messages than this never arrive at a printer.
const LARGEST: usize = 1 << 20;

/// So long a client may take for its first message.
const HELLO: Duration = Duration::from_secs(10);

/// One client. It is served until it leaves, is silent for too long, or sends something that is no MQTT.
pub async fn serve(shared: Arc<Shared>, acceptor: TlsAcceptor, stream: TcpStream) -> Option<()> {
    let stream = acceptor.accept(stream).await.ok()?;
    let mut link = Link {
        stream,
        arrived: BytesMut::with_capacity(4096),
    };
    let Packet::Connect(hello) = timeout(HELLO, link.next()).await.ok()?? else {
        return None;
    };
    let is_right = hello.login.is_some_and(|login| {
        shared.count_password();
        login.username == USER && login.password == shared.options.code
    });
    let code = if is_right {
        ConnectReturnCode::Success
    } else {
        ConnectReturnCode::NotAuthorized
    };
    link.send(&Packet::ConnAck(ConnAck::new(code, false)))
        .await?;
    if !is_right {
        return link.stream.shutdown().await.ok();
    }
    // A client that says nothing for one and a half times as long as it promised is gone.
    let patience = match hello.keep_alive {
        0 => Duration::MAX,
        seconds => Duration::from_millis(u64::from(seconds) * 1500),
    };
    let topic = |kind: &str| format!("device/{}/{kind}", shared.options.serial);
    let (reports, requests) = (topic("report"), topic("request"));
    let (sender, mut said) = unbounded_channel::<Arc<str>>();
    loop {
        tokio::select! {
            packet = timeout(patience, link.next()) => match packet.ok()?? {
                Packet::Subscribe(subscribe) => {
                    let codes = subscribe
                        .filters
                        .iter()
                        .map(|_| SubscribeReasonCode::Success(QoS::AtMostOnce))
                        .collect();
                    link.send(&Packet::SubAck(SubAck::new(subscribe.pkid, codes))).await?;
                    if subscribe.filters.iter().any(|filter| matches(&reports, &filter.path)) {
                        shared.listen(sender.clone());
                    }
                }
                Packet::Publish(publish) => {
                    if publish.qos == QoS::AtLeastOnce {
                        link.send(&Packet::PubAck(PubAck::new(publish.pkid))).await?;
                    }
                    if publish.topic == requests {
                        shared.obey(&publish.payload);
                    }
                }
                Packet::Unsubscribe(unsubscribe) => {
                    link.send(&Packet::UnsubAck(UnsubAck::new(unsubscribe.pkid))).await?;
                }
                Packet::PingReq => link.send(&Packet::PingResp).await?,
                Packet::Disconnect => return Some(()),
                _ => {}
            },
            Some(report) = said.recv() => {
                let report = Publish::new(reports.clone(), QoS::AtMostOnce, report.as_bytes());
                link.send(&Packet::Publish(report)).await?;
            }
        }
    }
}

struct Link {
    stream: TlsStream<TcpStream>,
    arrived: BytesMut,
}

impl Link {
    /// The next message, or nothing when the connection is over.
    async fn next(&mut self) -> Option<Packet> {
        loop {
            match Packet::read(&mut self.arrived, LARGEST) {
                Ok(packet) => return Some(packet),
                Err(mqttbytes::Error::InsufficientBytes(_)) => {}
                Err(_) => return None,
            }
            if self.stream.read_buf(&mut self.arrived).await.ok()? == 0 {
                return None;
            }
        }
    }

    async fn send(&mut self, packet: &Packet) -> Option<()> {
        let mut bytes = BytesMut::new();
        packet.write(&mut bytes, usize::MAX).ok()?;
        self.stream.write_all(&bytes).await.ok()?;
        self.stream.flush().await.ok()
    }
}
