//! Shared state of the handlers: database, access policy, clock, metrics, limits, the
//! authentication settings, the account machinery (password hashing, throttles) and the
//! per-token rate limits of API clients.

use std::fmt;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use stuffcloud_core::api_token::DAY_MS;
use stuffcloud_core::audit::DEFAULT_RETENTION_DAYS;
use stuffcloud_db::{Database, DbError, Lost, served};

use crate::access::{
    AccessPolicy, DenialKey, PERMISSIONS_REDUCED, Refused, SECOND_FACTOR_MISSING,
    SECOND_FACTOR_OVERDUE, note_refused_write,
};
use crate::accounts::Accounts;
use crate::auth::{AuthSettings, Authentication};
use crate::config::Limits;
use crate::hosting::Hosting;
use crate::mail::Mailer;
use crate::metrics::Metrics;
use crate::passkeys::Passkeys;
use crate::problem::{Problem, ProblemKind};
use crate::report_files::ReportFiles;
use crate::request_places::{RequestLimits, Requests};
use crate::sampler::{KeyedLimiter, LogSampler};
use crate::secrets::Vault;
use crate::single_sign_on::SingleSignOn;
use crate::site_routes::SiteRoutes;
use crate::tokens::{LiveTokens, TOKEN_PACE, TokenPaces};

/// Source of the current time, replaceable in tests.
pub trait Clock: Send + Sync + fmt::Debug {
    /// Unix time in milliseconds.
    fn now_millis(&self) -> i64;

    /// Milliseconds since some moment of this process. Nobody can set this one back or forward, so a long wait is counted with it.
    fn steady_millis(&self) -> i64;
}

/// Where [`SystemClock::steady_millis`] begins.
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// The system clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_millis(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
            })
    }

    fn steady_millis(&self) -> i64 {
        i64::try_from(START.elapsed().as_millis()).unwrap_or(i64::MAX)
    }
}

/// At most one log line per this interval for refused cross-site requests (#135); the exact
/// count is in the metrics.
pub const REJECTION_LOG_INTERVAL: Duration = Duration::from_secs(10);

/// An account that is refused again and again by the access policy is audited at most once per
/// this interval per rule (A-07); the exact count is in the metrics.
pub const DENIAL_AUDIT_INTERVAL: Duration = Duration::from_mins(1);

/// At most one log line per this interval says that the last use of an API token could not be
/// written down (#306): it can fail for every request.
pub const TOKEN_USE_LOG_INTERVAL: Duration = Duration::from_mins(1);

/// At most one log line per this interval says that the lookup of a session could not write what was
/// due (#348): it can fail for every request.
pub const SESSION_WRITE_LOG_INTERVAL: Duration = Duration::from_mins(1);

/// At most one log line per this interval says that refusals or failed logins are missing from the
/// audit log (#383); each is in the metrics.
pub const AUDIT_GAP_LOG_INTERVAL: Duration = Duration::from_mins(1);

/// At most one log line per this interval says that a TOTP secret could not be encrypted or opened
/// (#373): a person can ask again and again.
pub const TOTP_SECRET_LOG_INTERVAL: Duration = Duration::from_mins(1);

/// How many (account, rule) pairs the denial audit remembers; beyond it, new pairs are not
/// audited until old ones age out.
pub const DENIAL_AUDIT_CAPACITY: usize = 4096;

/// Everything a handler needs. Cheap to clone.
#[derive(Debug, Clone)]
pub struct AppState {
    inner: Arc<Inner>,
    vault: Arc<Vault>,
    single_sign_on: Arc<SingleSignOn>,
    audit_retention_days: i64,
    site_routes: Arc<SiteRoutes>,
    hosting: Arc<Hosting>,
    report_files: Arc<ReportFiles>,
    requests: Arc<Requests>,
}

#[derive(Debug)]
struct Inner {
    db: Arc<Database>,
    policy: Arc<dyn AccessPolicy>,
    clock: Arc<dyn Clock>,
    metrics: Metrics,
    limits: Limits,
    auth: AuthSettings,
    rejection_log: LogSampler,
    denial_audit: KeyedLimiter<DenialKey>,
    accounts: Accounts,
    mailer: Mailer,
    passkeys: Passkeys,
    token_paces: TokenPaces,
    live_tokens: LiveTokens,
    token_use_log: LogSampler,
    session_write_log: LogSampler,
    audit_gap_log: LogSampler,
    totp_secret_log: LogSampler,
}

