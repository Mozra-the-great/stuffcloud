//! API tokens and service accounts (A-08, ADR 0023, SPEC 10.4): what the HTTP routes
//! ([`crate::token_api`]) and the host command line ([`crate::cli`]) share.
//!
//! - **Secrets** are `sct_` and 64 hex digits of 32 bytes from the operating system
//!   ([`new_secret`]). The database keeps the SHA-256 of the bytes and the visible prefix
//!   ([`issued`]); the secret is shown once, in the answer that created or rotated it, and
//!   nowhere else: not in a log line, an audit row, a problem detail, a metric or a `Debug`
//!   output ([`TokenWritten`] and [`TokenRotated`] redact it).
//! - **Who may issue what** is [`stuffcloud_core::api_token::check_grant`], asked by every
//!   create, change and rotation ([`Grantor`]): a token grants only a subset of what it may do
//!   itself and nothing that outlives it, a session (stepped up, ADR 0020) only what its account
//!   may do, and a token with an admin scope expires within the maximum of the settings group
//!   `tokens` ([`token_limits`]). A rotation is checked like issuing the same token anew, so a
//!   narrow token cannot mint a new secret for a wider one; the check and the rotation are bound
//!   by the entity tag the check saw, so a change in between fails with 412.
//! - **Admins** read and revoke the tokens of every account and issue tokens for service
//!   accounts only: a person's tokens are made by the person ([`Owner`]). The operator on the
//!   host ([`Grantor::Operator`]) has no issuer limit.
//! - **Provenance** (ADR 0023 addendum, #299): a token made by a token records it
//!   ([`TokenMeta::issued_by`]); revoking or rotating the parent, or narrowing it, revokes the
//!   children that no longer lie within it and what they made (listed in the answer as
//!   `cascaded`), and "revoke all tokens of an account" ([`revoke_all_tokens`]) takes the
//!   descendants with it. A token changes or rotates only itself and the tokens it made
//!   (#317, ADR 0025 addendum): nothing it can reach escapes that cascade. The store checks it
//!   in the write's transaction against the token as it is then, selected by id and the hash of
//!   the secret the request authenticated with ([`Grantor::acting`]).
//! - **Refusals leave a trace** (#367): a refusal because of who asks (not because of what a token
//!   may be at all) carries the name of its rule ([`Problem::refused_by`]), and the routes count and
//!   audit it. The command line has no caller to record.
//! - **Rate limits** are kept per token ([`TokenPaces`], the pace [`TOKEN_PACE`]), in memory,
//!   bounded; a restart forgets them.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use serde_json::Value;
use stuffcloud_core::account::Login;
use stuffcloud_core::api_token::{
    ApiSecret, GrantLimits, GrantRefusal, Issuer, ServiceAccountSpec, TokenName, TokenSpec,
    check_grant, format_timestamp,
};
use stuffcloud_core::body::Writable;
use stuffcloud_core::etag::Condition;
use stuffcloud_core::policy::effective;
use stuffcloud_core::scope::Permission;
use stuffcloud_core::session::UserKind;
use stuffcloud_core::settings::TokenLimits;
use stuffcloud_core::throttle::Pace;
use stuffcloud_db::tokens::service_account_etag;
use stuffcloud_db::{
    ActingToken, ApiToken, Change, Database, DbError, IssuedSecret, MAX_TOKENS_PER_ACCOUNT,
    Preconditions, ServiceDelete, ServiceWrite, SiteFiles, TokenFields, TokenHash, TokenRevoke,
    TokenRevokeAll, TokenRotate, TokenWrite, User, WriteContext, token_hash,
};
use tokio::sync::Mutex as AsyncMutex;
use utoipa::ToSchema;

use crate::access;
use crate::account_deletion::files_remain;
use crate::auth::{Authentication, new_token, token_ended};
use crate::hosting_loss::{SitesLosingDocument, SitesReturningDocument};
use crate::problem::{Problem, ProblemKind};
use crate::resource::{FieldChange, WriteChange, diff, rfc3339};
use crate::settings::KIND as SETTINGS_KIND;
use crate::state::AppState;
use crate::stranded::stranded;

/// The pace of one token: 10 requests a second on average, up to 300 at once after a quiet
/// time. A client beyond it gets 429 with `Retry-After`.
pub const TOKEN_PACE: Pace = Pace {
    interval_ms: 100,
    burst: 300,
    overdraft: 0,
};

/// Most tokens whose pace is remembered at once (the table never grows past this, and at most
/// [`MAX_TOKENS_PER_ACCOUNT`] tokens per account exist). In a full table the tokens without a
/// place share one pace ([`TokenPaces::admit`]).
pub const PACE_CAPACITY: usize = 50_000;

/// A full table is searched for idle tokens at most this often (milliseconds), so a request
/// that finds it full does not walk through all of it under the lock (#306).
pub const PACE_SWEEP_MS: u64 = 1000;

/// The per-token rate limits (the [`Pace`] rule of `stuffcloud_core::throttle` on a bounded
/// table in memory).
#[derive(Debug)]
pub struct TokenPaces {
    pace: Pace,
    capacity: usize,
    table: Mutex<PaceTable>,
}

