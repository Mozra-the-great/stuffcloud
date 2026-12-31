//! Sites without an account (#54, ADR 0083) through the whole app: what the key opens and what it does not, from where, how much, and for how long.
//!
//! The acceptance of the issue: a client without an account cannot make a public, permanent or scripted site, cannot make one public, and
//! cannot make any where the zone does not allow it, whatever it sends.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_app::auth::{Authentication, KeyCaller};
use stuffcloud_app::resource::rfc3339;
use stuffcloud_app::server::declared_routes;
use stuffcloud_app::site_work::{keep_time, spawn_store_keeper};
use stuffcloud_core::policy::Requirement;
use stuffcloud_core::token::Token;
use stuffcloud_core::zone::Zone;
use stuffcloud_db::{Preconditions, WriteContext, token_hash};
use tower::ServiceExt as _;

use crate::common::{Browser, EPOCH, Policy, Reply, TestApp, csrf_headers};
use crate::hosted::{DAY, Fault, Hosted, When, eventually, open_zone, put_zone};

const HOSTING: &str = "/api/v1/anonymous-hosting";
const SITES: &str = "/api/v1/anonymous-sites";
const SITE: &str = "/api/v1/anonymous-site";
const HOUR: i64 = 3_600_000;

/// A zone like [`open_zone`] that also takes sites without an account.
pub(crate) fn zone_for_all() -> Zone {
    Zone {
        anonymous_hosting: true,
        ..open_zone()
    }
}

/// Somebody in the local network without an account.
#[derive(Debug, Clone)]
pub(crate) struct Visitor {
    from: IpAddr,
    headers: Vec<(String, String)>,
}

impl Visitor {
    pub(crate) fn at(from: &str) -> Self {
        Self {
            from: from.parse().unwrap(),
            headers: csrf_headers(),
        }
    }

    pub(crate) fn with_key(&self, key: &str) -> Self {
        self.with("authorization", &format!("SiteKey {key}"))
    }

    pub(crate) fn with(&self, name: &str, value: &str) -> Self {
        let mut other = self.clone();
        other.headers.push((name.to_owned(), value.to_owned()));
        other
    }

    /// The same in a browser that somebody logged in with.
    pub(crate) fn with_session(&self, browser: &Browser) -> Self {
        let mut other = self
            .without("origin")
            .without("x-csrf-token")
            .without("cookie");
        other.headers.extend(browser.write_headers());
        other
    }

    fn without(&self, name: &str) -> Self {
        let mut other = self.clone();
        other.headers.retain(|(known, _)| known != name);
        other
    }

    pub(crate) fn request(&self, method: &Method, path: &str, body: Body) -> Request<Body> {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        let mut request = request.body(body).unwrap();
        let peer = ConnectInfo(SocketAddr::from((self.from, 40000)));
        let _none = request.extensions_mut().insert(peer);
        request
    }

