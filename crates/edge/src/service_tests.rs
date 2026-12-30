use std::collections::BTreeSet;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::task::{Context, Poll};

use argon2::password_hash::PasswordHasher as _;
use argon2::{Argon2, Params};
use http_body_util::Full;
use hyper::body::Frame;
use hyper::header::{LOCATION, RETRY_AFTER};
use stuffcloud_core::headers::HeaderSet;
use stuffcloud_core::platform_page::{ERROR, PASSWORD, UNKNOWN, WRONG_PASSWORD, WaitTexts};
use stuffcloud_core::site_pass::{PassKey, PasswordVersion};
use stuffcloud_edge_db::{Contents, DatedKey, FILE_NAME, Mark, ProtectedSite, write};
use tracing_subscriber::filter::LevelFilter;

use super::*;
use crate::answer::COOKIE_HEADER;

#[path = "once_tests.rs"]
mod once;

#[path = "report_tests.rs"]
mod report;

const NOW: i64 = 1_800_000_000_500;
const OPEN: &str = "open.example.org";
const HOME: &str = "home.example.org";
/// What the visitor types; the hash is made in [`contents`].
const RIGHT: &str = "open sesame";

fn key(byte: u8) -> DatedKey {
    DatedKey {
        key: PassKey::new([byte; 32]),
        made_at: 1,
    }
}

fn contents(version: u8, keys: Vec<DatedKey>) -> Contents {
    let password_hash = Argon2::from(Params::new(8, 1, 1, None).unwrap())
        .hash_password_with_salt(RIGHT.as_bytes(), b"a salt of a test")
        .unwrap()
        .to_string();
    let site = |host: &str, public| ProtectedSite {
        host: host.to_owned(),
        public,
        password: Some(Password {
            hash: password_hash.clone(),
            version: PasswordVersion([version; 16]),
        }),
        once: None,
    };
    Contents {
        mark: Mark([1; 16]),
        sites: vec![site(OPEN, true), site(HOME, false)],
        keys,
    }
}

/// Below the directory of the file, to have one temporary directory; a deployment has two.
const MARKS: &str = "marks";
/// The same for the reports.
const REPORTS: &str = "reports";

fn service(side: Side, directory: &Path, scheme: Scheme) -> Service {
    let config = Config {
        directory: directory.to_owned(),
        marks: Some(directory.join(MARKS)),
        reports: Some(directory.join(REPORTS)),
        lan: "127.0.0.1:0".parse().unwrap(),
        tunnel: None,
        scheme,
        checks: 2,
        level: LevelFilter::INFO,
        json: true,
    };
    Service::new(side, &config)
}

struct Fixture {
    directory: tempfile::TempDir,
    lan: Service,
    internet: Service,
}

fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    for name in [MARKS, REPORTS] {
        std::fs::create_dir(directory.path().join(name)).unwrap();
    }
    write(directory.path(), &contents(1, vec![key(1)])).unwrap();
    Fixture {
        lan: service(Side::Lan, directory.path(), Scheme::Https),
        internet: service(Side::Internet, directory.path(), Scheme::Https),
        directory,
    }
}

/// An answer, read to its end.
#[derive(Debug, PartialEq, Eq)]
struct Got {
    status: u16,
    headers: BTreeSet<(String, String)>,
    body: String,
}

impl Got {
    fn header(&self, name: &HeaderName) -> Option<&str> {
        self.headers
            .iter()
            .find(|(known, _)| known == name.as_str())
            .map(|(_, value)| value.as_str())
    }

    /// The cookie as a browser sends it back.
    fn cookie(&self) -> String {
        let set = self.header(&COOKIE_HEADER).unwrap();
        set.split(';').next().unwrap().to_owned()
    }
}

async fn ask(
    service: &Service,
    now: i64,
    line: (&str, &str),
    headers: &[(&str, &str)],
    body: &str,
) -> Got {
    let mut request = Request::builder().method(line.0).uri(line.1);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request
        .body(Full::new(Bytes::from(body.to_owned())))
        .unwrap();
    answer_to(service, now, request).await
}

async fn answer_to<B>(service: &Service, now: i64, request: Request<B>) -> Got
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let route = Route::of(service.side, request.method(), request.uri());
    let (head, body) = service.answer(route, request, now).await.into_parts();
    Got {
        status: head.status.as_u16(),
        headers: head
            .headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()))
            .collect(),
        body: String::from_utf8(body.collect().await.unwrap().to_bytes().to_vec()).unwrap(),
    }
}

