//! The port for files, asked by a small client that knows only the old standards.

use std::time::{Duration, Instant};

use pretend::Pretend;
use rustls::ProtocolVersion;
use spool_core::view::Stick;
use tokio::time::timeout;

use crate::clients::{A_MOMENT, Ftp, PATIENCE, Tls, printer};

const NAME: &str = "globe trophy.gcode.3mf";

/// Bytes in which every mix-up would be seen.
fn content(length: u32) -> Vec<u8> {
    (0..length)
        .map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect()
}

#[tokio::test]
async fn a_file_arrives_and_can_be_listed_fetched_and_deleted() {
    let printer = printer(|_| {}).await;
    let mut client = Ftp::new(&printer).await;
    assert!(client.greeting.starts_with("220"), "{}", client.greeting);
    let content = content(300_000);
    assert!(client.store(NAME, &content).await.starts_with("226"));
    assert_eq!(client.ask(&format!("SIZE {NAME}")).await, "213 300000");
    assert_eq!(printer.stick(), [(NAME.to_owned(), 300_000)]);
    let list = client.fetch("LIST").await;
    let text = String::from_utf8(list.content).expect("text");
    let line = text.lines().find(|line| line.ends_with(NAME));
    let size = line.and_then(|line| line.split_whitespace().nth(4));
    assert_eq!(size, Some("300000"), "{text}");
    let fetched = client.fetch(&format!("RETR {NAME}")).await;
    assert!(fetched.content == content, "every byte is right");
    assert!(fetched.answer.starts_with("226"), "{}", fetched.answer);
    assert!(client.ask(&format!("DELE {NAME}")).await.starts_with("250"));
    assert!(client.ask(&format!("SIZE {NAME}")).await.starts_with("550"));
    assert!(printer.stick().is_empty());
}

#[tokio::test]
async fn a_transfer_ends_without_a_farewell_unless_it_is_told_to_say_one() {
    let printer = printer(|_| {}).await;
    printer.put_on_stick(NAME, &content(1000));
    let mut client = Ftp::new(&printer).await;
    let command = format!("RETR {NAME}");
    let rude = client.fetch(&command).await;
    assert_eq!((rude.content.len(), rude.farewell), (1000, false));
    printer.habits(|habits| habits.no_farewell = false);
    let polite = client.fetch(&command).await;
    assert_eq!((polite.content.len(), polite.farewell), (1000, true));
}

#[tokio::test]
async fn the_data_has_to_continue_the_encryption() {
    let printer = printer(|_| {}).await;
    let mut client = Ftp::connect(&printer, Tls::without_memory()).await;
    client.log_in("12345678").await;
    let refused = client.fetch("LIST").await;
    assert!(refused.answer.starts_with("522"), "{}", refused.answer);
    let refused = client.store(NAME, &content(1000)).await;
    assert!(refused.starts_with("522"), "{refused}");
    assert!(printer.stick().is_empty());
}

/// The rules around the printer's network let the console go to no other ports for it.
#[tokio::test]
async fn the_data_arrives_on_the_same_ports_as_with_the_real_one() {
    let printer = printer(|_| {}).await;
    let mut client = Ftp::new(&printer).await;
    for _ in 0..3 {
        let answer = client.ask("EPSV").await;
        let port = answer.split('|').nth(3).and_then(|port| port.parse().ok());
        assert!(
            port.is_some_and(|port: u16| (50_000..=50_100).contains(&port)),
            "{answer}"
        );
    }
}

/// Connects again and again until there is room. It takes a moment until the printer notices that somebody
/// has left.
async fn next_client(printer: &Pretend) -> Ftp {
    let next = async {
        loop {
            let client = Ftp::connect(printer, Tls::new()).await;
            if client.greeting.starts_with("220") {
                return client;
            }
        }
    };
    timeout(PATIENCE, next).await.expect("a free place in time")
}

#[tokio::test]
async fn there_is_room_for_one_client() {
    let printer = printer(|_| {}).await;
    let first = Ftp::new(&printer).await;
    let second = Ftp::connect(&printer, Tls::new()).await;
    assert!(second.greeting.starts_with("421"), "{}", second.greeting);
    assert_eq!(printer.most_transfers(), 2);
    drop(first);
    let mut third = next_client(&printer).await;
    assert_eq!(third.log_in("12345678").await, "230");
}

