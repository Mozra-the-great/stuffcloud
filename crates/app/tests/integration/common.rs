//! Helpers shared by the integration tests.

use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, OnceLock};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use serde_json::Value;
use stuffcloud_app::access::{AccessPolicy, MatrixPolicy};
use stuffcloud_app::auth::AuthSettings;
use stuffcloud_app::config::{Limits, MapEnvironment};
use stuffcloud_app::edge_file::EdgeFile;
use stuffcloud_app::hosting::Hosting;
use stuffcloud_app::mail::{Delivery, Mailer, NOTICE_INTERVAL, QUEUE_CAPACITY, Worker};
use stuffcloud_app::secrets::{KEY_FILE_VARIABLE, Vault};
use stuffcloud_app::server::router;
use stuffcloud_app::single_sign_on::SingleSignOn;
use stuffcloud_app::site_routes::SiteRoutes;
use stuffcloud_app::site_work::open_store;
use stuffcloud_app::state::{AppState, Clock};
use stuffcloud_core::Subdomain;
use stuffcloud_core::account::Login;
use stuffcloud_core::admin_account::{AccountState, AdminAccountSpec};
use stuffcloud_core::api_token::ApiSecret;
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::keyring::{KEY_BYTES, key_line};
use stuffcloud_core::lifetime::{Lifetime, Preset};
use stuffcloud_core::policy::{Access, Decision, Hold, Subject};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::second_factor::SecondFactor;
use stuffcloud_core::session::{Role, Timeouts, UserKind};
use stuffcloud_core::token::Token;
use stuffcloud_core::zone::Domain;
use stuffcloud_db::{
    Change, Database, NewSession, PersonWrite, Preconditions, SecondStep, Session, SiteOwner,
    SiteStep, SiteUsage, TokenFields, TokenHash, TokenWrite, Whose, WriteContext, token_hash,
};
use stuffcloud_mail::Recording;
use tower::ServiceExt;

/// Lets every request through: for tests of the resource conventions, which are about bodies,
/// preconditions and dry runs and not about who may write (the matrix tests are in `authz.rs`).
#[derive(Debug)]
pub(crate) struct AllowAll;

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

/// The database at `path` with the schema of this build. The migrations run once for the test process and every other new
/// database starts as a copy of that file: the tests that ask every route start a server for each (#563).
fn migrated(path: &Path) -> Database {
    static FILE: OnceLock<Vec<u8>> = OnceLock::new();
    if !path.exists() {
        let file = FILE.get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            let first = dir.path().join("first.sqlite3");
            // The last connection writes the log into the file when it closes.
            drop(Database::open(&first).unwrap().migrate().unwrap());
            std::fs::read(first).unwrap()
        });
        std::fs::write(path, file).unwrap();
    }
    let db = Database::open(path).unwrap();
    db.check_schema().unwrap();
    db
}

/// The account machinery with the cheapest Argon2 parameters (a hash costs next to nothing).
/// The hashing queue is long enough for every burst a test sends, so a count of password
/// checks never depends on how the requests interleave (the bound itself has unit tests).
pub(crate) fn cheap_accounts() -> stuffcloud_app::accounts::Accounts {
    cheap_accounts_behind("")
}

/// The one password on the list of the operator.
pub(crate) const LISTED_PASSWORD: &str = "on the list of this instance";

/// [`cheap_accounts`] behind the trusted proxies `proxies` (`STUFFCLOUD_TRUSTED_PROXIES`).
pub(crate) fn cheap_accounts_behind(proxies: &str) -> stuffcloud_app::accounts::Accounts {
    stuffcloud_app::accounts::Accounts::new(
        stuffcloud_app::password::Passwords::new(
            stuffcloud_app::password::Argon2Settings::CHEAPEST,
            stuffcloud_core::account::PasswordPolicy::default(),
            stuffcloud_app::password::Blocklist::from_text(LISTED_PASSWORD),
            2,
        )
        .unwrap()
        .for_host("app.example.com")
        .with_queue(1024, std::time::Duration::from_mins(1)),
        stuffcloud_core::client_ip::ProxyList::parse(proxies).unwrap(),
    )
}