    pub(crate) async fn ask(
        &self,
        app: &TestApp,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Reply {
        let sender = match &body {
            Some(_) => self.with("content-type", "application/json"),
            None => self.clone(),
        };
        let body = body.map_or_else(Body::empty, |json| Body::from(json.to_string()));
        app.send(sender.request(&method, path, body)).await
    }

    async fn upload(&self, app: &TestApp, version: &str, file: &str, content: Vec<u8>) -> Reply {
        let path = format!("{SITE}/versions/{version}/files/{file}");
        let sender = self.with("content-length", &content.len().to_string());
        app.send(sender.request(&Method::PUT, &path, Body::from(content)))
            .await
    }

    pub(crate) async fn create(&self, app: &TestApp) -> Reply {
        let body = json!({"zone": "example.org"});
        self.ask(app, Method::POST, SITES, Some(body)).await
    }

    /// Makes a site and returns whoever has its key, and its name.
    pub(crate) async fn made(&self, app: &TestApp) -> (Self, String) {
        let made = self.create(app).await;
        assert_eq!(made.status, 201, "{}", made.text());
        let made = made.json();
        let name = made["resource"]["meta"]["name"].as_str().unwrap();
        (
            self.with_key(made["key"].as_str().unwrap()),
            name.to_owned(),
        )
    }

    /// Starts a version of the site of the key and returns its id.
    async fn start(&self, app: &TestApp) -> String {
        let path = format!("{SITE}/versions");
        let started = self.ask(app, Method::POST, &path, None).await;
        assert_eq!(started.status, 201, "{}", started.text());
        let id = started.json()["resource"]["meta"]["version"]["id"].clone();
        id.as_str().unwrap().to_owned()
    }

    async fn publish_version(&self, app: &TestApp, version: &str, body: Value) -> Reply {
        let path = format!("{SITE}/versions/{version}/publish");
        self.ask(app, Method::POST, &path, Some(body)).await
    }

    /// Sends `index.html` and publishes it.
    pub(crate) async fn publish(&self, app: &TestApp, content: &str) -> Reply {
        let version = self.start(app).await;
        let sent = self.upload(app, &version, "index.html", content.into());
        let sent = sent.await;
        assert_eq!(sent.status, 201, "{}", sent.text());
        self.publish_version(app, &version, json!({})).await
    }

    async fn meta(&self, app: &TestApp) -> Value {
        let read = self.ask(app, Method::GET, SITE, None).await;
        assert_eq!(read.status, 200, "{}", read.text());
        read.json()["meta"].clone()
    }

    pub(crate) async fn act(&self, app: &TestApp, what: &str) -> Reply {
        self.ask(app, Method::POST, &format!("{SITE}/{what}"), None)
            .await
    }

    async fn lifetime(&self, app: &TestApp, lifetime: &str) -> Reply {
        let body = json!({"lifetime": lifetime});
        self.ask(app, Method::PUT, &format!("{SITE}/lifetime"), Some(body))
            .await
    }
}

/// An app whose zone `example.org` takes sites without an account, and somebody in its network.
pub(crate) async fn open() -> (Hosted, Visitor) {
    let hosted = Hosted::new().await;
    put_zone(&hosted.app, "example.org", &zone_for_all());
    (hosted, Visitor::at("192.168.1.20"))
}

pub(crate) fn settings(app: &TestApp, group: &str, document: &Value) {
    let ctx = WriteContext {
        now: EPOCH,
        actor: None,
        dry_run: false,
    };
    let none = Preconditions::default();
    let _written = app
        .db
        .put("settings", group, &document.to_string(), &none, &ctx)
        .unwrap();
}

pub(crate) fn limits(changes: &Value) -> Value {
    let mut document = json!({
        "site_megabytes": 10, "site_files": 100, "site_folders": 100, "max_days": 30, "sites": 100, "storage_megabytes": 1000, "networks": [],
    });
    for (name, value) in changes.as_object().unwrap() {
        document[name] = value.clone();
    }
    document
}

fn detail(reply: &Reply, status: u16, slug: &str) -> String {
    let problem = reply.problem(status, slug);
    problem["detail"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn a_site_without_an_account_from_its_start_to_its_end() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let options = visitor.ask(app, Method::GET, HOSTING, None).await;
    assert_eq!(options.status, 200, "{}", options.text());
    let options = options.json();
    let zones = &options["zones"];
    assert_eq!(zones.pointer("/0/domain"), Some(&json!("example.org")));
    assert_eq!(zones[0]["site_base"], "example.org");
    assert_eq!(zones.as_array().unwrap().len(), 1);
    assert_eq!(
        options,
        json!({
            "available": true,
            "zones": zones,
            "default_lifetime": "30d",
            "max_days": 30,
            "site_limits": {"bytes": 10_000_000, "files": 100, "folders": 100},
            "texts": {"files": 50, "file_bytes": 1_000_000, "bytes": 2_000_000},
            "entry_bytes": 4096,
        })
    );

    let made = visitor.create(app).await;
    assert_eq!(made.status, 201, "{}", made.text());
    assert_eq!(made.header("cache-control"), Some("no-store"));
    let document = made.json();
    let secret = document["key"].as_str().unwrap();
    assert_eq!(secret.len(), 64);
    let site = &document["resource"];
    assert_eq!(
        (
            &document["result"],
            &document["dry_run"],
            &site["visibility"]
        ),
        (&json!("created"), &json!(false), &json!("internal"))
    );
    let meta = &site["meta"];
    assert_eq!(meta["name_chosen"], false);
    assert_eq!(meta["state"], "draft");
    let name = meta["name"].as_str().unwrap().to_owned();
    let holder = visitor.with_key(secret);

    let published = holder.publish(app, "<h1>one</h1>").await;
    assert_eq!(published.status, 200, "{}", published.text());
    assert_eq!(hosted.served(), [format!("example.org/{name}/index.html")]);
    assert_eq!(hosted.routes().len(), 1);
    // The kind of the route decides the headers: no scripts, and no way in from the internet.
    assert!(hosted.routes()[0].ends_with(".internal-anonymous"));
    let read = holder.ask(app, Method::GET, SITE, None).await;
    assert_eq!(read.header("etag"), read.json()["meta"]["etag"].as_str());
    let meta = &read.json()["meta"];
    assert_eq!(meta["state"], "published");
    assert_eq!(meta["expires_at"], rfc3339(EPOCH + 30 * DAY).unwrap());

    // Another version instead of it, without a new end.
    app.clock.advance(DAY);
    assert_eq!(holder.publish(app, "<h1>two</h1>").await.status, 200);
    let end = rfc3339(EPOCH + 30 * DAY).unwrap();
    assert_eq!(holder.meta(app).await["expires_at"], end);

    let down = holder.act(app, "take-down").await;
    assert_eq!(down.json()["resource"]["meta"]["state"], "unpublished");
    assert_eq!(hosted.routes(), Vec::<String>::new());
    let up = holder.act(app, "put-up").await;
    assert_eq!(up.json()["resource"]["meta"]["state"], "published");
    assert_eq!(hosted.routes().len(), 1);
    let shorter = holder.lifetime(app, "1d").await;
    assert_eq!(shorter.status, 200, "{}", shorter.text());
    let end = rfc3339(EPOCH + 2 * DAY).unwrap();
    assert_eq!(holder.meta(app).await["expires_at"], end);

    let gone = holder.ask(app, Method::DELETE, SITE, None).await;
    assert_eq!(gone.json()["result"], "deleted");
    assert!(gone.json().get("resource").is_none());
    assert_eq!(hosted.routes(), Vec::<String>::new());
    let after = holder.ask(app, Method::GET, SITE, None).await;
    let _problem = after.problem(401, "unauthenticated");
    hosted.keep_store().await;
    assert_eq!(hosted.served(), Vec::<String>::new());
    let row = "site:1/key".to_owned();
    assert_eq!(hosted.actors_of_sites("created"), ["anonymous"]);
    assert_eq!(hosted.actors_of_sites("deleted"), [row]);
}

/// The key is in the one answer that makes it. The database has its hash, and nothing else has a trace of it.
#[tokio::test]
async fn the_key_is_shown_once() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let made = visitor.create(app).await.json();
    let secret = made["key"].as_str().unwrap();
    let holder = visitor.with_key(secret);
    let published = holder.publish(app, "hello").await.text();
    let read = holder.ask(app, Method::GET, SITE, None).await.text();
    let sites = hosted.ask(&hosted.root, Method::GET, "/api/v1/admin/sites", None);
    let seen = [published, read, sites.await.text(), hosted.log.text()];
    assert!(seen.iter().all(|text| !text.contains(secret)));
    let row = "SELECT count(*) FROM site_keys WHERE length(token_hash) = 32";
    assert_eq!(hosted.number(row), 1);
    let file = std::fs::read(app.dir.path().join("test.sqlite3")).unwrap();
    let found = |needle: &[u8]| file.windows(needle.len()).any(|part| part == needle);
    assert!(!found(secret.as_bytes()));

    // A dry run makes neither.
    let body = Some(json!({"zone": "example.org"}));
    let path = format!("{SITES}?dry_run=true");
    let dry = visitor.ask(app, Method::POST, &path, body).await;
    assert_eq!(dry.status, 200);
    assert_eq!(dry.json()["dry_run"], true);
    assert!(dry.json().get("key").is_none());
    assert_eq!(hosted.number("SELECT count(*) FROM sites"), 1);
}

/// The routes for a key, each with a request that a key would be allowed to send.
fn key_routes(version: &str) -> Vec<(Method, String, Option<Value>)> {
    let version = format!("{SITE}/versions/{version}");
    let lifetime = json!({"lifetime": "1d"});
    let text = json!({"title": "", "files": [{"name": "a.md", "content": "a"}]});
    vec![
        (Method::GET, SITE.to_owned(), None),
        (Method::GET, format!("{SITE}/text"), None),
        (Method::PUT, format!("{SITE}/text"), Some(text)),
        (Method::GET, format!("{version}/files"), None),
        (Method::PUT, format!("{version}/files/a.txt"), None),
        (Method::DELETE, format!("{version}/files/index.html"), None),
        (Method::POST, format!("{version}/publish"), Some(json!({}))),
        (Method::DELETE, version, None),
        (Method::POST, format!("{SITE}/versions"), None),
        (Method::PUT, format!("{SITE}/lifetime"), Some(lifetime)),
        (Method::POST, format!("{SITE}/take-down"), None),
        (Method::POST, format!("{SITE}/put-up"), None),
        (Method::DELETE, SITE.to_owned(), None),
    ]
}

/// A site with a published version and another one on its way in.
async fn with_two_versions(app: &TestApp, visitor: &Visitor) -> (Visitor, String) {
    let (holder, _name) = visitor.made(app).await;
    assert_eq!(holder.publish(app, "one").await.status, 200);
    let version = holder.start(app).await;
    let sent = holder.upload(app, &version, "index.html", b"two".to_vec());
    assert_eq!(sent.await.status, 201);
    (holder, version)
}

fn rows(hosted: &Hosted) -> (i64, i64) {
    (
        hosted.number("SELECT count(*) FROM audit_log"),
        hosted.number("SELECT coalesce(sum(updated_at), 0) + count(*) FROM sites"),
    )
}

#[tokio::test]
async fn every_route_for_a_key_needs_the_right_one() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (holder, version) = with_two_versions(app, &visitor).await;
    let declared: Vec<_> = declared_routes()
        .into_iter()
        .filter(|route| route.requirement == Requirement::SiteKey)
        .collect();
    let routes = key_routes(&version);
    assert_eq!(declared.len(), routes.len());
    let before = rows(&hosted);
    // Whatever is wrong with a key, the answer is the same. Without one the guard says what is needed.
    let (unknown, short) = ("0".repeat(64), "0".repeat(63));
    let mut answers = std::collections::BTreeSet::new();
    for (method, path, body) in &routes {
        for wrong in ["", "abc", unknown.as_str(), short.as_str(), "Bearer"] {
            let reply = visitor.with_key(wrong);
            let reply = reply.ask(app, method.clone(), path, body.clone()).await;
            let said = detail(&reply, 401, "unauthenticated");
            let _new = answers.insert(said);
        }
        for nobody in [
            &visitor,
            &visitor.with_session(&hosted.alice),
            &visitor.with_session(&hosted.root),
        ] {
            let reply = nobody.ask(app, method.clone(), path, body.clone()).await;
            let said = detail(&reply, 401, "unauthenticated");
            assert!(said.contains("after the word SiteKey"), "{said}");
        }
    }
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert!(
        answers
            .first()
            .unwrap()
            .starts_with("this key opens no site")
    );
    assert_eq!(rows(&hosted), before);
    // The right one opens every one of them, also when a session came along.
    for (method, path, body) in routes {
        let mut asking = holder.with_session(&hosted.alice);
        if method == Method::PUT && body.is_none() {
            asking = asking.with("content-length", "0");
        }
        let reply = asking.ask(app, method.clone(), &path, body).await;
        // It drops the version before it asks for the next one.
        let status = reply.status.as_u16();
        assert!(
            status != 401 && status != 403 && status < 500,
            "{method} {path}: {}",
            reply.text()
        );
    }
}

