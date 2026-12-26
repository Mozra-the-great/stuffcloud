//! Clients that keep places, against the whole app on a real socket (#541, ADR 0070).

use std::net::SocketAddr;
use std::time::Duration;

use serde_json::json;
use stuffcloud_app::connections::{ConnectionLimits, Connections, serve};
use stuffcloud_app::request_places::{BodyPace, RequestLimits};
use stuffcloud_app::server::router;
use stuffcloud_core::session::Role;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::common::{Policy, TestApp, csrf_headers};
use crate::hosted::Hosted;

/// Longer than any test takes.
const NEVER: Duration = Duration::from_hours(1);
/// When a test gives up. Nothing that works comes near it.
const LIMIT: Duration = Duration::from_secs(30);

const FEATURES: &str = "/api/v1/features";
const LOGIN: &str = "/api/v1/auth/login";
const ACCOUNT: &str = "/api/v1/account";

fn requests(grace: Duration) -> RequestLimits {
    RequestLimits {
        strangers: 4,
        accounts: 3,
        per_account: 2,
        probes: 1,
        bodies: BodyPace {
            grace,
            bytes_per_second: 1024,
        },
    }
}

/// `app` on a real socket.
async fn listen(app: &TestApp, limits: RequestLimits, connections: usize) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = app.state.clone().with_request_limits(limits);
    let limits = ConnectionLimits {
        connections,
        head_time: NEVER,
        idle_time: NEVER,
        ..ConnectionLimits::default()
    };
    let connections = Connections::new(limits, state.metrics());
    let _server = tokio::spawn(serve(
        listener,
        router(state),
        connections,
        std::future::pending(),
    ));
    address
}

fn head(method: &str, path: &str, headers: &[(String, String)], length: usize) -> String {
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: app.example.com\r\nConnection: close\r\nContent-Length: {length}\r\n"
    );
    for (name, value) in headers {
        head.extend([name.as_str(), ": ", value.as_str(), "\r\n"]);
    }
    head.push_str("\r\n");
    head
}

fn json_headers(headers: Vec<(String, String)>) -> Vec<(String, String)> {
    let json = ("content-type".to_owned(), "application/json".to_owned());
    [headers, vec![json]].concat()
}

async fn sends(address: SocketAddr, text: &str) -> TcpStream {
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(text.as_bytes()).await.unwrap();
    stream
}

/// What the server answers until it hangs up: the status and all of it.
async fn answer(mut stream: TcpStream) -> (u16, String) {
    let mut bytes = Vec::new();
    // An end with bytes that nobody read is a reset.
    let _end = tokio::time::timeout(LIMIT, stream.read_to_end(&mut bytes))
        .await
        .unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let status = text
        .split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok());
    (status.unwrap_or(0), text)
}

async fn get(address: SocketAddr, path: &str, headers: &[(String, String)]) -> (u16, String) {
    answer(sends(address, &head("GET", path, headers, 0)).await).await
}

