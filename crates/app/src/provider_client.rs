//! The connection to the OpenID provider (A-06, ADR 0043): the only requests the app sends out besides
//! mail.
//!
//! - It goes to the origin it is given (that of the configured issuer) and nowhere else: no redirect is
//!   followed, no proxy asked, and every request has a connection of its own.
//! - `https` with the roots of the system; `http` only for a provider on this machine:
//!   `stuffcloud_core::oidc::ProviderUrl` has checked the name, and here every address the name stands for has to be
//!   a loopback one, because a resolver may ask the DNS for `id.localhost` (#448).
//! - A request ends after [`TIMEOUT`], waiting for its turn included, at most [`AT_ONCE`] run at the same
//!   time, and an answer longer than the caller allows is not read to its end.
//! - An error is one of a few names. What the provider said is never part of it.

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::http::header::{ACCEPT, AUTHORIZATION, CONNECTION, CONTENT_TYPE, HOST, USER_AGENT};
use axum::http::{HeaderValue, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use stuffcloud_core::csrf::{Origin, Scheme};
use stuffcloud_core::secret::Secret;
use stuffcloud_oidc::TokenRequest;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{OnceCell, Semaphore};
use tokio::task::JoinSet;
use tokio_rustls::TlsConnector;
use zeroize::Zeroizing;

use crate::tls_provider::provider;

/// How long a request may take in all. A login needs up to four, which fit in the time limit of a request
/// to this server.
pub const TIMEOUT: Duration = Duration::from_secs(6);

/// How many requests to the provider run at the same time.
pub const AT_ONCE: usize = 4;

/// Most bytes of the head of an answer.
const MAX_HEAD: usize = 32 * 1024;

/// What the provider is told about us.
const AGENT: HeaderValue = HeaderValue::from_static("stuffcloud");

/// Why there is no answer of the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallError {
    /// No connection: the name is unknown, or nobody listens there.
    Connect,
    /// `http`, and the name of the host does not stand for this machine.
    NotLocal,
    /// No secure connection: the certificate is not trusted, or not for this host.
    Tls,
    /// It took longer than [`TIMEOUT`].
    Timeout,
    /// The answer is no HTTP, or the connection broke.
    Http,
    /// The answer is longer than it may be.
    TooLarge,
    /// The answer has another status than 200.
    Status(u16),
}

impl CallError {
    /// The name in the log.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Connect => "provider_connect",
            Self::NotLocal => "provider_not_local",
            Self::Tls => "provider_tls",
            Self::Timeout => "provider_timeout",
            Self::Http => "provider_http",
            Self::TooLarge => "provider_too_large",
            Self::Status(300..=399) => "provider_redirect",
            Self::Status(_) => "provider_status",
        }
    }
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for CallError {}

/// An answer: its status and its body. The body can hold tokens.
pub struct Answer {
    /// The status.
    pub status: StatusCode,
    /// The body, no longer than was allowed.
    pub body: Zeroizing<Vec<u8>>,
}

/// Leaves the body out.
impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answer")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

/// Sends requests to the provider.
#[derive(Debug)]
pub struct ProviderClient {
    timeout: Duration,
    /// Trusted besides the roots of the system.
    extra_roots: Vec<CertificateDer<'static>>,
    tls: OnceCell<Arc<ClientConfig>>,
    turns: Semaphore,
}

impl Default for ProviderClient {
    fn default() -> Self {
        Self::with_limits(TIMEOUT, Vec::new())
    }
}

/// The path of an address of `origin`, as a request names it.
fn target<'a>(address: &'a str, origin: &str) -> &'a str {
    address
        .strip_prefix(origin)
        .filter(|path| !path.is_empty())
        .unwrap_or("/")
}

/// The roots of the system and `extra`.
fn tls_config(extra: Vec<CertificateDer<'static>>) -> Result<ClientConfig, CallError> {
    let mut roots = RootCertStore::empty();
    // One that cannot be read is left out; without any no certificate is trusted, and the call fails.
    let (_added, _ignored) =
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    let (_added, _ignored) = roots.add_parsable_certificates(extra);
    Ok(ClientConfig::builder_with_provider(Arc::new(provider()))
        .with_safe_default_protocol_versions()
        .map_err(|_unsupported| CallError::Tls)?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

/// Sends one request over a connection and reads the answer. The connection ends with it.
async fn exchange<S>(
    stream: S,
    request: Request<Full<Bytes>>,
    limit: usize,
) -> Result<Answer, CallError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, connection) = http1::Builder::new()
        .max_buf_size(MAX_HEAD)
        .handshake::<_, Full<Bytes>>(TokioIo::new(stream))
        .await
        .map_err(|_broken| CallError::Http)?;
    // Dropping the set stops the connection, also when this future is dropped by the time limit.
    let mut driver = JoinSet::new();
    let _handle = driver.spawn(connection);
    let response: Response<Incoming> = sender
        .send_request(request)
        .await
        .map_err(|_broken| CallError::Http)?;
    let status = response.status();
    let body = Limited::new(response.into_body(), limit)
        .collect()
        .await
        .map_err(|error| {
            if error.is::<LengthLimitError>() {
                CallError::TooLarge
            } else {
                CallError::Http
            }
        })?;
    Ok(Answer {
        status,
        body: Zeroizing::new(body.to_bytes().to_vec()),
    })
}

