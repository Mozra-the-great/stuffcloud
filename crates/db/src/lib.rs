//! The SQLite database of stuffcloud (SPEC 9, ADR 0001 addendum "SQLite driver").
//!
//! - [`Database::open`] opens (or creates) the database file in WAL mode with foreign keys
//!   on, `synchronous = FULL`, a busy timeout and `trusted_schema` off, and checks that WAL is really active.
//! - [`migrate`] holds the versioned migrations and their runner.
//! - [`store`] is the resource store behind the API conventions of ADR 0010 (idempotent
//!   create-or-replace, strong entity tags, preconditions, dry runs, audit rows) and the
//!   one-time bootstrap.
//! - [`auth`] holds accounts and sessions (A-02): hashed session and CSRF tokens, timeouts,
//!   rotation, logout, the session cap, and the security events of the audit log.
//! - [`account_data`] names what is stored about an account, table by table, and reads it for its owner;
//!   [`account_deletion`] deletes it (A-11).
//! - [`accounts`] holds local accounts (A-03): passwords, registration, invitations and
//!   password reset tokens.
//! - [`admin_accounts`] is what an admin does with the accounts of persons (A-09): the list, the
//!   role, disabling and enabling, and the rule that one usable admin always remains.
//! - [`audit_log`] reads the audit log with filters and removes its old rows (A-09).
//! - [`files`] keeps the database files owner-only on Unix and reports the ones that stay
//!   readable by others (#284).
//! - [`second_factor`] holds the second factor (A-05): the TOTP credential and its replay
//!   protection, recovery codes, sign-in challenges and step-up.
//! - [`required_factors`] says which accounts still lack the second factor that the settings ask of them (ADR 0077), and
//!   [`factor_times`] counts for how long they may (ADR 0080).
//! - [`passkeys`] holds passkeys (A-04): what is kept of them, logins and step-ups with one, and
//!   the rule that the last way to log in stays.
//! - [`identities`] holds the accounts of a provider that log in here (A-06): the login, the role the
//!   provider gives, linking and unlinking. [`provider_only`] restricts an account to that way in (#526, ADR 0081).
//! - [`secrets`] holds the write-only secrets of resources (#152): ciphertexts only, written in
//!   the transaction of their resource, and encrypted again in batches when the key changes.
//! - [`totp_secrets`] encrypts the TOTP secrets of the second factor with the same keys (#350), the
//!   existing ones too, and removes their plain text from the file.
//! - [`tokens`] holds API tokens and service accounts (A-08): hashed secrets with a visible
//!   prefix, scopes, expiry, last use, rotation and revocation.
//! - [`zones`] holds the zones (H-02): their settings, and the refusal of every write that would strand a site.
//! - [`sites`] holds the sites: who has which name with which visibility, and the names that stay with their last
//!   owner after a deletion. [`site_life`] is their life (H-05): drafts, publishing, the end, the files that have to go.
//! - [`hosting_periods`] lets a site go offline seven days after its owner lost the right to host it (#525, ADR 0078).
//! - [`site_passwords`] holds the passwords of sites (H-04), and which file `edge` got from this database (ADR 0060).
//! - [`site_conversions`] turns a text into a site with files, and back (ADR 0071).
//! - [`site_texts`] holds which sites are a text (H-07): their titles and files, and whose page has to be written again.
//! - [`routes`] says which sites the web server has to serve and how, and notices writes that may change it
//!   (ADR 0050).
//!
//! The crate is synchronous (`rusqlite`). One connection is shared behind a mutex: SQLite
//! has a single writer anyway, and the `app` crate calls every method from
//! `tokio::task::spawn_blocking`, never on an async worker. The crate reads no clock: every
//! write takes the time as an argument, which keeps it deterministic under test.

