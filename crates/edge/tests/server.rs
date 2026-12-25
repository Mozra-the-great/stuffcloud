//! The listeners with real connections: their limits and their end.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "clippy.toml allows these inside #[test] functions; the helpers here are only called from tests"
)]

mod common;

use std::time::Duration;

use common::{ASK, SOON, rest, send, start};
use stuffcloud_edge::server::{LIMITS, Limits};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

/// A form with a good head, whose body stops in the middle.
const SLOW_FORM: &str = "POST /.stuffcloud/unlock HTTP/1.1\r\nHost: open.example.org\r\nOrigin: https://open.example.org\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 10\r\n\r\npass";

#[tokio::test]
async fn a_connection_carries_one_request() {
    let edge = start(LIMITS).await;
    let got = rest(send(edge.address, &format!("{ASK}{ASK}")).await).await;
    assert!(got.starts_with("HTTP/1.1 401 Unauthorized\r\n"), "{got}");
    assert_eq!(got.matches("HTTP/1.1").count(), 1);
    let files = std::fs::read_dir(edge.directory.path()).unwrap().count();
    assert_eq!(files, 1, "nothing is written next to the file of the app");
    assert!(got.contains("\r\nconnection: close\r\n"), "{got}");
}

#[tokio::test]
async fn headers_have_a_largest_size() {
    let edge = start(LIMITS).await;
    let with = |bytes: usize| {
        format!(
            "GET /authorize HTTP/1.1\r\nHost: open.example.org\r\nX: {}\r\n\r\n",
            "x".repeat(bytes)
        )
    };
    let got = rest(send(edge.address, &with(60_000)).await).await;
    assert!(got.starts_with("HTTP/1.1 401"), "{got}");
    let got = rest(send(edge.address, &with(65_536)).await).await;
    assert!(got.starts_with("HTTP/1.1 431"), "{got}");
}

#[tokio::test]
async fn slow_headers_and_slow_bodies_end() {
    let fast = Duration::from_millis(100);
    let headers = start(Limits {
        header_time: fast,
        total_time: Duration::from_hours(1),
        ..LIMITS
    })
    .await;
    let got = rest(send(headers.address, "GET /authorize HTTP/1.1\r\n").await).await;
    assert!(!got.contains("401"), "{got}");
    let body = start(Limits {
        total_time: fast,
        ..LIMITS
    })
    .await;
    assert_eq!(rest(send(body.address, SLOW_FORM).await).await, "");
}

#[tokio::test]
async fn connections_beyond_the_limit_wait_for_a_place() {
    let edge = start(Limits {
        connections: 2,
        ..LIMITS
    })
    .await;
    let first = send(edge.address, "GET").await;
    let second = send(edge.address, "GET").await;
    // Both are taken before the third one comes, because connections are taken in order.
    let mut third = send(edge.address, ASK).await;
    let mut byte = [0_u8; 1];
    let early = tokio::time::timeout(Duration::from_millis(200), third.read(&mut byte)).await;
    assert!(early.is_err(), "nobody answers it yet");
    drop(first);
    assert!(rest(third).await.starts_with("HTTP/1.1 401"));
    drop(second);
}

#[tokio::test]
async fn the_end_waits_for_open_connections_and_not_for_ever() {
    let edge = start(LIMITS).await;
    let mut open = send(edge.address, "GET /authorize HTTP/1.1\r\n").await;
    // Another one after it: the first is taken by now.
    let _answered = rest(send(edge.address, ASK).await).await;
    let _before = edge.stop.send_replace(true);
    open.write_all(b"Host: open.example.org\r\n\r\n")
        .await
        .unwrap();
    assert!(rest(open).await.starts_with("HTTP/1.1 401"));
    tokio::time::timeout(SOON, edge.done)
        .await
        .unwrap()
        .unwrap();
    assert!(TcpStream::connect(edge.address).await.is_err());

    let edge = start(Limits {
        stop_time: Duration::from_millis(50),
        ..LIMITS
    })
    .await;
    let _hangs = send(edge.address, "GET").await;
    let _answered = rest(send(edge.address, ASK).await).await;
    let _before = edge.stop.send_replace(true);
    // Less than the time that a connection has for its headers.
    tokio::time::timeout(Duration::from_secs(4), edge.done)
        .await
        .unwrap()
        .unwrap();
}

/// Forms whose bodies never come: more than there are connections. Everybody else is still answered.
#[tokio::test]
async fn slow_forms_keep_nobody_waiting() {
    let edge = start(LIMITS).await;
    let mut open = Vec::new();
    for _ in 0..140 {
        open.push(send(edge.address, SLOW_FORM).await);
    }
    let asked = async { rest(send(edge.address, ASK).await).await };
    // Before the first of the slow ones runs out of time, which is after five seconds.
    let got = tokio::time::timeout(Duration::from_secs(3), asked).await;
    assert!(got.unwrap().starts_with("HTTP/1.1 401"));
    let refused = rest(open.pop().unwrap()).await;
    assert!(refused.starts_with("HTTP/1.1 429"), "{refused}");
}