/// A key says which site it is for, so no address leads to another one. The id of a version is no way either.
#[tokio::test]
async fn a_key_reaches_its_own_site_only() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (first, version) = with_two_versions(app, &visitor).await;
    let (second, _name) = visitor.made(app).await;
    let other = first.meta(app).await;
    for (method, path, body) in key_routes(&version) {
        if !path.contains(&version) {
            continue;
        }
        let asking = second.with("content-length", "0");
        let asking = if method == Method::PUT {
            asking
        } else {
            second.clone()
        };
        let reply = asking.ask(app, method, &path, body).await;
        let said = detail(&reply, 404, "not-found");
        assert_eq!(said, "the site has no such version");
    }
    assert_eq!(first.meta(app).await, other);
    let gone = second.ask(app, Method::DELETE, SITE, None).await;
    assert_eq!(gone.status, 200);
    assert_eq!(first.meta(app).await, other);
}

/// Every other route of the app treats a key like nobody: there is no way to a public address, a chosen name, an archive, a password,
/// an edit link or an account.
#[tokio::test]
async fn a_key_opens_nothing_else() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (holder, name) = visitor.made(app).await;
    let mut tried = 0;
    for route in declared_routes() {
        if matches!(
            route.requirement,
            Requirement::SiteKey | Requirement::Public
        ) {
            continue;
        }
        let path = route
            .path
            .replace("{domain}", "example.org")
            .replace("{name}", &name);
        let body = (route.method == Method::PUT).then(|| json!({"visibility": "public"}));
        let reply = holder.ask(app, route.method.clone(), &path, body).await;
        assert_eq!(reply.status, 401, "{} {path}", route.method);
        tried += 1;
    }
    assert!(tried > 100, "only {tried}");
    assert_eq!(
        hosted.number("SELECT count(*) FROM sites WHERE visibility = 'internal'"),
        1
    );
    // Not for an account either: the site is nobody's.
    let path = format!("/api/v1/sites/example.org/{name}");
    assert_eq!(hosted.get(&path).await.status, 404);
    let public = json!({"visibility": "public"});
    let taken = hosted
        .ask(&hosted.alice, Method::PUT, &path, Some(public))
        .await;
    assert_ne!(taken.status, 200, "{}", taken.text());
    assert_eq!(holder.meta(app).await["name"], name);
}

