//! What the tests of hosted sites share: an app with a store of its own, a store that fails or waits on demand, and
//! bodies that arrive as a test wants.

use std::collections::VecDeque;
use std::future::Future;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{Method, Request};
use hyper::body::Frame;
use serde_json::{Value, json};
use stuffcloud_app::config::{LogFormat, LogLevel};
use stuffcloud_app::hosting::{
    ACCOUNT_ARCHIVE_MEMORY, ARCHIVE_MEMORY, CopyLimits, FILE_PACE, Hosting, Store,
    TEXT_BODY_RESERVE, UploadLimits,
};
use stuffcloud_app::site_work::{keep_store, take_into_use};
use stuffcloud_app::telemetry;
use stuffcloud_app::text_answers::AnswerLimits;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::session::Role;
use stuffcloud_core::throttle::Pace;
use stuffcloud_core::zone::{Domain, Zone};
use stuffcloud_db::{Preconditions, WriteContext};
use stuffcloud_storage::{
    BoxFuture, Changed, DraftId, FileEntry, FilePage, Free, FsStorage, Limits, Object, Published,
    SiteKey, Source, StorageBackend, StorageError, StoreId, Stored, Tree, Usage,
};
use tokio::sync::Semaphore;
use tower::ServiceExt;
use tracing::subscriber::DefaultGuard;
use tracing_subscriber::fmt::MakeWriter;

use crate::common::{Browser, EPOCH, Policy, Reply, TestApp};

pub(crate) const HOUR: i64 = 3_600_000;
pub(crate) const DAY: i64 = 24 * HOUR;

/// The site most tests use.
pub(crate) const GARDEN: &str = "/api/v1/sites/example.org/garden";
/// Another one.
pub(crate) const MEADOW: &str = "/api/v1/sites/example.org/meadow";

/// Whether a fault comes before the store does its work, or after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum When {
    Before,
    After,
}

/// What happens at one call.
#[derive(Clone)]
pub(crate) enum Fault {
    /// It fails as a broken disk does.
    Broken(When),
    /// It waits until the test lets it go on.
    Wait(When, Gate),
    /// It hangs in a thread of the pool, as on a slow disk, until the test lets it go on.
    Hang(Arc<Hung>),
    /// It fails with this instead of doing its work.
    Instead(fn() -> StorageError),
}

/// A call, or a body, that waits.
#[derive(Clone)]
pub(crate) struct Gate {
    arrived: Arc<Semaphore>,
    open: Arc<Semaphore>,
}

impl Gate {
    pub(crate) fn new() -> Self {
        Self {
            arrived: Arc::new(Semaphore::new(0)),
            open: Arc::new(Semaphore::new(0)),
        }
    }

    /// Waits until the call is there. One that never comes fails the test instead of holding it up.
    pub(crate) async fn arrived(&self) {
        let arrived = tokio::time::timeout(Duration::from_secs(20), self.arrived.acquire());
        let Ok(permit) = arrived.await else {
            panic!("the call never came");
        };
        permit.unwrap().forget();
    }

    /// Lets it go on.
    pub(crate) fn open(&self) {
        self.open.add_permits(1);
    }

    async fn wait(&self) {
        self.arrived.add_permits(1);
        self.open.acquire().await.unwrap().forget();
    }
}

/// Calls that hang, each in a thread.
#[derive(Default)]
pub(crate) struct Hung {
    count: AtomicUsize,
    over: Mutex<bool>,
    changed: Condvar,
}

impl Hung {
    fn hang(&self) {
        let _before = self.count.fetch_add(1, Ordering::SeqCst);
        let over = self.over.lock().unwrap();
        let _over = self.changed.wait_while(over, |over| !*over).unwrap();
    }
}

/// Lets the calls go on when it is dropped, also when the test fails: the runtime waits for its threads.
pub(crate) struct Release(Arc<Hung>);

