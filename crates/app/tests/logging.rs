//! Log redaction (acceptance criterion of A-01, SPEC 11): requests that carry tokens,
//! cookies, forwarded client addresses and secrets in the query string go through a real
//! TCP server, and none of it appears in the log, while the access lines are there (and the
//! warning about an unlisted reverse proxy, which names no address). API tokens (A-08): a
//! valid one, an unknown one and a secret the API just issued never appear either.
//!
//! A test binary of its own: it installs the process-wide subscriber, which a thread-local
//! one in the shared integration binary cannot replace reliably (tests run on many threads
//! and `tracing` caches per call site whether anyone listens).

#![expect(
    clippy::unwrap_used,
    reason = "test code: a panic is a failed test, and the helpers outside #[test] functions are test code too"
)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use stuffcloud_app::access::AccessPolicy;
use stuffcloud_app::config::{Limits, LogLevel, MapEnvironment};
use stuffcloud_app::connections::{ConnectionLimits, Connections, serve};
use stuffcloud_app::secrets::{KEY_VARIABLE, Stored, Vault, log_problems};
use stuffcloud_app::server::router;
use stuffcloud_app::state::{AppState, SystemClock};
use stuffcloud_app::telemetry::targets;
use stuffcloud_core::api_token::{ApiSecret, secret_from};
use stuffcloud_core::policy::{Access, Decision, Hold, Subject};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_db::{Database, Preconditions, TokenFields, WriteContext};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::{Layer, Registry, fmt};

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'w> MakeWriter<'w> for Buffer {
    type Writer = Self;

    fn make_writer(&'w self) -> Self::Writer {
        self.clone()
    }
}

impl Buffer {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

/// Lets the write through, so the request reaches validation (and its error paths).
#[derive(Debug)]
struct AllowAll;

impl AccessPolicy for AllowAll {
    fn decide(
        &self,
        _subject: &Subject<'_>,
        _access: Access,
        _lacks_second_factor: Hold,
    ) -> Decision {
        Decision::Allow
    }
}

fn raw_http(address: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer).unwrap();
    String::from_utf8_lossy(&answer).into_owned()
}

const TOKEN: &str = "stc_live_7f3a9b2c4d5e6f708192a3b4c5d6e7f8";
const COOKIE: &str = "session-cookie-value-0c1d2e3f";
const FORWARDED: &str = "203.0.113.77";
const QUERY_SECRET: &str = "query-secret-5a6b7c8d";
const SECRET_VALUE: &str = "smtp-canary-1b2c3d4e";
const FOREIGN_HOST: &str = "mail.attacker.test";
const CSRF: &str = "c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5";
const LOGIN_BODY: &str = r#"{"login":"nobody","password":"a wrong passphrase"}"#;

/// A real API token of a service account, so its requests get past authentication into
/// validation.
fn api_token(db: &Database) -> ApiSecret {
    let secret: ApiSecret = secret_from([
        0x3c, 0x91, 0x0e, 0x5f, 0xa2, 0x47, 0xd8, 0x1b, 0x66, 0xc3, 0x2a, 0x9d, 0x70, 0xe4, 0x15,
        0xb8, 0x4f, 0x02, 0xdb, 0x87, 0x39, 0xae, 0x51, 0xf6, 0x0c, 0x7b, 0xe9, 0x24, 0x93, 0x5d,
        0xc0, 0x18,
    ]);
    let robot = db
        .create_user("robot", UserKind::Service, Role::Admin, None, 1)
        .unwrap();
    let _ = db
        .put_token(
            robot.id,
            "ci",
            &TokenFields {
                scopes: Scopes::parse(["admin:settings:write", "tokens:write"]).unwrap(),
                expires_at: None,
                issued_by: None,
            },
            &stuffcloud_app::tokens::issued(&secret),
            &Preconditions::default(),
            &WriteContext {
                now: 1,
                actor: None,
                dry_run: false,
            },
        )
        .unwrap();
    secret
}

