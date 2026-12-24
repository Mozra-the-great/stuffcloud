//! Tests of the connection to the provider against servers on this machine, with TLS and without.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use rcgen::generate_simple_self_signed;
use rustls::ServerConfig;
use rustls::crypto::{CryptoProvider, KeyProvider, ring};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::sign::SigningKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use super::*;

const SHORT: Duration = Duration::from_millis(300);
const LONG: Duration = Duration::from_secs(20);
const OK: &str = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}";

/// The part of a server that shows a certificate.
#[derive(Debug)]
struct WithKey;

impl KeyProvider for WithKey {
    fn load_private_key(
        &self,
        key: PrivateKeyDer<'static>,
    ) -> Result<Arc<dyn SigningKey>, rustls::Error> {
        ring::sign::any_supported_type(&key)
    }
}

/// A server that sends `answer` to every request, or nothing at all.
struct Server {
    origin: Origin,
    requests: Arc<Mutex<Vec<String>>>,
    connections: Arc<AtomicUsize>,
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    answer: Option<Vec<u8>>,
    requests: &Mutex<Vec<String>>,
) {
    let mut text = Vec::new();
    let mut buffer = [0; 1024];
    loop {
        let read = stream.read(&mut buffer).await.unwrap_or(0);
        if read == 0 {
            return;
        }
        text.extend_from_slice(&buffer[..read]);
        let seen = String::from_utf8(text.clone()).unwrap();
        if let Some((head, body)) = seen.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .map_or(0, |length| length.parse().unwrap());
            if body.len() == length {
                requests.lock().unwrap().push(seen);
                break;
            }
        }
    }
    let Some(answer) = answer else {
        return std::future::pending().await;
    };
    let _gone = stream.write_all(&answer).await;
    let _gone = stream.shutdown().await;
}

impl Server {
    async fn start(answer: Option<Vec<u8>>, tls: Option<TlsAcceptor>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let scheme = if tls.is_some() { "https" } else { "http" };
        let port = listener.local_addr().unwrap().port();
        let server = Self {
            origin: Origin::parse(format!("{scheme}://localhost:{port}").as_bytes()).unwrap(),
            requests: Arc::default(),
            connections: Arc::default(),
        };
        let (requests, connections) = (
            Arc::clone(&server.requests),
            Arc::clone(&server.connections),
        );
        let _task = tokio::spawn(async move {
            while let Ok((stream, _peer)) = listener.accept().await {
                let _before = connections.fetch_add(1, Ordering::SeqCst);
                let (answer, tls, requests) = (answer.clone(), tls.clone(), Arc::clone(&requests));
                let _connection = tokio::spawn(async move {
                    match tls {
                        None => serve(stream, answer, &requests).await,
                        Some(tls) => {
                            if let Ok(stream) = tls.accept(stream).await {
                                serve(stream, answer, &requests).await;
                            }
                        }
                    }
                });
            }
        });
        server
    }

    async fn plain(answer: &str) -> Self {
        Self::start(Some(answer.as_bytes().to_vec()), None).await
    }

    /// Waits until there were `number` connections.
    async fn connected(&self, number: usize) {
        while self.connections.load(Ordering::SeqCst) < number {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.origin)
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

fn pki(name: &str) -> (TlsAcceptor, CertificateDer<'static>) {
    let certified = generate_simple_self_signed(vec![name.to_owned()]).unwrap();
    let certificate = certified.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(certified.signing_key.serialize_der());
    let parts = CryptoProvider {
        key_provider: &WithKey,
        ..provider()
    };
    let config = ServerConfig::builder_with_provider(Arc::new(parts))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], PrivateKeyDer::Pkcs8(key))
        .unwrap();
    (TlsAcceptor::from(Arc::new(config)), certificate)
}

fn client() -> ProviderClient {
    ProviderClient::with_limits(LONG, Vec::new())
}

fn code_exchange(authorization: Option<&str>) -> TokenRequest {
    TokenRequest {
        authorization: authorization.map(|text| Secret::new(text.to_owned())),
        body: Secret::new("grant_type=authorization_code&code=c".to_owned()),
    }
}

#[test]
fn the_numbers_of_the_design() {
    assert_eq!(TIMEOUT, Duration::from_secs(6));
    assert_eq!(AT_ONCE, 4);
    assert_eq!(ProviderClient::default().timeout, TIMEOUT);
    assert_eq!(MAX_HEAD, 32_768);
}