async fn authorize(service: &Service, now: i64, host: &str, cookies: &[&str]) -> Got {
    let mut headers = vec![("host", host)];
    headers.extend(cookies.iter().map(|cookie| ("cookie", *cookie)));
    ask(service, now, ("GET", "/authorize"), &headers, "").await
}

const FORM: (&str, &str) = ("content-type", "application/x-www-form-urlencoded");
const CLIENT: (&str, &str) = ("x-forwarded-for", "192.0.2.1");
const UNLOCK: (&str, &str) = ("POST", UNLOCK_PATH);

async fn unlock(service: &Service, now: i64, host: &str, password: &str) -> Got {
    let origin = format!("https://{host}");
    let headers = [("host", host), ("origin", &origin), FORM, CLIENT];
    let body = format!("password={}", password.replace(' ', "+"));
    ask(service, now, UNLOCK, &headers, &body).await
}

fn set(set: HeaderSet, more: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    set.headers()
        .iter()
        .chain(more)
        .map(|(name, value)| (name.to_ascii_lowercase(), (*value).to_owned()))
        .collect()
}

const HTML: (&str, &str) = ("content-type", "text/html; charset=utf-8");

#[tokio::test]
async fn a_visitor_gets_in_with_the_password() {
    let fixture = fixture();
    for (service, host) in [
        (&fixture.lan, OPEN),
        (&fixture.lan, HOME),
        (&fixture.internet, OPEN),
    ] {
        let asked = authorize(service, NOW, host, &[]).await;
        assert_eq!((asked.status, asked.body), (401, PASSWORD.html()));
        assert_eq!(asked.headers, set(HeaderSet::PageForm, &[HTML]));
        let opened = unlock(service, NOW, host, RIGHT).await;
        assert_eq!((opened.status, opened.body.as_str()), (303, ""));
        assert_eq!(opened.header(&LOCATION), Some("/"));
        let cookie = opened.cookie();
        assert_eq!(
            opened.header(&COOKIE_HEADER).unwrap(),
            format!("{cookie}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=43200")
        );
        let passed = authorize(service, NOW, host, &["other=1", &cookie]).await;
        assert_eq!((passed.status, passed.body.as_str()), (204, ""));
        assert_eq!(passed.headers, set(HeaderSet::Page, &[]));
        // Its time: 12 hours.
        assert_eq!(
            authorize(service, NOW + 43_199_000, host, &[&cookie])
                .await
                .status,
            204
        );
        assert_eq!(
            authorize(service, NOW + 43_200_000, host, &[&cookie])
                .await
                .status,
            401
        );
    }
}

#[tokio::test]
async fn a_cookie_counts_for_one_site_one_password_and_a_known_key() {
    let fixture = fixture();
    let service = &fixture.lan;
    let cookie = unlock(service, NOW, OPEN, RIGHT).await.cookie();
    let status = async |host| authorize(service, NOW, host, &[&cookie]).await.status;
    assert_eq!(status(HOME).await, 401, "replayed at another site");
    let directory = fixture.directory.path();
    // A new key signs from now on, the old one still counts.
    write(directory, &contents(1, vec![key(1), key(2)])).unwrap();
    assert_eq!(status(OPEN).await, 204);
    let newer = unlock(service, NOW, OPEN, RIGHT).await.cookie();
    assert_ne!(newer, cookie);
    write(directory, &contents(1, vec![key(2)])).unwrap();
    assert_eq!(status(OPEN).await, 401);
    assert_eq!(authorize(service, NOW, OPEN, &[&newer]).await.status, 204);
    write(directory, &contents(2, vec![key(1), key(2)])).unwrap();
    assert_eq!(status(OPEN).await, 401, "the password is a new one");
}