/// Host and port of `origin`.
fn authority(origin: &Origin) -> String {
    format!("{}:{}", origin.host(), origin.port())
}

/// Connects to `origin` without encryption: only to an address of this machine, whatever its name resolves
/// to.
async fn connect_here(origin: &Origin) -> Result<TcpStream, CallError> {
    let found = tokio::net::lookup_host(authority(origin))
        .await
        .map_err(|_unknown| CallError::Connect)?;
    let here: Vec<SocketAddr> = found.filter(|address| address.ip().is_loopback()).collect();
    if here.is_empty() {
        return Err(CallError::NotLocal);
    }
    TcpStream::connect(here.as_slice())
        .await
        .map_err(|_unreachable| CallError::Connect)
}

/// A request to `path` of `origin` with what every one has.
fn request(
    method: Method,
    origin: &Origin,
    path: &str,
    body: Bytes,
) -> Result<Request<Full<Bytes>>, CallError> {
    let origin = origin.to_string();
    let host = origin.split_once("://").map_or("", |(_scheme, host)| host);
    Request::builder()
        .method(method)
        .uri(path)
        .header(HOST, host)
        .header(USER_AGENT, AGENT)
        .header(ACCEPT, HeaderValue::from_static("application/json"))
        .header(CONNECTION, HeaderValue::from_static("close"))
        .body(Full::new(body))
        .map_err(|_invalid| CallError::Http)
}

impl ProviderClient {
    /// A client that gives up after `timeout` and also trusts the certificates `extra_roots`: for tests.
    #[must_use]
    pub fn with_limits(timeout: Duration, extra_roots: Vec<CertificateDer<'static>>) -> Self {
        Self {
            timeout,
            extra_roots,
            tls: OnceCell::new(),
            turns: Semaphore::new(AT_ONCE),
        }
    }

    /// The TLS set-up, made at the first use: reading the roots takes a while.
    async fn tls(&self) -> Result<TlsConnector, CallError> {
        let config = self
            .tls
            .get_or_try_init(|| async {
                let extra = self.extra_roots.clone();
                tokio::task::spawn_blocking(move || tls_config(extra).map(Arc::new))
                    .await
                    .map_err(|_panicked| CallError::Tls)?
            })
            .await?;
        Ok(TlsConnector::from(Arc::clone(config)))
    }

    async fn send(
        &self,
        origin: &Origin,
        request: Request<Full<Bytes>>,
        limit: usize,
    ) -> Result<Answer, CallError> {
        let _turn = self
            .turns
            .acquire()
            .await
            .map_err(|_closed| CallError::Timeout)?;
        if origin.scheme() == Scheme::Http {
            let stream = connect_here(origin).await?;
            return exchange(stream, request, limit).await;
        }
        let stream = TcpStream::connect(authority(origin))
            .await
            .map_err(|_unreachable| CallError::Connect)?;
        let name = origin
            .host()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let name = ServerName::try_from(name).map_err(|_invalid| CallError::Tls)?;
        let stream = self
            .tls()
            .await?
            .connect(name, stream)
            .await
            .map_err(|_refused| CallError::Tls)?;
        exchange(stream, request, limit).await
    }

    async fn call(
        &self,
        origin: &Origin,
        request: Request<Full<Bytes>>,
        limit: usize,
    ) -> Result<Answer, CallError> {
        tokio::time::timeout(self.timeout, self.send(origin, request, limit))
            .await
            .unwrap_or(Err(CallError::Timeout))
    }

    /// Reads the document at `address`, an address of `origin`.
    ///
    /// # Errors
    ///
    /// [`CallError`]; every status but 200 is one.
    pub async fn get(
        &self,
        origin: &Origin,
        address: &str,
        limit: usize,
    ) -> Result<Zeroizing<Vec<u8>>, CallError> {
        let path = target(address, &origin.to_string()).to_owned();
        let request = request(Method::GET, origin, &path, Bytes::new())?;
        let answer = self.call(origin, request, limit).await?;
        if answer.status == StatusCode::OK {
            Ok(answer.body)
        } else {
            Err(CallError::Status(answer.status.as_u16()))
        }
    }

    /// Sends the exchange of a code to `address`, an address of `origin`.
    ///
    /// # Errors
    ///
    /// [`CallError`], but not for a status: the body of a refusal says why.
    pub async fn exchange_code(
        &self,
        origin: &Origin,
        address: &str,
        exchange: &TokenRequest,
        limit: usize,
    ) -> Result<Answer, CallError> {
        let path = target(address, &origin.to_string()).to_owned();
        let body = Bytes::copy_from_slice(exchange.body.expose().as_bytes());
        let mut request = request(Method::POST, origin, &path, body)?;
        let form = HeaderValue::from_static("application/x-www-form-urlencoded");
        let _previous = request.headers_mut().insert(CONTENT_TYPE, form);
        if let Some(authorization) = &exchange.authorization {
            let value = sensitive(authorization)?;
            let _previous = request.headers_mut().insert(AUTHORIZATION, value);
        }
        self.call(origin, request, limit).await
    }
}

/// A header value that is left out of debug output.
fn sensitive(secret: &Secret) -> Result<HeaderValue, CallError> {
    let mut value = HeaderValue::from_str(secret.expose()).map_err(|_invalid| CallError::Http)?;
    value.set_sensitive(true);
    Ok(value)
}

#[cfg(test)]
#[path = "provider_client_tests.rs"]
mod tests;