/// What a client can say about a new site is its zone.
#[tokio::test]
async fn nobody_asks_for_more_than_a_zone() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    for more in [
        json!({"zone": "example.org", "visibility": "public"}),
        json!({"zone": "example.org", "visibility": "internal"}),
        json!({"zone": "example.org", "name": "garden"}),
        json!({"zone": "example.org", "lifetime": "permanent"}),
        json!({}),
    ] {
        let reply = visitor.ask(app, Method::POST, SITES, Some(more)).await;
        assert!(
            [400, 422].contains(&reply.status.as_u16()),
            "{}",
            reply.text()
        );
    }
    assert!(!hosted.db_has_site());
    // The routes for accounts are closed, whatever the zone says.
    let site = Some(json!({"zone": "example.org", "visibility": "internal"}));
    let reply = visitor.ask(app, Method::POST, "/api/v1/sites", site).await;
    let _problem = reply.problem(401, "unauthenticated");
}

#[tokio::test]
async fn a_session_or_a_token_makes_such_a_site_as_a_stranger() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let alice = visitor.with_session(&hosted.alice);
    let made = alice.create(app).await;
    assert_eq!(made.status, 201, "{}", made.text());
    assert_eq!(hosted.actors_of_sites("created"), ["anonymous"]);
    assert_eq!(
        hosted.number("SELECT count(*) FROM sites WHERE owner_id IS NULL"),
        1
    );
    assert_eq!(hosted.get("/api/v1/sites").await.json()["sites"], json!([]));
}

/// A site ends, and at the latest thirty days after it was first published, whatever is asked for.
#[tokio::test]
async fn no_such_site_stays() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (holder, _name) = visitor.made(app).await;
    let version = holder.start(app).await;
    let sent = holder.upload(app, &version, "index.html", b"hello".to_vec());
    assert_eq!(sent.await.status, 201);
    let at = |days: i64, more: i64| rfc3339(EPOCH + days * DAY + more).unwrap();
    for (long, why) in [
        ("permanent".to_owned(), "account"),
        (at(90, 0), "at most 30 days"),
        (at(30, 1000), "at most 30 days"),
    ] {
        let body = json!({"lifetime": long});
        let refused = holder.publish_version(app, &version, body).await;
        let problem = refused.problem(422, "validation-failed");
        let said = problem["errors"][0]["detail"].as_str().unwrap();
        assert!(said.contains(why), "{long}: {said}");
    }
    let body = json!({"lifetime": at(30, 0)});
    let published = holder.publish_version(app, &version, body).await;
    assert_eq!(published.status, 200, "{}", published.text());
    app.clock.advance(10 * DAY);
    for long in ["permanent".to_owned(), "30d".to_owned(), at(30, 1000)] {
        let refused = holder.lifetime(app, &long).await;
        let _problem = refused.problem(422, "validation-failed");
    }
    assert_eq!(holder.lifetime(app, "7d").await.status, 200);
    assert_eq!(holder.lifetime(app, &at(30, 0)).await.status, 200);

    // Over: offline, and gone with its key a day later.
    app.clock.advance(20 * DAY);
    keep_time(&app.state).await.unwrap();
    assert_eq!(hosted.routes(), Vec::<String>::new());
    assert_eq!(holder.meta(app).await["state"], "expired");
    let _problem = holder
        .lifetime(app, "1d")
        .await
        .problem(422, "validation-failed");
    // The clock for that goes no further than an hour with one look at the time.
    let mut hours = 0;
    while hosted.db_has_site() {
        app.clock.advance(HOUR);
        keep_time(&app.state).await.unwrap();
        hours += 1;
        assert!(hours < 1000, "the site stays for ever");
    }
    assert_eq!(hours, 24);
    let after = holder.ask(app, Method::GET, SITE, None).await;
    let _problem = after.problem(401, "unauthenticated");
}

/// What was made and never shown to anybody goes after a day, with what was uploaded, also when files still come.
#[tokio::test]
async fn a_site_that_is_not_published_is_deleted_after_a_day() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (empty, _name) = visitor.made(app).await;
    let (filled, _name) = visitor.made(app).await;
    let (online, _name) = visitor.made(app).await;
    assert_eq!(online.publish(app, "hello").await.status, 200);
    let version = filled.start(app).await;
    app.clock.advance(DAY - 1);
    let sent = filled.upload(app, &version, "index.html", b"hello".to_vec());
    assert_eq!(sent.await.status, 201);
    keep_time(&app.state).await.unwrap();
    assert_eq!(hosted.number("SELECT count(*) FROM sites"), 3);
    assert_eq!(hosted.unserved().len(), 1);
    app.clock.advance(1);
    keep_time(&app.state).await.unwrap();
    assert_eq!(hosted.number("SELECT count(*) FROM sites"), 1);
    for holder in [empty, filled] {
        let after = holder.ask(app, Method::GET, SITE, None).await;
        let _problem = after.problem(401, "unauthenticated");
    }
    assert_eq!(online.meta(app).await["state"], "published");
    hosted.keep_store().await;
    assert_eq!(hosted.unserved(), Vec::<String>::new());
    assert_eq!(hosted.logged("anonymous=2"), 1);
}

/// Whoever deletes such a site wakes the store keeper, which comes once an hour here, and nobody else does.
#[tokio::test]
async fn the_files_of_a_deleted_site_go_at_once() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let keeper = spawn_store_keeper(app.state.clone(), Duration::from_hours(1)).unwrap();
    eventually(|| hosted.store.calls().contains(&"sweep")).await;
    let (one, _name) = visitor.made(app).await;
    let (other, _name) = visitor.made(app).await;
    for holder in [&one, &other] {
        assert_eq!(holder.publish(app, "hello").await.status, 200);
    }
    let _before = hosted.store.calls();
    // What fails waits for the next pass, so one more pass would be seen.
    hosted.store.fail("remove", Fault::Broken(When::Before));
    let deleted = one.ask(app, Method::DELETE, SITE, None).await;
    assert_eq!(deleted.status, 200, "{}", deleted.text());
    eventually(|| hosted.logged("deleting files") == 1).await;
    let trial = format!("{SITE}?dry_run=true");
    let trial = other.ask(app, Method::DELETE, &trial, None).await;
    assert_eq!(trial.json()["dry_run"], true);
    for step in ["take-down", "put-up"] {
        assert_eq!(other.act(app, step).await.status, 200);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(hosted.store.calls(), ["remove"]);
    assert_eq!(hosted.served().len(), 2);
    let deleted = other.ask(app, Method::DELETE, SITE, None).await;
    assert_eq!(deleted.status, 200, "{}", deleted.text());
    eventually(|| hosted.served().is_empty()).await;

    // One that nobody published goes with what was uploaded.
    let (draft, _name) = visitor.made(app).await;
    let version = draft.start(app).await;
    let sent = draft.upload(app, &version, "index.html", b"hello".to_vec());
    assert_eq!(sent.await.status, 201);
    assert_eq!(hosted.unserved().len(), 1);
    app.clock.advance(DAY);
    keep_time(&app.state).await.unwrap();
    eventually(|| hosted.unserved().is_empty()).await;
    keeper.abort();
}