#[tokio::test]
async fn hostile_cookies_open_nothing() {
    let fixture = fixture();
    let service = &fixture.internet;
    let cookie = unlock(service, NOW, OPEN, RIGHT).await.cookie();
    let value = cookie.split_once('=').unwrap().1;
    let twice = format!("{cookie}; {cookie}");
    for cookies in [
        &[twice.as_str()][..],
        &[&cookie, &cookie],
        &[&format!("__host-stuffcloud-site={value}")],
        &[&format!("stuffcloud-site={value}")],
        &[&format!("__Host-stuffcloud-session={value}")],
        &[&format!("__Host-stuffcloud-csrf={value}")],
        &[&format!("{cookie}0")],
        &[&cookie.to_uppercase()],
        &["__Host-stuffcloud-site="],
        &["__Host-stuffcloud-site"],
        &[""],
    ] {
        let got = authorize(service, NOW, OPEN, cookies).await;
        assert_eq!(got.status, 401, "{cookies:?}");
    }
}

/// The acceptance criterion of ZT-06: the side of the internet does not tell an internal site from no site.
#[tokio::test]
async fn an_internal_site_is_an_unknown_one_on_the_side_of_the_internet() {
    let fixture = fixture();
    let service = &fixture.internet;
    // The cookie of the LAN side does not help.
    let cookie = unlock(&fixture.lan, NOW, HOME, RIGHT).await.cookie();
    let unknown = Got {
        status: 404,
        headers: set(HeaderSet::Page, &[HTML]),
        body: UNKNOWN.html(),
    };
    for host in [
        HOME,
        "never.example.org",
        "localhost",
        "Open.example.org",
        "open.example.org.",
        "",
    ] {
        assert_eq!(authorize(service, NOW, host, &[]).await, unknown, "{host}");
        assert_eq!(
            authorize(service, NOW, host, &[&cookie]).await,
            unknown,
            "{host}"
        );
        for _ in 0..8 {
            assert_eq!(unlock(service, NOW, host, RIGHT).await, unknown, "{host}");
        }
        let foreign = [("host", host), ("origin", "https://evil.example.net")];
        assert_eq!(
            ask(service, NOW, UNLOCK, &foreign, "x").await,
            unknown,
            "{host}"
        );
    }
    assert_eq!(unlock(&fixture.lan, NOW, HOME, RIGHT).await.status, 303);
}

#[tokio::test]
async fn no_header_changes_the_side_or_the_host() {
    let fixture = fixture();
    let headers = [
        ("host", HOME),
        ("x-forwarded-host", OPEN),
        ("x-forwarded-proto", "https"),
        ("x-forwarded-for", "127.0.0.1"),
        ("x-real-ip", "127.0.0.1"),
        ("forwarded", "host=open.example.org"),
        ("x-forwarded-port", "8001"),
    ];
    let got = ask(&fixture.internet, NOW, ("GET", "/authorize"), &headers, "").await;
    assert_eq!(got.status, 404);
    let two = [("host", OPEN), ("host", OPEN)];
    let got = ask(&fixture.lan, NOW, ("GET", "/authorize"), &two, "").await;
    assert_eq!(got.status, 404);
}

