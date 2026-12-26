//! What a request gets.
//!
//! | Request | From | Answer |
//! |---|---|---|
//! | `GET /authorize` | Caddy, before each request to a site with a password | 204 with a pass, 401 with the form without one |
//! | `POST /.stuffcloud/unlock` | the form | 303 to `/` with the cookie, 403 after a wrong password, 429 after too many |
//! | `GET /healthz` | the health check, LAN side only; Caddy never passes it on | 204, or 503 when nobody can get in |
//! | anything else | | the page for an unknown address, 404 |
//!
//! The method and the path are compared with these texts as they arrive; the query is ignored. A name that the file of `app`
//! does not have is unknown, and so is an internal site on the side of the internet, before anything else is looked at. When
//! the file cannot be read, nobody gets in.
//!
//! Of a form everything that the head tells is checked before its body is read. Then it needs one of [`FORMS`] places, which it keeps until it
//! is answered, so forms never take the connections that `/authorize` and the health check need.

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use http_body_util::{BodyExt as _, LengthLimitError, Limited};
use hyper::body::{Body, Buf, Bytes};
use hyper::header::{CONTENT_TYPE, COOKIE, HOST, HeaderMap, HeaderName, HeaderValue, ORIGIN};
use hyper::{Method, Request, StatusCode, Uri};
use stuffcloud_core::client_ip::{is_internal, named_client};
use stuffcloud_core::cookie::{Lookup, lookup};
use stuffcloud_core::csrf::{Scheme, check_origin};
use stuffcloud_core::password_form::{is_form, password_of};
use stuffcloud_core::platform_page::UNLOCK_PATH;
use stuffcloud_core::site_address::SiteAddress;
use stuffcloud_core::site_pass::{PASS_COOKIE, PASS_SECONDS, is_valid, issue};
use stuffcloud_edge_db::{EdgeDbError, Protection, Side, find};
use tokio::sync::Semaphore;

use crate::answer::{self, Answer};
use crate::config::Config;
use crate::limits::{Attempts, CAPACITY, Checks, MAX_WAIT, NotChecked};
use crate::logging::TARGET;

/// The longest body. A form has [`stuffcloud_core::password_form::MAX_FORM_BYTES`] at most.
pub const MAX_BODY_BYTES: usize = 4_096;

/// The time for a body. Caddy has all of it before it asks (`request_buffers`).
pub const BODY_TIME: Duration = Duration::from_secs(5);

/// Forms at once, for each side: a quarter of its connections ([`crate::server::LIMITS`]).
pub const FORMS: usize = 32;

/// The time and the bytes for a body that nobody wants. Closing a connection with something unread in it can take the answer away
/// from the other end.
const UNWANTED_TIME: Duration = Duration::from_millis(100);
const UNWANTED_BYTES: usize = 65_536;

/// How often the log says that clients have no address.
const WARNING_MS: u64 = 3_600_000;

const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");
const X_FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");

/// One side of `edge`. The two share nothing but the file of `app`.
#[derive(Debug)]
pub struct Service {
    side: Side,
    directory: PathBuf,
    scheme: Scheme,
    attempts: Attempts,
    checks: Checks,
    forms: Semaphore,
    body_time: Duration,
    /// When the log last said that a client has no address (Unix milliseconds).
    warned: AtomicI64,
    /// Whether the file could be read last time, so the log says it once.
    readable: AtomicBool,
}

/// What a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Authorize,
    Unlock,
    Health,
    Nothing,
}

impl Route {
    fn of(side: Side, method: &Method, target: &Uri) -> Self {
        // `GET http://host/path` names a host of its own; Caddy never sends that.
        if target.authority().is_some() {
            return Self::Nothing;
        }
        match (method.as_str(), target.path()) {
            ("GET", "/authorize") => Self::Authorize,
            ("POST", UNLOCK_PATH) => Self::Unlock,
            ("GET", "/healthz") if side == Side::Lan => Self::Health,
            _ => Self::Nothing,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Authorize => "authorize",
            Self::Unlock => "unlock",
            Self::Health => "health",
            Self::Nothing => "nothing",
        }
    }
}

/// The values of a header.
fn values<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Vec<&'a [u8]> {
    headers
        .get_all(name)
        .iter()
        .map(HeaderValue::as_bytes)
        .collect()
}

/// Unix milliseconds.
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}