/// A clock that moves one second forward on every read, so a write that touched a
/// timestamp would show it. Tests move it further with [`SteppingClock::advance`]. A frozen
/// one ([`TestApp::frozen`]) only moves on `advance`: a burst of parallel requests then
/// happens at one instant, as it does for the throttles.
#[derive(Debug)]
pub(crate) struct SteppingClock {
    offset: AtomicI64,
    step: i64,
    /// How far the time of the day was set back.
    behind: AtomicI64,
}

impl Default for SteppingClock {
    fn default() -> Self {
        Self {
            offset: AtomicI64::new(0),
            step: 1000,
            behind: AtomicI64::new(0),
        }
    }
}

/// The first reading of [`SteppingClock`].
pub(crate) const EPOCH: i64 = 1_763_510_400_000;

impl SteppingClock {
    pub(crate) fn advance(&self, millis: i64) {
        let _ = self.offset.fetch_add(millis, Ordering::SeqCst);
    }

    /// Somebody sets the time of the day back. What only passes does not notice.
    pub(crate) fn set_back(&self, millis: i64) {
        let _ = self.behind.fetch_add(millis, Ordering::SeqCst);
    }
}

impl Clock for SteppingClock {
    fn now_millis(&self) -> i64 {
        EPOCH + self.offset.fetch_add(self.step, Ordering::SeqCst)
            - self.behind.load(Ordering::SeqCst)
    }

    fn steady_millis(&self) -> i64 {
        self.offset.load(Ordering::SeqCst)
    }
}

/// The value of the secret `STUFFCLOUD_SECRET_SMTP` of an app built with [`TestApp::with_mail`].
pub(crate) const SMTP_PASSWORD: &str = "smtp-test-password";

/// The app address of every test app: a name that a hosted site may share (RFC 2606).
pub(crate) const APP_ORIGIN: &str = "https://app.example.com";

/// A hosted site on the same registrable domain as the app.
pub(crate) const SITE_ORIGIN: &str = "https://site.example.com";

/// The CSRF token the helpers send by default (header and cookie) for anonymous writes.
pub(crate) const CSRF: &str = "c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5";

/// Headers that pass the CSRF checks without a session.
pub(crate) fn csrf_headers() -> Vec<(String, String)> {
    vec![
        ("origin".to_owned(), APP_ORIGIN.to_owned()),
        ("x-csrf-token".to_owned(), CSRF.to_owned()),
        (
            "cookie".to_owned(),
            format!("__Host-stuffcloud-csrf={CSRF}"),
        ),
    ]
}

/// A logged-in browser: the session and the tokens its cookies hold.
#[derive(Debug, Clone)]
pub(crate) struct Browser {
    pub(crate) session: Session,
    pub(crate) token: Token,
    pub(crate) csrf: Token,
}

impl Browser {
    /// The `Cookie` header with both cookies.
    pub(crate) fn cookie(&self) -> String {
        format!(
            "__Host-stuffcloud-session={}; __Host-stuffcloud-csrf={}",
            self.token.to_hex(),
            self.csrf.to_hex()
        )
    }

    /// Headers of a read from this browser: both cookies.
    pub(crate) fn read_headers(&self) -> Vec<(String, String)> {
        vec![("cookie".to_owned(), self.cookie())]
    }

    /// Headers of a write from this browser: origin, CSRF header and both cookies.
    pub(crate) fn write_headers(&self) -> Vec<(String, String)> {
        vec![
            ("origin".to_owned(), APP_ORIGIN.to_owned()),
            ("x-csrf-token".to_owned(), self.csrf.to_hex()),
            ("cookie".to_owned(), self.cookie()),
        ]
    }
}

/// Test timeouts: short enough to cross with [`SteppingClock::advance`].
pub(crate) const TIMEOUTS: Timeouts = Timeouts {
    idle_ms: 10 * 60_000,
    absolute_ms: 60 * 60_000,
};