/// The state of [`TokenPaces`].
#[derive(Debug, Default)]
struct PaceTable {
    /// The theoretical arrival time of each remembered token.
    tokens: HashMap<i64, i64>,
    /// The one of all tokens together that found no place.
    others: i64,
    /// When the table was last searched for idle tokens.
    swept_at: Option<i64>,
}

impl PaceTable {
    /// Forgets the tokens that are idle at `now`; returns how many.
    fn sweep(&mut self, pace: Pace, now: i64) -> usize {
        self.swept_at = Some(now);
        let before = self.tokens.len();
        self.tokens.retain(|_id, tat| !pace.is_idle(*tat, now));
        before.saturating_sub(self.tokens.len())
    }
}

/// Whether something was done at `at` within the last `interval` milliseconds before `now`. A
/// request that waited for a lock may come with a `now` shortly before `at`, which is recent too;
/// a time further ahead comes from a clock that was set back since, and is not.
fn is_recent(at: Option<i64>, now: i64, interval: u64) -> bool {
    at.is_some_and(|at| now.abs_diff(at) < interval)
}

impl TokenPaces {
    /// An empty table for `pace` with room for [`PACE_CAPACITY`] tokens.
    #[must_use]
    pub fn new(pace: Pace) -> Self {
        Self::with_capacity(pace, PACE_CAPACITY)
    }

    /// An empty table for `pace` with room for `capacity` tokens.
    #[must_use]
    pub fn with_capacity(pace: Pace, capacity: usize) -> Self {
        Self {
            pace,
            capacity,
            table: Mutex::new(PaceTable::default()),
        }
    }

    fn table(&self) -> MutexGuard<'_, PaceTable> {
        // The table holds plain numbers; a panic elsewhere cannot leave it half written.
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Admits a request of the token `token_id` at `now`. A token that is not remembered yet needs
    /// a place in the table; when there is none, not even after the idle tokens were forgotten
    /// (at most once per [`PACE_SWEEP_MS`]), its request counts against one pace that all such
    /// tokens share. So no request is admitted without being counted (#300).
    ///
    /// # Errors
    ///
    /// The wait in milliseconds when the token is beyond its pace (nothing is counted then).
    pub fn admit(&self, token_id: i64, now: i64) -> Result<(), i64> {
        self.update(token_id, now, |tat| self.count(tat, now))
    }

    /// Whether [`TokenPaces::admit`] would admit a request now. Nothing is counted: this is for work that is
    /// counted while it goes on ([`TokenPaces::charge`]).
    ///
    /// # Errors
    ///
    /// The wait in milliseconds when it would not.
    pub fn check(&self, token_id: i64, now: i64) -> Result<(), i64> {
        self.update(token_id, now, |tat| {
            *tat = self.pace.current(*tat, now);
            self.pace.admit(*tat, now).map(drop)
        })
    }

    /// Counts `count` requests at once, also beyond the pace ([`Pace::charge`]).
    pub fn charge(&self, token_id: i64, now: i64, count: i64) {
        self.update(token_id, now, |tat| {
            *tat = self.pace.charge(*tat, now, count);
        });
    }

    /// Changes the state that counts for the token: its own, or the shared one when the table is full.
    fn update<T>(&self, token_id: i64, now: i64, change: impl FnOnce(&mut i64) -> T) -> T {
        let mut table = self.table();
        if let Some(tat) = table.tokens.get_mut(&token_id) {
            return change(tat);
        }
        if table.tokens.len() >= self.capacity && !is_recent(table.swept_at, now, PACE_SWEEP_MS) {
            let _idle = table.sweep(self.pace, now);
        }
        if table.tokens.len() >= self.capacity {
            return change(&mut table.others);
        }
        let mut tat = 0;
        let result = change(&mut tat);
        if !self.pace.is_idle(tat, now) {
            let _none = table.tokens.insert(token_id, tat);
        }
        result
    }

    /// Counts a request at `now` against the state `tat`. The state is brought down to what
    /// counts now even when the request is refused, so a token that was busy before the clock was
    /// set back waits for one request and not for the clock (#337).
    fn count(&self, tat: &mut i64, now: i64) -> Result<(), i64> {
        *tat = self.pace.current(*tat, now);
        *tat = self.pace.admit(*tat, now)?;
        Ok(())
    }

    /// Forgets every token that is idle at `now` (it would start afresh anyway); returns how
    /// many.
    pub fn sweep(&self, now: i64) -> usize {
        self.table().sweep(self.pace, now)
    }

    /// How many tokens are remembered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.table().tokens.len()
    }

    /// Whether no token is remembered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.table().tokens.is_empty()
    }
}

/// How long the hashes of [`LiveTokens`] are used before they are read again (milliseconds).
pub const LIVE_TOKENS_MS: u64 = 1000;