pub mod account_data;
pub mod account_deletion;
pub mod account_limits;
pub mod account_usage;
pub mod accounts;
pub mod admin_accounts;
pub mod app_addresses;
pub mod audit_log;
pub mod auth;
pub mod blocklist;
pub mod caller;
pub mod edit_links;
pub mod factor_times;
pub mod files;
pub mod held_names;
pub mod hosting_periods;
pub mod identities;
pub mod migrate;
pub mod passkeys;
pub mod provider_only;
pub mod required_factors;
pub mod routes;
pub mod second_factor;
pub mod secrets;
pub mod sessions;
pub mod sign_in_changes;
pub mod site_conversions;
pub mod site_files;
pub mod site_keys;
pub mod site_life;
pub mod site_passwords;
pub mod site_reads;
pub mod site_reports;
pub mod site_texts;
pub mod sites;
pub mod store;
pub mod tokens;
pub mod totp_secrets;
pub mod zones;

use std::path::Path;
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use stuffcloud_core::keyring::SecretCipher;

pub use account_data::{
    ACCOUNT_EXPORTED, AccountData, Column, LinkedIdentity, SessionTimes, StoredTable, TABLES,
    Validity,
};
pub use account_deletion::{DeletedPerson, PersonDeletion, REBUILD_PAUSE_MS, SiteFiles, Traces};
pub use account_limits::{
    AS_THE_INSTANCE, LimitsOfAccount, LimitsWrite, SITE_FILES_LIMIT_CHANGED,
    SITE_FOLDERS_LIMIT_CHANGED, SITE_LIMIT_CHANGED, SITE_SIZE_LIMIT_CHANGED, STORAGE_LIMIT_CHANGED,
};
pub use account_usage::UsagePage;
pub use accounts::{
    CheckedLogin, Invitation, InvitationOutcome, MAX_MAILED_PER_HOUR, MailedReset, NewAccount,
    PasswordChange, PasswordLogin, PasswordRecord, Profile, Registration, ResetIssue, ResetOrigin,
    SecondStepMethods,
};
pub use admin_accounts::{AccountDetails, AccountPage, Ended, PersonWrite};
pub use audit_log::{AUDIT_PAGE_SPAN, AUDIT_PURGE_BATCH, AuditPage};
pub use auth::{
    NewSession, PresentedSession, RoleChange, Rotation, Session, SessionLookup, TOUCH_INTERVAL_MS,
    TokenHash, User, token_hash,
};
pub use blocklist::{
    BLOCKLIST_KIND, CONTENT_ALLOWED, CONTENT_BLOCKED, CONTENT_REFUSED, EntryPage, EntryWrite,
    JudgedSite, Listed,
};
pub use caller::{ActingSession, Credential, CredentialKind, Lost};
pub use edit_links::{ActingLink, EDIT_LINK_REMOVED, EDIT_LINK_SET, EditLink, edit_link_actor};
pub use factor_times::{
    FACTOR_TIME_OVER, FACTOR_TIME_RELEASED, FACTOR_TIME_SESSIONS_ENDED, FactorDeadline, FactorPass,
    FactorRelease, FactorReminder, LOGIN_FACTOR_OVERDUE,
};
pub use held_names::{
    APP_ADDRESS_KIND, HELD_NAME_KIND, HeldNamePage, NameRelease, NameReleased, OwnedHold, RELEASED,
};
pub use hosting_periods::{
    HostingLoss, HostingMoves, HostingNotice, HostingPass, SITE_HOSTING_ENDED, SITE_HOSTING_LOST,
    SITE_HOSTING_RESUMED, SITE_HOSTING_RETURNED,
};
pub use identities::{
    IDENTITY_KIND, Identity, IdentityLink, IdentityStepUp, IdentityUnlink,
    LOGIN_REFUSED_LAST_ADMIN, LostLogins, ProvidedAccount, ProviderLogin, ProviderPerson,
    SessionStart, provider_actor,
};
pub use migrate::{MIGRATIONS, Migration, MigrationReport};
pub use passkeys::{
    IsUsable, NewPasskey, PASSKEY_COUNTER_REGRESSED, PASSKEY_KIND, Passkey, PasskeyAddition,
    PasskeyRemoval, PasskeyRename, PasskeyUse, PasskeyUseOutcome,
};
pub use provider_only::{
    PROVIDER_RESTRICTION_LIFTED, RESTRICTED_TO_PROVIDER, RemovedWays,
    SESSIONS_ENDED_BY_PROVIDER_ONLY, SignInWrite, sign_in_etag,
};
pub use required_factors::FactorDemand;
pub use routes::{Served, Serving, served};
pub use second_factor::{
    Blocked, Confirmation, Disabling, Enrolment, FactorOutcome, Failure,
    LOGIN_SECOND_FACTOR_FAILED, LOGIN_SECOND_FACTOR_PASSKEY_FAILED, RecoveryEntry, RecoveryHash,
    SECOND_FACTOR_LOCKED, STEP_UP_SECOND_FACTOR_FAILED, SecondFactorStatus, SecondStep,
    StepUpOutcome, TotpState, Used, recovery_entry,
};
pub use secrets::{
    Reseal, RewrapBatch, SecretAction, SecretChange, SecretEffect, SecretRefusal, SecretWrite,
    StoredSecret,
};
pub use sessions::{ListedSession, PersonSignOut, SESSION_ENDED_REMOTELY};
pub use sign_in_changes::{DueNotice, RecordedChange, Round};
pub use site_conversions::{SITE_FILES_TO_TEXT, SITE_TEXT_TO_FILES, ToFiles};
pub use site_files::{
    EmptySites, ExpectedFiles, HostingOptions, HostingZone, SitePage, UploadRequest, UploadRoom,
    UsageChange, WaitingRemovals,
};
pub use site_keys::{
    ANONYMOUS_ACTOR, ActingKey, AnonymousOptions, NewAnonymousSite, site_key_actor,
};
pub use site_life::{HostingUsage, Settled, SiteBatch, SiteRemoval, SiteStep, moves_on};
pub use site_passwords::{
    EDGE_MARK_BYTES, EdgeMarks, GuardedSite, GuardedText, PASS_KEYS_KIND, PASS_KEYS_REPLACED,
    SITE_PASSWORD_REMOVED, SITE_PASSWORD_SET, SitePassword,
};
pub use site_reads::{
    EdgeOrigin, SITE_TEXT_CONFIRMED_UNREAD, SITE_TEXT_PRESUMED_READ, SITE_TEXT_READ,
    SITE_TEXT_READ_UNKNOWN, WIPE_AFTER_MS,
};
pub use site_reports::{
    BanStep, BlockEnd, BlockWrite, CASE_PURGE_BATCH, CASES_KEPT_MS, CasePage, CaseStep,
    HANDLED_KEPT, Handling, KeptReport, REPORT_HANDLED, REPORT_KIND, REPORT_OWNER_BANNED,
    REPORTS_KEPT, REPORTS_MOST, REPORTS_PER_CASE, ReportCase, SITE_BLOCK_APPEALED,
    SITE_BLOCK_CHANGED, SITE_BLOCKED, SITE_RELEASED, Taken, block_etag,
};
pub use site_texts::{NewText, TextStart};
pub use sites::{
    AffectedSite, Appeal, Blocked as SiteBlocked, HeldName, ListedSite, MAX_LISTED_SITES, NewSite,
    SITE_KIND, Site, SiteCreation, SiteHolder, SiteHost, SiteName, SiteOwner, SiteTarget,
    SiteUsage, SiteVersion, StrandedSites, Stranding, Whose,
};
pub use store::{
    AuditEntry, BootstrapOutcome, Change, DeleteOutcome, Document, Preconditions, PutOutcome,
    REPAIRED, Stored, WriteContext, Written, etag_for,
};
pub use tokens::{
    ActingToken, Along, ApiToken, BootstrapToken, IssuedSecret, MAX_TOKENS_PER_ACCOUNT,
    ServiceDelete, ServiceWrite, SignedOut, TokenFields, TokenLookup, TokenRevoke, TokenRevokeAll,
    TokenRotate, TokenWrite, WrittenToken,
};
pub use totp_secrets::{StoredTotp, TotpForm, TotpRewrap};
pub use zones::{StoredZone, ZONE_KIND, ZoneDelete, ZoneWrite};