impl AppState {
    /// Builds the state, without a secrets key ([`AppState::with_vault`] adds it).
    #[must_use]
    pub fn new(
        db: Arc<Database>,
        policy: Arc<dyn AccessPolicy>,
        clock: Arc<dyn Clock>,
        limits: Limits,
        auth: AuthSettings,
        accounts: Accounts,
        mailer: Mailer,
    ) -> Self {
        let metrics = Metrics::new();
        let turned_away = Arc::clone(metrics.turned_away());
        Self {
            requests: Requests::new(RequestLimits::default(), turned_away),
            inner: Arc::new(Inner {
                db,
                policy,
                clock,
                metrics,
                limits,
                passkeys: Passkeys::new(&auth.app_origin),
                auth,
                rejection_log: LogSampler::new(REJECTION_LOG_INTERVAL),
                denial_audit: KeyedLimiter::new(DENIAL_AUDIT_INTERVAL, DENIAL_AUDIT_CAPACITY),
                accounts,
                mailer,
                token_paces: TokenPaces::new(TOKEN_PACE),
                live_tokens: LiveTokens::default(),
                token_use_log: LogSampler::new(TOKEN_USE_LOG_INTERVAL),
                session_write_log: LogSampler::new(SESSION_WRITE_LOG_INTERVAL),
                audit_gap_log: LogSampler::new(AUDIT_GAP_LOG_INTERVAL),
                totp_secret_log: LogSampler::new(TOTP_SECRET_LOG_INTERVAL),
            }),
            vault: Arc::new(Vault::without_key()),
            single_sign_on: Arc::new(SingleSignOn::default()),
            audit_retention_days: DEFAULT_RETENTION_DAYS,
            site_routes: Arc::default(),
            hosting: Arc::default(),
            report_files: Arc::default(),
        }
    }

    /// The same state that keeps these route files as the database says (ADR 0050).
    #[must_use]
    pub fn with_site_routes(self, site_routes: Arc<SiteRoutes>) -> Self {
        Self {
            site_routes,
            ..self
        }
    }

    /// The same state with places for so many requests (ADR 0070).
    #[must_use]
    pub fn with_request_limits(self, limits: RequestLimits) -> Self {
        let turned_away = Arc::clone(self.metrics().turned_away());
        Self {
            requests: Requests::new(limits, turned_away),
            ..self
        }
    }

    /// The requests that run.
    pub(crate) const fn requests(&self) -> &Arc<Requests> {
        &self.requests
    }

    /// The same state that keeps the files of sites this way.
    #[must_use]
    pub fn with_hosting(self, hosting: Arc<Hosting>) -> Self {
        Self { hosting, ..self }
    }

    /// The files of the sites.
    #[must_use]
    pub const fn hosting(&self) -> &Arc<Hosting> {
        &self.hosting
    }

    /// The same state that takes the reports about sites from here (ADR 0082).
    #[must_use]
    pub fn with_report_files(self, report_files: Arc<ReportFiles>) -> Self {
        Self {
            report_files,
            ..self
        }
    }

    /// The reports about sites that `edge` left.
    #[must_use]
    pub const fn report_files(&self) -> &Arc<ReportFiles> {
        &self.report_files
    }

    /// The route files of the sites.
    #[must_use]
    pub const fn site_routes(&self) -> &Arc<SiteRoutes> {
        &self.site_routes
    }

    /// The same state that keeps the rows of the audit log for `days`
    /// (`STUFFCLOUD_AUDIT_RETENTION_DAYS`).
    #[must_use]
    pub fn with_audit_retention(self, days: i64) -> Self {
        Self {
            audit_retention_days: days,
            ..self
        }
    }

    /// How long a row of the audit log is kept, in days.
    #[must_use]
    pub const fn audit_retention_days(&self) -> i64 {
        self.audit_retention_days
    }

    /// The time before which a row of the audit log is old at `now` (Unix milliseconds).
    #[must_use]
    pub const fn audit_cutoff(&self, now: i64) -> i64 {
        now.saturating_sub(self.audit_retention_days.saturating_mul(DAY_MS))
    }