/// The app on `db`, letting every request through.
fn app_state(db: Arc<Database>) -> AppState {
    AppState::new(
        db,
        Arc::new(AllowAll),
        Arc::new(SystemClock),
        Limits::default(),
        stuffcloud_app::auth::AuthSettings {
            app_origin: stuffcloud_core::csrf::Origin::parse(b"https://app.example.com").unwrap(),
            timeouts: stuffcloud_core::session::Timeouts::default(),
            max_sessions: 10,
        },
        stuffcloud_app::accounts::Accounts::new(
            stuffcloud_app::password::Passwords::new(
                stuffcloud_app::password::Argon2Settings::CHEAPEST,
                stuffcloud_core::account::PasswordPolicy::default(),
                stuffcloud_app::password::Blocklist::default(),
                2,
            )
            .unwrap(),
            stuffcloud_core::client_ip::ProxyList::default(),
        ),
        stuffcloud_app::mail::Mailer::disabled(),
    )
    .with_vault(vault())
}

/// What the start logs when the key file has only the key and no id; returns that text.
fn lose_the_key(db: &Database) -> String {
    let stored = db.secrets().unwrap();
    assert_eq!(stored.len(), 1);
    let key = key_line().split_once(':').unwrap().1.to_owned();
    let broken = Vault::from_env(&MapEnvironment::default().with(KEY_VARIABLE, &key));
    assert_eq!(log_problems(&broken, &Stored::read(db).unwrap()), 2);
    key
}

/// A vault with an artificial key: one byte, 32 times.
fn vault() -> Vault {
    Vault::from_env(&MapEnvironment::default().with(KEY_VARIABLE, &key_line()))
}

fn key_line() -> String {
    stuffcloud_core::keyring::key_line("k1", &[0x51; 32])
        .unwrap()
        .to_string()
}