impl Release {
    /// How many calls hung so far.
    pub(crate) fn count(&self) -> usize {
        self.0.count.load(Ordering::SeqCst)
    }
}

impl Drop for Release {
    fn drop(&mut self) {
        *self.0.over.lock().unwrap() = true;
        self.0.changed.notify_all();
    }
}

#[derive(Default)]
struct Plan {
    faults: Vec<(&'static str, Fault)>,
    calls: Vec<&'static str>,
}

/// The real store, with a fault for the next call of an operation.
#[derive(Clone)]
pub(crate) struct Flaky {
    store: Arc<FsStorage>,
    plan: Arc<Mutex<Plan>>,
    unsettled: Arc<Mutex<Vec<String>>>,
    /// How many bytes too many (or too few) the next `get` announces.
    wrong_by: Arc<AtomicI64>,
    /// What the disk says it has: much, however full that of this machine is.
    free: Arc<Mutex<Free>>,
}

fn broken() -> StorageError {
    StorageError::Io {
        action: "testing",
        source: std::io::Error::other("the disk of /secret/path is broken"),
    }
}

impl Flaky {
    async fn open(root: PathBuf) -> Self {
        Self {
            store: Arc::new(FsStorage::open(root, Duration::ZERO).await.unwrap()),
            plan: Arc::default(),
            unsettled: Arc::default(),
            wrong_by: Arc::default(),
            free: Arc::new(Mutex::new(Free {
                bytes: Some(1 << 50),
                entries: Some(1 << 40),
            })),
        }
    }

    /// The next file that is read is said to be larger by this than it is, as one that somebody changes meanwhile.
    pub(crate) fn wrong_size(&self, by: i64) {
        self.wrong_by.store(by, Ordering::SeqCst);
    }

    /// The disk has this much left from now on.
    pub(crate) fn free_space(&self, bytes: u64, entries: Option<u64>) {
        *self.free.lock().unwrap() = Free {
            bytes: Some(bytes),
            entries,
        };
    }

    /// What the store says about publishes that need the operator.
    pub(crate) fn unsettled(&self, lines: &[&str]) {
        *self.unsettled.lock().unwrap() = lines.iter().map(|&line| line.to_owned()).collect();
    }

    /// The next call of `operation` has this fault.
    pub(crate) fn fail(&self, operation: &'static str, fault: Fault) {
        self.plan.lock().unwrap().faults.push((operation, fault));
    }

    /// The next call of `operation` waits before or after its work until the test opens the gate.
    pub(crate) fn hold(&self, operation: &'static str, when: When) -> Gate {
        let gate = Gate::new();
        self.fail(operation, Fault::Wait(when, gate.clone()));
        gate
    }

    /// The next `calls` calls of `operation` hang until the answer is dropped.
    pub(crate) fn hang(&self, operation: &'static str, calls: usize) -> Release {
        let hung = Arc::new(Hung::default());
        for _ in 0..calls {
            self.fail(operation, Fault::Hang(Arc::clone(&hung)));
        }
        Release(hung)
    }

    /// The calls since the last time, in their order.
    pub(crate) fn calls(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.plan.lock().unwrap().calls)
    }

    fn run<'a, T: Send + 'a>(
        &'a self,
        operation: &'static str,
        work: BoxFuture<'a, T>,
    ) -> BoxFuture<'a, T> {
        let fault = {
            let mut plan = self.plan.lock().unwrap();
            plan.calls.push(operation);
            plan.faults
                .iter()
                .position(|(name, _fault)| *name == operation)
                .map(|index| plan.faults.remove(index).1)
        };
        Box::pin(async move {
            match fault {
                None => work.await,
                Some(Fault::Broken(When::Before)) => Err(broken()),
                Some(Fault::Broken(When::After)) => {
                    let _done = work.await?;
                    Err(broken())
                }
                Some(Fault::Instead(error)) => Err(error()),
                Some(Fault::Hang(hung)) => {
                    tokio::task::spawn_blocking(move || hung.hang())
                        .await
                        .unwrap();
                    work.await
                }
                Some(Fault::Wait(When::Before, gate)) => {
                    gate.wait().await;
                    work.await
                }
                Some(Fault::Wait(When::After, gate)) => {
                    let done = work.await;
                    gate.wait().await;
                    done
                }
            }
        })
    }
}