/// A zone that takes no such sites, one that is switched off and one that does not exist get the same answer.
#[tokio::test]
async fn a_zone_has_to_allow_it() {
    let hosted = Hosted::new().await;
    let (app, visitor) = (&hosted.app, Visitor::at("10.0.0.7"));
    let off = Zone {
        enabled: false,
        ..zone_for_all()
    };
    put_zone(app, "example.net", &off);
    let mut answers = std::collections::BTreeSet::new();
    for zone in ["example.org", "example.net", "example.com"] {
        let body = Some(json!({"zone": zone}));
        let refused = visitor.ask(app, Method::POST, SITES, body).await;
        let _new = answers.insert(detail(&refused, 403, "forbidden"));
    }
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert!(
        answers
            .first()
            .unwrap()
            .starts_with("there is no zone of this name")
    );
    let options = visitor.ask(app, Method::GET, HOSTING, None).await.json();
    assert_eq!(
        (&options["available"], &options["zones"]),
        (&json!(false), &json!([]))
    );
    assert!(!hosted.db_has_site());
}

/// An admin changes the zone `example.org`.
async fn switch(hosted: &Hosted, zone: &Zone) {
    let zone = Some(serde_json::to_value(zone).unwrap());
    let path = "/api/v1/zones/example.org";
    let written = hosted.ask(&hosted.root, Method::PUT, path, zone).await;
    assert_eq!(written.status, 200, "{}", written.text());
}

/// The admin's switch: the sites are offline at once, nothing more is written, and their holders can still look and delete.
#[tokio::test]
async fn the_sites_go_offline_with_the_switch_of_the_zone() {
    for closed in [
        open_zone(),
        Zone {
            enabled: false,
            ..zone_for_all()
        },
    ] {
        let (hosted, visitor) = open().await;
        let app = &hosted.app;
        let (holder, version) = with_two_versions(app, &visitor).await;
        assert_eq!(hosted.routes().len(), 1);
        switch(&hosted, &closed).await;
        assert_eq!(hosted.routes(), Vec::<String>::new());
        let upload = holder.upload(app, &version, "a.txt", b"a".to_vec()).await;
        let publish = holder.publish_version(app, &version, json!({})).await;
        let longer = holder.lifetime(app, "7d").await;
        for refused in [upload, publish, longer] {
            let _problem = refused.problem(403, "forbidden");
        }
        assert_eq!(holder.meta(app).await["state"], "published");
        // Switched on again it is back.
        switch(&hosted, &zone_for_all()).await;
        assert_eq!(hosted.routes().len(), 1);
        switch(&hosted, &closed).await;
        assert_eq!(holder.act(app, "take-down").await.status, 200);
        let _problem = holder.act(app, "put-up").await.problem(403, "forbidden");
        let gone = holder.ask(app, Method::DELETE, SITE, None).await;
        assert_eq!(gone.status, 200, "{}", gone.text());
    }
}

/// Nobody hosts like this from elsewhere, or when nobody can say from where: neither with a key nor without one.
#[tokio::test]
async fn it_works_in_the_local_network_only() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (holder, version) = with_two_versions(app, &visitor).await;
    let before = rows(&hosted);
    let marks = [
        "cf-connecting-ip",
        "x-stuffcloud-unknown-proxy",
        "x-forwarded-for",
        "forwarded",
        "x-real-ip",
        "true-client-ip",
        "x-client-ip",
        "x-original-forwarded-for",
        "x-forwarded-host",
        "x-forwarded-port",
        "x-forwarded-proto",
        "x-forwarded-server",
        "via",
    ];
    let elsewhere = |visitor: &Visitor, from: &str| Visitor {
        from: from.parse().unwrap(),
        ..visitor.clone()
    };
    let ways = |visitor: &Visitor| {
        let mut ways = ["203.0.113.9", "2001:db8::9", "100.64.0.9"]
            .map(|from| elsewhere(visitor, from))
            .to_vec();
        ways.extend(marks.map(|name| visitor.with(name, "192.168.1.21")));
        ways
    };
    for outside in ways(&holder) {
        for (method, path, body) in key_routes(&version) {
            let reply = outside.ask(app, method, &path, body).await;
            let said = detail(&reply, 403, "forbidden");
            assert!(said.contains("only from the local network"), "{said}");
        }
    }
    // Whether a key is one is no matter there.
    let wrong = elsewhere(&visitor.with_key("abc"), "203.0.113.9");
    let reply = wrong.ask(app, Method::GET, SITE, None).await;
    let _problem = reply.problem(403, "forbidden");
    for outside in ways(&visitor) {
        let _problem = outside.create(app).await.problem(403, "forbidden");
        let options = outside.ask(app, Method::GET, HOSTING, None).await;
        assert_eq!(options.status, 200);
        assert_eq!(options.json()["available"], false);
        assert_eq!(options.json()["zones"], json!([]));
    }
    // A request that nobody can say anything about.
    let body = Some(json!({"zone": "example.org"}));
    let reply = app
        .call(Method::POST, SITES, &csrf_headers(), body.as_ref())
        .await;
    let _problem = reply.problem(403, "forbidden");
    assert_eq!(rows(&hosted), before);
    let metrics = app.get("/metrics").await.text();
    let count = ways(&visitor).len() * (key_routes("").len() + 1) + 2;
    let line = format!("stuffcloud_auth_rejections_total{{reason=\"not_local\"}} {count}\n");
    assert!(metrics.contains(&line), "{line}");
}

