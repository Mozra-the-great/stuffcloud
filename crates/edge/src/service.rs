//! What a request gets.
//!
//! | Request | From | Answer |
//! |---|---|---|
//! | `GET /authorize` | Caddy, before each request to a site with a password | 204 with a pass, 401 with the form without one |
//! | `POST /.stuffcloud/unlock` | the form | 303 to `/` with the cookie, 403 after a wrong password, 429 after too many |
//! | `GET` or `HEAD` `/.stuffcloud/text` | Caddy, for the page of a text that can be read once | 200 with the page that asks, 410 after somebody has read it |
//! | `POST /.stuffcloud/view` | the form of that page | 200 with the id of the text for Caddy, once; 410 for everybody else |
//! | `GET /.stuffcloud/report` | anybody, for every address | 200 with the form for a report |
//! | `POST /.stuffcloud/report` | the form | 200 when the report is on the disk, 429 after too many, 503 when there is no place for it |
//! | `GET /healthz` | the health check, LAN side only; Caddy never passes it on | 204, or 503 when nobody can get in |
//! | anything else | | the page for an unknown address, 404 |
//!
//! The method and the path are compared with these texts as they arrive; the query is ignored. A name that the file of `app`
//! does not have is unknown, and so is an internal site on the side of the internet, before anything else is looked at. When
//! the file cannot be read, nobody gets in.
//!
//! **A text that can be read once** (ADR 0074) is never let through by `/authorize`, whoever asks. The mark that it is read is on the disk
//! before the one answer with its id, and the file of `app` is read again after it: a text that was replaced or taken offline in this moment is not sent.
//!
//! **A report** (ADR 0082) is the only thing that does not look into the file of `app`. That file does not have most sites, so `edge` cannot say
//! whether there is one at the address, and it does not need to: the answer is the same for every address, and `app` throws away what is about
//! none.
//!
//! Of a form everything that the head tells is checked before its body is read. Then it needs one of [`FORMS`] places, which it keeps until it
//! is answered, so forms never take the connections that `/authorize` and the health check need.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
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
use stuffcloud_core::read_once::{FRONT_PATH, ReadId, VIEW_PATH, is_confirmed};
use stuffcloud_core::site_address::SiteAddress;
use stuffcloud_core::site_pass::{PASS_COOKIE, PASS_SECONDS, is_valid, issue};
use stuffcloud_core::site_report::{self, REPORT_ID_BYTES, REPORT_PATH, Report, ReportId, form_of};
use stuffcloud_edge_db::marks::{Marking, mark, marked_at};
use stuffcloud_edge_db::reports::{Delivery, Mailbox};
use stuffcloud_edge_db::{EdgeDbError, Once, Password, Protection, Side, find};
use tokio::sync::Semaphore;

use crate::answer::{self, Answer};
use crate::config::Config;
use crate::limits::{Attempts, CAPACITY, Checks, MAX_WAIT, NotChecked};
use crate::logging::TARGET;
use crate::report_limits::Paces;

/// The longest body, except for a report ([`site_report::MAX_FORM_BYTES`]). A form has [`stuffcloud_core::password_form::MAX_FORM_BYTES`] at most.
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
/// How often one line about the marks may be in the log. Each request could make one, and those come from the internet.
const MARKS_WARNING_MS: u64 = 60_000;
/// The same for a report that cannot be kept.
const REPORTS_WARNING_MS: u64 = 60_000;

const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");
/// How the browser makes a request: `navigate` for a link or a form.
const SEC_FETCH_MODE: HeaderName = HeaderName::from_static("sec-fetch-mode");
/// Where the browser shows the answer: `document` for a page of its own, `iframe` for a frame.
const SEC_FETCH_DEST: HeaderName = HeaderName::from_static("sec-fetch-dest");
const X_FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");

/// One side of `edge`. The two share nothing but the file of `app`.
#[derive(Debug)]
pub struct Service {
    side: Side,
    directory: PathBuf,
    /// Where the marks of the texts go that were read.
    marks: Option<PathBuf>,
    /// Where the reports go.
    reports: Option<Arc<Mailbox>>,
    report_paces: Paces,
    scheme: Scheme,
    attempts: Attempts,
    checks: Checks,
    forms: Semaphore,
    body_time: Duration,
    /// When the log last said that a client has no address (Unix milliseconds).
    warned: AtomicI64,
    /// When the last line about the marks was.
    marks_warned: AtomicI64,
    /// When the last line about a report was that could not be kept.
    reports_warned: AtomicI64,
    /// Whether the file could be read last time, so the log says it once.
    readable: AtomicBool,
}