/// The text of a key file with these artificial keys: one byte, 32 times.
pub(crate) fn key_file(keys: &[(&str, u8)]) -> String {
    keys.iter()
        .map(|(id, byte)| key_line(id, &[*byte; KEY_BYTES]).unwrap().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The vault of an app whose key file has these keys.
pub(crate) fn vault(keys: &[(&str, u8)]) -> Vault {
    Vault::from_env(
        &MapEnvironment::default()
            .with(KEY_FILE_VARIABLE, "/keys")
            .with_file("/keys", &key_file(keys)),
    )
}

/// The keys of every test app that says nothing else.
pub(crate) const KEYS: [(&str, u8); 1] = [("k1", 1)];

/// An app on a fresh temporary database.
pub(crate) struct TestApp {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) db: Arc<Database>,
    pub(crate) clock: Arc<SteppingClock>,
    pub(crate) state: AppState,
    pub(crate) router: Router,
    /// The mails the app delivered (an app built with [`TestApp::with_mail`]).
    pub(crate) mail: Recording,
    /// The worker of a queue that nobody empties, kept so the queue stays open.
    _stalled: Option<Worker>,
}

/// What a test app does with mail.
enum MailMode {
    /// No mailer.
    Off,
    /// A worker that delivers to [`TestApp::mail`], with this environment for secrets.
    Working(MapEnvironment, std::time::Duration),
    /// A queue of this size without a worker.
    Stalled(usize),
}

/// Which policy the test app uses.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Policy {
    AllowAll,
    Production,
}

impl TestApp {
    pub(crate) fn new(policy: Policy) -> Self {
        Self::with_limits(policy, Limits::default())
    }

    /// A test app whose clock stands still between `advance` calls.
    pub(crate) fn frozen(policy: Policy) -> Self {
        Self::frozen_behind(policy, "")
    }

    /// [`TestApp::frozen`] with a time limit of its own for each request.
    pub(crate) fn frozen_within(policy: Policy, request_timeout: std::time::Duration) -> Self {
        Self::build(
            policy,
            Limits {
                request_timeout,
                ..Limits::default()
            },
            SteppingClock {
                offset: AtomicI64::new(0),
                step: 0,
                behind: AtomicI64::new(0),
            },
        )
    }

    /// [`TestApp::frozen`] behind the trusted proxies `proxies`.
    pub(crate) fn frozen_behind(policy: Policy, proxies: &str) -> Self {
        Self::build_with(
            policy,
            Limits::default(),
            SteppingClock {
                offset: AtomicI64::new(0),
                step: 0,
                behind: AtomicI64::new(0),
            },
            MailMode::Off,
            proxies,
        )
    }

    /// A test app at the address `origin`, with the production policy and a clock that stands
    /// still.
    pub(crate) fn at(origin: &str) -> Self {
        let frozen = SteppingClock {
            offset: AtomicI64::new(0),
            step: 0,
            behind: AtomicI64::new(0),
        };
        Self::build_at(
            origin,
            Policy::Production,
            Limits::default(),
            frozen,
            MailMode::Off,
            "",
        )
    }

    pub(crate) fn with_limits(policy: Policy, limits: Limits) -> Self {
        Self::build(policy, limits, SteppingClock::default())
    }

    /// A test app whose mailer works: its mails go to [`TestApp::mail`] and the retries wait 10
    /// milliseconds. The secret `STUFFCLOUD_SECRET_SMTP` is [`SMTP_PASSWORD`].
    pub(crate) fn with_mail(policy: Policy) -> Self {
        Self::build_with(
            policy,
            Limits::default(),
            SteppingClock::default(),
            MailMode::Working(
                MapEnvironment::default().with("STUFFCLOUD_SECRET_SMTP", SMTP_PASSWORD),
                NOTICE_INTERVAL,
            ),
            "",
        )
    }

    /// The same that also looks for changed ways to log in every few milliseconds, not every ten
    /// seconds. It reads the clock each time, so the clock stands still.
    pub(crate) fn with_notices(policy: Policy) -> Self {
        Self::build_with(
            policy,
            Limits::default(),
            SteppingClock {
                offset: AtomicI64::new(0),
                step: 0,
                behind: AtomicI64::new(0),
            },
            MailMode::Working(
                MapEnvironment::default().with("STUFFCLOUD_SECRET_SMTP", SMTP_PASSWORD),
                std::time::Duration::from_millis(20),
            ),
            "",
        )
    }