/// The whole body, or the status that refuses it.
async fn read<B>(body: B, time: Duration) -> Result<Bytes, StatusCode>
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let whole = Limited::new(body, MAX_BODY_BYTES).collect();
    match tokio::time::timeout(time, whole).await {
        Err(_late) => Err(StatusCode::REQUEST_TIMEOUT),
        Ok(Ok(whole)) => Ok(whole.to_bytes()),
        Ok(Err(error)) if error.is::<LengthLimitError>() => Err(StatusCode::PAYLOAD_TOO_LARGE),
        Ok(Err(_broken)) => Err(StatusCode::BAD_REQUEST),
    }
}

/// Takes what is there of a body that nobody wants.
async fn discard<B: Body>(body: B) {
    let mut body = std::pin::pin!(body);
    let all = async {
        let mut left = UNWANTED_BYTES;
        while let Some(Ok(frame)) = body.frame().await {
            let bytes = frame.data_ref().map_or(0, Buf::remaining);
            let Some(rest) = left.checked_sub(bytes) else {
                return;
            };
            left = rest;
        }
    };
    let _done = tokio::time::timeout(UNWANTED_TIME, all).await;
}

impl Service {
    /// The service of one side.
    #[must_use]
    pub fn new(side: Side, config: &Config) -> Self {
        Self {
            side,
            directory: config.directory.clone(),
            scheme: config.scheme,
            attempts: Attempts::new(CAPACITY),
            checks: Checks::new(config.checks, MAX_WAIT),
            forms: Semaphore::new(FORMS),
            body_time: BODY_TIME,
            warned: AtomicI64::new(0),
            readable: AtomicBool::new(true),
        }
    }