/// What a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Authorize,
    Unlock,
    Front,
    View,
    ReportPage,
    Report,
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
            ("GET" | "HEAD", FRONT_PATH) => Self::Front,
            ("POST", VIEW_PATH) => Self::View,
            ("GET", REPORT_PATH) => Self::ReportPage,
            ("POST", REPORT_PATH) => Self::Report,
            ("GET", "/healthz") if side == Side::Lan => Self::Health,
            _ => Self::Nothing,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Authorize => "authorize",
            Self::Unlock => "unlock",
            Self::Front => "front",
            Self::View => "view",
            Self::ReportPage => "report-page",
            Self::Report => "report",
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

/// The whole body of at most `most` bytes, or the status that refuses it.
async fn read<B>(body: B, most: usize, time: Duration) -> Result<Bytes, StatusCode>
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let whole = Limited::new(body, most).collect();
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

/// Whether the visitor may go on: the site has no password, or the visitor has given it.
fn is_in(headers: &HeaderMap, address: &SiteAddress, protection: &Protection, now: i64) -> bool {
    let Some(password) = &protection.password else {
        return true;
    };
    // Two cookies: one was planted, and nobody can say which.
    let Lookup::Found(cookie) = lookup(values(headers, &COOKIE), PASS_COOKIE.name()) else {
        return false;
    };
    let seconds = now.div_euclid(1000);
    is_valid(
        &protection.keys,
        cookie,
        address.host(),
        &password.version,
        seconds,
    )
}

/// Whether it is time for the next line in the log, `every` so many milliseconds after the `last` one. A clock that was set back does not silence it.
fn is_due(last: &AtomicI64, every: u64, now: i64) -> bool {
    let due = |last: i64| (now.abs_diff(last) >= every).then_some(now);
    last.try_update(Ordering::Relaxed, Ordering::Relaxed, due)
        .is_ok()
}