/// The hashes of the live tokens, for one question only: is a token presented from an address
/// that is over its guesses ([`crate::throttle::TOKEN_GUESS_RULE`]) worth a lookup? (#300)
///
/// A throttle by address alone would lock out every valid token behind the address (a NAT, a
/// proxy) as soon as a stranger there guesses. With the hashes in memory the guesses are refused
/// without a lookup each, and the valid tokens go on. It is no cache of valid tokens (ADR 0023,
/// decision 3): a token found here is still looked up in the database, so one that was revoked
/// is refused at once. The hashes are read only when the question is asked, at most once
/// per [`LIVE_TOKENS_MS`] however many requests ask it, and again after this process has made a
/// token or a new secret ([`LiveTokens::discard`], #337). One made by another process (the host's
/// command line) may have to wait that long at such an address.
#[derive(Debug, Default)]
pub struct LiveTokens {
    snapshot: Arc<AsyncMutex<LiveSnapshot>>,
}

/// The hashes as read at one time. `Debug` shows how many there are, never a hash.
#[derive(Default)]
struct LiveSnapshot {
    /// When the read had ended: a slow one does not use up the time its result is good for.
    read_at: Option<i64>,
    hashes: HashSet<TokenHash>,
}

impl fmt::Debug for LiveSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveSnapshot")
            .field("read_at", &self.read_at)
            .field("hashes", &self.hashes.len())
            .finish()
    }
}

impl LiveTokens {
    /// Forgets the hashes, so the next question reads them again. Call it after a new secret was
    /// stored: a read that is running may have missed it, so this waits for that one first.
    pub async fn discard(&self) {
        self.snapshot.lock().await.read_at = None;
    }

    /// Whether a live token has the hash `hash`, as of at most [`LIVE_TOKENS_MS`] ago.
    ///
    /// # Errors
    ///
    /// An internal problem when the database fails.
    pub async fn contain(&self, state: &AppState, hash: &TokenHash) -> Result<bool, Problem> {
        // The lock is held while the hashes are read, so requests that arrive meanwhile wait for
        // that read instead of starting their own. It moves into the job: a client that hangs up
        // does not release it before the read has ended.
        let mut snapshot = Arc::clone(&self.snapshot).lock_owned().await;
        let now = state.now_millis();
        if !is_recent(snapshot.read_at, now, LIVE_TOKENS_MS) {
            let clock = state.clone();
            snapshot = state
                .db(move |db| {
                    snapshot.hashes = db.live_token_hashes(now)?;
                    snapshot.read_at = Some(clock.now_millis());
                    Ok(snapshot)
                })
                .await?;
        }
        Ok(snapshot.hashes.contains(hash))
    }
}

/// A new secret from the operating system's random source.
///
/// # Errors
///
/// An internal problem when the random source fails.
pub fn new_secret() -> Result<ApiSecret, Problem> {
    Ok(ApiSecret::new(new_token()?))
}

/// What the database stores of a secret: its hash and its visible prefix.
#[must_use]
pub fn issued(secret: &ApiSecret) -> IssuedSecret {
    IssuedSecret {
        hash: token_hash(secret.token()),
        prefix: secret.visible_prefix(),
    }
}

/// The read-only part of a token document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TokenMeta {
    /// Internal id; never needed to address the token.
    pub id: i64,
    /// The strong entity tag, exactly as in the `ETag` header (with quotes). A rotation keeps
    /// it; a change of the scopes or the expiry changes it.
    #[schema(example = "\"3f2a9c0b7d1e4a5f8b6c2d0e9f1a7b3c\"")]
    pub etag: String,
    /// The login name of the account the token belongs to.
    pub owner: String,
    /// The token's name (unique per account).
    pub name: String,
    /// The first twelve characters of the secret, to tell which token a secret is.
    #[schema(example = "sct_3f2a9c0b")]
    pub prefix: String,
    /// Creation time (RFC 3339, UTC).
    pub created_at: String,
    /// Time of the last change of the scopes, the expiry or the secret (RFC 3339, UTC).
    pub updated_at: String,
    /// The last use (RFC 3339, UTC; recorded at most once a minute); `null`: never used since
    /// it was created or rotated.
    pub last_used_at: Option<String>,
    /// The id (`meta.id`) of the API token that made this one; `null` when a browser session,
    /// the host's command line or the bootstrap did, or when it was made before this was
    /// recorded. Revoking or rotating that token revokes this one, and so does narrowing it
    /// below what this one holds.
    pub issued_by: Option<i64>,
}

/// A token as `GET` returns it: the writable shape plus `meta`. Never the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TokenDocument {
    /// The writable fields.
    #[serde(flatten)]
    pub body: TokenSpec,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: TokenMeta,
}

/// A list of tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TokenList {
    /// The live tokens, by owner and name.
    pub tokens: Vec<TokenDocument>,
}

/// The answer to a write of a token (`PUT`, `DELETE`).
#[derive(Clone, PartialEq, Serialize, ToSchema)]
pub struct TokenWritten {
    /// What happened.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// Every field that changed (or would change).
    pub diff: Vec<FieldChange>,
    /// The token after the write; absent after a delete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<TokenDocument>,
    /// The secret, only in the answer that created the token (not in a dry run): store it now,
    /// it is never shown again. Send it as `Authorization: Bearer <secret>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "sct_000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f")]
    pub secret: Option<String>,
    /// The other live tokens this write revoked (or would, in a dry run): after a revocation
    /// the tokens the revoked one made, directly or through others; after a change that
    /// narrows the token, the children that no longer lie within it and what they made; after a
    /// create, the tokens that an expired token of the account had made, because a create deletes
    /// the expired ones with what they made. Absent when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cascaded: Vec<TokenDocument>,
}

