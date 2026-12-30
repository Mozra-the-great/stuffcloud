//! Clients that keep places, against the whole app on a real socket (#541, ADR 0070).

use std::net::SocketAddr;
use std::time::Duration;

use serde_json::json;
use stuffcloud_app::connections::{ConnectionLimits, Connections, serve};
use stuffcloud_app::request_places::{BodyPace, KeptPlaces, RequestLimits};
use stuffcloud_app::server::router;
use stuffcloud_core::session::Role;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::common::{Policy, TestApp, bearer, csrf_headers};
use crate::edit_links::{LINKED, linked, with_secret};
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
        kept: KeptPlaces {
            all: 3,
            per_account: 2,
            per_sender: 1,
        },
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

/// Whoever has the edit link of a text counts among strangers, not for the account of its owner. A text may take its time there too, and does
/// not go when strangers need the places.
#[tokio::test]
async fn a_text_through_an_edit_link_may_take_its_time_and_no_place_of_the_owner() {
    let hosted = Hosted::new().await;
    let garden = crate::hosted::GARDEN;
    hosted.text(garden, "one").await;
    let secret = hosted.link(garden).await;
    let read = hosted.read_with(&secret).await;
    let etag = read.header("etag").unwrap().to_owned();
    let limits = RequestLimits {
        per_account: 1,
        ..requests(Duration::from_millis(500))
    };
    let address = listen(&hosted.app, limits, 30).await;
    let mut headers = json_headers(with_secret(&secret));
    headers.push(("if-match".to_owned(), etag));
    let text = linked("slow").to_string();
    let (first, rest) = text.split_at(10);
    let put = head("PUT", LINKED, &expecting(headers), text.len());
    let mut held = Vec::new();
    for _ in 0..2 {
        let mut stream = asked_for_the_body(address, &put).await;
        stream.write_all(first.as_bytes()).await.unwrap();
        held.push(stream);
    }
    // Two of the four places are left for strangers, whose half logins go for one another.
    let login = head("POST", LOGIN, &json_headers(csrf_headers()), 100);
    let mut logins = Vec::new();
    for _ in 0..8 {
        logins.push(sends(address, &format!("{login}{{")).await);
    }
    for stream in logins {
        let (status, answered) = answer(stream).await;
        assert!([429, 503].contains(&status), "{answered}");
    }
    // The last of them waited for longer than a JSON document may. The one place of the owner is free all the time.
    let own = hosted.alice.read_headers();
    let (status, answered) = get(address, ACCOUNT, &own).await;
    assert_eq!(status, 200, "{answered}");
    let mut last = held.pop().unwrap();
    last.write_all(rest.as_bytes()).await.unwrap();
    let (status, answered) = answer(last).await;
    assert_eq!(status, 200, "{answered}");
    // The other one is only late: somebody was faster.
    let mut first = held.pop().unwrap();
    first.write_all(rest.as_bytes()).await.unwrap();
    let (status, answered) = answer(first).await;
    assert_eq!(status, 412, "{answered}");
    assert_eq!(hosted.first_file(garden).await, "slow");
}

/// Sends `head`, which has to expect it, and waits until the server asks for the body: the request has its place by then.
async fn asked_for_the_body(address: SocketAddr, head: &str) -> TcpStream {
    let mut stream = sends(address, head).await;
    let mut said = [0; 25];
    let read = tokio::time::timeout(LIMIT, stream.read_exact(&mut said)).await;
    let _length = read.unwrap().unwrap();
    assert_eq!(&said, b"HTTP/1.1 100 Continue\r\n\r\n");
    stream
}

fn expecting(headers: Vec<(String, String)>) -> Vec<(String, String)> {
    let expect = ("expect".to_owned(), "100-continue".to_owned());
    [headers, vec![expect]].concat()
}