impl Service {
    /// The service of one side.
    #[must_use]
    pub fn new(side: Side, config: &Config) -> Self {
        Self {
            side,
            directory: config.directory.clone(),
            marks: config.marks.clone(),
            reports: config
                .reports
                .clone()
                .map(|directory| Arc::new(Mailbox::new(directory))),
            report_paces: Paces::new(CAPACITY),
            scheme: config.scheme,
            attempts: Attempts::new(CAPACITY),
            checks: Checks::new(config.checks, MAX_WAIT),
            forms: Semaphore::new(FORMS),
            body_time: BODY_TIME,
            warned: AtomicI64::new(0),
            marks_warned: AtomicI64::new(0),
            reports_warned: AtomicI64::new(0),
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

    /// Forgets who may report again as if nothing had been. A new report does that too, but none may come for a long time.
    pub(crate) fn tidy(&self) {
        self.report_paces.tidy(now_ms());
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
        if matches!(route, Route::Unlock | Route::View | Route::Report) {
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
            Route::Front => self.front(request.headers(), now).await,
            // Nobody writes a report that cannot be kept anyway.
            Route::ReportPage if self.reports.is_none() => answer::not_reported(),
            Route::ReportPage => answer::ask_report(),
            Route::Report => self.report(request, now).await,
            Route::Unlock | Route::View => {
                let (head, body) = request.into_parts();
                match self.form(&head.headers, body.size_hint().lower()).await {
                    Ok((address, protection)) if route == Route::View => {
                        self.view(&head.headers, &address, &protection, body, now)
                            .await
                    }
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
        if !is_in(headers, &address, &protection, now) {
            answer::ask_password()
        } else if protection.once.is_some() {
            // Whatever Caddy would do with a yes: no file of such a text is served by its path.
            answer::missing()
        } else {
            answer::pass()
        }
    }

    /// The page of a text that can be read once. It reads nothing and changes nothing, so a program that looks at the address leaves the text
    /// there.
    async fn front(&self, headers: &HeaderMap, now: i64) -> Answer {
        let (address, protection) = match self.site(headers).await {
            Ok(found) => found,
            Err(answer) => return *answer,
        };
        if !is_in(headers, &address, &protection, now) {
            return answer::ask_password();
        }
        let id = match protection.once {
            None => return answer::unknown(),
            Some(Once::Read) => return answer::already_read(),
            Some(Once::Unknown) => return answer::locked(),
            Some(Once::Unread(id)) => id,
        };
        match self
            .with_marks(now, move |marks| marked_at(marks, id))
            .await
        {
            Ok(None) => answer::ask_read_once(),
            Ok(Some(_at)) => answer::already_read(),
            Err(()) => answer::unavailable(),
        }
    }

    /// Does something with the directory of the marks, on a thread for blocking work. It goes on when the visitor goes away.
    async fn with_marks<T: Send + 'static>(
        &self,
        now: i64,
        work: impl FnOnce(&Path) -> std::io::Result<T> + Send + 'static,
    ) -> Result<T, ()> {
        let side = self.side_name();
        let may_say = || is_due(&self.marks_warned, MARKS_WARNING_MS, now);
        let Some(marks) = self.marks.clone() else {
            if may_say() {
                tracing::error!(target: TARGET, side, "there is a text that can be read once, but STUFFCLOUD_EDGE_MARKS_DIR is not set: nobody can read it (docs/EDGE.md)");
            }
            return Err(());
        };
        tokio::task::spawn_blocking(move || work(&marks))
            .await
            .unwrap_or_else(|broken| Err(std::io::Error::other(broken)))
            .map_err(|error| {
                if may_say() {
                    tracing::error!(target: TARGET, side, %error, "the directory of the marks cannot be used: nobody can read a text that can be read once");
                }
            })
    }

    /// Lets the one visitor read the text who is the first to say so.
    async fn view<B>(
        &self,
        headers: &HeaderMap,
        address: &SiteAddress,
        protection: &Protection,
        body: B,
        now: i64,
    ) -> Answer
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let id = match protection.once {
            _ if !is_in(headers, address, protection, now) => Err(answer::ask_password()),
            None => Err(answer::unknown()),
            Some(Once::Read) => Err(answer::already_read()),
            Some(Once::Unknown) => Err(answer::locked()),
            Some(Once::Unread(id)) => Ok(id),
        };
        let id = match id {
            Ok(id) => id,
            Err(answer) => {
                discard(body).await;
                return answer;
            }
        };
        let Ok(_place) = self.forms.try_acquire() else {
            discard(body).await;
            return answer::refused(StatusCode::TOO_MANY_REQUESTS);
        };
        match read(body, MAX_BODY_BYTES, self.body_time).await {
            Ok(body) if is_confirmed(&body) => {}
            Ok(_other) => return answer::refused(StatusCode::BAD_REQUEST),
            Err(status) => return answer::refused(status),
        }
        match self.with_marks(now, move |marks| mark(marks, id)).await {
            Ok(Marking::First) => self.after_mark(address, id).await,
            Ok(Marking::Taken) => answer::already_read(),
            Err(()) => answer::unavailable(),
        }
    }

    /// The text is read now, as far as everybody else is told. Whether this is still what the site shows, the file says that is there now: `app` may
    /// have written another one, and taken an older mark of this text away, since this request looked.
    async fn after_mark(&self, address: &SiteAddress, id: ReadId) -> Answer {
        match self.find(address.host().to_owned()).await {
            Ok(Some(protection)) => match protection.once {
                Some(Once::Unread(there)) if there == id => answer::read_now(id),
                Some(Once::Read) => answer::already_read(),
                Some(Once::Unknown) => answer::locked(),
                _ => answer::refused(StatusCode::CONFLICT),
            },
            Ok(None) => answer::unknown(),
            Err(()) => answer::unavailable(),
        }
    }

    /// Everything about a form that its head tells: the site, where it comes from, what it is and how long (`bytes`).
    async fn form(
        &self,
        headers: &HeaderMap,
        bytes: u64,
    ) -> Result<(SiteAddress, Protection), Box<Answer>> {
        let (address, protection) = self.site(headers).await?;
        self.sent_by(headers, &address, bytes, MAX_BODY_BYTES)
            .map_err(answer::refused)?;
        Ok((address, protection))
    }

    /// Whether a form of `bytes` bytes was sent by a page of this address and is not longer than `most`, or the status that refuses it.
    fn sent_by(
        &self,
        headers: &HeaderMap,
        address: &SiteAddress,
        bytes: u64,
        most: usize,
    ) -> Result<(), StatusCode> {
        let origins = values(headers, &ORIGIN);
        let fetch_sites = values(headers, &SEC_FETCH_SITE);
        let own = |origin: &_| address.is_origin(self.scheme, origin);
        if check_origin(&origins, &fetch_sites, own).is_err() {
            Err(StatusCode::FORBIDDEN)
        } else if !is_form(&values(headers, &CONTENT_TYPE)) {
            Err(StatusCode::BAD_REQUEST)
        } else if usize::try_from(bytes).is_ok_and(|bytes| bytes <= most) {
            Ok(())
        } else {
            Err(StatusCode::PAYLOAD_TOO_LARGE)
        }
    }

    /// Whether the browser says that this is a form that somebody sees being sent. A script of the site could use up the paces of its visitors with
    /// `fetch` or a hidden frame otherwise. Browsers that say nothing are believed: old ones, and every one in a site without HTTPS.
    fn is_seen(headers: &HeaderMap) -> bool {
        [(SEC_FETCH_MODE, "navigate"), (SEC_FETCH_DEST, "document")]
            .iter()
            .all(|(name, wanted)| headers.get_all(name).iter().all(|value| value == wanted))
    }

    /// Takes a report about the site of the request.
    async fn report<B>(&self, request: Request<B>, now: i64) -> Answer
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let (head, body) = request.into_parts();
        let headers = &head.headers;
        let most = site_report::MAX_FORM_BYTES;
        let Some(address) = SiteAddress::parse(&values(headers, &HOST)) else {
            discard(body).await;
            return answer::unknown();
        };
        if let Err(status) = self.sent_by(headers, &address, body.size_hint().lower(), most) {
            discard(body).await;
            return answer::refused(status);
        }
        if !Self::is_seen(headers) {
            discard(body).await;
            return answer::refused(StatusCode::FORBIDDEN);
        }
        let Ok(_place) = self.forms.try_acquire() else {
            discard(body).await;
            return answer::too_many_reports(1_000);
        };
        let body = match read(body, most, self.body_time).await {
            Ok(body) => body,
            Err(status) => return answer::refused(status),
        };
        let Some((reason, note)) = form_of(&body) else {
            return answer::refused(StatusCode::BAD_REQUEST);
        };
        let client = self.client(headers, now);
        if let Err(wait) = self.report_paces.admit(client, address.host(), now) {
            return answer::too_many_reports(wait);
        }
        let report = Report {
            host: address.host().to_owned(),
            reason,
            note,
            at: now.max(0),
        };
        if self.keep(report, now).await {
            answer::reported()
        } else {
            answer::not_reported()
        }
    }

    /// Brings a report to the disk, on a thread for blocking work. It goes on when the visitor goes away. `false`: it was not kept, and the log says why,
    /// without the report.
    async fn keep(&self, report: Report, now: i64) -> bool {
        let delivery = match self.reports.clone() {
            None => Err("STUFFCLOUD_EDGE_REPORTS_DIR is not set (docs/EDGE.md)".to_owned()),
            Some(mailbox) => tokio::task::spawn_blocking(move || {
                let mut id = [0_u8; REPORT_ID_BYTES];
                getrandom::fill(&mut id).map_err(|error| error.to_string())?;
                mailbox
                    .put(ReportId::from_bytes(id), &report)
                    .map_err(|error| error.to_string())
            })
            .await
            .unwrap_or_else(|broken| Err(broken.to_string())),
        };
        let error = match delivery {
            Ok(Delivery::Kept) => return true,
            Ok(Delivery::Full) => {
                "too many reports wait for app. Is it running, and does it have the same directory?"
                    .to_owned()
            }
            Err(error) => error,
        };
        if is_due(&self.reports_warned, REPORTS_WARNING_MS, now) {
            tracing::error!(target: TARGET, side = self.side_name(), error, "a report about a site was lost");
        }
        false
    }

    /// Who sends a form, or `None` when that would be everybody. On the side of the internet an address of a local network is that of
    /// something in between: Caddy does not know the tunnel connector.
    fn client(&self, headers: &HeaderMap, now: i64) -> Option<IpAddr> {
        let named = named_client(&values(headers, &X_FORWARDED_FOR))
            .filter(|address| self.side == Side::Lan || !is_internal(*address));
        if named.is_none() && is_due(&self.warned, WARNING_MS, now) {
            tracing::warn!(target: TARGET, side = self.side_name(), "nobody can tell the visitors apart, so only the pace of a site slows guessing down: set trusted_proxies and client_ip_headers in Caddy (see the head of serving.caddy)");
        }
        named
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
        let Some(Password { hash, version }) = protection.password else {
            discard(body).await;
            return answer::unknown();
        };
        let Ok(_place) = self.forms.try_acquire() else {
            discard(body).await;
            return answer::too_many_attempts(1_000);
        };
        let body = match read(body, MAX_BODY_BYTES, self.body_time).await {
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
        let checked = self.checks.check(attempt, password, hash);
        match checked.await {
            Ok(true) => {
                self.attempts.succeeded(attempt);
                let pass = issue(
                    &protection.signs,
                    address.host(),
                    &version,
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