impl fmt::Debug for TokenWritten {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenWritten")
            .field("result", &self.result)
            .field("dry_run", &self.dry_run)
            .field("diff", &self.diff)
            .field("resource", &self.resource)
            .field("secret", &self.secret.as_ref().map(|_secret| "<redacted>"))
            .field("cascaded", &self.cascaded)
            .finish()
    }
}

/// The answer to a rotation.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TokenRotated {
    /// Whether this was a dry run (then nothing was changed and there is no secret).
    pub dry_run: bool,
    /// The new secret (not in a dry run): store it now, it is never shown again. The old one
    /// stopped working.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// The token with its new prefix.
    pub resource: TokenDocument,
    /// The live tokens it made, directly or through others: a rotation revokes them (the
    /// secret may have been leaked, and so may what it made). Absent when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cascaded: Vec<TokenDocument>,
}

/// The answer to "revoke all tokens of an account".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TokensRevoked {
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// How many live tokens were revoked (or would be, in a dry run): `tokens.len()`.
    pub revoked: u64,
    /// The live tokens revoked: every token of the account and everything they made, also for
    /// other accounts, by owner and name. Never their secrets.
    pub tokens: Vec<TokenDocument>,
}

impl fmt::Debug for TokenRotated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenRotated")
            .field("dry_run", &self.dry_run)
            .field("secret", &self.secret.as_ref().map(|_secret| "<redacted>"))
            .field("resource", &self.resource)
            .field("cascaded", &self.cascaded)
            .finish()
    }
}

/// The read-only part of a service account document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ServiceAccountMeta {
    /// Internal id.
    pub id: i64,
    /// The strong entity tag, exactly as in the `ETag` header (with quotes).
    pub etag: String,
    /// The login name (the key of the resource).
    pub login: String,
    /// Creation time (RFC 3339, UTC).
    pub created_at: String,
}

/// A service account as `GET` returns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ServiceAccountDocument {
    /// The writable fields.
    #[serde(flatten)]
    pub body: ServiceAccountSpec,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: ServiceAccountMeta,
}

/// The service accounts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ServiceAccountList {
    /// Every service account, by login name.
    pub service_accounts: Vec<ServiceAccountDocument>,
}

/// The answer to a write of a service account.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ServiceAccountWritten {
    /// What happened.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// Every field that changed (or would change).
    pub diff: Vec<FieldChange>,
    /// The account after the write; absent after a delete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<ServiceAccountDocument>,
    /// After a change of the role: the live tokens this revoked (or would, in a dry run), those that
    /// tokens of the account made beyond the new role, also for other accounts. The account's own
    /// stay and only stop granting what the role does not allow. Absent when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub affected_tokens: Vec<TokenDocument>,
    /// After a change of the role: the live tokens of the account that may do more now (or would, in a
    /// dry run), because the role before held back some of their scopes. Absent when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub woken_tokens: Vec<TokenDocument>,
    /// The published sites whose owners may not host them any more after this change (or would not, in a dry run). They stay online
    /// until the times given here. Absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hosting_lost: Option<SitesLosingDocument>,
    /// The published sites whose owners may host them again: they stay online, or come back. Absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hosting_returned: Option<SitesReturningDocument>,
}

/// Who issues (creates, changes or rotates) a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grantor {
    /// A browser session: what its account may do.
    Session(BTreeSet<Permission>),
    /// An API token: what it may do itself, and its expiry.
    Token {
        /// Its scopes within its owner's role.
        has: BTreeSet<Permission>,
        /// When it expires (`None`: never).
        expires_at: Option<i64>,
        /// Its internal id: the tokens it makes record it as their issuer.
        token_id: i64,
        /// The hash of the secret the request authenticated with (#317).
        token_hash: TokenHash,
    },
    /// The operator on the host (command line, bootstrap): no issuer limit.
    Operator,
}

impl Grantor {
    /// The issuer of a request at `now`.
    #[must_use]
    pub fn of(authentication: &Authentication, now: i64) -> Self {
        let has = effective(&authentication.subject(now));
        match authentication {
            Authentication::Token(caller) => Self::Token {
                has,
                expires_at: caller.expires_at,
                token_id: caller.token_id,
                token_hash: caller.token_hash,
            },
            Authentication::Anonymous
            | Authentication::Session(_)
            | Authentication::EditLink(_)
            | Authentication::SiteKey(_) => Self::Session(has),
        }
    }

    fn issuer(&self) -> Issuer<'_> {
        match self {
            Self::Session(has) => Issuer::Session { has },
            Self::Token {
                has, expires_at, ..
            } => Issuer::Token {
                has,
                expires_at: *expires_at,
            },
            Self::Operator => Issuer::Operator,
        }
    }

    /// Whether a token that expires at `expires_at` would outlive the API token that asks for it.
    fn is_outlived_by(&self, expires_at: Option<i64>) -> bool {
        match self {
            Self::Token {
                expires_at: Some(limit),
                ..
            } => expires_at.is_none_or(|at| at > *limit),
            Self::Token {
                expires_at: None, ..
            }
            | Self::Session(_)
            | Self::Operator => false,
        }
    }

    /// The API token that sends the request (`None`: a session or the operator): what it
    /// makes records it as the issuer, and it changes or rotates only itself and what it made,
    /// while it still has the secret the request authenticated with (#317).
    #[must_use]
    pub const fn acting(&self) -> Option<ActingToken> {
        match self {
            Self::Token {
                token_id,
                token_hash,
                ..
            } => Some(ActingToken {
                id: *token_id,
                hash: *token_hash,
            }),
            Self::Session(_) | Self::Operator => None,
        }
    }
}