/// How long a statement waits for a lock held by another connection (for example `edge`)
/// before it fails with "database is locked".
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Everything that can go wrong in this crate.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DbError {
    /// An error reported by SQLite.
    #[error("sqlite: {0}")]
    Sqlite(#[source] rusqlite::Error),
    /// The journal mode could not be switched to WAL (for example on a file system without
    /// shared memory support).
    #[error("the journal mode is {0:?}, expected \"wal\"")]
    NotWal(String),
    /// The compiled migration list is not numbered 1, 2, 3, ….
    #[error("migration list is not numbered 1, 2, 3, …: position {position} has version {found}")]
    InvalidMigrationList {
        /// Expected version at this position.
        position: u32,
        /// Version found there.
        found: u32,
    },
    /// An applied migration was edited afterwards.
    #[error("migration {version} was changed after it was applied (checksum mismatch)")]
    ChecksumMismatch {
        /// The edited migration.
        version: u32,
    },
    /// The database was migrated by a newer build.
    #[error(
        "the database has schema version {found}, this build knows only up to {known} (downgrades are not supported)"
    )]
    SchemaTooNew {
        /// Highest version recorded in the database.
        found: u32,
        /// Highest version this build knows.
        known: u32,
    },
    /// A migration failed and was rolled back.
    #[error("migration {version} ({name}) failed: {source}")]
    MigrationFailed {
        /// The failing migration.
        version: u32,
        /// Its name.
        name: &'static str,
        /// What SQLite reported.
        source: rusqlite::Error,
    },
    /// The schema is older than this build expects ([`Database::check_schema`]).
    #[error("the database has schema version {found}, this build needs {expected}")]
    SchemaOutdated {
        /// Version found.
        found: u32,
        /// Version expected.
        expected: u32,
    },
    /// No account has this id.
    #[error("there is no account with id {0}")]
    UnknownUser(i64),
    /// A service account cannot have a browser session (SPEC 10.4).
    #[error("account {0} is a service account and cannot log in interactively")]
    NoInteractiveLogin(i64),
    /// An admin disabled the account ([`admin_accounts`]): no session starts for it.
    #[error("account {0} is disabled")]
    AccountDisabled(i64),
    /// A stored value is impossible for this build (the file was edited by hand).
    #[error("the database holds an invalid value: {0}")]
    Corrupt(&'static str),
    /// The credential of the caller ended while the request ran ([`caller`]); nothing was written.
    #[error("the {} of the request has ended", .0.as_str())]
    CredentialEnded(CredentialKind),
    /// The API token of the caller lost a permission while the request ran: its scopes were narrowed
    /// or the role of its account was lowered ([`caller`]); nothing was written.
    #[error("the API token of the request may do less than when the request was sent")]
    PermissionsReduced,
    /// The account of the caller has to set up a second factor since the request was sent: the settings
    /// ask one of it now, or it lost the one it had ([`required_factors`]); nothing was written. With the kind of
    /// credential, because an API token is told less than its owner (ADR 0077).
    #[error("the account of the request has to set up a second factor first")]
    SecondFactorMissing(CredentialKind),
    /// The time in which the account could set up a second factor is over ([`factor_times`], ADR 0080): no session starts for it, and
    /// one that it has writes nothing. Only for somebody who has proved who they are.
    #[error("the time for setting up a second factor is over for the account")]
    SecondFactorOverdue,
    /// The account logs in through the provider only ([`provider_only`], ADR 0081): it gets no password, no authenticator app, no passkey, no
    /// reset link and no session that began another way. A trigger of the database says so; nothing was written.
    #[error("the account logs in through the sign-in provider only")]
    ProviderOnly,
    /// A secret could not be encrypted although there is a key; nothing was written.
    #[error("a secret could not be encrypted: {0}")]
    Cipher(String),
    /// A thread panicked while it held the connection.
    #[error("the database connection is unusable after a panic")]
    Poisoned,
}