    /// A test app whose mail queue holds `capacity` requests and is never emptied.
    pub(crate) fn with_stalled_mail(policy: Policy, capacity: usize) -> Self {
        Self::build_with(
            policy,
            Limits::default(),
            SteppingClock::default(),
            MailMode::Stalled(capacity),
            "",
        )
    }

    fn build(policy: Policy, limits: Limits, clock: SteppingClock) -> Self {
        Self::build_with(policy, limits, clock, MailMode::Off, "")
    }

    fn build_with(
        policy: Policy,
        limits: Limits,
        clock: SteppingClock,
        mail_mode: MailMode,
        proxies: &str,
    ) -> Self {
        Self::build_at(APP_ORIGIN, policy, limits, clock, mail_mode, proxies)
    }

    fn build_at(
        origin: &str,
        policy: Policy,
        limits: Limits,
        clock: SteppingClock,
        mail_mode: MailMode,
        proxies: &str,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let place = (dir, Arc::new(clock));
        Self::start(
            place,
            origin,
            policy,
            limits,
            mail_mode,
            proxies,
            vault(&KEYS),
        )
    }

    /// The app started again on the same data with another key file, as an operator would. It has
    /// a mailer as [`TestApp::with_mail`] has.
    pub(crate) fn restarted(self, keys: Vault) -> Self {
        Self::start(
            (self.dir, self.clock),
            APP_ORIGIN,
            Policy::Production,
            Limits::default(),
            MailMode::Working(
                MapEnvironment::default().with("STUFFCLOUD_SECRET_SMTP", SMTP_PASSWORD),
                NOTICE_INTERVAL,
            ),
            "",
            keys,
        )
    }

    /// The app started again on the same data, without a mailer.
    pub(crate) fn started_again(self) -> Self {
        Self::start(
            (self.dir, self.clock),
            APP_ORIGIN,
            Policy::Production,
            Limits::default(),
            MailMode::Off,
            "",
            vault(&KEYS),
        )
    }

    fn start(
        (dir, clock): (tempfile::TempDir, Arc<SteppingClock>),
        origin: &str,
        policy: Policy,
        limits: Limits,
        mail_mode: MailMode,
        proxies: &str,
        vault: Vault,
    ) -> Self {
        let db = Arc::new(migrated(&dir.path().join("test.sqlite3")));
        let policy: Arc<dyn AccessPolicy> = match policy {
            Policy::AllowAll => Arc::new(AllowAll),
            Policy::Production => Arc::new(MatrixPolicy),
        };
        let shared_clock: Arc<dyn Clock> = Arc::<SteppingClock>::clone(&clock);
        let mail = Recording::new();
        let (mailer, worker, stalled) = match mail_mode {
            MailMode::Off => (Mailer::disabled(), None, None),
            MailMode::Working(env, interval) => {
                let (mailer, worker) = Mailer::queue(QUEUE_CAPACITY);
                (mailer, Some((worker, env, interval)), None)
            }
            MailMode::Stalled(capacity) => {
                let (mailer, worker) = Mailer::queue(capacity);
                (mailer, None, Some(worker))
            }
        };
        let state = AppState::new(
            Arc::clone(&db),
            policy,
            shared_clock,
            limits,
            AuthSettings {
                app_origin: Origin::parse(origin.as_bytes()).unwrap(),
                timeouts: TIMEOUTS,
                max_sessions: 10,
            },
            cheap_accounts_behind(proxies),
            mailer,
        )
        .with_vault(vault);
        if let Some((worker, env, interval)) = worker {
            let _worker = worker.spawn(
                state.clone(),
                Delivery::with_delays(
                    Arc::new(mail.clone()),
                    Arc::new(env),
                    vec![std::time::Duration::from_millis(10); 4],
                )
                .noticing_every(interval),
            );
        }
        Self {
            dir,
            db,
            clock,
            router: router(state.clone()),
            state,
            mail,
            _stalled: stalled,
        }
    }

    /// The directory of the files of sites and the one of the routes, of [`TestApp::with_hosting`].
    pub(crate) fn sites_dir(&self) -> std::path::PathBuf {
        self.dir.path().join("sites")
    }