/// Whose token a request is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    /// The caller's own (`/api/v1/tokens`).
    Caller(User),
    /// An account named by its login (`/api/v1/admin/users/{login}/tokens`, the command line).
    Login(String),
}

/// A write of one token.
#[derive(Debug, Clone)]
pub struct TokenRequest {
    /// Whose token.
    pub owner: Owner,
    /// Its name (as given; checked by the operation).
    pub name: String,
    /// Who issues it.
    pub grantor: Grantor,
    /// `If-Match` / `If-None-Match`.
    pub preconditions: Preconditions,
    /// Time, audit actor, dry run.
    pub ctx: WriteContext,
}

fn internal(error: &DbError) -> Problem {
    Problem::database(error)
}

/// The problem for a token that does not exist (or has expired).
#[must_use]
pub fn token_not_found(name: &str) -> Problem {
    Problem::with_detail(
        ProblemKind::NotFound,
        format!("token {name:?} does not exist"),
    )
}

fn account_not_found(login: &str) -> Problem {
    Problem::with_detail(
        ProblemKind::NotFound,
        format!("account {login:?} does not exist"),
    )
}

fn service_not_found(login: &str) -> Problem {
    Problem::with_detail(
        ProblemKind::NotFound,
        format!("service account {login:?} does not exist"),
    )
}

/// The detail of the 403 for a token that changes or rotates a token outside its subtree.
const FOREIGN_TOKEN: &str = "a token changes or rotates only itself and the tokens it made";

/// The detail of the 403 for a write beyond the requesting token as it is now.
const BEYOND_ISSUER: &str = "the API token of this request no longer holds what the token asks for (it was narrowed while the request ran); read both again and retry";

/// The 403 with `detail` for a request that `rule` refused, marked for the audit log.
fn refused(rule: &'static str, detail: impl Into<String>) -> Problem {
    Problem::with_detail(ProblemKind::Forbidden, detail).refused_by(rule)
}

pub(crate) fn precondition_failed() -> Problem {
    Problem::with_detail(
        ProblemKind::PreconditionFailed,
        "the resource does not match If-Match / If-None-Match; read it again and retry",
    )
}

/// A token name for a write: 400 when it is none.
fn name_for_write(name: &str) -> Result<TokenName, Problem> {
    TokenName::parse(name).map_err(|error| {
        Problem::with_detail(
            ProblemKind::BadRequest,
            format!("{name:?} is not a token name: {error}"),
        )
    })
}

/// A token name for a read, rotation or revocation: 404 when it is none (no token has it).
fn name_for_lookup(name: &str) -> Result<TokenName, Problem> {
    TokenName::parse(name).map_err(|_not_a_name| token_not_found(name))
}

/// The limits of the settings group `tokens` (the defaults when it was never written).
///
/// # Errors
///
/// An internal problem when the database fails or holds a broken document.
pub fn token_limits(db: &Database) -> Result<TokenLimits, Problem> {
    match db
        .get(SETTINGS_KIND, TokenLimits::GROUP)
        .map_err(|error| internal(&error))?
    {
        None => Ok(TokenLimits::default()),
        Some(stored) => {
            serde_json::from_str(&stored.body).map_err(|error| Problem::internal(&error))
        }
    }
}

/// The account a request is about. `issuing`: the request creates, changes or rotates a token;
/// then an admin's request must name a service account (an admin never issues a person's
/// token; the operator may).
fn owner_of(
    db: &Database,
    owner: &Owner,
    grantor: &Grantor,
    issuing: bool,
) -> Result<User, Problem> {
    let user = match owner {
        Owner::Caller(user) => return Ok(user.clone()),
        Owner::Login(text) => {
            let login = Login::parse(text).map_err(|_not_a_login| account_not_found(text))?;
            db.user_by_login(&login)
                .map_err(|error| internal(&error))?
                .ok_or_else(|| account_not_found(text))?
        }
    };
    if issuing && user.kind == UserKind::Person && *grantor != Grantor::Operator {
        return Err(refused(
            access::PERSON_TOKEN,
            "an admin issues tokens for service accounts only; a person's tokens are made by the person",
        ));
    }
    Ok(user)
}