#[test]
fn every_error_has_its_name() {
    for (error, code) in [
        (CallError::Connect, "provider_connect"),
        (CallError::NotLocal, "provider_not_local"),
        (CallError::Tls, "provider_tls"),
        (CallError::Timeout, "provider_timeout"),
        (CallError::Http, "provider_http"),
        (CallError::TooLarge, "provider_too_large"),
        (CallError::Status(299), "provider_status"),
        (CallError::Status(300), "provider_redirect"),
        (CallError::Status(399), "provider_redirect"),
        (CallError::Status(400), "provider_status"),
    ] {
        assert_eq!(error.code(), code);
        assert_eq!(error.to_string(), code);
    }
}

#[test]
fn a_request_names_the_path_only() {
    let origin = "https://id.example.com";
    for (address, path) in [
        ("https://id.example.com/a/b?c=d", "/a/b?c=d"),
        ("https://id.example.com", "/"),
        ("https://other.example.com/a", "/"),
    ] {
        assert_eq!(target(address, origin), path);
    }
}

#[tokio::test]
async fn a_document_is_read_with_one_plain_request() {
    let server = Server::plain(OK).await;
    let answer = client()
        .get(&server.origin, &server.at("/a/b?c=d"), 2)
        .await
        .unwrap();
    assert_eq!(answer.as_slice(), b"{}");
    let host = server.origin.to_string().replace("http://", "");
    assert_eq!(
        server.requests(),
        [format!(
            "GET /a/b?c=d HTTP/1.1\r\nhost: {host}\r\nuser-agent: stuffcloud\r\naccept: application/json\r\nconnection: close\r\n\r\n"
        )]
    );
}

#[tokio::test]
async fn a_code_is_sent_as_a_form() {
    let server = Server::plain("HTTP/1.1 400 Bad Request\r\ncontent-length: 1\r\n\r\nx").await;
    let address = server.at("/token/");
    for authorization in [Some("Basic abc"), None] {
        let answer = client()
            .exchange_code(&server.origin, &address, &code_exchange(authorization), 1)
            .await
            .unwrap();
        // A refusal is an answer; its text stays out of debug output.
        assert_eq!(answer.status, StatusCode::BAD_REQUEST);
        assert_eq!(answer.body.as_slice(), b"x");
        assert_eq!(format!("{answer:?}"), "Answer { status: 400, .. }");
    }
    let requests = server.requests();
    for request in &requests {
        assert!(request.starts_with("POST /token/ HTTP/1.1\r\n"));
        assert!(request.contains("\r\ncontent-type: application/x-www-form-urlencoded\r\n"));
        assert!(request.ends_with("\r\n\r\ngrant_type=authorization_code&code=c"));
    }
    assert!(requests[0].contains("\r\nauthorization: Basic abc\r\n"));
    assert!(!requests[1].contains("authorization:"));
}

#[test]
fn a_secret_in_a_header_is_not_shown() {
    let value = sensitive(&Secret::new("Basic abc".to_owned())).unwrap();
    assert_eq!(format!("{value:?}"), "Sensitive");
    let broken = sensitive(&Secret::new("a\nb".to_owned()));
    assert_eq!(broken, Err(CallError::Http));
}

#[tokio::test]
async fn only_an_answer_with_200_is_a_document() {
    for (status, error) in [
        ("201 Created", CallError::Status(201)),
        ("302 Found\r\nlocation: /elsewhere", CallError::Status(302)),
        ("404 Not Found", CallError::Status(404)),
        ("503 Busy", CallError::Status(503)),
    ] {
        let server =
            Server::plain(&format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\n\r\n")).await;
        let result = client().get(&server.origin, &server.at("/a"), 10).await;
        assert_eq!(result.unwrap_err(), error);
        assert_eq!(server.requests().len(), 1, "a redirect was followed");
    }
}

#[tokio::test]
async fn an_answer_is_read_up_to_its_limit() {
    let announced = "HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\n12345";
    let chunked =
        "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n3\r\n123\r\n2\r\n45\r\n0\r\n\r\n";
    let until_the_end = "HTTP/1.1 200 OK\r\n\r\n12345";
    for answer in [announced, chunked, until_the_end] {
        let server = Server::plain(answer).await;
        let read = async |limit| client().get(&server.origin, &server.at("/a"), limit).await;
        assert_eq!(read(5).await.unwrap().as_slice(), b"12345");
        assert_eq!(read(4).await.unwrap_err(), CallError::TooLarge);
    }
}

#[tokio::test]
async fn what_is_no_http_is_an_error() {
    let long_head = format!(
        "HTTP/1.1 200 OK\r\nx: {}\r\ncontent-length: 2\r\n\r\n{{}}",
        "a".repeat(4 * MAX_HEAD)
    );
    for answer in [
        "",
        "hello\r\n\r\n",
        "HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\n1",
        &long_head,
    ] {
        let server = Server::plain(answer).await;
        let result = client().get(&server.origin, &server.at("/a"), 10).await;
        assert_eq!(result.unwrap_err(), CallError::Http);
    }
}

#[tokio::test]
async fn nobody_there_is_an_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let origin = Origin::parse(format!("http://localhost:{port}").as_bytes()).unwrap();
    let result = client().get(&origin, &format!("{origin}/a"), 10).await;
    assert_eq!(result.unwrap_err(), CallError::Connect);
}