/// Sends SMTP passwords through the API with the token `valid`: accepted, as a dry run, refused in
/// several ways and with JSON that does not parse; then a rotation and the status (#152).
async fn send_secrets(address: SocketAddr, valid: &str) {
    let group = |password: &str| {
        format!(
            r#"{{"host":"smtp.example.com","port":587,"security":"starttls","username":"u","password":{password},"from":"noreply@example.com","from_name":null}}"#
        )
    };
    let good = group(&format!(r#"{{"value":"{SECRET_VALUE}"}}"#));
    let twice = group(&format!(r#"{{"value":"{SECRET_VALUE}","stored":true}}"#));
    let bare = group(&format!(r#""{SECRET_VALUE}""#));
    let broken = format!(r#"{{"password":{{"value":"{SECRET_VALUE}"#);
    for (method, path, body, status) in [
        ("PUT", "settings/smtp?dry_run=true", good.as_str(), "200"),
        ("PUT", "settings/smtp", &good, "201"),
        ("PUT", "settings/smtp", &twice, "422"),
        ("PUT", "settings/smtp", &bare, "422"),
        ("PUT", "settings/smtp", &broken, "400"),
        ("POST", "admin/secrets/rewrap", "", "200"),
        ("GET", "admin/secrets", "", "200"),
        ("GET", "settings/smtp", "", "200"),
    ] {
        let request = format!(
            "{method} /api/v1/{path} HTTP/1.1\r\nHost: stuff.localhost\r\nAuthorization: Bearer {valid}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let answer = tokio::task::spawn_blocking(move || raw_http(address, &request))
            .await
            .unwrap();
        assert!(
            answer.starts_with(&format!("HTTP/1.1 {status}")),
            "{method} {path}: {answer}"
        );
        assert!(!answer.contains(SECRET_VALUE), "{method} {path}");
    }
}

/// Two audit rows are missing since a line two minutes ago, and the purger says so (#395).
async fn miss_audit_rows(state: &AppState) {
    let log = state.audit_gap_log();
    let earlier = std::time::Instant::now()
        .checked_sub(Duration::from_mins(2))
        .unwrap();
    for held_back in [Some(0), None, None] {
        assert_eq!(log.admit_at(earlier), held_back);
    }
    let period = Duration::from_millis(1);
    let purger = stuffcloud_app::maintenance::spawn_purger(state.clone(), period);
    // Every run sweeps the idle paces first: when the second one has, the first one is over.
    for _run in 0..2 {
        assert!(state.token_paces().admit(9, 0).is_ok());
        // Bounded: a purger that sweeps nothing has to fail here, not to keep the test going (#372).
        tokio::time::timeout(Duration::from_secs(30), async {
            while !state.token_paces().is_empty() {
                tokio::time::sleep(period).await;
            }
        })
        .await
        .unwrap();
    }
    purger.abort();
}

/// Something else than the app changes the SMTP settings in the database `path`. Then the right ones are
/// put back, as a dry run first: that is said once, without the content (#395).
async fn repair(path: &Path, address: SocketAddr, valid: &str, log: &Buffer) {
    let _rows = rusqlite::Connection::open(path)
        .unwrap()
        .execute(
            "UPDATE resources SET body = replace(body, 'smtp.example.com', ?1)",
            [FOREIGN_HOST],
        )
        .unwrap();
    let body = format!(
        r#"{{"host":"smtp.example.com","port":587,"security":"starttls","username":"u","password":{{"value":"{SECRET_VALUE}"}},"from":"noreply@example.com","from_name":null}}"#
    );
    for query in ["?dry_run=true", ""] {
        let request = format!(
            "PUT /api/v1/settings/smtp{query} HTTP/1.1\r\nHost: stuff.localhost\r\nAuthorization: Bearer {valid}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let answer = tokio::task::spawn_blocking(move || raw_http(address, &request))
            .await
            .unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{query}: {answer}");
        let said = log.text().contains("had been changed outside the app");
        assert_eq!(said, query.is_empty(), "a dry run replaces nothing");
    }
}

/// Creates a token through the API with the token `valid`; returns the new secret.
async fn issue_token(address: SocketAddr, valid: &str) -> String {
    let issue = format!(
        "PUT /api/v1/tokens/laptop HTTP/1.1\r\nHost: stuff.localhost\r\nAuthorization: Bearer {valid}\r\nContent-Type: application/json\r\nContent-Length: 31\r\nConnection: close\r\n\r\n{{\"scopes\":[],\"expires_at\":null}}"
    );
    let answer = tokio::task::spawn_blocking(move || raw_http(address, &issue))
        .await
        .unwrap();
    assert!(answer.starts_with("HTTP/1.1 201"), "{answer}");
    let issued = answer
        .split("\"secret\":\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_owned();
    assert!(ApiSecret::parse(issued.as_bytes()).is_ok());
    issued
}

/// The process-wide subscriber and what it writes, as JSON and as text.
fn install_subscriber() -> (Buffer, Buffer) {
    // Both formats of `telemetry`, with its filter, at the most verbose level.
    let json = Buffer::default();
    let text = Buffer::default();
    let subscriber = Registry::default()
        .with(
            fmt::layer()
                .json()
                .with_current_span(false)
                .with_span_list(false)
                .with_writer(json.clone())
                .with_filter(targets(LogLevel::Trace)),
        )
        .with(
            fmt::layer()
                .with_writer(text.clone())
                .with_filter(targets(LogLevel::Trace)),
        );
    tracing::subscriber::set_global_default(subscriber).unwrap();
    (json, text)
}

fn three_connections(state: &AppState) -> Arc<Connections> {
    let limits = ConnectionLimits {
        connections: 3,
        ..ConnectionLimits::default()
    };
    Connections::new(limits, state.metrics())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn logs_contain_no_addresses_tokens_cookies_or_queries() {
    let (json, text) = install_subscriber();
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("log.sqlite3")).unwrap());
    let _ = db.migrate().unwrap();
    let secret = api_token(&db);
    let valid = secret.expose();
    let prefix = secret.visible_prefix();
    let unknown = secret_from([0x42; 32]).expose();
    let secrets_of = Arc::clone(&db);
    let state = app_state(db);
    miss_audit_rows(&state).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let connections = three_connections(&state);
    let server = tokio::spawn(serve(listener, router(state), connections, async move {
        let _ = stopped.await;
    }));
    // They say nothing, so they go when the others come.
    let _silent = [(); 3].map(|()| TcpStream::connect(address).unwrap());

    let requests = [
        format!(
            "GET /api/v1/settings/reserved-names?token={QUERY_SECRET} HTTP/1.1\r\nHost: stuff.localhost\r\nAuthorization: Bearer {TOKEN}\r\nCookie: session={COOKIE}\r\nX-Forwarded-For: {FORWARDED}\r\nX-Real-IP: {FORWARDED}\r\nConnection: close\r\n\r\n"
        ),
        format!(
            "PUT /api/v1/settings/reserved-names HTTP/1.1\r\nHost: stuff.localhost\r\nAuthorization: Bearer {valid}\r\nContent-Type: application/json\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{{\"names\":[\"x\"]}}"
        ),
        format!(
            "GET /api/v1/tokens HTTP/1.1\r\nHost: stuff.localhost\r\nAuthorization: Bearer {unknown}\r\nConnection: close\r\n\r\n"
        ),
        format!(
            "GET /nope/{QUERY_SECRET} HTTP/1.1\r\nHost: stuff.localhost\r\nForwarded: for={FORWARDED}\r\nConnection: close\r\n\r\n"
        ),
        // A login through an unlisted proxy (loopback peer, forwarded address, no list): the
        // warning names no address.
        format!(
            "POST /api/v1/auth/login HTTP/1.1\r\nHost: stuff.localhost\r\nOrigin: https://app.example.com\r\nCookie: __Host-stuffcloud-csrf={CSRF}\r\nX-CSRF-Token: {CSRF}\r\nX-Forwarded-For: {FORWARDED}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{LOGIN_BODY}",
            LOGIN_BODY.len()
        ),
    ];
    for request in requests {
        let answer = tokio::task::spawn_blocking(move || raw_http(address, &request))
            .await
            .unwrap();
        assert!(answer.starts_with("HTTP/1.1 4"), "{answer}");
    }
    // The API issues a token: its secret is in the answer and nowhere in the log.
    let issued = issue_token(address, &valid).await;
    // Secrets (#152), and what the start says when their key is gone or broken.
    send_secrets(address, &valid).await;
    repair(&dir.path().join("log.sqlite3"), address, &valid, &json).await;
    let key = lose_the_key(&secrets_of);
    stop.send(()).unwrap();
    server.await.unwrap();

    assert!(json.text().contains("\"missing\":2"), "the sum of the gap");
    for (format, log) in [("json", json.text()), ("text", text.text())] {
        for expected in [
            "/api/v1/settings/reserved-names",
            "unmatched",
            "STUFFCLOUD_TRUSTED_PROXIES does not list",
            "connection_needed",
            "STUFFCLOUD_SECRETS_KEY: line 1: ",
            "a stored secret is unavailable",
            "First check these settings (for the SMTP password host, port and security)",
            "422",
            "401",
            "201",
            "404",
            "the audit log has a gap",
        ] {
            assert!(log.contains(expected), "{format}, {expected}: {log}");
        }
        assert_eq!(
            log.matches("had been changed outside the app").count(),
            1,
            "{format}: {log}"
        );
        // Probes are named by position, so a failure message never repeats the value itself.
        let forbidden: [&str; 18] = [
            FOREIGN_HOST,
            SECRET_VALUE,
            &key,
            TOKEN,
            COOKIE,
            FORWARDED,
            QUERY_SECRET,
            "127.0.0.1",
            "Bearer",
            "stuff.localhost",
            &valid,
            valid.strip_prefix("sct_").unwrap(),
            &prefix,
            &unknown,
            unknown.strip_prefix("sct_").unwrap(),
            &issued,
            issued.strip_prefix("sct_").unwrap(),
            "sct_",
        ];
        for (index, probe) in forbidden.iter().enumerate() {
            assert!(
                !log.contains(probe),
                "forbidden value #{index} leaked into the {format} log"
            );
        }
    }
}