/// Asks [`check_grant`] for a token of `owner` with `scopes` and `expires_at`.
fn check(
    grantor: &Grantor,
    owner: &User,
    scopes: &[Permission],
    expires_at: Option<i64>,
    limits: &TokenLimits,
    now: i64,
) -> Result<(), Problem> {
    check_grant(
        &grantor.issuer(),
        owner.role,
        scopes,
        expires_at,
        GrantLimits {
            now,
            admin_max_ms: limits.admin_max_ms(),
        },
    )
    .map_err(|refusal| match refusal {
        GrantRefusal::Wider(_) => refused(access::BEYOND_ISSUER, refusal.to_string()),
        GrantRefusal::Invalid(errors) if grantor.is_outlived_by(expires_at) => {
            Problem::validation(errors).refused_by(access::BEYOND_ISSUER)
        }
        GrantRefusal::Invalid(errors) => Problem::validation(errors),
    })
}

/// The writable shape of a stored token.
fn spec_of(token: &ApiToken) -> TokenSpec {
    TokenSpec::of(&token.scopes, token.expires_at)
}

fn spec_value(token: &ApiToken) -> Value {
    serde_json::to_value(spec_of(token)).unwrap_or(Value::Null)
}

/// The document of a stored token.
///
/// # Errors
///
/// An internal problem for a corrupt timestamp.
pub fn document(token: &ApiToken) -> Result<TokenDocument, Problem> {
    Ok(TokenDocument {
        body: spec_of(token),
        meta: TokenMeta {
            id: token.id,
            etag: format!("\"{}\"", token.etag()),
            owner: token.owner.login.clone(),
            name: token.name.clone(),
            prefix: token.prefix.clone(),
            created_at: rfc3339(token.created_at)?,
            updated_at: rfc3339(token.updated_at)?,
            last_used_at: token.last_used_at.map(rfc3339).transpose()?,
            issued_by: token.issued_by,
        },
    })
}

/// The documents of stored tokens.
///
/// # Errors
///
/// An internal problem for a corrupt timestamp.
pub fn token_list(tokens: &[ApiToken]) -> Result<TokenList, Problem> {
    Ok(TokenList {
        tokens: tokens.iter().map(document).collect::<Result<_, _>>()?,
    })
}

/// The documents of the tokens a write revoked or woke besides the one it was about.
pub(crate) fn cascaded(tokens: &[ApiToken]) -> Result<Vec<TokenDocument>, Problem> {
    tokens.iter().map(document).collect()
}

/// The live tokens of an account (`None`: of every account).
///
/// # Errors
///
/// 404 for an unknown account, 500 when the database fails.
pub fn list_tokens(db: &Database, owner: Option<&Owner>, now: i64) -> Result<TokenList, Problem> {
    let tokens = match owner {
        None => db.all_tokens(now),
        Some(owner) => {
            let user = owner_of(db, owner, &Grantor::Operator, false)?;
            db.tokens_of(user.id, now)
        }
    }
    .map_err(|error| internal(&error))?;
    token_list(&tokens)
}

/// One live token.
///
/// # Errors
///
/// 404 for an unknown account or token, 500 when the database fails.
pub fn read_token(
    db: &Database,
    owner: &Owner,
    name: &str,
    now: i64,
) -> Result<TokenDocument, Problem> {
    let user = owner_of(db, owner, &Grantor::Operator, false)?;
    let name = name_for_lookup(name)?;
    let token = db
        .token(user.id, name.as_str(), now)
        .map_err(|error| internal(&error))?
        .ok_or_else(|| token_not_found(name.as_str()))?;
    document(&token)
}

/// Creates a token with `secret` or changes the scopes and expiry of the existing one.
///
/// # Errors
///
/// 400 (name), 401 (the issuing token was revoked, rotated or expired while the request ran),
/// 403 (wider than the issuer, also as the issuer is now; a token changes only itself and the
/// tokens it made; a person's token through the admin routes), 404 (account), 409 (the account
/// holds too many tokens), 412, 422 (every broken rule), 500.
pub fn put_token(
    db: &Database,
    request: &TokenRequest,
    spec: &TokenSpec,
    secret: &ApiSecret,
) -> Result<TokenWritten, Problem> {
    let name = name_for_write(&request.name)?;
    let owner = owner_of(db, &request.owner, &request.grantor, true)?;
    let limits = token_limits(db)?;
    let ctx = &request.ctx;
    check(
        &request.grantor,
        &owner,
        &spec.permissions(),
        spec.expiry(),
        &limits,
        ctx.now,
    )?;
    let fields = TokenFields {
        scopes: spec.scope_set(),
        expires_at: spec.expiry(),
        issued_by: request.grantor.acting(),
    };
    let outcome = db
        .put_token(
            owner.id,
            name.as_str(),
            &fields,
            &issued(secret),
            &request.preconditions,
            ctx,
        )
        .map_err(|error| internal(&error))?;
    let written = match outcome {
        TokenWrite::Written(written) => written,
        TokenWrite::PreconditionFailed => return Err(precondition_failed()),
        TokenWrite::LimitReached => {
            return Err(Problem::with_detail(
                ProblemKind::LimitReached,
                format!(
                    "an account holds at most {MAX_TOKENS_PER_ACCOUNT} tokens; revoke one first"
                ),
            ));
        }
        TokenWrite::UnknownOwner => return Err(account_not_found(&owner.login)),
        TokenWrite::OwnerDisabled => {
            return Err(Problem::with_detail(
                ProblemKind::Conflict,
                format!("{:?} is disabled; enable the account first", owner.login),
            ));
        }
        TokenWrite::IssuerGone => {
            return Err(token_ended());
        }
        TokenWrite::ForeignToken => {
            return Err(refused(access::FOREIGN_TOKEN, FOREIGN_TOKEN));
        }
        TokenWrite::BeyondIssuer => {
            return Err(refused(access::ISSUER_NARROWED, BEYOND_ISSUER));
        }
    };
    let before = written.previous.as_ref().map(spec_value);
    let after = spec_value(&written.current);
    let created = written.change == Change::Created;
    Ok(TokenWritten {
        result: written.change.into(),
        dry_run: ctx.dry_run,
        diff: diff(TokenSpec::FIELDS, before.as_ref(), Some(&after)),
        resource: Some(document(&written.current)?),
        secret: (created && !ctx.dry_run).then(|| secret.expose()),
        cascaded: cascaded(&written.revoked)?,
    })
}