impl StorageBackend for Flaky {
    fn create<'a>(&'a self, draft: &'a DraftId) -> BoxFuture<'a, ()> {
        self.run("create", self.store.create(draft))
    }

    fn put<'a>(
        &'a self,
        draft: &'a DraftId,
        path: &'a SafeRelPath,
        limits: Limits,
        source: Source<'a>,
    ) -> BoxFuture<'a, Stored> {
        self.run("put", self.store.put(draft, path, limits, source))
    }

    fn delete<'a>(&'a self, draft: &'a DraftId, path: &'a SafeRelPath) -> BoxFuture<'a, Changed> {
        self.run("delete", self.store.delete(draft, path))
    }

    fn lift<'a>(&'a self, draft: &'a DraftId, folder: &'a SafeRelPath) -> BoxFuture<'a, Changed> {
        self.run("lift", self.store.lift(draft, folder))
    }

    fn discard<'a>(&'a self, draft: &'a DraftId) -> BoxFuture<'a, ()> {
        self.run("discard", self.store.discard(draft))
    }

    fn forget<'a>(&'a self, draft: &'a DraftId) -> BoxFuture<'a, ()> {
        self.run("forget", self.store.forget(draft))
    }

    fn publish<'a>(
        &'a self,
        draft: &'a DraftId,
        site: &'a SiteKey,
        limits: Limits,
    ) -> BoxFuture<'a, Published> {
        self.run("publish", self.store.publish(draft, site, limits))
    }

    fn unpublish<'a>(&'a self, site: &'a SiteKey, into: &'a DraftId) -> BoxFuture<'a, ()> {
        self.run("unpublish", self.store.unpublish(site, into))
    }

    fn remove<'a>(&'a self, site: &'a SiteKey) -> BoxFuture<'a, ()> {
        self.run("remove", self.store.remove(site))
    }

    fn get<'a>(&'a self, tree: &'a Tree, path: &'a SafeRelPath) -> BoxFuture<'a, Object> {
        let object = self.store.get(tree, path);
        let work = async move {
            let mut object = object.await?;
            let wrong_by = self.wrong_by.swap(0, Ordering::SeqCst);
            object.size = object.size.checked_add_signed(wrong_by).unwrap();
            Ok(object)
        };
        self.run("get", Box::pin(work))
    }

    fn stat<'a>(&'a self, tree: &'a Tree, path: &'a SafeRelPath) -> BoxFuture<'a, FileEntry> {
        self.run("stat", self.store.stat(tree, path))
    }

    fn list<'a>(&'a self, tree: &'a Tree) -> BoxFuture<'a, Vec<FileEntry>> {
        self.run("list", self.store.list(tree))
    }

    fn page<'a>(
        &'a self,
        tree: &'a Tree,
        after: Option<&'a str>,
        limit: NonZeroUsize,
    ) -> BoxFuture<'a, FilePage> {
        self.run("page", self.store.page(tree, after, limit))
    }

    fn free(&self) -> BoxFuture<'_, Free> {
        let free = *self.free.lock().unwrap();
        self.run("free", Box::pin(async move { Ok(free) }))
    }

    fn id(&self) -> BoxFuture<'_, Option<StoreId>> {
        self.run("id", self.store.id())
    }

    fn is_handed_over(&self) -> BoxFuture<'_, bool> {
        self.run("is_handed_over", self.store.is_handed_over())
    }

    fn set_id<'a>(&'a self, id: &'a StoreId) -> BoxFuture<'a, ()> {
        self.run("set_id", self.store.set_id(id))
    }

    fn usage<'a>(&'a self, tree: &'a Tree) -> BoxFuture<'a, Usage> {
        self.run("usage", self.store.usage(tree))
    }

    fn drafts(&self) -> BoxFuture<'_, Vec<DraftId>> {
        self.run("drafts", self.store.drafts())
    }

    fn sites(&self) -> BoxFuture<'_, Vec<SiteKey>> {
        self.run("sites", self.store.sites())
    }

    fn sweep(&self) -> BoxFuture<'_, ()> {
        self.run("sweep", self.store.sweep())
    }
}