/// Whoever got hold of a token with few rights sends half requests with it, and more whenever one ends. The owner can still withdraw it.
#[tokio::test]
async fn a_token_with_few_rights_does_not_lock_its_owner_out() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::User);
    let token = app.token_for(alice.session.user.id, "ci", &["sites:write"], None);
    let limits = RequestLimits::default();
    let most = limits.per_account;
    let bodies = BodyPace {
        grace: NEVER,
        ..limits.bodies
    };
    let limits = RequestLimits { bodies, ..limits };
    let address = listen(&app, limits, 200).await;
    let half = head(
        "PUT",
        "/api/v1/sites/example.org/x",
        &expecting(json_headers(vec![bearer(&token)])),
        1000,
    );
    let mut held = Vec::new();
    for _ in 0..most {
        let mut stream = asked_for_the_body(address, &half).await;
        stream.write_all(b"{").await.unwrap();
        held.push(stream);
    }
    let withdraw = head(
        "DELETE",
        "/api/v1/tokens/ci?dry_run=true",
        &alice.write_headers(),
        0,
    );
    for _ in 0..10 {
        held.push(asked_for_the_body(address, &half).await);
        let (status, text) = answer(sends(address, &withdraw).await).await;
        assert_eq!(status, 200, "{text}");
    }
    let (status, text) = answer(held.remove(0)).await;
    assert_eq!(status, 429, "{text}");
    assert!(text.contains("needed the place"), "{text}");
}

/// One account cannot take the places of the others, and what the server is at does not go for another request.
#[tokio::test]
async fn an_account_has_so_many_requests_at_once() {
    let hosted = Hosted::new().await;
    let garden = crate::hosted::GARDEN;
    hosted.create(garden).await;
    let version = hosted.start(garden).await;
    let address = listen(&hosted.app, requests(NEVER), 12).await;
    let mut uploads = Vec::new();
    for name in ["a", "b"] {
        let path = format!("{version}/files/{name}.html");
        let upload = head("PUT", &path, &expecting(hosted.alice.write_headers()), 4);
        uploads.push(asked_for_the_body(address, &upload).await);
    }
    let (status, text) = get(address, ACCOUNT, &hosted.alice.read_headers()).await;
    assert_eq!(status, 429, "{text}");
    assert!(text.contains("2 requests of this account"), "{text}");
    let others = hosted.bob.read_headers();
    assert_eq!(get(address, ACCOUNT, &others).await.0, 200);
    assert_eq!(get(address, FEATURES, &[]).await.0, 200);
    for mut upload in uploads {
        upload.write_all(b"done").await.unwrap();
        let (status, text) = answer(upload).await;
        assert_eq!(status, 201, "{text}");
    }
    until_counted(address, "stuffcloud_connections_open 1\n").await;
    let own = hosted.alice.read_headers();
    assert_eq!(get(address, ACCOUNT, &own).await.0, 200);
}

/// Whoever got hold of a session sends half requests with it all the time. What the owner sends from another session arrives, also when its body comes in two
/// parts (#547).
#[tokio::test]
async fn a_session_with_many_half_requests_does_not_push_out_the_owner() {
    let hosted = Hosted::new().await;
    let thief = hosted.app.session_for(hosted.alice.session.user.id);
    let limits = RequestLimits {
        per_account: 8,
        accounts: 16,
        ..requests(NEVER)
    };
    let address = listen(&hosted.app, limits, 200).await;
    let text = json!({"visibility": "internal"}).to_string();
    let (first, rest) = text.split_at(5);
    let put = |headers| {
        let path = format!("{}?dry_run=true", crate::hosted::GARDEN);
        head("PUT", &path, &expecting(json_headers(headers)), text.len())
    };
    let (own, stolen) = (
        put(hosted.alice.write_headers()),
        put(thief.write_headers()),
    );
    let mut held = Vec::new();
    for _ in 0..8 {
        held.push(asked_for_the_body(address, &stolen).await);
    }
    for _ in 0..3 {
        let mut stream = asked_for_the_body(address, &own).await;
        stream.write_all(first.as_bytes()).await.unwrap();
        for _ in 0..12 {
            held.push(asked_for_the_body(address, &stolen).await);
        }
        stream.write_all(rest.as_bytes()).await.unwrap();
        let (status, text) = answer(stream).await;
        assert_eq!(status, 200, "{text}");
    }
}