impl From<rusqlite::Error> for DbError {
    /// [`DbError::ProviderOnly`] for the refusal of a trigger that says so, [`DbError::Sqlite`] for everything else.
    fn from(error: rusqlite::Error) -> Self {
        match &error {
            rusqlite::Error::SqliteFailure(failure, Some(message))
                if failure.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER
                    && message == provider_only::REFUSAL =>
            {
                Self::ProviderOnly
            }
            _ => Self::Sqlite(error),
        }
    }
}

/// Switches the connection to WAL and checks that SQLite really did.
fn enable_wal(conn: &Connection) -> Result<(), DbError> {
    let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if mode.eq_ignore_ascii_case("wal") {
        Ok(())
    } else {
        Err(DbError::NotWal(mode))
    }
}

/// Runs a write that a request can do without, such as the time of the last use of its credential:
/// while another connection holds the write lock it fails at once instead of after
/// [`BUSY_TIMEOUT`], because every request needs this one connection and each would wait in turn
/// (#337, #348). The outer error is that of the timeout, which holds again afterwards whatever
/// `write` returned; the inner one is that of `write`.
fn without_waiting<T>(
    conn: &mut Connection,
    write: impl FnOnce(&mut Connection) -> Result<T, DbError>,
) -> Result<Result<T, DbError>, DbError> {
    conn.busy_timeout(Duration::ZERO)?;
    let outcome = write(conn);
    conn.busy_timeout(BUSY_TIMEOUT)?;
    Ok(outcome)
}