    pub(crate) fn routes_dir(&self) -> std::path::PathBuf {
        self.dir.path().join("routes")
    }

    pub(crate) fn edge_dir(&self) -> std::path::PathBuf {
        self.dir.path().join("edge")
    }

    /// Where `edge` notes which texts were read.
    pub(crate) fn marks_dir(&self) -> std::path::PathBuf {
        self.dir.path().join("marks")
    }

    /// The same app with this hosting, which writes the routes and the file of `edge` too.
    pub(crate) fn hosting(self, hosting: Hosting) -> Self {
        for directory in [self.routes_dir(), self.edge_dir(), self.marks_dir()] {
            std::fs::create_dir_all(directory).unwrap();
        }
        let routes = SiteRoutes::new(Some(self.routes_dir()), self.dir.path().join("routes.lock"))
            .with_edge(Some(
                EdgeFile::new(self.edge_dir())
                    .with_marks(Some(self.marks_dir()))
                    .with_clock(Arc::<SteppingClock>::clone(&self.clock)),
            ));
        let state = self
            .state
            .clone()
            .with_site_routes(Arc::new(routes))
            .with_hosting(Arc::new(hosting));
        Self {
            router: router(state.clone()),
            state,
            ..self
        }
    }

    /// The same app with hosting switched on, so accounts with files of sites can be deleted (#527). Nobody opens the store,
    /// and nothing else changes.
    pub(crate) fn hosting_on(self) -> Self {
        let hosting = Hosting::new(Some(self.sites_dir()));
        let state = self.state.clone().with_hosting(Arc::new(hosting));
        Self {
            router: router(state.clone()),
            state,
            ..self
        }
    }

    /// The same app, which has nowhere to put the file of `edge`.
    pub(crate) fn without_edge(self) -> Self {
        let routes = SiteRoutes::new(Some(self.routes_dir()), self.dir.path().join("routes.lock"));
        let state = self.state.clone().with_site_routes(Arc::new(routes));
        Self {
            router: router(state.clone()),
            state,
            ..self
        }
    }

    /// The same app with the files of sites in a directory of its own, opened as at a start.
    pub(crate) async fn with_hosting(self) -> Self {
        std::fs::create_dir_all(self.sites_dir()).unwrap();
        // How full the disk of this machine is decides nothing.
        let hosting = Hosting::new(Some(self.sites_dir())).with_reserve(0);
        let app = self.hosting(hosting);
        assert!(open_store(&app.state).await);
        app
    }

    /// The same app with this connection to a sign-in provider.
    pub(crate) fn with_single_sign_on(self, single_sign_on: SingleSignOn) -> Self {
        let state = self.state.clone().with_single_sign_on(single_sign_on);
        Self {
            router: router(state.clone()),
            state,
            ..self
        }
    }

    /// Creates a person with `role` and a session for it, as a login would.
    pub(crate) fn login(&self, login: &str, role: Role) -> Browser {
        let user = self
            .db
            .create_user(login, UserKind::Person, role, None, EPOCH)
            .unwrap();
        self.session_for(user.id)
    }

    /// Disables the account of a person, as the operator would.
    pub(crate) fn disable(&self, login: &str) {
        let login = Login::parse(login).unwrap();
        let role = self.db.person(&login).unwrap().unwrap().user.role;
        let written = self
            .db
            .put_person(
                &login,
                AdminAccountSpec {
                    role,
                    state: AccountState::Disabled,
                },
                None,
                &Preconditions::default(),
                &WriteContext {
                    now: EPOCH,
                    actor: None,
                    dry_run: false,
                },
            )
            .unwrap();
        assert!(matches!(written, PersonWrite::Written { .. }));
    }