/// What each route of the API says to an account that has all its places, here none at all: those that sign out or withdraw something find one that is kept
/// for them, and the ways in take one of strangers, whatever cookie comes along (#547). Not one route more.
#[tokio::test]
async fn only_what_ends_something_and_the_ways_in_have_a_place_beyond_those_of_the_account() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::Admin);
    let limits = RequestLimits {
        per_account: 0,
        ..requests(NEVER)
    };
    let state = app.state.clone().with_request_limits(limits);
    let mut admitted = Vec::new();
    let mut others = 0;
    for declared in stuffcloud_app::server::endpoints(state.clone())
        .into_parts()
        .1
    {
        // The health check has places of its own, and whoever has an edit link or the key of a site has no account: a session is nothing there.
        let of_nobody = declared.path == "/api/v1/edit-link/text"
            || declared.requirement == stuffcloud_core::policy::Requirement::SiteKey;
        if !declared.path.starts_with("/api/") || of_nobody {
            continue;
        }
        let path = declared
            .path
            .replace("{domain}", "example.org")
            .replace(['{', '}'], "");
        // A login that ended with the request before is of no use here.
        let caller = app.session_for(alice.session.user.id);
        let mut built = axum::http::Request::builder()
            .method(declared.method.clone())
            .uri(&path);
        for (name, value) in caller.write_headers() {
            built = built.header(name, value);
        }
        let request = built.body(axum::body::Body::empty()).unwrap();
        let answer = tower::ServiceExt::oneshot(router(state.clone()), request)
            .await
            .unwrap();
        let body = axum::body::to_bytes(answer.into_body(), 1 << 20)
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&body);
        if text.contains("0 requests of this account are running") {
            others += 1;
        } else {
            admitted.push(format!("{} {}", declared.method, declared.path));
        }
    }
    admitted.sort();
    assert_eq!(admitted, ADMITTED);
    assert!(others > 100, "{others}");
}

const ADMITTED: [&str; 17] = [
    "DELETE /api/v1/account/sessions/{id}",
    "DELETE /api/v1/admin/users/{login}/sessions",
    "DELETE /api/v1/auth/session",
    "DELETE /api/v1/auth/sessions",
    "DELETE /api/v1/sites/{domain}/{name}/text/edit-link",
    "DELETE /api/v1/tokens",
    "DELETE /api/v1/tokens/{name}",
    "POST /api/v1/auth/login",
    "POST /api/v1/auth/login/second-factor",
    "POST /api/v1/auth/oidc",
    "POST /api/v1/auth/oidc/account",
    "POST /api/v1/auth/oidc/options",
    "POST /api/v1/auth/passkey",
    "POST /api/v1/auth/passkey/options",
    "POST /api/v1/auth/password-reset",
    "POST /api/v1/auth/password-reset/request",
    "POST /api/v1/auth/register",
];

/// The owner logs in again in the same browser while somebody keeps all places of the account busy with the stolen session: the browser sends its cookie
/// along, and the login does not count for it. It ends none of the requests of the account either.
#[tokio::test]
async fn a_login_with_the_cookie_of_a_full_account_is_that_of_a_stranger() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::User);
    let address = listen(&app, requests(NEVER), 200).await;
    let token = json!({"scopes": ["sites:read"], "expires_at": null}).to_string();
    let half = head(
        "PUT",
        "/api/v1/tokens/ci?dry_run=true",
        &expecting(json_headers(alice.write_headers())),
        token.len(),
    );
    let flood = [
        asked_for_the_body(address, &half).await,
        asked_for_the_body(address, &half).await,
    ];
    let text = json!({"login": "alice", "password": "not the one"}).to_string();
    let login = head(
        "POST",
        "/api/v1/auth/login",
        &json_headers(alice.write_headers()),
        text.len(),
    );
    let (status, said) = answer(sends(address, &format!("{login}{text}")).await).await;
    assert_eq!(status, 401, "{said}");
    for mut stream in flood {
        stream.write_all(token.as_bytes()).await.unwrap();
        let (status, said) = answer(stream).await;
        assert_eq!(status, 200, "{said}");
    }
}