/// The database: one connection behind a mutex.
#[derive(Debug)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    /// The caller whose credential every write transaction checks first ([`caller`]).
    acting: Option<caller::Acting>,
    /// The keys that encrypt TOTP secrets ([`totp_secrets`]), shared by every handle.
    cipher: Arc<RwLock<Option<Arc<dyn SecretCipher>>>>,
    /// The time of the last [`Database::settle_hosting`] when it failed, shared by every handle; `i64::MIN`: it did not.
    unsettled_at: Arc<AtomicI64>,
}

impl Database {
    /// Opens or creates the database file at `path` and configures the connection. On Unix a
    /// new file is created with mode 0600 and an existing one (with its `-wal` and `-shm`) is
    /// set to 0600 when group or others can read it ([`files`]). Does not migrate; call
    /// [`Database::migrate`] next.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] when the file cannot be opened, [`DbError::NotWal`] when WAL
    /// cannot be enabled.
    pub fn open(path: &Path) -> Result<Self, DbError> {
        // The file holds password hashes, and TOTP secrets in plain text without a secrets key: a new
        // file is created owner-only, and an old one that others can read is tightened (see
        // [`files`]).
        files::create_private(path);
        let mut conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                .union(OpenFlags::SQLITE_OPEN_CREATE)
                .union(OpenFlags::SQLITE_OPEN_NO_MUTEX),
        )?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        enable_wal(&conn)?;
        files::tighten(path);
        // FULL: a commit is on the disk when it returns. With NORMAL the last ones could be lost when the machine goes
        // down, and a site that somebody switched off would be public again (ADR 0050, ADR 0001 addendum).
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA synchronous = FULL;
             PRAGMA trusted_schema = OFF;",
        )?;
        // What is deleted or replaced is overwritten with zeros instead of staying in the file.
        let _on: i64 = conn.query_row("PRAGMA secure_delete = ON", [], |row| row.get(0))?;
        routes::watch(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            acting: None,
            cipher: Arc::default(),
            unsettled_at: Arc::new(AtomicI64::new(i64::MIN)),
        })
    }

    /// Locks the connection.
    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Connection>, DbError> {
        self.conn.lock().map_err(|_poisoned| DbError::Poisoned)
    }

    /// Applies the pending migrations of this build ([`MIGRATIONS`]).
    ///
    /// # Errors
    ///
    /// See [`migrate::migrate`].
    pub fn migrate(&self) -> Result<MigrationReport, DbError> {
        migrate::migrate(&mut *self.lock()?, MIGRATIONS)
    }

    /// Readiness probe: the connection answers and the schema is the one this build needs.
    ///
    /// # Errors
    ///
    /// [`DbError::SchemaOutdated`] or [`DbError::Sqlite`].
    pub fn check_schema(&self) -> Result<(), DbError> {
        let found = migrate::current_version(&*self.lock()?)?;
        let expected = u32::try_from(MIGRATIONS.len()).unwrap_or(u32::MAX);
        if found == expected {
            Ok(())
        } else {
            Err(DbError::SchemaOutdated { found, expected })
        }
    }

    /// The journal mode, as SQLite reports it (`"wal"` after [`Database::open`]).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`].
    pub fn journal_mode(&self) -> Result<String, DbError> {
        Ok(self
            .lock()?
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::env;
    use std::fs;
    use std::io::Write as _;
    use std::path::Path;
    use std::process::Command;
    use std::sync::OnceLock;

    use proptest::prelude::{ProptestConfig, Strategy, any};
    use proptest::test_runner::{TestCaseResult, TestRunner};
    use stuffcloud_core::Subdomain;
    use stuffcloud_core::lifetime::{Lifetime, Preset};
    use stuffcloud_core::scope::Scopes;
    use stuffcloud_core::zone::Domain;

    use super::*;

    /// A new database at `path` with the schema of this build. The migrations run once for each test process and every
    /// other database starts as a copy of that file: they took most of the time of the tests (#563). What they do is
    /// tested in [`migrate`] and below.
    pub(crate) fn migrated(path: &Path) -> Database {
        static FILE: OnceLock<Vec<u8>> = OnceLock::new();
        let file = FILE.get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            let first = dir.path().join("first.sqlite3");
            // The last connection writes the log into the file when it closes.
            drop(Database::open(&first).unwrap().migrate().unwrap());
            fs::read(first).unwrap()
        });
        fs::write(path, file).unwrap();
        let db = Database::open(path).unwrap();
        db.check_schema().unwrap();
        db
    }

    /// Publishes the site `name`, if there is one, at `at` and for good. One that is nobody's is written as published:
    /// nobody can prove yet that it is theirs.
    pub(crate) fn publish(db: &Database, zone: &Domain, name: &Subdomain, at: i64) {
        let Some(site) = db.site(zone, name, Whose::Everybody).unwrap() else {
            return;
        };
        let Some(user_id) = site.owner_id else {
            let _rows = db
                .lock()
                .unwrap()
                .execute(
                    "UPDATE sites SET state = 'published', expires_at = ?2, first_published_at = ?3 WHERE id = ?1",
                    [site.id, i64::MAX, at],
                )
                .unwrap();
            return;
        };
        let scopes = Scopes::parse(["sites:write"]).unwrap();
        let owner = SiteOwner::Token {
            user_id,
            scopes: &scopes,
        };
        let lifetime = Some(Lifetime::Preset(Preset::Permanent));
        let ctx = WriteContext {
            now: at,
            actor: None,
            dry_run: false,
        };
        // Unused before: a site has one draft at a time, and its id is not used again.
        let draft = format!("{:032x}", site.id);
        for step in [
            db.start_version(site.id, &draft, &owner, &ctx),
            db.begin_publish(site.id, &draft, lifetime, &owner, &ctx),
            db.finish_publish(site.id, &draft, &SiteUsage::default(), &ctx),
        ] {
            let step = step.unwrap();
            assert!(matches!(step, SiteStep::Done(..)), "{step:?}");
        }
    }

    /// Deletes the site `name`, whoever it is of; `None` when there is none.
    pub(crate) fn delete_site(
        db: &Database,
        zone: &Domain,
        name: &Subdomain,
        ctx: &WriteContext,
    ) -> Option<Site> {
        let id = db.site(zone, name, Whose::Everybody).unwrap()?.id;
        match db.delete_site(id, Whose::Everybody, ctx).unwrap() {
            SiteStep::Done(Change::Deleted, site) => Some(*site),
            other => panic!("{other:?}"),
        }
    }

    /// The files of every deleted site are gone, so its name is as free as the holds say.
    pub(crate) fn files_gone(db: &Database) {
        for removal in db.site_removals(0, u32::MAX).unwrap() {
            assert!(db.removal_done(removal.id).unwrap());
        }
    }

    /// The configuration of a property test that opens a database file for every case: at least
    /// `cases` of them, and more with `PROPTEST_CASES`, so CI and the nightly run reach these tests
    /// too (#291). A case costs a thousand times one without a database, so they grow with the square
    /// root: 4096 (a pull request, 16 times the 256 of proptest) means 4 times `cases`, 500 000 (the
    /// nightly run) 44 times. Only [`database_proptest`] keeps to it.
    fn database_cases(cases: u32) -> ProptestConfig {
        let config = ProptestConfig::default();
        ProptestConfig {
            cases: scaled(cases, config.cases),
            ..config
        }
    }

    /// `proptest!` for tests that open a database for every case, with the number of cases of
    /// [`database_cases`]. `proptest!` itself puts `PROPTEST_CASES` over whatever its configuration
    /// says, so such a test ran 4096 cases on every pull request and 500 000 at night (#372).
    macro_rules! database_proptest {
        (
            #![cases($cases:expr)]
            $(
                $(#[$meta:meta])*
                fn $name:ident($($parm:pat in $strategy:expr),+ $(,)?) $body:block
            )+
        ) => {
            $(
                $(#[$meta])*
                fn $name() {
                    $crate::tests::run_database_cases(
                        $cases,
                        concat!(module_path!(), "::", stringify!($name)),
                        file!(),
                        &($($strategy,)+),
                        |($($parm,)+)| {
                            $body
                            Ok(())
                        },
                    );
                }
            )+
        };
    }
    pub(crate) use database_proptest;

    /// What [`database_proptest`] does; `name` and `file` are for the message and the seeds of a failure.
    pub(crate) fn run_database_cases<S: Strategy>(
        cases: u32,
        name: &'static str,
        file: &'static str,
        strategy: &S,
        body: impl Fn(S::Value) -> TestCaseResult,
    ) {
        let mut runner = TestRunner::new(ProptestConfig {
            test_name: Some(name),
            source_file: Some(file),
            ..database_cases(cases)
        });
        let result = runner.run(strategy, body);
        assert!(result.is_ok(), "{}\n{runner}", result.unwrap_err());
    }

    /// `cases` times the square root of `wanted` / 256, at least `cases`.
    fn scaled(cases: u32, wanted: u32) -> u32 {
        cases.saturating_mul((wanted / 256).isqrt().max(1))
    }

    #[test]
    fn the_cases_of_a_database_property_test_follow_the_environment() {
        assert_eq!(scaled(24, 1), 24);
        assert_eq!(scaled(24, 256), 24);
        assert_eq!(scaled(24, 4096), 96);
        assert_eq!(scaled(12, 500_000), 528);
        assert_eq!(scaled(u32::MAX, 4096), u32::MAX);
        let config = database_cases(24);
        assert_eq!(config.cases, scaled(24, ProptestConfig::default().cases));
    }

    /// Names the file in which [`counts_its_cases`] leaves a byte per case.
    const COUNT_FILE: &str = "STUFFCLOUD_TEST_COUNT_FILE";

    database_proptest! {
        #![cases(3)]

        /// Does something only when the test below runs it.
        #[test]
        fn counts_its_cases(_case in any::<bool>()) {
            if let Some(file) = env::var_os(COUNT_FILE) {
                let mut file = fs::OpenOptions::new().create(true).append(true).open(file).unwrap();
                file.write_all(b".").unwrap();
            }
        }
    }

    /// #372: the number of cases that really run, not the one of a configuration, in a process of its own
    /// because the environment belongs to the whole process.
    #[test]
    fn the_environment_does_not_lift_the_limit_of_a_database_property_test() {
        for (wanted, expected) in [("1", 3), ("256", 3), ("4096", 12), ("500000", 132)] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("cases");
            let output = Command::new(env::current_exe().unwrap())
                .args(["--exact", "tests::counts_its_cases"])
                .env("PROPTEST_CASES", wanted)
                .env(COUNT_FILE, &file)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(fs::read(&file).unwrap().len(), expected, "{wanted}");
        }
    }

    /// Every property test of this crate opens a database for every case, but for one that only hashes. A
    /// new one that uses `proptest!` would run without the limit.
    #[test]
    fn the_property_tests_that_open_a_database_have_the_limit() {
        let mut plain = Vec::new();
        let mut limited = Vec::new();
        for entry in fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap() {
            let entry = entry.unwrap();
            let text = fs::read_to_string(entry.path()).unwrap();
            assert!(
                !text.contains(concat!("#![proptest", "_config(")),
                "{entry:?}"
            );
            for line in text.lines().map(str::trim) {
                if line.ends_with("database_proptest! {") {
                    limited.push(entry.file_name());
                } else if line.ends_with(concat!("proptest", "! {")) {
                    plain.push(entry.file_name().into_string().unwrap());
                }
            }
        }
        assert_eq!(plain, ["second_factor_tests.rs"]);
        assert!(limited.len() > 1, "{limited:?}");
    }

    #[test]
    fn opens_in_wal_mode_and_migrates() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.sqlite3")).unwrap();
        assert_eq!(db.journal_mode().unwrap(), "wal");
        assert!(matches!(
            db.check_schema(),
            Err(DbError::SchemaOutdated {
                found: 0,
                expected: 41
            })
        ));
        assert_eq!(
            db.migrate().unwrap().applied,
            vec![
                1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
                24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41
            ]
        );
        db.check_schema().unwrap();
        assert_eq!(db.migrate().unwrap().applied, Vec::<u32>::new());
        let conn = db.lock().unwrap();
        let foreign_keys: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .unwrap();
        assert_eq!(foreign_keys, 1);
        let trusted: i64 = conn
            .query_row("PRAGMA trusted_schema", [], |row| row.get(0))
            .unwrap();
        assert_eq!(trusted, 0);
        let synchronous: i64 = conn
            .query_row("PRAGMA synchronous", [], |row| row.get(0))
            .unwrap();
        assert_eq!(synchronous, 2, "FULL");
    }

    #[test]
    fn reopening_keeps_the_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite3");
        {
            let db = Database::open(&path).unwrap();
            let _ = db.migrate().unwrap();
        }
        let db = Database::open(&path).unwrap();
        db.check_schema().unwrap();
    }

    #[test]
    fn fails_for_a_path_that_cannot_be_created() {
        let dir = tempfile::tempdir().unwrap();
        let error = Database::open(&dir.path().join("missing").join("x.sqlite3")).unwrap_err();
        assert!(matches!(error, DbError::Sqlite(_)), "{error:?}");
        assert!(error.to_string().starts_with("sqlite: "));
    }

    #[test]
    fn a_poisoned_lock_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Database::open(&dir.path().join("p.sqlite3")).unwrap());
        let clone = Arc::clone(&db);
        let _ = std::thread::spawn(move || {
            let _guard = clone.lock().unwrap();
            panic!("poison the lock");
        })
        .join();
        assert!(matches!(db.migrate(), Err(DbError::Poisoned)));
        assert_eq!(
            DbError::Poisoned.to_string(),
            "the database connection is unusable after a panic"
        );
    }

    #[test]
    fn wal_is_checked() {
        // An in-memory database cannot use WAL: SQLite keeps "memory".
        let conn = Connection::open_in_memory().unwrap();
        match enable_wal(&conn) {
            Err(DbError::NotWal(mode)) => assert_eq!(mode, "memory"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn error_messages() {
        assert_eq!(
            DbError::UnknownUser(4).to_string(),
            "there is no account with id 4"
        );
        assert_eq!(
            DbError::NoInteractiveLogin(5).to_string(),
            "account 5 is a service account and cannot log in interactively"
        );
        assert_eq!(
            DbError::AccountDisabled(6).to_string(),
            "account 6 is disabled"
        );
        assert_eq!(
            DbError::CredentialEnded(CredentialKind::Session).to_string(),
            "the session of the request has ended"
        );
        assert_eq!(
            DbError::CredentialEnded(CredentialKind::Token).to_string(),
            "the API token of the request has ended"
        );
        assert_eq!(
            DbError::CredentialEnded(CredentialKind::EditLink).to_string(),
            "the edit link of the request has ended"
        );
        assert_eq!(
            DbError::PermissionsReduced.to_string(),
            "the API token of the request may do less than when the request was sent"
        );
        assert_eq!(
            DbError::SecondFactorMissing(CredentialKind::Session).to_string(),
            "the account of the request has to set up a second factor first"
        );
        assert_eq!(
            DbError::ProviderOnly.to_string(),
            "the account logs in through the sign-in provider only"
        );
        assert_eq!(
            DbError::SecondFactorOverdue.to_string(),
            "the time for setting up a second factor is over for the account"
        );
        assert_eq!(
            DbError::Corrupt("unknown role").to_string(),
            "the database holds an invalid value: unknown role"
        );
        assert_eq!(
            DbError::NotWal("delete".to_owned()).to_string(),
            "the journal mode is \"delete\", expected \"wal\""
        );
        assert_eq!(
            DbError::SchemaOutdated {
                found: 0,
                expected: 1
            }
            .to_string(),
            "the database has schema version 0, this build needs 1"
        );
    }
}