/// A listed proxy writes some of these headers itself and passes others on. What it does not know our Caddy says in a header of its own.
#[tokio::test]
async fn a_listed_proxy_says_who_is_local() {
    let app = TestApp::frozen_behind(Policy::Production, "192.0.2.10, 192.0.2.11").hosting_on();
    put_zone(&app, "example.org", &zone_for_all());
    let proxy = Visitor::at("192.0.2.10");
    for (headers, available) in [
        (vec![("x-forwarded-for", "192.168.1.21")], true),
        // Another listed one in front of it.
        (vec![("x-forwarded-for", "192.168.1.21, 192.0.2.11")], true),
        (
            vec![
                ("x-forwarded-for", "192.168.1.21"),
                ("x-forwarded-proto", "https"),
                ("x-real-ip", "192.168.1.21"),
                ("via", "1.1 proxy"),
            ],
            true,
        ),
        (vec![("x-forwarded-for", "203.0.113.9")], false),
        (vec![("x-forwarded-for", "100.64.0.9")], false),
        (vec![("x-real-ip", "192.168.1.21")], false),
        // It names the client elsewhere, and what the client wrote itself comes along.
        (
            vec![
                ("x-forwarded-for", "192.168.1.21"),
                ("forwarded", "for=192.168.1.21;proto=https"),
                ("true-client-ip", "192.168.1.21"),
                ("x-client-ip", "192.168.1.21"),
                ("x-original-forwarded-for", "192.168.1.21"),
            ],
            true,
        ),
        (
            vec![
                ("x-forwarded-for", "192.168.1.21"),
                ("x-real-ip", "203.0.113.9"),
            ],
            false,
        ),
        (
            vec![
                ("x-forwarded-for", "192.168.1.21"),
                ("true-client-ip", "203.0.113.9"),
            ],
            false,
        ),
        (
            vec![
                ("x-forwarded-for", "192.168.1.21"),
                ("x-client-ip", "203.0.113.9"),
            ],
            false,
        ),
        (
            vec![
                ("x-forwarded-for", "192.168.1.21"),
                ("x-original-forwarded-for", "203.0.113.9"),
            ],
            false,
        ),
        (
            vec![
                ("x-forwarded-for", "192.168.1.21"),
                ("forwarded", "for=203.0.113.9"),
            ],
            false,
        ),
        // The second line counts too, and so does what nobody can read.
        (
            vec![
                ("x-forwarded-for", "192.168.1.21"),
                ("x-real-ip", "192.168.1.21"),
                ("x-real-ip", "203.0.113.9"),
            ],
            false,
        ),
        (
            vec![
                ("x-forwarded-for", "192.168.1.21"),
                ("x-real-ip", "unknown"),
            ],
            false,
        ),
        (
            vec![
                ("x-forwarded-for", "192.168.1.21"),
                ("x-stuffcloud-unknown-proxy", "1"),
            ],
            false,
        ),
    ] {
        let sender = headers.iter().fold(proxy.clone(), |sender, (name, value)| {
            sender.with(name, value)
        });
        let options = sender.ask(&app, Method::GET, HOSTING, None).await;
        assert_eq!(options.status, 200);
        assert_eq!(options.json()["available"], available, "{headers:?}");
    }
}

/// An admin says which networks are local too (ADR 0085). That widens who is local and takes no doubt away: a proxy that nobody named and a header that
/// names somebody else keep everybody out.
#[tokio::test]
async fn an_admin_names_more_networks() {
    let (hosted, _visitor) = open().await;
    let app = &hosted.app;
    let available = async |app: &TestApp, visitor: Visitor| {
        let options = visitor.ask(app, Method::GET, HOSTING, None).await;
        assert_eq!(options.status, 200);
        options.json()["available"].as_bool().unwrap()
    };
    let addresses = ["2001:db8:12:7::9", "100.64.0.9", "198.51.100.9"];
    for address in addresses {
        assert!(!available(app, Visitor::at(address)).await, "{address}");
    }
    let networks = json!({"networks": ["2001:db8:12::/48", "100.64.0.0/10", "198.51.100.0/24"]});
    settings(app, "anonymous-sites", &limits(&networks));
    for address in addresses {
        let client = Visitor::at(address);
        assert!(available(app, client.clone()).await, "{address}");
        let (holder, _name) = client.made(app).await;
        assert_eq!(holder.meta(app).await["state"], "draft");
        for doubt in [
            "cf-connecting-ip",
            "x-stuffcloud-unknown-proxy",
            "x-forwarded-for",
            "forwarded",
            "x-real-ip",
            "via",
        ] {
            let doubtful = client.with(doubt, address);
            assert!(!available(app, doubtful).await, "{address} {doubt}");
            let reply = holder.with(doubt, address);
            let reply = reply.ask(app, Method::GET, SITE, None).await;
            let _problem = reply.problem(403, "forbidden");
        }
    }
    for outside in ["2001:db8:13::9", "198.51.101.9", "203.0.113.9"] {
        assert!(!available(app, Visitor::at(outside)).await, "{outside}");
    }
    assert!(available(app, Visitor::at("192.168.1.20")).await);
    // Whoever is taken out of the list is out at once, also with a key.
    let (holder, _name) = Visitor::at("198.51.100.9").made(app).await;
    settings(app, "anonymous-sites", &limits(&json!({})));
    let reply = holder.ask(app, Method::GET, SITE, None).await;
    let _problem = reply.problem(403, "forbidden");

    // Behind a listed proxy it is the client that counts, and every header that names one.
    let app = TestApp::frozen_behind(Policy::Production, "192.0.2.10").hosting_on();
    put_zone(&app, "example.org", &zone_for_all());
    settings(&app, "anonymous-sites", &limits(&networks));
    let behind = Visitor::at("192.0.2.10").with("x-forwarded-for", "198.51.100.9");
    for (name, value, local) in [
        ("x-real-ip", "198.51.100.9", true),
        ("x-real-ip", "203.0.113.9", false),
        ("forwarded", "for=\"[2001:db8:12::9]\"", true),
        ("forwarded", "for=\"[2001:db8:13::9]\"", false),
        ("cf-connecting-ip", "198.51.100.9", false),
        ("x-stuffcloud-unknown-proxy", "1", false),
    ] {
        assert_eq!(available(&app, behind.with(name, value)).await, local);
    }
    let further = Visitor::at("192.0.2.10").with("x-forwarded-for", "192.168.1.9, 198.51.100.9");
    assert!(!available(&app, further).await);
}