    /// An API token named `name` of the account `user_id` with `scopes`, expiring at
    /// `expires_at`; returns its secret.
    pub(crate) fn token_for(
        &self,
        user_id: i64,
        name: &str,
        scopes: &[&str],
        expires_at: Option<i64>,
    ) -> ApiSecret {
        let secret = ApiSecret::new(Token::from_bytes(random_bytes()));
        let written = self
            .db
            .put_token(
                user_id,
                name,
                &TokenFields {
                    scopes: Scopes::parse(scopes.iter().copied()).unwrap(),
                    expires_at,
                    issued_by: None,
                },
                &stuffcloud_app::tokens::issued(&secret),
                &Preconditions::default(),
                &WriteContext {
                    now: self.clock.now_millis(),
                    actor: None,
                    dry_run: false,
                },
            )
            .unwrap();
        assert!(matches!(written, TokenWrite::Written(_)), "{written:?}");
        secret
    }

    /// A new service account `login` with `role` and one token with `scopes` (no expiry).
    pub(crate) fn service_token(&self, login: &str, role: Role, scopes: &[&str]) -> ApiSecret {
        let user = self
            .db
            .create_user(login, UserKind::Service, role, None, EPOCH)
            .unwrap();
        self.token_for(user.id, "test", scopes, None)
    }

    /// A new session for an existing account.
    pub(crate) fn session_for(&self, user_id: i64) -> Browser {
        self.session_created_at(user_id, self.clock.now_millis())
    }

    /// [`TestApp::session_for`] with the time of its login.
    pub(crate) fn session_created_at(&self, user_id: i64, now: i64) -> Browser {
        let token = Token::from_bytes(random_bytes());
        let csrf = Token::from_bytes(random_bytes());
        let session = self
            .db
            .create_session(
                &NewSession {
                    user_id,
                    token_hash: token_hash(&token),
                    csrf_hash: token_hash(&csrf),
                    replaces: None,
                    max_per_user: None,
                },
                &TIMEOUTS,
                now,
            )
            .unwrap();
        Browser {
            session,
            token,
            csrf,
        }
    }

    /// A second step of a login of `user_id` at `at`, straight through the database: a new
    /// challenge with the token hash `challenge`, and `factor` for it.
    pub(crate) fn second_step_in_db(
        &self,
        user_id: i64,
        challenge: &TokenHash,
        factor: &SecondFactor,
        at: i64,
    ) -> SecondStep {
        let _expires_at = self.db.create_challenge(user_id, challenge, at).unwrap();
        let session = NewSession {
            user_id,
            token_hash: token_hash(&Token::from_bytes(random_bytes())),
            csrf_hash: token_hash(&Token::from_bytes(random_bytes())),
            replaces: None,
            max_per_user: None,
        };
        self.db
            .complete_second_step(challenge, factor, &session, &TIMEOUTS, at)
            .unwrap()
    }

    /// Runs SQL on the app's database from a connection of its own: how a test makes a write of
    /// the app fail (a trigger that raises).
    pub(crate) fn sql(&self, batch: &str) {
        rusqlite::Connection::open(self.dir.path().join("test.sqlite3"))
            .unwrap()
            .execute_batch(batch)
            .unwrap();
    }

    /// Sends `method path` with `headers` and an optional JSON body.
    pub(crate) async fn call(
        &self,
        method: Method,
        path: &str,
        headers: &[(String, String)],
        body: Option<&Value>,
    ) -> Reply {
        let mut builder = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let body = match body {
            Some(json) => {
                builder = builder.header("content-type", "application/json");
                Body::from(json.to_string())
            }
            None => Body::empty(),
        };
        self.send(builder.body(body).unwrap()).await
    }

    pub(crate) async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        Reply {
            status,
            headers,
            body: bytes.to_vec(),
        }
    }

    pub(crate) async fn get(&self, path: &str) -> Reply {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    pub(crate) async fn put_json(
        &self,
        path: &str,
        body: &Value,
        headers: &[(&str, &str)],
    ) -> Reply {
        let mut builder = Request::put(path).header("content-type", "application/json");
        for (name, value) in csrf_headers() {
            builder = builder.header(name, value);
        }
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        self.send(builder.body(Body::from(body.to_string())).unwrap())
            .await
    }

    pub(crate) async fn delete(&self, path: &str, headers: &[(&str, &str)]) -> Reply {
        let mut builder = Request::builder().method(Method::DELETE).uri(path);
        for (name, value) in csrf_headers() {
            builder = builder.header(name, value);
        }
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        self.send(builder.body(Body::empty()).unwrap()).await
    }

    pub(crate) fn audit_actions(&self) -> Vec<String> {
        self.db
            .audit_log()
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect()
    }
}