/// #448: without encryption only this machine is asked, whatever a name resolves to. `0.0.0.0` stands in for
/// such a name: it is no loopback address, and yet a connection to it would reach the server here.
#[tokio::test]
async fn http_goes_to_no_other_machine() {
    let server = Server::plain(OK).await;
    let port = server.origin.port();
    let ask = async |host: &str| {
        let origin = Origin::parse(format!("http://{host}:{port}").as_bytes()).unwrap();
        client().get(&origin, &format!("{origin}/a"), 10).await
    };
    assert_eq!(ask("0.0.0.0").await.unwrap_err(), CallError::NotLocal);
    assert_eq!(server.connections.load(Ordering::SeqCst), 0);
    for host in ["localhost", "127.0.0.1"] {
        assert!(ask(host).await.is_ok(), "{host}");
    }
    assert_eq!(server.connections.load(Ordering::SeqCst), 2);
}

/// Four at a time; the others wait for their turn, and one that is given up makes room.
#[tokio::test]
async fn a_silent_provider_holds_few_connections() {
    let server = Server::start(None, None).await;
    let client = ProviderClient::with_limits(LONG, Vec::new());
    let address = server.at("/a");
    let call = || client.get(&server.origin, &address, 10);
    let six = async { tokio::join!(call(), call(), call(), call(), call(), call()) };
    tokio::select! {
        _answers = six => panic!("the server never answers"),
        () = async {
            server.connected(AT_ONCE).await;
            // Time enough for one more, if there were a turn for it.
            tokio::time::sleep(SHORT).await;
        } => {}
    }
    assert_eq!(server.connections.load(Ordering::SeqCst), AT_ONCE);
    // The turns are free again.
    tokio::select! {
        _answer = call() => panic!("the server never answers"),
        () = server.connected(AT_ONCE + 1) => {}
    }
}

/// The time for a request is over at some point, and the wait for a turn counts.
#[tokio::test]
async fn a_silent_provider_holds_nobody_for_long() {
    let server = Server::start(None, None).await;
    let client = ProviderClient::with_limits(SHORT, Vec::new());
    let address = server.at("/a");
    let call = || client.get(&server.origin, &address, 10);
    assert_eq!(call().await.unwrap_err(), CallError::Timeout);
    let before = server.connections.load(Ordering::SeqCst);
    let turns = client.turns.acquire_many(4).await.unwrap();
    assert_eq!(client.turns.available_permits(), 0);
    assert_eq!(call().await.unwrap_err(), CallError::Timeout);
    assert_eq!(server.connections.load(Ordering::SeqCst), before);
    drop(turns);
}

#[tokio::test]
async fn a_trusted_certificate_for_the_host_is_needed() {
    let (tls, root) = pki("localhost");
    let server = Server::start(Some(OK.as_bytes().to_vec()), Some(tls)).await;
    let address = server.at("/a");
    let trusting = ProviderClient::with_limits(LONG, vec![root]);
    for _again in 0..2 {
        let answer = trusting.get(&server.origin, &address, 10).await.unwrap();
        assert_eq!(answer.as_slice(), b"{}");
    }
    assert_eq!(server.requests().len(), 2);
    let result = client().get(&server.origin, &address, 10).await;
    assert_eq!(result.unwrap_err(), CallError::Tls, "nobody vouches for it");

    let (tls, root) = pki("other.example.com");
    let other = Server::start(Some(OK.as_bytes().to_vec()), Some(tls)).await;
    let trusting = ProviderClient::with_limits(LONG, vec![root]);
    let result = trusting.get(&other.origin, &other.at("/a"), 10).await;
    assert_eq!(
        result.unwrap_err(),
        CallError::Tls,
        "it is for another host"
    );
    assert_eq!(other.requests(), [""; 0]);
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn the_client_has_no_certificate_of_its_own() {
    let key = PrivatePkcs8KeyDer::from(vec![1, 2, 3]);
    let error = provider()
        .key_provider
        .load_private_key(PrivateKeyDer::Pkcs8(key))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "unexpected error: this connection has no client certificate"
    );
    let mut bytes = [0; 32];
    provider().secure_random.fill(&mut bytes).unwrap();
    assert_ne!(bytes, [0; 32]);
}
