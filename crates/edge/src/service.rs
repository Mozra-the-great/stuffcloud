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

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use http_body_util::{BodyExt as _, LengthLimitError, Limited};
use hyper::body::{Body, Bytes};
use hyper::header::{CONTENT_TYPE, COOKIE, HOST, HeaderMap, HeaderName, HeaderValue, ORIGIN};
use hyper::{Method, Request, StatusCode, Uri};
use stuffcloud_core::client_ip::named_client;
use stuffcloud_core::cookie::{Lookup, lookup};
use stuffcloud_core::csrf::{Scheme, check_origin};
use stuffcloud_core::password_form::password_of;
use stuffcloud_core::platform_page::UNLOCK_PATH;
use stuffcloud_core::site_address::SiteAddress;
use stuffcloud_core::site_pass::{PASS_COOKIE, PASS_SECONDS, is_valid, issue};
use stuffcloud_edge_db::{EdgeDbError, Protection, Side, find};

use crate::answer::{self, Answer};
use crate::config::Config;
use crate::limits::{Attempts, CAPACITY, Checks, MAX_WAIT, NotChecked};
use crate::logging::TARGET;

/// The longest body, that of `request_body` in Caddy.
pub const MAX_BODY_BYTES: usize = 65_536;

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
async fn read<B>(body: B) -> Result<Bytes, StatusCode>
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    match Limited::new(body, MAX_BODY_BYTES).collect().await {
        Ok(whole) => Ok(whole.to_bytes()),
        Err(error) if error.is::<LengthLimitError>() => Err(StatusCode::PAYLOAD_TOO_LARGE),
        Err(_broken) => Err(StatusCode::BAD_REQUEST),
    }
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
                // First of all: an answer before the end of the body could get lost.
                match read(body).await {
                    Ok(body) => self.unlock(&head.headers, &body, now).await,
                    Err(status) => answer::refused(status),
                }
            }
        }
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
    async fn site(&self, headers: &HeaderMap) -> Result<(SiteAddress, Protection), Answer> {
        let address = SiteAddress::parse(&values(headers, &HOST));
        // What cannot be a site is looked up too: every unknown name takes the same steps.
        let host = address.as_ref().map(SiteAddress::host).unwrap_or_default();
        match (self.find(host.to_owned()).await, address) {
            (Err(()), _) => Err(answer::unavailable()),
            (Ok(Some(protection)), Some(address)) => Ok((address, protection)),
            _ => Err(answer::unknown()),
        }
    }

    async fn authorize(&self, headers: &HeaderMap, now: i64) -> Answer {
        let (address, protection) = match self.site(headers).await {
            Ok(found) => found,
            Err(answer) => return answer,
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

    async fn unlock(&self, headers: &HeaderMap, body: &[u8], now: i64) -> Answer {
        let (address, protection) = match self.site(headers).await {
            Ok(found) => found,
            Err(answer) => return answer,
        };
        let origins = values(headers, &ORIGIN);
        let fetch_sites = values(headers, &SEC_FETCH_SITE);
        let own = |origin: &_| address.is_origin(self.scheme, origin);
        if check_origin(&origins, &fetch_sites, own).is_err() {
            return answer::refused(StatusCode::FORBIDDEN);
        }
        let Some(password) = password_of(&values(headers, &CONTENT_TYPE), body) else {
            return answer::refused(StatusCode::BAD_REQUEST);
        };
        let client: Option<IpAddr> = named_client(&values(headers, &X_FORWARDED_FOR));
        let attempt = match self.attempts.begin(client, address.host(), now) {
            Ok(attempt) => attempt,
            Err(wait) => return answer::too_many_attempts(wait),
        };
        match self.checks.check(password, protection.password_hash).await {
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