/// The `Authorization` header that presents `secret`.
pub(crate) fn bearer(secret: &ApiSecret) -> (String, String) {
    (
        "authorization".to_owned(),
        format!("Bearer {}", secret.expose()),
    )
}

/// 32 bytes that differ on every call (tests need uniqueness, not secrecy).
fn random_bytes() -> [u8; 32] {
    static NEXT: AtomicI64 = AtomicI64::new(1);
    let seed = NEXT.fetch_add(1, Ordering::SeqCst).to_le_bytes();
    let mut bytes = [0x5a_u8; 32];
    for (index, slot) in bytes.iter_mut().enumerate() {
        *slot ^= seed[index % 8].wrapping_add(u8::try_from(index).unwrap());
    }
    bytes
}

/// A response with its body read.
#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) status: StatusCode,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Vec<u8>,
}

impl Reply {
    pub(crate) fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|error| panic!("not JSON ({error}): {}", self.text()))
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }

    /// Every `Set-Cookie` value.
    pub(crate) fn set_cookies(&self) -> Vec<String> {
        self.headers
            .get_all("set-cookie")
            .iter()
            .map(|value| value.to_str().unwrap().to_owned())
            .collect()
    }

    /// Asserts a problem document of the given type slug and status.
    pub(crate) fn assert_problem(&self, status: u16, slug: &str) {
        let _document = self.problem(status, slug);
    }

    /// As [`Reply::assert_problem`], returning the document.
    pub(crate) fn problem(&self, status: u16, slug: &str) -> Value {
        assert_eq!(self.status.as_u16(), status, "{}", self.text());
        assert_eq!(
            self.header("content-type"),
            Some("application/problem+json"),
            "{}",
            self.text()
        );
        let json = self.json();
        assert_eq!(
            json["type"],
            format!("{}{slug}", stuffcloud_app::problem::TYPE_BASE),
            "{json}"
        );
        assert_eq!(json["status"], status);
        json
    }
}

/// A minimal HTTP/1.1 client over a real socket: returns the raw answer.
#[cfg(unix)]
pub(crate) fn raw_http(address: std::net::SocketAddr, request: &str) -> String {
    use std::io::{Read, Write};
    use std::time::Duration;

    let mut stream =
        std::net::TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer).unwrap();
    String::from_utf8_lossy(&answer).into_owned()
}

/// Both ends of a connection. The port of the first refuses connections: nothing listens on it, and
/// no other process gets it while the connection is open. (A port that was bound and released can be
/// given to one.)
pub(crate) fn closed_port() -> (std::net::TcpStream, std::net::TcpStream) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    (client, listener.accept().unwrap().0)
}

/// Deletes a site, whoever it is of.
pub(crate) fn delete_site(db: &Database, zone: &Domain, name: &Subdomain, ctx: &WriteContext) {
    let site = db.site(zone, name, Whose::Everybody).unwrap().unwrap();
    let step = db.delete_site(site.id, Whose::Everybody, ctx).unwrap();
    assert!(matches!(step, SiteStep::Done(Change::Deleted, _)));
}

/// Publishes the site of an account at `at`, for good.
pub(crate) fn publish(db: &Database, zone: &Domain, name: &Subdomain, at: i64) {
    let site = db.site(zone, name, Whose::Everybody).unwrap().unwrap();
    let owner = SiteOwner::Session {
        user_id: site.owner_id.unwrap(),
    };
    let ctx = WriteContext {
        now: at,
        actor: None,
        dry_run: false,
    };
    let draft = format!("{:032x}", site.id);
    let lifetime = Some(Lifetime::Preset(Preset::Permanent));
    for step in [
        db.start_version(site.id, &draft, &owner, &ctx),
        db.begin_publish(site.id, &draft, lifetime, &owner, &ctx),
        db.finish_publish(site.id, &draft, &SiteUsage::default(), &ctx),
    ] {
        assert!(matches!(step.unwrap(), SiteStep::Done(..)));
    }
}