/// Gives a token the new secret `secret`, after checking it like issuing the same token anew.
/// A token rotates only itself and the tokens it made (#317).
///
/// # Errors
///
/// 401 (the requesting token was revoked, rotated or expired while the request ran), 403
/// (wider than the requesting token, or not made by it), 404, 412, 422 (the token no longer
/// meets the rules, e.g. a lower maximum for admin scopes), 500.
pub fn rotate_token(
    db: &Database,
    request: &TokenRequest,
    secret: &ApiSecret,
) -> Result<TokenRotated, Problem> {
    let name = name_for_lookup(&request.name)?;
    let owner = owner_of(db, &request.owner, &request.grantor, true)?;
    let ctx = &request.ctx;
    let current = db
        .token(owner.id, name.as_str(), ctx.now)
        .map_err(|error| internal(&error))?
        .ok_or_else(|| token_not_found(name.as_str()))?;
    let tag = current
        .entity_tag()
        .ok_or_else(|| Problem::internal(&"a token has no entity tag"))?;
    if !request.preconditions.allow(Some(&tag)) {
        return Err(precondition_failed());
    }
    let limits = token_limits(db)?;
    let scopes: Vec<Permission> = current.scopes.iter().collect();
    check(
        &request.grantor,
        &owner,
        &scopes,
        current.expires_at,
        &limits,
        ctx.now,
    )?;
    // The rotation applies only to the token the check saw: a change in between fails it.
    let seen = Preconditions {
        if_match: Some(Condition::Tags(vec![tag])),
        if_none_match: None,
    };
    let acting = request.grantor.acting();
    match db
        .rotate_token(
            owner.id,
            name.as_str(),
            &issued(secret),
            acting.as_ref(),
            &seen,
            ctx,
        )
        .map_err(|error| internal(&error))?
    {
        TokenRotate::Rotated { token, revoked } => Ok(TokenRotated {
            dry_run: ctx.dry_run,
            secret: (!ctx.dry_run).then(|| secret.expose()),
            resource: document(&token)?,
            cascaded: cascaded(&revoked)?,
        }),
        TokenRotate::NotFound => Err(token_not_found(name.as_str())),
        TokenRotate::PreconditionFailed => Err(precondition_failed()),
        TokenRotate::IssuerGone => Err(token_ended()),
        TokenRotate::ForeignToken => Err(refused(access::FOREIGN_TOKEN, FOREIGN_TOKEN)),
        TokenRotate::BeyondIssuer => Err(refused(access::ISSUER_NARROWED, BEYOND_ISSUER)),
    }
}

/// Revokes a token: its secret is refused from the next request on.
///
/// # Errors
///
/// 404, 412, 500.
pub fn revoke_token(db: &Database, request: &TokenRequest) -> Result<TokenWritten, Problem> {
    let name = name_for_lookup(&request.name)?;
    let owner = owner_of(db, &request.owner, &request.grantor, false)?;
    let ctx = &request.ctx;
    match db
        .revoke_token(owner.id, name.as_str(), &request.preconditions, ctx)
        .map_err(|error| internal(&error))?
    {
        TokenRevoke::Revoked { token, descendants } => Ok(TokenWritten {
            result: WriteChange::Deleted,
            dry_run: ctx.dry_run,
            diff: diff(TokenSpec::FIELDS, Some(&spec_value(&token)), None),
            resource: None,
            secret: None,
            cascaded: cascaded(&descendants)?,
        }),
        TokenRevoke::NotFound => Err(token_not_found(name.as_str())),
        TokenRevoke::PreconditionFailed => Err(precondition_failed()),
    }
}

/// Revokes every token of an account (the caller's own, or the one named by an admin or the
/// operator) and everything those made, also for other accounts: the answer for a person who
/// thinks a credential leaked, and for an admin who cuts an account off. Idempotent: an account
/// without tokens answers an empty list.
///
/// # Errors
///
/// 404 for an unknown account, 500 when the database fails.
pub fn revoke_all_tokens(
    db: &Database,
    owner: &Owner,
    ctx: &WriteContext,
) -> Result<TokensRevoked, Problem> {
    let user = owner_of(db, owner, &Grantor::Operator, false)?;
    match db
        .revoke_all_tokens(user.id, ctx)
        .map_err(|error| internal(&error))?
    {
        TokenRevokeAll::Revoked(tokens) => Ok(TokensRevoked {
            dry_run: ctx.dry_run,
            revoked: u64::try_from(tokens.len()).unwrap_or(u64::MAX),
            tokens: cascaded(&tokens)?,
        }),
        TokenRevokeAll::UnknownOwner => Err(account_not_found(&user.login)),
    }
}