/// The group is refused with a network that is the internet, or that is written as another one, and says which.
#[tokio::test]
async fn a_network_has_to_be_one() {
    let (hosted, _visitor) = open().await;
    let path = "/api/v1/settings/anonymous-sites";
    let put = async |networks: Value, query: &str| {
        let body = limits(&json!({ "networks": networks }));
        let path = format!("{path}{query}");
        hosted
            .ask(&hosted.root, Method::PUT, &path, Some(body))
            .await
    };
    for (network, said) in [
        ("0.0.0.0/0", "strangers would count as local"),
        ("::/0", "strangers would count as local"),
        ("198.51.100.9/24", "write 198.51.100.0/24"),
        ("198.51.100.0", "not an address block"),
    ] {
        let refused = put(json!(["100.64.0.0/10", network]), "?dry_run=true").await;
        let problem = refused.problem(422, "validation-failed").to_string();
        assert!(problem.contains(said), "{problem}");
        assert!(problem.contains("/networks/1"), "{problem}");
    }
    let networks = json!(["2001:db8:12::/48"]);
    let dry = put(networks.clone(), "?dry_run=true").await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(hosted.get(path).await.status, 403);
    let read = async || {
        let read = hosted.ask(&hosted.root, Method::GET, path, None).await;
        read.json()["networks"].clone()
    };
    assert_ne!(read().await, networks);
    assert_eq!(put(networks.clone(), "").await.status, 201);
    assert_eq!(read().await, networks);
    // The whole document is sent, so a client that knows nothing of the list does not empty it.
    let mut old = limits(&json!({}));
    let _list = old.as_object_mut().unwrap().remove("networks");
    let refused = hosted.ask(&hosted.root, Method::PUT, path, Some(old)).await;
    let _problem = refused.problem(422, "validation-failed");
}

/// Another page in the browser of somebody in the network can neither make a site nor use a key, also when it knows one.
#[tokio::test]
async fn another_page_cannot_act_through_a_visitor() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (holder, version) = with_two_versions(app, &visitor).await;
    let before = rows(&hosted);
    let pages = |visitor: &Visitor| {
        [
            visitor
                .without("origin")
                .with("origin", "https://example.net"),
            visitor
                .without("origin")
                .with("origin", "https://garden.example.org"),
            visitor.without("origin").with("origin", "null"),
            visitor.without("origin"),
            visitor.with("sec-fetch-site", "cross-site"),
            visitor.with("sec-fetch-site", "same-site"),
            visitor.without("x-csrf-token"),
            visitor.without("cookie"),
        ]
    };
    for page in pages(&holder) {
        for (method, path, body) in key_routes(&version) {
            if method == Method::GET {
                continue;
            }
            let reply = page.ask(app, method, &path, body).await;
            let _problem = reply.problem(403, "csrf-rejected");
        }
    }
    for page in pages(&visitor) {
        let _problem = page.create(app).await.problem(403, "csrf-rejected");
    }
    assert_eq!(rows(&hosted), before);
    // A browser asks first for a header like this one, and is never told yes.
    let page = holder
        .without("origin")
        .with("origin", "https://example.net")
        .with("access-control-request-method", "DELETE")
        .with("access-control-request-headers", "authorization");
    for (method, path) in [
        (Method::OPTIONS, SITE),
        (Method::GET, SITE),
        (Method::OPTIONS, SITES),
    ] {
        let reply = page.ask(app, method, path, None).await;
        assert_eq!(reply.header("access-control-allow-origin"), None);
        assert_eq!(reply.header("access-control-allow-headers"), None);
    }
}

#[tokio::test]
async fn a_site_has_its_limits() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    settings(
        app,
        "anonymous-sites",
        &limits(&json!({"site_megabytes": 1, "site_files": 2})),
    );
    let (holder, _name) = visitor.made(app).await;
    let version = holder.start(app).await;
    // No program, and nothing that has no type.
    for name in ["setup.exe", "a.JAR"] {
        let refused = holder.upload(app, &version, name, b"x".to_vec()).await;
        let said = detail(&refused, 400, "bad-request");
        assert!(
            said.contains("no site can have a file of this type"),
            "{said}"
        );
    }
    let large = holder
        .upload(app, &version, "a.txt", vec![b'x'; 1_000_001])
        .await;
    let _problem = large.problem(409, "limit-reached");
    let whole = holder
        .upload(app, &version, "a.txt", vec![b'x'; 1_000_000])
        .await;
    assert_eq!(whole.status, 201, "{}", whole.text());
    let more = holder.upload(app, &version, "b.txt", vec![b'x'; 1]).await;
    let _problem = more.problem(409, "limit-reached");
    let empty = holder.upload(app, &version, "b.txt", Vec::new()).await;
    assert_eq!(empty.status, 201, "{}", empty.text());
    let third = holder.upload(app, &version, "c.txt", Vec::new()).await;
    let _problem = third.problem(409, "limit-reached");
    let list = format!("{SITE}/versions/{version}/files");
    let files = holder.ask(app, Method::GET, &list, None).await.json();
    let expected = json!([{"path": "a.txt", "size": 1_000_000}, {"path": "b.txt", "size": 0}]);
    assert_eq!(files["files"], expected);
    // Not even one file has the limit of an account.
    let account = hosted.get("/api/v1/hosting").await.json();
    assert_ne!(account["site_limits"]["files"], 2);
}