#[tokio::test]
async fn whoever_leaves_in_the_middle_of_a_slow_transfer_makes_room_at_once() {
    let printer = printer(|_| {}).await;
    printer.habits(|habits| habits.transfer_rate = Some(1));
    let mut client = Ftp::new(&printer).await;
    // The printer needs days for this, and the client only a moment to give up.
    let content = content(300_000);
    let store = client.store(NAME, &content);
    assert!(timeout(A_MOMENT * 3, store).await.is_err());
    drop(client);
    next_client(&printer).await;
    let stick = printer.stick();
    assert_eq!(stick.len(), 1);
    assert!(stick[0].1 < 300_000, "{stick:?}");
}

#[tokio::test]
async fn a_wrong_code_opens_nothing() {
    let printer = printer(|_| {}).await;
    printer.put_on_stick(NAME, &content(1000));
    let mut client = Ftp::connect(&printer, Tls::new()).await;
    assert_eq!(client.log_in("87654321").await, "530");
    assert_eq!(printer.passwords(), 1);
    for command in [
        "PASV".to_owned(),
        format!("DELE {NAME}"),
        format!("SIZE {NAME}"),
    ] {
        let answer = client.ask(&command).await;
        assert!(answer.starts_with("530"), "{command}: {answer}");
    }
    assert_eq!(printer.stick().len(), 1);
}

#[tokio::test]
async fn a_transfer_can_break_off_and_can_be_slow() {
    let printer = printer(|_| {}).await;
    let mut client = Ftp::new(&printer).await;
    printer.habits(|habits| habits.cut_transfer_after = Some(100_000));
    let answer = client.store(NAME, &content(300_000)).await;
    assert!(answer.starts_with("426"), "{answer}");
    assert_eq!(printer.stick(), [(NAME.to_owned(), 100_000)]);
    printer.put_on_stick(NAME, &content(300_000));
    let fetched = client.fetch(&format!("RETR {NAME}")).await;
    assert_eq!(fetched.content.len(), 100_000);
    assert!(fetched.answer.starts_with("426"), "{}", fetched.answer);

    printer.habits(|habits| {
        habits.cut_transfer_after = None;
        habits.transfer_rate = Some(600_000);
    });
    let since = Instant::now();
    assert!(
        client
            .store(NAME, &content(300_000))
            .await
            .starts_with("226")
    );
    assert!(
        since.elapsed() >= Duration::from_millis(450),
        "{:?}",
        since.elapsed()
    );
    assert_eq!(printer.stick(), [(NAME.to_owned(), 300_000)]);
}

#[tokio::test]
async fn without_a_good_stick_nothing_is_stored() {
    let printer = printer(|_| {}).await;
    printer.put_on_stick(NAME, &content(1000));
    let mut client = Ftp::new(&printer).await;
    let size = format!("SIZE {NAME}");
    for (stick, can_read) in [
        (Stick::None, false),
        (Stick::Faulty, false),
        (Stick::ReadOnly, true),
    ] {
        printer.habits(|habits| habits.stick = stick);
        let answer = client.store("other.gcode.3mf", &content(1000)).await;
        assert!(answer.starts_with("553"), "{stick:?}: {answer}");
        let list = client.fetch("LIST").await.content;
        assert_eq!(!list.is_empty(), can_read, "{stick:?}");
        assert_eq!(client.ask(&size).await.starts_with("213"), can_read);
        assert!(client.ask(&format!("DELE {NAME}")).await.starts_with("550"));
    }
    assert_eq!(printer.stick().len(), 1);
}

#[tokio::test]
async fn it_can_be_as_old_as_tls_1_2() {
    let printer = printer(|_| {}).await;
    for (is_old, version) in [
        (false, ProtocolVersion::TLSv1_3),
        (true, ProtocolVersion::TLSv1_2),
    ] {
        printer.habits(|habits| habits.old_encryption = is_old);
        let stream = Tls::new().connect(printer.ports().commands).await;
        let stream = stream.expect("a connection");
        assert_eq!(stream.get_ref().1.protocol_version(), Some(version));
        let mut client = Ftp::new(&printer).await;
        assert!(client.store(NAME, &content(1000)).await.starts_with("226"));
        // The next one finds its place free.
        assert!(client.ask("QUIT").await.starts_with("221"));
    }
}