/// One piece of a [`Script`].
pub(crate) enum Piece {
    Data(&'static [u8]),
    /// Nothing comes for this long.
    Pause(Duration),
    /// Nothing comes until the test opens the gate. It has arrived when the server wants to have the rest.
    Held(Gate),
    /// The client is gone.
    Broken,
}

/// A body that arrives piece by piece.
pub(crate) struct Script {
    pieces: VecDeque<Piece>,
    pause: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

impl Script {
    pub(crate) fn body(pieces: impl IntoIterator<Item = Piece>) -> Body {
        Body::new(Self {
            pieces: pieces.into_iter().collect(),
            pause: None,
        })
    }
}

impl hyper::body::Body for Script {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        loop {
            if let Some(pause) = &mut self.pause {
                std::task::ready!(pause.as_mut().poll(cx));
                self.pause = None;
            }
            match self.pieces.pop_front() {
                None => return Poll::Ready(None),
                Some(Piece::Data(data)) => {
                    return Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(data)))));
                }
                Some(Piece::Broken) => {
                    return Poll::Ready(Some(Err(std::io::Error::other("connection reset"))));
                }
                Some(Piece::Pause(time)) => self.pause = Some(Box::pin(tokio::time::sleep(time))),
                Some(Piece::Held(gate)) => {
                    self.pause = Some(Box::pin(async move { gate.wait().await }));
                }
            }
        }
    }
}

/// What the app logs on the thread of a test.
#[derive(Clone, Default)]
pub(crate) struct Log(Arc<Mutex<Vec<u8>>>);