/// What strangers take is bounded for all of them together, and none of it is taken from accounts.
#[tokio::test]
async fn all_such_sites_share_one_limit() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    settings(
        app,
        "anonymous-sites",
        &limits(&json!({"sites": 2, "storage_megabytes": 1})),
    );
    let (one, _name) = visitor.made(app).await;
    let (other, _name) = Visitor::at("192.168.1.30").made(app).await;
    let full = Visitor::at("192.168.1.40").create(app).await;
    let said = detail(&full, 409, "limit-reached");
    assert!(
        said.starts_with("2 sites on this server were made without an account"),
        "{said}"
    );
    let (first, second) = (one.start(app).await, other.start(app).await);
    let sent = one.upload(app, &first, "a.txt", vec![b'x'; 600_000]).await;
    assert_eq!(sent.status, 201, "{}", sent.text());
    let full = other
        .upload(app, &second, "a.txt", vec![b'x'; 600_000])
        .await;
    let said = detail(&full, 409, "limit-reached");
    assert!(
        said.starts_with(
            "all sites on this server that were made without an account can take 1000000 bytes"
        ),
        "{said}"
    );
    assert!(
        said.ends_with("the sites of an account have room of their own"),
        "{said}"
    );
    let little = other
        .upload(app, &second, "a.txt", vec![b'x'; 300_000])
        .await;
    assert_eq!(little.status, 201, "{}", little.text());
    // An account has all of its own.
    hosted
        .publish("/api/v1/sites/example.org/garden", b"hello")
        .await;
    let used = hosted.get("/api/v1/hosting").await.json()["storage_used_bytes"].clone();
    assert!(used.as_u64().unwrap() < 20_000, "{used}");
    // One site less makes room for another.
    assert_eq!(one.ask(app, Method::DELETE, SITE, None).await.status, 200);
    assert_eq!(visitor.create(app).await.status, 201);
}

#[tokio::test]
async fn one_client_cannot_take_everything() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let mut holders = Vec::new();
    for _ in 0..5 {
        holders.push(visitor.made(app).await.0);
    }
    let sixth = visitor.create(app).await;
    let said = detail(&sixth, 429, "too-many-requests");
    assert!(
        said.starts_with("too many sites were made without an account"),
        "{said}"
    );
    assert_eq!(sixth.header("retry-after"), Some("600"));
    // Somebody else still can, and the same one ten minutes later.
    let _other = Visitor::at("192.168.1.21").made(app).await;
    app.clock.advance(600_000);
    assert_eq!(visitor.create(app).await.status, 201);

    // The keys of one client share a pace for changes. What takes something away has none.
    let holder = &holders[0];
    assert_eq!(holder.publish(app, "hello").await.status, 200);
    let mut admitted = 2;
    let refused = loop {
        let reply = holders[admitted % 5].act(app, "put-up").await;
        if reply.status == 429 {
            break reply;
        }
        admitted += 1;
        assert!(admitted < 100);
    };
    assert_eq!(admitted, 60);
    let said = detail(&refused, 429, "too-many-requests");
    assert!(
        said.starts_with("too many changes to sites without an account"),
        "{said}"
    );
    for _ in 0..3 {
        assert_eq!(holder.act(app, "take-down").await.status, 200);
    }
    assert_eq!(
        holder.ask(app, Method::DELETE, SITE, None).await.status,
        200
    );
}

/// The key is looked at again in every write: a site that is deleted meanwhile takes no file and no change.
#[tokio::test]
async fn nothing_is_written_for_a_site_that_was_deleted_meanwhile() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (_holder, version) = with_two_versions(app, &visitor).await;
    let hash = token_hash(&Token::from_bytes([7; 32]));
    let caller = |site| {
        Authentication::SiteKey(KeyCaller {
            site,
            token_hash: hash,
            client: app.state.hosting().stranger(visitor.from),
        })
    };
    let before = rows(&hosted);
    // The site is there, and this is not its key any more; and one that is gone.
    for site in [1, 99] {
        let router = crate::authz::router_for(app, caller(site));
        for (method, path, body) in key_routes(&version) {
            if method == Method::GET {
                continue;
            }
            let content = body.map_or_else(Body::empty, |json| Body::from(json.to_string()));
            let request = Request::builder()
                .method(&method)
                .uri(&path)
                .header("content-type", "application/json")
                .header("content-length", content_length(&content))
                .body(content)
                .unwrap();
            let reply = router.clone().oneshot(request).await.unwrap();
            assert_eq!(reply.status(), 401, "{method} {path} of {site}");
        }
    }
    assert_eq!(rows(&hosted), before);
}

fn content_length(body: &Body) -> String {
    use axum::body::HttpBody as _;
    body.size_hint().exact().unwrap().to_string()
}

/// Admins see such a site, without an owner, and can take it down and delete it.
#[tokio::test]
async fn an_admin_finds_takes_down_and_deletes_it() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (holder, name) = visitor.made(app).await;
    assert_eq!(holder.publish(app, "hello").await.status, 200);
    let admin = async |method, path: &str| {
        let path = format!("/api/v1/admin/sites{path}");
        hosted.ask(&hosted.root, method, &path, None).await
    };
    let list = admin(Method::GET, "").await.json();
    assert_eq!(list["sites"][0]["meta"]["name"], name);
    assert!(list["sites"][0]["meta"].get("owner").is_none());
    assert_eq!(admin(Method::POST, "/1/take-down").await.status, 200);
    assert_eq!(holder.meta(app).await["state"], "unpublished");
    assert_eq!(admin(Method::DELETE, "/1").await.status, 200);
    let after = holder.ask(app, Method::GET, SITE, None).await;
    let _problem = after.problem(401, "unauthenticated");
}

#[tokio::test]
async fn without_a_place_for_files_nobody_hosts() {
    let app = TestApp::frozen(Policy::Production);
    put_zone(&app, "example.org", &zone_for_all());
    let visitor = Visitor::at("127.0.0.1");
    let options = visitor.ask(&app, Method::GET, HOSTING, None).await.json();
    assert_eq!(options["available"], false);
    let refused = visitor.create(&app).await;
    let _problem = refused.problem(409, "hosting-not-configured");
}

/// A stored group that cannot be read stops these sites and none of an account.
#[tokio::test]
async fn broken_settings_open_nothing() {
    let (hosted, visitor) = open().await;
    hosted.tamper("INSERT INTO resources (kind, key, body, etag, created_at, updated_at) VALUES ('settings', 'anonymous-sites', '{}', 'x', 0, 0)");
    let app = &hosted.app;
    assert_eq!(visitor.create(app).await.status, 500);
    assert_eq!(
        visitor.ask(app, Method::GET, HOSTING, None).await.status,
        500
    );
    hosted.create("/api/v1/sites/example.org/garden").await;
}