    /// The same state with the keys of the write-only secrets (#152). The database gets them too, for
    /// the TOTP secrets (#350).
    #[must_use]
    pub fn with_vault(self, vault: Vault) -> Self {
        let vault = Arc::new(vault);
        self.inner.db.set_cipher(Arc::<Vault>::clone(&vault));
        Self { vault, ..self }
    }

    /// The same state with this connection to the sign-in provider and these open logins (A-06).
    #[must_use]
    pub fn with_single_sign_on(self, single_sign_on: SingleSignOn) -> Self {
        Self {
            single_sign_on: Arc::new(single_sign_on),
            ..self
        }
    }

    /// The connection to the sign-in provider and the logins through it that are open.
    #[must_use]
    pub fn single_sign_on(&self) -> &SingleSignOn {
        &self.single_sign_on
    }

    /// The keys of the write-only secrets.
    #[must_use]
    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// The same, for work on another thread.
    #[must_use]
    pub fn vault_handle(&self) -> Arc<Vault> {
        Arc::clone(&self.vault)
    }

    /// The authentication settings.
    #[must_use]
    pub fn auth(&self) -> &AuthSettings {
        &self.inner.auth
    }

    /// The database (for work outside a request, such as the command line and tests).
    #[must_use]
    pub fn database(&self) -> Arc<Database> {
        Arc::clone(&self.inner.db)
    }

    /// Password hashing, the throttles and the trusted proxies.
    #[must_use]
    pub fn accounts(&self) -> &Accounts {
        &self.inner.accounts
    }

    /// The queue of the optional mailer.
    #[must_use]
    pub fn mailer(&self) -> &Mailer {
        &self.inner.mailer
    }

    /// The relying party of the passkeys and their open ceremonies (A-04).
    #[must_use]
    pub fn passkeys(&self) -> &Passkeys {
        &self.inner.passkeys
    }

    /// The per-token rate limits of API clients (A-08).
    #[must_use]
    pub fn token_paces(&self) -> &TokenPaces {
        &self.inner.token_paces
    }

    /// The hashes of the live tokens, asked for an address that guesses tokens (#300).
    #[must_use]
    pub fn live_tokens(&self) -> &LiveTokens {
        &self.inner.live_tokens
    }

    /// The rate limit of the log line for a token use that could not be recorded.
    #[must_use]
    pub fn token_use_log(&self) -> &LogSampler {
        &self.inner.token_use_log
    }

    /// The rate limit of the log line for a lookup of a session that could not write.
    #[must_use]
    pub fn session_write_log(&self) -> &LogSampler {
        &self.inner.session_write_log
    }

    /// The rate limit of the log line for rows that are missing from the audit log.
    #[must_use]
    pub fn audit_gap_log(&self) -> &LogSampler {
        &self.inner.audit_gap_log
    }

    /// The rate limit of the log line for a TOTP secret that could not be encrypted or opened.
    #[must_use]
    pub fn totp_secret_log(&self) -> &LogSampler {
        &self.inner.totp_secret_log
    }

    /// The rate limit of the log lines for refused requests.
    #[must_use]
    pub fn rejection_log(&self) -> &LogSampler {
        &self.inner.rejection_log
    }

    /// The rate limit of the audit rows for refused requests.
    #[must_use]
    pub fn denial_audit(&self) -> &KeyedLimiter<DenialKey> {
        &self.inner.denial_audit
    }

    /// The access policy.
    #[must_use]
    pub fn policy(&self) -> &dyn AccessPolicy {
        &*self.inner.policy
    }

    /// The clock.
    #[must_use]
    pub fn now_millis(&self) -> i64 {
        self.inner.clock.now_millis()
    }

    /// The time that only passes ([`Clock::steady_millis`]). It says nothing about the date.
    #[must_use]
    pub fn steady_millis(&self) -> i64 {
        self.inner.clock.steady_millis()
    }

    /// The metrics registry.
    #[must_use]
    pub fn metrics(&self) -> &Metrics {
        &self.inner.metrics
    }

    /// The request limits.
    #[must_use]
    pub fn limits(&self) -> Limits {
        self.inner.limits
    }