/// Waits until the metrics have `line`. They need the place for a probe, which the one before may still have.
async fn until_counted(address: SocketAddr, line: &str) {
    let mut last = String::new();
    let found = tokio::time::timeout(LIMIT, async {
        loop {
            last = get(address, "/metrics", &[]).await.1;
            if last.contains(line) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert!(found.await.is_ok(), "missing {line} in\n{last}");
}

/// Strangers with half a head, half a login or nothing at all keep neither the health check nor anybody who is logged in out, nor
/// strangers who send what they have to say.
#[tokio::test]
async fn slow_strangers_keep_nobody_out() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::User);
    let address = listen(&app, requests(NEVER), 12).await;
    let login = json!({"login": "nobody", "password": "a password of nobody"}).to_string();
    let half = head("POST", LOGIN, &json_headers(csrf_headers()), login.len());
    let mut held = Vec::new();
    for _ in 0..30 {
        held.push(sends(address, &format!("{half}{{\"login\":")).await);
        held.push(sends(address, "GET /healthz HTTP/1.1\r\nHost: app.exam").await);
        held.push(sends(address, "").await);
    }
    for _ in 0..3 {
        assert_eq!(get(address, "/healthz", &[]).await.0, 200);
        assert_eq!(get(address, FEATURES, &[]).await.0, 200);
        assert_eq!(get(address, ACCOUNT, &alice.read_headers()).await.0, 200);
        // A login is checked, not refused for want of a place.
        let whole = sends(address, &format!("{half}{login}")).await;
        let (status, text) = answer(whole).await;
        assert_eq!(status, 401, "{text}");
        assert!(text.contains("#invalid-credentials"), "{text}");
    }
    // Whoever had sent a request got an answer, unless its connection was needed before the head was read.
    let mut told = 0;
    for stream in held.into_iter().step_by(3).take(10) {
        let (status, text) = answer(stream).await;
        if status == 0 {
            continue;
        }
        assert_eq!(status, 429, "{text}");
        assert!(text.contains("application/problem+json"), "{text}");
        assert!(text.contains("retry-after: 5\r\n"), "{text}");
        assert!(text.contains("needed the place"), "{text}");
        told += 1;
    }
    assert!(told > 0);
    let metrics = get(address, "/metrics", &[]).await.1;
    for line in [
        "stuffcloud_clients_turned_away_total{reason=\"place_needed\"} ",
        "stuffcloud_clients_turned_away_total{reason=\"connection_needed\"} ",
        "stuffcloud_connections_open ",
    ] {
        assert!(metrics.contains(line), "missing {line} in\n{metrics}");
    }
}

#[tokio::test]
async fn a_slow_document_ends_with_a_problem() {
    let app = TestApp::new(Policy::Production);
    let address = listen(&app, requests(Duration::from_millis(100)), 12).await;
    let half = head("POST", LOGIN, &json_headers(csrf_headers()), 100);
    let (status, text) = answer(sends(address, &half).await).await;
    assert_eq!(status, 503, "{text}");
    assert!(text.contains("#timeout"), "{text}");
    assert!(text.contains("the body came too slowly"), "{text}");
    until_counted(
        address,
        "stuffcloud_clients_turned_away_total{reason=\"body_too_slow\"} 1",
    )
    .await;
}

/// An upload is one of the requests of its account, but the pace of JSON documents is not for it, and it does not go for another request.
#[tokio::test]
async fn an_upload_may_take_its_time() {
    let hosted = Hosted::new().await;
    let garden = crate::hosted::GARDEN;
    hosted.create(garden).await;
    let version = hosted.start(garden).await;
    let address = listen(&hosted.app, requests(Duration::from_millis(100)), 12).await;
    let path = format!("{version}/files/index.html");
    let upload = head("PUT", &path, &hosted.alice.write_headers(), 4);
    let mut upload = sends(address, &format!("{upload}ab")).await;
    // Alice has two places. While she sends the file the other one is hers, again and again.
    for _ in 0..5 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let (status, text) = get(address, ACCOUNT, &hosted.alice.read_headers()).await;
        assert_eq!(status, 200, "{text}");
    }
    upload.write_all(b"cd").await.unwrap();
    let (status, text) = answer(upload).await;
    assert_eq!(status, 201, "{text}");
    until_counted(address, "stuffcloud_connections_open 1\n").await;
}

/// One account cannot take the places of the others.
#[tokio::test]
async fn an_account_has_so_many_requests_at_once() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::User);
    let bob = app.login("bob", Role::User);
    let address = listen(&app, requests(NEVER), 12).await;
    let step_up = head(
        "POST",
        "/api/v1/auth/step-up",
        &[
            json_headers(alice.write_headers()),
            vec![("expect".to_owned(), "100-continue".to_owned())],
        ]
        .concat(),
        100,
    );
    let mut held = Vec::new();
    for _ in 0..2 {
        let mut stream = sends(address, &step_up).await;
        // It is said when the body is read for the first time, and the request has its place by then.
        let mut said = [0; 25];
        let _length = stream.read_exact(&mut said).await.unwrap();
        assert_eq!(&said, b"HTTP/1.1 100 Continue\r\n\r\n");
        held.push(stream);
    }
    let (status, text) = get(address, ACCOUNT, &alice.read_headers()).await;
    assert_eq!(status, 429, "{text}");
    assert!(text.contains("2 requests of this account"), "{text}");
    assert_eq!(get(address, ACCOUNT, &bob.read_headers()).await.0, 200);
    assert_eq!(get(address, FEATURES, &[]).await.0, 200);
    drop(held);
    until_counted(address, "stuffcloud_connections_open 1\n").await;
    assert_eq!(get(address, ACCOUNT, &alice.read_headers()).await.0, 200);
}