    /// Which side it is, for the log.
    #[must_use]
    pub const fn side_name(&self) -> &'static str {
        match self.side {
            Side::Lan => "lan",
            Side::Internet => "internet",
        }
    }

    /// Answers a request and logs it: what was asked for, the status and the time, nothing that says who or which site.
    pub async fn handle<B>(&self, request: Request<B>) -> Answer
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let started = Instant::now();
        let route = Route::of(self.side, request.method(), request.uri());
        let answer = self.answer(route, request, now_ms()).await;
        let side = self.side_name();
        let status = answer.status().as_u16();
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if route == Route::Unlock {
            tracing::info!(target: TARGET, side, request = route.name(), status, ms, "request");
        } else {
            // One for each file of a site.
            tracing::debug!(target: TARGET, side, request = route.name(), status, ms, "request");
        }
        answer
    }

    async fn answer<B>(&self, route: Route, request: Request<B>, now: i64) -> Answer
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        match route {
            Route::Nothing => answer::unknown(),
            Route::Health => match self.find(String::new()).await {
                Ok(_nothing) => answer::healthy(),
                Err(_unreadable) => answer::unavailable(),
            },
            Route::Authorize => self.authorize(request.headers(), now).await,
            Route::Unlock => {
                let (head, body) = request.into_parts();
                match self.form(&head.headers, body.size_hint().lower()).await {
                    Ok((address, protection)) => {
                        self.unlock(&head.headers, &address, protection, body, now)
                            .await
                    }
                    Err(answer) => {
                        discard(body).await;
                        *answer
                    }
                }
            }
        }
    }

    /// Reads the file once at the start, so the log says at once when it cannot be used. `app` may write it later, so that is no reason
    /// to stop.
    pub async fn look(&self) {
        let _said = self.find(String::new()).await;
    }

    /// Asks the file about a host.
    async fn find(&self, host: String) -> Result<Option<Protection>, ()> {
        let (directory, side) = (self.directory.clone(), self.side);
        let found = tokio::task::spawn_blocking(move || find(&directory, side, &host))
            .await
            .unwrap_or_else(|broken| Err(EdgeDbError::Io(std::io::Error::other(broken))));
        let readable = found.is_ok();
        let before = self.readable.swap(readable, Ordering::Relaxed);
        let side = self.side_name();
        found.map_or_else(
            |error| {
                if before {
                    tracing::error!(target: TARGET, side, %error, "the file of the app cannot be read: nobody gets into a site with a password");
                }
                Err(())
            },
            |protection| {
                if !before {
                    tracing::info!(target: TARGET, side, "the file of the app can be read again");
                }
                Ok(protection)
            },
        )
    }

    /// The site of the request and its protection, or the answer when there is none.
    async fn site(&self, headers: &HeaderMap) -> Result<(SiteAddress, Protection), Box<Answer>> {
        let address = SiteAddress::parse(&values(headers, &HOST));
        // What cannot be a site is looked up too: every unknown name takes the same steps.
        let host = address.as_ref().map(SiteAddress::host).unwrap_or_default();
        match (self.find(host.to_owned()).await, address) {
            (Err(()), _) => Err(answer::unavailable().into()),
            (Ok(Some(protection)), Some(address)) => Ok((address, protection)),
            _ => Err(answer::unknown().into()),
        }
    }

    async fn authorize(&self, headers: &HeaderMap, now: i64) -> Answer {
        let (address, protection) = match self.site(headers).await {
            Ok(found) => found,
            Err(answer) => return *answer,
        };
        // Two of them: one was planted, and nobody can say which.
        let Lookup::Found(cookie) = lookup(values(headers, &COOKIE), PASS_COOKIE.name()) else {
            return answer::ask_password();
        };
        let seconds = now.div_euclid(1000);
        if is_valid(
            &protection.keys,
            cookie,
            address.host(),
            &protection.version,
            seconds,
        ) {
            answer::pass()
        } else {
            answer::ask_password()
        }
    }

    /// Everything about a form that its head tells: the site, where it comes from, what it is and how long (`bytes`).
    async fn form(
        &self,
        headers: &HeaderMap,
        bytes: u64,
    ) -> Result<(SiteAddress, Protection), Box<Answer>> {
        let (address, protection) = self.site(headers).await?;
        let origins = values(headers, &ORIGIN);
        let fetch_sites = values(headers, &SEC_FETCH_SITE);
        let own = |origin: &_| address.is_origin(self.scheme, origin);
        if check_origin(&origins, &fetch_sites, own).is_err() {
            return Err(answer::refused(StatusCode::FORBIDDEN).into());
        }
        if !is_form(&values(headers, &CONTENT_TYPE)) {
            return Err(answer::refused(StatusCode::BAD_REQUEST).into());
        }
        if usize::try_from(bytes).is_ok_and(|bytes| bytes <= MAX_BODY_BYTES) {
            Ok((address, protection))
        } else {
            Err(answer::refused(StatusCode::PAYLOAD_TOO_LARGE).into())
        }
    }

    /// Who sends a form, or `None` when that would be everybody. On the side of the internet an address of a local network is that of
    /// something in between: Caddy does not know the tunnel connector.
    fn client(&self, headers: &HeaderMap, now: i64) -> Option<IpAddr> {
        let named = named_client(&values(headers, &X_FORWARDED_FOR))
            .filter(|address| self.side == Side::Lan || !is_internal(*address));
        if named.is_none() && self.may_warn(now) {
            tracing::warn!(target: TARGET, side = self.side_name(), "nobody can tell the visitors apart, so only the pace of a site slows guessing down: set trusted_proxies and client_ip_headers in Caddy (see the head of serving.caddy)");
        }
        named
    }

    /// Whether it is time for the next warning. A clock that was set back does not silence it.
    fn may_warn(&self, now: i64) -> bool {
        let due = |last: i64| (now.abs_diff(last) >= WARNING_MS).then_some(now);
        self.warned
            .try_update(Ordering::Relaxed, Ordering::Relaxed, due)
            .is_ok()
    }

    async fn unlock<B>(
        &self,
        headers: &HeaderMap,
        address: &SiteAddress,
        protection: Protection,
        body: B,
        now: i64,
    ) -> Answer
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let Ok(_place) = self.forms.try_acquire() else {
            discard(body).await;
            return answer::too_many_attempts(1_000);
        };
        let body = match read(body, self.body_time).await {
            Ok(body) => body,
            Err(status) => return answer::refused(status),
        };
        let Some(password) = password_of(&body) else {
            return answer::refused(StatusCode::BAD_REQUEST);
        };
        let client = self.client(headers, now);
        let attempt = match self.attempts.begin(client, address.host(), now) {
            Ok(attempt) => attempt,
            Err(wait) => return answer::too_many_attempts(wait),
        };
        let checked = self
            .checks
            .check(attempt, password, protection.password_hash);
        match checked.await {
            Ok(true) => {
                self.attempts.succeeded(attempt);
                let pass = issue(
                    &protection.signs,
                    address.host(),
                    &protection.version,
                    now.div_euclid(1000),
                );
                answer::unlocked(&PASS_COOKIE.set(&pass, Some(PASS_SECONDS.into())))
            }
            Ok(false) => answer::wrong_password(),
            Err(NotChecked::Busy) => {
                self.attempts.undo(attempt);
                answer::too_many_attempts(1_000)
            }
            Err(NotChecked::Broken(error)) => {
                self.attempts.undo(attempt);
                tracing::error!(target: TARGET, side = self.side_name(), error, "a password could not be checked");
                answer::unavailable()
            }
        }
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