/// The entity tag of a service account, as in the `ETag` header.
#[must_use]
pub fn service_etag(account: &User) -> String {
    format!("\"{}\"", service_account_etag(account))
}

/// The document of a service account.
///
/// # Errors
///
/// An internal problem for a corrupt timestamp.
pub fn service_document(account: &User) -> Result<ServiceAccountDocument, Problem> {
    Ok(ServiceAccountDocument {
        body: ServiceAccountSpec { role: account.role },
        meta: ServiceAccountMeta {
            id: account.id,
            etag: service_etag(account),
            login: account.login.clone(),
            created_at: rfc3339(account.created_at)?,
        },
    })
}

fn service_value(account: &User) -> Value {
    serde_json::to_value(ServiceAccountSpec { role: account.role }).unwrap_or(Value::Null)
}

/// Every service account.
///
/// # Errors
///
/// 500 when the database fails.
pub fn list_service_accounts(db: &Database) -> Result<ServiceAccountList, Problem> {
    let accounts = db.service_accounts().map_err(|error| internal(&error))?;
    Ok(ServiceAccountList {
        service_accounts: accounts
            .iter()
            .map(service_document)
            .collect::<Result<_, _>>()?,
    })
}

/// One service account.
///
/// # Errors
///
/// 404, 500.
pub fn read_service_account(db: &Database, login: &str) -> Result<User, Problem> {
    let parsed = Login::parse(login).map_err(|_not_a_login| service_not_found(login))?;
    db.service_account(&parsed)
        .map_err(|error| internal(&error))?
        .ok_or_else(|| service_not_found(login))
}

/// Creates a service account or changes its role.
///
/// # Errors
///
/// 400 (login), 409 (a person has the login), 412, 500.
pub fn put_service_account(
    db: &Database,
    login: &str,
    spec: ServiceAccountSpec,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<ServiceAccountWritten, Problem> {
    let parsed = Login::parse(login).map_err(|error| {
        Problem::with_detail(
            ProblemKind::BadRequest,
            format!("{login:?} is not a login name: {error}"),
        )
    })?;
    match db
        .put_service_account(&parsed, spec.role, preconditions, ctx)
        .map_err(|error| internal(&error))?
    {
        ServiceWrite::Written {
            change,
            previous,
            current,
            revoked,
            woken,
            hosting,
        } => Ok(ServiceAccountWritten {
            result: change.into(),
            dry_run: ctx.dry_run,
            diff: diff(
                ServiceAccountSpec::FIELDS,
                previous.as_ref().map(service_value).as_ref(),
                Some(&service_value(&current)),
            ),
            resource: Some(service_document(&current)?),
            affected_tokens: cascaded(&revoked)?,
            woken_tokens: cascaded(&woken)?,
            hosting_lost: SitesLosingDocument::new(&hosting)?,
            hosting_returned: SitesReturningDocument::new(&hosting),
        }),
        ServiceWrite::PreconditionFailed => Err(precondition_failed()),
        ServiceWrite::PersonExists => Err(Problem::with_detail(
            ProblemKind::Conflict,
            format!("{login:?} is a person's account; a service account needs a login of its own"),
        )),
    }
}

/// Deletes a service account and revokes its tokens.
///
/// # Errors
///
/// 404, 409 for an account that still has sites, or files of deleted ones that nobody would delete, 412, 500.
pub fn delete_service_account(
    db: &Database,
    login: &str,
    preconditions: &Preconditions,
    files: SiteFiles,
    ctx: &WriteContext,
) -> Result<ServiceAccountWritten, Problem> {
    let parsed = Login::parse(login).map_err(|_not_a_login| service_not_found(login))?;
    match db
        .delete_service_account(&parsed, preconditions, files, ctx)
        .map_err(|error| internal(&error))?
    {
        ServiceDelete::Deleted(account) => Ok(ServiceAccountWritten {
            result: WriteChange::Deleted,
            dry_run: ctx.dry_run,
            diff: diff(
                ServiceAccountSpec::FIELDS,
                Some(&service_value(&account)),
                None,
            ),
            resource: None,
            affected_tokens: Vec::new(),
            woken_tokens: Vec::new(),
            hosting_lost: None,
            hosting_returned: None,
        }),
        ServiceDelete::Stranded(found) => Err(stranded(found)),
        ServiceDelete::FilesRemain => Err(files_remain()),
        ServiceDelete::NotFound => Err(service_not_found(login)),
        ServiceDelete::PreconditionFailed => Err(precondition_failed()),
    }
}

/// The expiry of a token as the API spells it (for messages of the command line).
#[must_use]
pub fn expiry_text(expires_at: Option<i64>) -> String {
    expires_at
        .and_then(format_timestamp)
        .unwrap_or_else(|| "never".to_owned())
}

#[cfg(test)]
#[path = "tokens_tests.rs"]
mod tests;