#[tokio::test]
async fn only_the_exact_method_and_path_are_known() {
    let fixture = fixture();
    let cookie = unlock(&fixture.lan, NOW, OPEN, RIGHT).await.cookie();
    let headers = [("host", OPEN), ("cookie", cookie.as_str())];
    let status = async |method, target| {
        ask(&fixture.lan, NOW, (method, target), &headers, "")
            .await
            .status
    };
    assert_eq!(status("GET", "/authorize?").await, 204, "as Caddy asks");
    assert_eq!(status("GET", "/authorize?a=/b").await, 204);
    assert_eq!(
        status("POST", "/.stuffcloud/unlock?a=b").await,
        403,
        "no origin"
    );
    assert_eq!(status("POST", "/.stuffcloud/view?a=b").await, 403);
    assert_eq!(status("POST", "/.stuffcloud/report?a=b").await, 403);
    assert_eq!(status("GET", "/.stuffcloud/report?a=b").await, 200);
    for (method, target) in [
        ("HEAD", "/authorize"),
        ("POST", "/authorize"),
        ("get", "/authorize"),
        ("GET", "/authorize/"),
        ("GET", "//authorize"),
        ("GET", "/Authorize"),
        ("GET", "/%61uthorize"),
        ("GET", "/x/../authorize"),
        ("GET", "/./authorize"),
        ("GET", "/authorize;x"),
        ("GET", "/authorize%00"),
        ("GET", "http://open.example.org/authorize"),
        ("GET", "/.stuffcloud/unlock"),
        ("PUT", "/.stuffcloud/unlock"),
        ("POST", "/.stuffcloud/unlock/"),
        ("POST", "/.stuffcloud//unlock"),
        ("POST", "/.stuffcloud/%75nlock"),
        ("POST", "/.stuffcloud/x/../unlock"),
        // A report.
        ("HEAD", "/.stuffcloud/report"),
        ("PUT", "/.stuffcloud/report"),
        ("post", "/.stuffcloud/report"),
        ("GET", "/.stuffcloud/report/"),
        ("POST", "/.stuffcloud//report"),
        ("POST", "/.stuffcloud/%72eport"),
        // A text that can be read once.
        ("GET", "/.stuffcloud/view"),
        ("HEAD", "/.stuffcloud/view"),
        ("PUT", "/.stuffcloud/view"),
        ("post", "/.stuffcloud/view"),
        ("POST", "/.stuffcloud/view/"),
        ("POST", "/.stuffcloud//view"),
        ("POST", "/.stuffcloud/%76iew"),
        ("POST", "/.stuffcloud/x/../view"),
        ("POST", "/.stuffcloud/text"),
        ("GET", "/.stuffcloud/text/"),
        ("GET", "/.stuffcloud/%74ext"),
        // What `app` has.
        ("GET", "/api/v1/auth/session"),
        ("GET", "/readyz"),
        ("GET", "/metrics"),
        ("GET", "/"),
        ("OPTIONS", "*"),
    ] {
        assert_eq!(status(method, target).await, 404, "{method} {target}");
    }
}

#[tokio::test]
async fn a_form_comes_from_the_site_itself() {
    let fixture = fixture();
    let service = &fixture.internet;
    let send = async |more: &[(&str, &str)]| {
        let mut headers = vec![("host", OPEN), FORM, CLIENT];
        headers.extend_from_slice(more);
        ask(service, NOW, UNLOCK, &headers, "password=open+sesame").await
    };
    let own = ("origin", "https://open.example.org");
    for refused in [
        &[][..],
        &[("origin", "null")],
        &[("origin", "http://open.example.org")],
        &[("origin", "https://home.example.org")],
        &[("origin", "https://example.org")],
        &[("origin", "https://open.example.org:8443")],
        &[own, own],
        &[own, ("sec-fetch-site", "same-site")],
        &[own, ("sec-fetch-site", "cross-site")],
        &[own, ("sec-fetch-site", "none")],
    ] {
        let got = send(refused).await;
        assert_eq!((got.status, got.body), (403, ERROR.html()), "{refused:?}");
        assert_eq!(got.headers, set(HeaderSet::Page, &[HTML]));
    }
    assert_eq!(send(&[own]).await.status, 303);
    assert_eq!(
        send(&[own, ("sec-fetch-site", "same-origin")]).await.status,
        303
    );
    // The dev stack: http, and a port.
    let plain = self::service(Side::Lan, fixture.directory.path(), Scheme::Http);
    let headers = [
        ("host", "open.example.org:8080"),
        FORM,
        ("origin", "http://open.example.org:8080"),
    ];
    let got = ask(&plain, NOW, UNLOCK, &headers, "password=open+sesame").await;
    assert_eq!(got.status, 303);
}

#[tokio::test]
async fn a_body_that_is_not_our_form_is_refused() {
    let fixture = fixture();
    let status = async |kind, body: &str| {
        let headers = [
            ("host", OPEN),
            ("origin", "https://open.example.org"),
            kind,
            CLIENT,
        ];
        ask(&fixture.lan, NOW, UNLOCK, &headers, body).await.status
    };
    assert_eq!(status(FORM, "").await, 400);
    assert_eq!(status(FORM, "password=a&password=b").await, 400);
    assert_eq!(
        status(("content-type", "text/plain"), "password=a").await,
        400
    );
    assert_eq!(status(FORM, &"x".repeat(4_096)).await, 400);
    assert_eq!(status(FORM, &"x".repeat(4_097)).await, 413);
}

/// A body that does not say how long it is: 1 KiB at a time, and then it breaks off, ends or stops.
struct Pieces {
    left: usize,
    end: End,
    taken: Arc<AtomicUsize>,
}