impl Log {
    /// Captures the log of this thread until the guard is dropped. Every test that can reach a line about the storage has
    /// it, or it could hide the line from the tests that read it (`tests/callsite_interest.rs`).
    pub(crate) fn captured() -> (Self, DefaultGuard) {
        let log = Self::default();
        let capture = tracing::subscriber::set_default(telemetry::subscriber(
            LogLevel::Debug,
            LogFormat::Text,
            log.clone(),
        ));
        (log, capture)
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl std::io::Write for Log {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for Log {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        self.clone()
    }
}

/// An app with the zone `example.org`, where every account may host, also publicly, and the people `alice`, `bob` and
/// `root`, who is an admin.
pub(crate) struct Hosted {
    pub(crate) app: TestApp,
    pub(crate) store: Flaky,
    pub(crate) alice: Browser,
    pub(crate) bob: Browser,
    pub(crate) root: Browser,
    pub(crate) log: Log,
    pub(crate) capture: DefaultGuard,
}

/// Gives the zone `domain` its settings.
pub(crate) fn put_zone(app: &TestApp, domain: &str, zone: &Zone) {
    let ctx = WriteContext {
        now: EPOCH,
        actor: None,
        dry_run: false,
    };
    let _written = app
        .db
        .put_zone(
            &Domain::parse(domain).unwrap(),
            zone,
            None,
            &Preconditions::default(),
            &ctx,
        )
        .unwrap();
}

/// A zone where every account may have public sites, without a warning page.
pub(crate) fn open_zone() -> Zone {
    Zone {
        public_sites: true,
        interstitial: false,
        ..Zone::default()
    }
}

/// See [`Hosted::tamper`].
pub(crate) fn tamper(app: &TestApp, statements: &str) {
    rusqlite::Connection::open(app.dir.path().join("test.sqlite3"))
        .unwrap()
        .execute_batch(&format!(
            "PRAGMA ignore_check_constraints = ON; {statements}"
        ))
        .unwrap();
}

/// The limits of an instance, for a test that needs others.
#[derive(Default)]
struct Bounds {
    uploads: UploadLimits,
    copies: CopyLimits,
    answers: AnswerLimits,
    archive_memory: Option<usize>,
    file_pace: Option<Pace>,
    /// `None`: that of every instance.
    text_body_reserve: Option<Duration>,
    /// The same.
    request: Option<Duration>,
}

async fn opened(app: TestApp, bounds: Bounds) -> (TestApp, Flaky) {
    let _ = std::fs::create_dir_all(app.sites_dir());
    let store = Flaky::open(app.sites_dir()).await;
    let lines = Arc::clone(&store.unsettled);
    let hosting = Hosting::new(Some(app.sites_dir()))
        .with_upload_limits(bounds.uploads)
        .with_copy_limits(bounds.copies)
        .with_answer_limits(bounds.answers)
        .with_archive_memory(
            bounds.archive_memory.unwrap_or(ARCHIVE_MEMORY),
            ACCOUNT_ARCHIVE_MEMORY,
        )
        .with_text_body_reserve(bounds.text_body_reserve.unwrap_or(TEXT_BODY_RESERVE))
        .with_file_pace(bounds.file_pace.unwrap_or(FILE_PACE));
    let app = app.hosting(hosting);
    let open = Store::new(Arc::new(store.clone()), move || {
        lines.lock().unwrap().clone()
    });
    assert!(take_into_use(&app.state, open).await);
    (app, store)
}

impl Hosted {
    pub(crate) async fn new() -> Self {
        Self::with_limits(Bounds::default()).await
    }

    pub(crate) async fn with_uploads(uploads: UploadLimits) -> Self {
        Self::with_limits(Bounds {
            uploads,
            ..Bounds::default()
        })
        .await
    }

    pub(crate) async fn with_copies(copies: CopyLimits) -> Self {
        Self::with_limits(Bounds {
            copies,
            ..Bounds::default()
        })
        .await
    }

    pub(crate) async fn with_answers(answers: AnswerLimits) -> Self {
        Self::with_limits(Bounds {
            answers,
            ..Bounds::default()
        })
        .await
    }

    /// The same, where a request may take as long as it needs.
    pub(crate) async fn with_answers_in_no_hurry(answers: AnswerLimits) -> Self {
        Self::with_limits(Bounds {
            answers,
            request: Some(Duration::from_mins(10)),
            ..Bounds::default()
        })
        .await
    }

    pub(crate) async fn with_archive_memory(bytes: usize) -> Self {
        Self::with_limits(Bounds {
            archive_memory: Some(bytes),
            ..Bounds::default()
        })
        .await
    }

    /// Files and archives have this pace.
    pub(crate) async fn with_file_pace(pace: Pace) -> Self {
        Self::with_limits(Bounds {
            file_pace: Some(pace),
            ..Bounds::default()
        })
        .await
    }

    /// An account may be at sending texts for so long.
    pub(crate) async fn with_text_body_reserve(reserve: Duration) -> Self {
        Self::with_limits(Bounds {
            text_body_reserve: Some(reserve),
            ..Bounds::default()
        })
        .await
    }

    /// Each request may take this long.
    pub(crate) async fn with_request_timeout(limit: Duration) -> Self {
        Self::with_limits(Bounds {
            request: Some(limit),
            ..Bounds::default()
        })
        .await
    }

    async fn with_limits(bounds: Bounds) -> Self {
        let (log, capture) = Log::captured();
        let app = bounds.request.map_or_else(
            || TestApp::frozen(Policy::Production),
            |limit| TestApp::frozen_within(Policy::Production, limit),
        );
        let (app, store) = opened(app, bounds).await;
        put_zone(&app, "example.org", &open_zone());
        Self {
            log,
            capture,
            alice: app.login("alice", Role::User),
            bob: app.login("bob", Role::User),
            root: app.login("root", Role::Admin),
            app,
            store,
        }
    }

    /// The process is killed and starts again. Nothing of it is running any more.
    pub(crate) async fn restarted(self) -> Self {
        let Self {
            app,
            store,
            alice,
            bob,
            root,
            log,
            capture,
        } = self;
        drop(store);
        let (app, store) = opened(app.started_again(), Bounds::default()).await;
        Self {
            app,
            store,
            alice,
            bob,
            root,
            log,
            capture,
        }
    }

    /// New logins: the old ones are over after a jump of the clock.
    pub(crate) fn logins_again(&mut self) {
        for browser in [&mut self.alice, &mut self.bob, &mut self.root] {
            *browser = self.app.session_for(browser.session.user.id);
        }
    }

    pub(crate) async fn ask(
        &self,
        who: &Browser,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Reply {
        let headers = if method == Method::GET {
            who.read_headers()
        } else {
            who.write_headers()
        };
        self.app.call(method, path, &headers, body.as_ref()).await
    }

    pub(crate) async fn get(&self, path: &str) -> Reply {
        self.ask(&self.alice, Method::GET, path, None).await
    }

    pub(crate) async fn post(&self, path: &str, body: Option<Value>) -> Reply {
        self.ask(&self.alice, Method::POST, path, body).await
    }

    /// The request for an upload of `alice` that announces `length` bytes.
    pub(crate) fn upload_request(
        who: &Browser,
        path: &str,
        length: Option<&str>,
        body: Body,
    ) -> Request<Body> {
        let mut request = Request::put(path);
        for (name, value) in who.write_headers() {
            request = request.header(name, value);
        }
        if let Some(length) = length {
            request = request.header("content-length", length);
        }
        request.body(body).unwrap()
    }

    /// `alice` sends a file for the version below `version`.
    pub(crate) async fn upload(&self, version: &str, file: &str, content: &'static [u8]) -> Reply {
        let path = format!("{version}/files/{file}");
        let length = content.len().to_string();
        self.app
            .send(Self::upload_request(
                &self.alice,
                &path,
                Some(&length),
                Body::from(content),
            ))
            .await
    }

    /// `alice` creates the site at `path`.
    pub(crate) async fn create(&self, path: &str) {
        let body = json!({"visibility": "internal"});
        let reply = self.ask(&self.alice, Method::PUT, path, Some(body)).await;
        assert_eq!(reply.status, 201, "{}", reply.text());
    }

    /// Starts a version of the site at `path`, and returns the path of the version.
    pub(crate) async fn start(&self, path: &str) -> String {
        let reply = self.post(&format!("{path}/versions"), None).await;
        assert_eq!(reply.status, 201, "{}", reply.text());
        let id = reply.json()["resource"]["meta"]["version"]["id"].clone();
        format!("{path}/versions/{}", id.as_str().unwrap())
    }

    /// [`Hosted::start`] with one file, `index.html`.
    pub(crate) async fn version(&self, path: &str, content: &'static [u8]) -> String {
        let version = self.start(path).await;
        let reply = self.upload(&version, "index.html", content).await;
        assert_eq!(reply.status, 201, "{}", reply.text());
        version
    }

    /// Creates the site at `path` and publishes `content` for a week.
    pub(crate) async fn publish(&self, path: &str, content: &'static [u8]) {
        self.create(path).await;
        let version = self.version(path, content).await;
        let reply = self
            .post(&format!("{version}/publish"), Some(json!({})))
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
    }

    /// A pass of the store keeper with everything it does.
    pub(crate) async fn keep_store(&self) {
        keep_store(&self.app.state, true, &mut Vec::new())
            .await
            .unwrap();
    }

    /// The files on the disk that the web server would read: `<base>/<name>/<path>`, sorted.
    pub(crate) fn served(&self) -> Vec<String> {
        below(&self.app.sites_dir())
            .into_iter()
            .filter(|path| !path.starts_with(".work/"))
            .collect()
    }

    /// How often the log has `line`.
    pub(crate) fn logged(&self, line: &str) -> usize {
        self.log.text().matches(line).count()
    }

    /// The files of versions that are not published, and what is being received.
    pub(crate) fn unserved(&self) -> Vec<String> {
        below(&self.app.sites_dir())
            .into_iter()
            .filter(|path| path.starts_with(".work/drafts/") || path.starts_with(".work/parts/"))
            .collect()
    }

    /// The sites that are online for the web server.
    pub(crate) fn routes(&self) -> Vec<String> {
        below(&self.app.routes_dir())
            .into_iter()
            .filter(|route| !route.contains("/."))
            .collect()
    }

    /// Who did the action `action`, for each row of the audit log that has it, the oldest first.
    pub(crate) fn actors(&self, action: &str) -> Vec<String> {
        let rows = self.app.db.audit_log().unwrap().into_iter();
        rows.filter(|row| row.action == action)
            .map(|row| row.actor.unwrap_or_default())
            .collect()
    }

    /// Who did this to a site as a whole, as [`Hosted::actors`].
    pub(crate) fn actors_of_sites(&self, action: &str) -> Vec<String> {
        let rows = self.app.db.audit_log().unwrap().into_iter();
        rows.filter(|row| row.kind == "site" && row.action == action)
            .map(|row| row.actor.unwrap_or_default())
            .collect()
    }

    /// Whether the database has any site.
    pub(crate) fn db_has_site(&self) -> bool {
        self.number("SELECT count(*) FROM sites") > 0
    }

    /// The bytes that the database counts for `alice`, with what is reserved.
    pub(crate) fn counted(&self) -> i64 {
        self.number(
            "SELECT (SELECT coalesce(sum(bytes), 0) FROM sites) + (SELECT coalesce(sum(bytes), 0) FROM site_drafts)",
        )
    }

    /// Changes the database behind the back of the app, as a newer version of it could.
    pub(crate) fn tamper(&self, statements: &str) {
        tamper(&self.app, statements);
    }

    /// The number that a query gives.
    pub(crate) fn number(&self, query: &str) -> i64 {
        rusqlite::Connection::open(self.app.dir.path().join("test.sqlite3"))
            .unwrap()
            .query_row(query, [], |row| row.get(0))
            .unwrap()
    }
}

/// Every file below `root`, with its path from there. A folder that is deleted meanwhile has none.
fn below(root: &std::path::Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Err(gone) if gone.kind() == std::io::ErrorKind::NotFound && folder != root => continue,
            entries => entries.unwrap(),
        };
        for entry in entries {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                folders.push(entry.path());
            } else {
                let path = entry.path();
                let path = path.strip_prefix(root).unwrap();
                files.push(path.to_str().unwrap().replace('\\', "/"));
            }
        }
    }
    files.sort();
    files
}

pub(crate) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// Runs `until` and then kills the process: every task of it stops where it is.
pub(crate) fn killed<T>(until: impl Future<Output = T>) -> T {
    runtime().block_on(until)
}

/// Sends a request in a task of its own.
pub(crate) fn send(
    hosted: &Hosted,
    request: Request<Body>,
) -> tokio::task::JoinHandle<axum::response::Response> {
    let router = hosted.app.router.clone();
    tokio::spawn(async move { router.oneshot(request).await.unwrap() })
}

/// Waits until `condition` holds.
pub(crate) async fn eventually(condition: impl Fn() -> bool) {
    for _ in 0..1000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("it never came true");
}