    /// Runs a database operation on the blocking thread pool (never on an async worker) and
    /// hands back its own error, for callers that react to a specific [`DbError`].
    ///
    /// Every operation goes through here, so this is where the routes of the sites follow a committed write to
    /// a zone or a site ([`crate::site_routes`]): in the same job, so a client that hangs up changes nothing
    /// about it, and before anybody is told that the write is done.
    ///
    /// # Errors
    ///
    /// An internal problem when the operation's thread panics; 503 (`still-served`) when the operation is done, but
    /// the web server may still serve what it took away, or what the same request took away before.
    pub async fn db_outcome<T, F>(&self, operation: F) -> Result<Result<T, DbError>, Problem>
    where
        T: Send + 'static,
        F: FnOnce(&Database) -> Result<T, DbError> + Send + 'static,
    {
        let db = Arc::clone(&self.inner.db);
        let routes = Arc::clone(&self.site_routes);
        tokio::task::spawn_blocking(move || {
            let before = served();
            let outcome = operation(&db);
            if let Err(sentence) = routes.follow(&db, before)
                && outcome.is_ok()
            {
                return Err(Problem::with_detail(ProblemKind::StillServed, sentence));
            }
            Ok(outcome)
        })
        .await
        .map_err(|join_error| Problem::internal(&join_error))?
    }

    /// Runs a database operation on the blocking thread pool (never on an async worker).
    ///
    /// # Errors
    ///
    /// An internal problem when the operation fails or its thread panics.
    pub async fn db<T, F>(&self, operation: F) -> Result<T, Problem>
    where
        T: Send + 'static,
        F: FnOnce(&Database) -> Result<T, DbError> + Send + 'static,
    {
        self.db_outcome(operation)
            .await?
            .map_err(|error| Problem::database(&error))
    }

    /// [`AppState::db`] for a write of the request that `caller` sent: the handle it gets checks,
    /// inside every write transaction, that the session or API token still exists with the token
    /// the request presented (`Database::acting_as`, #327). One that ended since the request was
    /// authenticated (while its body arrived or its password was checked) writes nothing, not
    /// even as a dry run, and neither does an API token that may do less than it could then (#334) or
    /// anybody whose account has to set up a second factor since (ADR 0077). Every handler of a route that needs a session or a permission writes
    /// through this; an anonymous caller gets the plain handle (its guard decided already).
    ///
    /// A write refused because the token lost a permission or the account its second factor is counted and audited here, once for the
    /// whole operation, in the same job and whatever the operation makes of the error (#354).
    ///
    /// # Errors
    ///
    /// 401 when the credential ended, 403 when it is a token that lost a permission or the account has to
    /// set up a second factor first, otherwise as [`AppState::db`].
    pub async fn db_as<T, F>(&self, caller: &Authentication, operation: F) -> Result<T, Problem>
    where
        T: Send + 'static,
        F: FnOnce(&Database) -> Result<T, DbError> + Send + 'static,
    {
        let credential = caller.credential(&self.auth().timeouts);
        let refused = Refused::of(caller);
        let now = self.now_millis();
        let state = self.clone();
        self.db(move |db| {
            let Some(credential) = credential else {
                return operation(db);
            };
            let acting = db.acting_as(credential, now);
            let outcome = operation(&acting);
            // An edit link has nothing that it could lose.
            if let (Some(refused), Some(lost)) = (refused, acting.lost()) {
                let rule = match lost {
                    Lost::Permissions => PERMISSIONS_REDUCED,
                    Lost::SecondFactor => SECOND_FACTOR_MISSING,
                    Lost::SecondFactorTime => SECOND_FACTOR_OVERDUE,
                };
                note_refused_write(&state, db, &refused, rule);
            }
            outcome
        })
        .await
    }