#[derive(Clone, Copy)]
enum End {
    Breaks,
    Ends,
    Stops,
}

fn pieces(left: usize, end: End) -> (Pieces, Arc<AtomicUsize>) {
    let taken = Arc::new(AtomicUsize::new(0));
    let body = Pieces {
        left,
        end,
        taken: Arc::clone(&taken),
    };
    (body, taken)
}

impl Body for Pieces {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        if let Some(left) = self.left.checked_sub(1) {
            self.left = left;
            let _before = self.taken.fetch_add(1, Ordering::Relaxed);
            return Poll::Ready(Some(Ok(Frame::data(Bytes::from(vec![b'x'; 1_024])))));
        }
        match self.end {
            End::Breaks => Poll::Ready(Some(Err(std::io::Error::other("gone")))),
            End::Ends => Poll::Ready(None),
            // Nobody wakes it again, so only a time limit ends the wait.
            End::Stops => Poll::Pending,
        }
    }
}

#[tokio::test]
async fn a_body_has_a_largest_size_and_a_time() {
    let read = async |left, end, time| read(pieces(left, end).0, MAX_BODY_BYTES, time).await;
    let long = Duration::from_mins(1);
    assert_eq!(read(4, End::Ends, long).await.unwrap().len(), 4_096);
    let refused = async |left, end, time| read(left, end, time).await.unwrap_err();
    assert_eq!(
        refused(5, End::Ends, long).await,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(refused(1, End::Breaks, long).await, StatusCode::BAD_REQUEST);
    let short = Duration::from_millis(20);
    assert_eq!(
        refused(1, End::Stops, short).await,
        StatusCode::REQUEST_TIMEOUT
    );
}

/// It ends on its own: `SOON` is only there so that a mistake is a failure.
#[tokio::test]
async fn a_body_that_nobody_wants_is_taken_up_to_a_limit() {
    for (left, end, expected) in [
        (3, End::Ends, 3),
        (3, End::Breaks, 3),
        (3, End::Stops, 3),
        (64, End::Ends, 64),
        (90, End::Ends, 65),
    ] {
        let (body, taken) = pieces(left, end);
        tokio::time::timeout(SOON, discard(body)).await.unwrap();
        assert_eq!(taken.load(Ordering::Relaxed), expected);
    }
}

const SOON: Duration = Duration::from_secs(4);

fn form_with<B>(headers: &[(&str, &str)], body: B) -> Request<B> {
    let mut request = Request::builder().method("POST").uri(UNLOCK_PATH);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.body(body).unwrap()
}

/// A client that sends its body drop by drop keeps no place when the head says that nothing will come of it.
#[tokio::test]
async fn what_the_head_tells_is_checked_before_the_body_is_read() {
    let fixture = fixture();
    let own = ("origin", "https://open.example.org");
    let host = ("host", OPEN);
    let mut service = service(Side::Internet, fixture.directory.path(), Scheme::Https);
    service.body_time = Duration::from_hours(1);
    // Reading the body needs a place, and there is none.
    service.forms = Semaphore::new(0);
    for (headers, status) in [
        (&[("host", HOME), own, FORM][..], 404),
        (&[("host", "never.example.org"), own, FORM], 404),
        (&[host, FORM], 403),
        (&[host, ("origin", "https://evil.example.net"), FORM], 403),
        (&[host, own], 400),
        (&[host, own, ("content-type", "text/plain")], 400),
        (&[host, own, FORM], 429),
    ] {
        let (body, taken) = pieces(2, End::Stops);
        let answer = answer_to(&service, NOW, form_with(headers, body));
        let got = tokio::time::timeout(SOON, answer).await.unwrap();
        assert_eq!(got.status, status, "{headers:?}");
        assert_eq!(taken.load(Ordering::Relaxed), 2, "what is there is taken");
    }
    // A length that is too much is refused although no place is free.
    let long = Full::new(Bytes::from("x".repeat(4_097)));
    let got = answer_to(&service, NOW, form_with(&[host, own, FORM], long)).await;
    assert_eq!(got.status, 413);
    // Without a place for forms, those who are in stay in.
    let cookie = unlock(&fixture.internet, NOW, OPEN, RIGHT).await.cookie();
    let passed = authorize(&service, NOW, OPEN, &[&cookie]).await;
    assert_eq!(passed.status, 204);
}

#[tokio::test]
async fn a_form_keeps_its_place_until_its_body_is_there() {
    let fixture = fixture();
    let mut service = service(Side::Lan, fixture.directory.path(), Scheme::Https);
    assert_eq!(service.forms.available_permits(), 32);
    service.body_time = Duration::from_millis(50);
    let headers = [("host", OPEN), ("origin", "https://open.example.org"), FORM];
    let slow = answer_to(&service, NOW, form_with(&headers, pieces(1, End::Stops).0));
    let look = async {
        tokio::task::yield_now().await;
        // The look into the file comes first.
        while service.forms.available_permits() == 32 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    let (got, looked) = tokio::join!(slow, tokio::time::timeout(SOON, look));
    looked.unwrap();
    assert_eq!((got.status, got.body), (408, ERROR.html()));
    assert_eq!(service.forms.available_permits(), 32);
}

/// Without `trusted_proxies` in Caddy everybody on the internet has the address of the connector.
#[tokio::test]
async fn visitors_that_cannot_be_told_apart_do_not_slow_each_other_down() {
    let fixture = fixture();
    let guess = async |service: &Service, client: &str| {
        let mut statuses = Vec::new();
        for _ in 0..8 {
            let mut headers = vec![("host", OPEN), ("origin", "https://open.example.org"), FORM];
            if !client.is_empty() {
                headers.push(("x-forwarded-for", client));
            }
            let got = ask(service, NOW, UNLOCK, &headers, "password=wrong").await;
            statuses.push(got.status);
        }
        statuses
    };
    let slowed = [403, 403, 403, 403, 403, 403, 429, 429];
    for client in ["", "192.0.2.1, 192.0.2.2", "10.0.0.1", "fd00::1"] {
        // Each has the pace of the site, so a new one.
        let service = service(Side::Internet, fixture.directory.path(), Scheme::Https);
        assert_eq!(guess(&service, client).await, [403; 8], "{client:?}");
    }
    assert_eq!(guess(&fixture.internet, "192.0.2.1").await, slowed);
    assert_eq!(guess(&fixture.lan, "10.0.0.1").await, slowed);
}

#[test]
fn the_warning_comes_once_an_hour() {
    let fixture = fixture();
    let warn = |now| is_due(&fixture.internet.warned, WARNING_MS, now);
    assert!(warn(NOW));
    assert!(!warn(NOW));
    assert!(!warn(NOW + 3_599_999));
    assert!(warn(NOW + 3_600_000));
    assert!(!warn(NOW + 3_600_001));
    assert!(warn(NOW - 86_400_000), "the clock was set back");
}

#[tokio::test]
async fn wrong_passwords_slow_a_visitor_down() {
    let fixture = fixture();
    let service = &fixture.internet;
    for _ in 0..6 {
        let got = unlock(service, NOW, OPEN, "wrong").await;
        assert_eq!((got.status, got.body), (403, WRONG_PASSWORD.html()));
        assert_eq!(got.headers, set(HeaderSet::PageForm, &[HTML]));
    }
    let got = unlock(service, NOW, OPEN, RIGHT).await;
    assert_eq!(
        (got.status, got.body),
        (429, WaitTexts::new(1).page().html())
    );
    assert_eq!(
        got.headers,
        set(HeaderSet::PageForm, &[HTML, ("retry-after", "1")])
    );
    // The other side counts for itself, and the wait ends.
    assert_eq!(unlock(&fixture.lan, NOW, OPEN, RIGHT).await.status, 303);
    assert_eq!(unlock(service, NOW + 1_000, OPEN, RIGHT).await.status, 303);
    // The right password cleared the count.
    assert_eq!(
        unlock(service, NOW + 1_000, OPEN, "wrong").await.status,
        403
    );
}

#[test]
fn the_time_to_wait_is_in_whole_seconds() {
    for (ms, seconds) in [
        (-5, "1"),
        (0, "1"),
        (1, "1"),
        (999, "1"),
        (1_000, "1"),
        (1_001, "2"),
        (600_000, "600"),
    ] {
        let answer = answer::too_many_attempts(ms);
        assert_eq!(answer.headers()[RETRY_AFTER], seconds, "{ms}");
    }
}

/// A password that was not checked is no wrong one.
#[tokio::test]
async fn a_hash_that_cannot_be_used_costs_nobody_an_attempt() {
    let fixture = fixture();
    let mut broken = contents(1, vec![key(1)]);
    for site in &mut broken.sites {
        if let Some(password) = &mut site.password {
            "nothing".clone_into(&mut password.hash);
        }
    }
    write(fixture.directory.path(), &broken).unwrap();
    for _ in 0..8 {
        let got = unlock(&fixture.lan, NOW, OPEN, RIGHT).await;
        assert_eq!((got.status, got.body), (503, ERROR.html()));
    }
}

/// The answer says one second, so one second is enough, also for somebody who had to wait for ten minutes before.
#[tokio::test]
async fn whoever_met_a_busy_process_gets_in_a_second_later() {
    let fixture = fixture();
    let mut service = service(Side::Lan, fixture.directory.path(), Scheme::Https);
    let mut now = NOW;
    let mut waited = 0;
    // 16 wrong ones, and a refused one after each from the sixth on. A few more, so that this ends when nobody is ever refused.
    for _attempt in 0..40 {
        if waited == 600 {
            break;
        }
        let got = unlock(&service, now, OPEN, "wrong").await;
        if got.status == 429 {
            waited = got.header(&RETRY_AFTER).unwrap().parse().unwrap();
            assert_eq!(got.body, WaitTexts::new(waited).page().html());
            now += i64::try_from(waited).unwrap() * 1_000;
        } else {
            assert_eq!(got.status, 403);
        }
    }
    assert_eq!(waited, 600, "the longest wait never came");
    let checks = std::mem::replace(&mut service.checks, Checks::new(0, MAX_WAIT));
    let got = unlock(&service, now, OPEN, RIGHT).await;
    assert_eq!((got.status, got.header(&RETRY_AFTER)), (429, Some("1")));
    service.checks = checks;
    assert_eq!(unlock(&service, now + 1_000, OPEN, RIGHT).await.status, 303);
}

#[tokio::test]
async fn a_busy_process_costs_nobody_an_attempt() {
    let fixture = fixture();
    let mut service = service(Side::Lan, fixture.directory.path(), Scheme::Https);
    service.checks = Checks::new(0, MAX_WAIT);
    for _ in 0..8 {
        let got = unlock(&service, NOW, OPEN, RIGHT).await;
        assert_eq!(got.status, 429);
    }
    service.checks = Checks::new(1, MAX_WAIT);
    assert_eq!(unlock(&service, NOW, OPEN, RIGHT).await.status, 303);
}

#[tokio::test]
async fn without_the_file_nobody_gets_in() {
    let fixture = fixture();
    let service = &fixture.internet;
    let cookie = unlock(service, NOW, OPEN, RIGHT).await.cookie();
    let health = async |service| ask(service, NOW, ("GET", "/healthz"), &[], "").await.status;
    assert_eq!(health(&fixture.lan).await, 204);
    assert_eq!(health(service).await, 404, "nothing for the internet");
    std::fs::remove_file(fixture.directory.path().join(FILE_NAME)).unwrap();
    let closed = Got {
        status: 503,
        headers: set(HeaderSet::Page, &[HTML]),
        body: ERROR.html(),
    };
    for host in [OPEN, HOME, "never.example.org", "localhost"] {
        assert_eq!(authorize(service, NOW, host, &[&cookie]).await, closed);
        assert_eq!(unlock(service, NOW, host, RIGHT).await, closed);
    }
    assert_eq!(health(&fixture.lan).await, 503);
    assert_eq!(health(service).await, 404);
    // As soon as it is back, everything is as before.
    write(fixture.directory.path(), &contents(1, vec![key(1)])).unwrap();
    assert_eq!(authorize(service, NOW, OPEN, &[&cookie]).await.status, 204);
    // A site that is gone from the file is gone.
    write(
        fixture.directory.path(),
        &Contents {
            mark: Mark([1; 16]),
            sites: Vec::new(),
            keys: vec![key(1)],
        },
    )
    .unwrap();
    assert_eq!(authorize(service, NOW, OPEN, &[&cookie]).await.status, 404);
}

#[test]
fn the_clock_is_that_of_the_system() {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let now = now_ms().div_euclid(1000);
    assert!((0..=2).contains(&(now - i64::try_from(seconds).unwrap())));
}