    /// Refuses when the credential of `caller` has ended since the request was authenticated. A
    /// handler that checks a password or a code for a session asks this after it has reserved the
    /// attempt and before it checks anything: a request that was held open across "log out
    /// everywhere" would otherwise be a guess on a count that was just forgotten (#342).
    ///
    /// # Errors
    ///
    /// As [`AppState::db_as`].
    pub async fn still_admits(&self, caller: &Authentication) -> Result<(), Problem> {
        self.db_as(caller, Database::check_caller).await
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::access::MatrixPolicy;

    fn settings() -> AuthSettings {
        AuthSettings {
            app_origin: stuffcloud_core::csrf::Origin::parse(b"https://app.example.com").unwrap(),
            timeouts: stuffcloud_core::session::Timeouts::default(),
            max_sessions: 10,
        }
    }

    /// The account machinery with the cheapest hashing parameters.
    pub(crate) fn accounts() -> Accounts {
        accounts_behind("")
    }

    /// The same behind the trusted proxies `proxies`.
    fn accounts_behind(proxies: &str) -> Accounts {
        Accounts::new(
            crate::password::Passwords::new(
                crate::password::Argon2Settings::CHEAPEST,
                stuffcloud_core::account::PasswordPolicy::default(),
                crate::password::Blocklist::default(),
                2,
            )
            .unwrap(),
            stuffcloud_core::client_ip::ProxyList::parse(proxies).unwrap(),
        )
    }

    /// A state on a fresh database (kept on disk until the process ends).
    pub(crate) fn state() -> AppState {
        state_with_proxies("")
    }

    /// A state whose app trusts the proxies `proxies`.
    pub(crate) fn state_with_proxies(proxies: &str) -> AppState {
        state_with_accounts(accounts_behind(proxies))
    }

    /// A state with this account machinery.
    pub(crate) fn state_with_accounts(accounts: Accounts) -> AppState {
        state_with_mailer(accounts, Mailer::disabled())
    }

    /// A state with this account machinery and this mailer.
    pub(crate) fn state_with_mailer(accounts: Accounts, mailer: Mailer) -> AppState {
        build(accounts, mailer, Arc::new(SystemClock))
    }

    /// A state that reads its time from `clock`.
    pub(crate) fn state_with_clock(clock: Arc<dyn Clock>) -> AppState {
        build(accounts(), Mailer::disabled(), clock)
    }

    fn build(accounts: Accounts, mailer: Mailer, clock: Arc<dyn Clock>) -> AppState {
        let state = build_without_schema(accounts, mailer, clock);
        let _ = state.database().migrate().unwrap();
        state
    }

    /// A state whose database has no tables, so everything it is asked fails.
    pub(crate) fn state_without_schema() -> AppState {
        build_without_schema(accounts(), Mailer::disabled(), Arc::new(SystemClock))
    }

    fn build_without_schema(accounts: Accounts, mailer: Mailer, clock: Arc<dyn Clock>) -> AppState {
        let dir = tempfile::tempdir().unwrap().keep();
        let db = Database::open(&dir.join("s.sqlite3")).unwrap();
        on(db, accounts, mailer, clock)
    }

    /// A state on the database `db` that reads its time from `clock`.
    pub(crate) fn state_on(db: Database, clock: Arc<dyn Clock>) -> AppState {
        on(db, accounts(), Mailer::disabled(), clock)
    }

    fn on(db: Database, accounts: Accounts, mailer: Mailer, clock: Arc<dyn Clock>) -> AppState {
        AppState::new(
            Arc::new(db),
            Arc::new(MatrixPolicy),
            clock,
            Limits::default(),
            settings(),
            accounts,
            mailer,
        )
    }

    #[test]
    fn system_clock_is_plausible() {
        // 2026-01-01T00:00:00Z in milliseconds; the clock must be past it.
        assert!(SystemClock.now_millis() > 1_767_225_600_000);
    }

    #[test]
    fn the_steady_clock_passes_and_is_no_date() {
        let before = SystemClock.steady_millis();
        std::thread::sleep(Duration::from_millis(2));
        let after = SystemClock.steady_millis();
        assert!(before >= 0 && after > before, "{before} {after}");
        assert!(after < SystemClock.now_millis() / 2);
    }

    /// The one place where handlers write for a caller: the credential is looked up with the id, the
    /// token hash and the absolute timeout of what was authenticated (#327).
    #[tokio::test]
    async fn a_write_for_a_caller_needs_its_credential() {
        let state = state();
        let db = state.database();
        let now = state.now_millis();
        let user = db
            .create_user(
                "alice",
                stuffcloud_core::session::UserKind::Person,
                stuffcloud_core::session::Role::User,
                None,
                now,
            )
            .unwrap();
        let hash = stuffcloud_db::token_hash(&stuffcloud_core::token::Token::from_bytes([1; 32]));
        let session = db
            .create_session(
                &stuffcloud_db::NewSession {
                    user_id: user.id,
                    token_hash: hash,
                    csrf_hash: hash,
                    replaces: None,
                    max_per_user: None,
                },
                &state.auth().timeouts,
                now,
            )
            .unwrap();
        let caller = Authentication::Session(session.clone());
        let id = session.id;
        let bind = move |db: &Database| db.set_session_csrf(id, &hash);
        assert!(state.db_as(&caller, bind).await.unwrap());
        // Older than the absolute timeout by the clock at the write.
        let old = Authentication::Session(stuffcloud_db::Session {
            created_at: now - state.auth().timeouts.absolute_ms - 1,
            ..session
        });
        let refused = state.db_as(&old, bind).await.unwrap_err();
        assert_eq!(refused.kind(), ProblemKind::Unauthenticated);
        assert!(db.end_session(id, now).unwrap());
        let refused = state.db_as(&caller, bind).await.unwrap_err();
        assert_eq!(refused.kind(), ProblemKind::Unauthenticated);
        // Nothing ended for a caller without a credential; the operation says the row is gone.
        assert!(!state.db_as(&Authentication::Anonymous, bind).await.unwrap());
    }

    /// #354: what is recorded is the refusal of the check, not an error of that name: an operation of
    /// a caller without a token has no permissions to lose.
    #[tokio::test]
    async fn only_the_check_of_a_caller_records_lost_permissions() {
        let state = state();
        let refused = state
            .db_as(&Authentication::Anonymous, |_db| {
                Err::<(), _>(DbError::PermissionsReduced)
            })
            .await
            .unwrap_err();
        assert_eq!(refused.kind(), ProblemKind::Forbidden);
        assert!(
            state.database().audit_log().unwrap().is_empty(),
            "nothing is audited"
        );
    }

    #[tokio::test]
    async fn db_errors_and_panics_become_internal_problems() {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Database::open(&dir.path().join("s.sqlite3")).unwrap());
        let state = AppState::new(
            db,
            Arc::new(MatrixPolicy),
            Arc::new(SystemClock),
            Limits::default(),
            settings(),
            accounts(),
            Mailer::disabled(),
        );
        assert_eq!(state.db(|_db| Ok(7)).await.unwrap(), 7);
        let failed = state
            .db(|_db| Err::<(), _>(DbError::Poisoned))
            .await
            .unwrap_err();
        assert_eq!(failed.kind(), ProblemKind::Internal);
        let panicked = state
            .db(|_db| -> Result<(), DbError> { panic!("boom") })
            .await
            .unwrap_err();
        assert_eq!(panicked.kind(), ProblemKind::Internal);
        assert_eq!(state.limits(), Limits::default());
        assert_eq!(state.auth(), &settings());
    }

    #[tokio::test]
    async fn db_outcome_keeps_the_database_error() {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Database::open(&dir.path().join("s.sqlite3")).unwrap());
        let state = AppState::new(
            db,
            Arc::new(MatrixPolicy),
            Arc::new(SystemClock),
            Limits::default(),
            settings(),
            accounts(),
            Mailer::disabled(),
        );
        let outcome = state
            .db_outcome(|_db| Err::<(), _>(DbError::Poisoned))
            .await
            .unwrap();
        assert!(matches!(outcome, Err(DbError::Poisoned)));
        assert_eq!(state.db_outcome(|_db| Ok(3)).await.unwrap().unwrap(), 3);
        let panicked = state
            .db_outcome(|_db| -> Result<(), DbError> { panic!("boom") })
            .await
            .unwrap_err();
        assert_eq!(panicked.kind(), ProblemKind::Internal);
        // The denial audit starts empty and admits a rule once per interval.
        let key = (1_i64, None, "insufficient_role", None);
        assert!(state.denial_audit().admit(key));
        assert!(!state.denial_audit().admit(key));
        assert!(
            state
                .denial_audit()
                .admit((2_i64, None, "insufficient_role", None))
        );
    }
}
