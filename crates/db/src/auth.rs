//! Accounts and sessions (A-02, ADR 0005 addendum): the storage side of the auth model.
//!
//! - A session is identified by a random token that only the browser holds (in a `__Host-`
//!   cookie); the database stores its SHA-256 hash ([`token_hash`]), so a copy of the
//!   database does not contain a usable session. The same holds for the CSRF token bound to
//!   the session.
//! - Lookups apply the idle and absolute timeouts of the deployment ([`Timeouts`]); an expired
//!   session is deleted on sight, [`Database::create_session`] purges the expired sessions of the
//!   account that logs in (through the account's index, so a login never scans every session
//!   under the write lock, #307), and the periodic purge ([`Database::purge_expired_sessions`])
//!   those of every account. A session from the future is one of them (the clock ran ahead and was
//!   corrected, #43): nobody knows how old it is, and unused it would wake up when its time comes.
//! - A new session never reuses a presented one (session fixation): login replaces it
//!   ([`NewSession::replaces`]), [`Database::rotate_session`] gives an existing session a new
//!   token, and a role change ends every session of the account ([`Database::set_role`]).
//! - Every security event is a row in the audit log with category `security`. Rows hold
//!   internal ids only (`user:<id>` as the actor, with `/session` or `/token:<id>` after it for a
//!   write that names its credential; the session id as the key): no login name,
//!   e-mail address, token, hash or IP address.
//!
//! As in the rest of the crate, every write takes the time as an argument.

use std::fmt;
use std::ops::Deref;

use rusqlite::types::{FromSql, FromSqlResult, ValueRef};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use stuffcloud_core::policy::Hold;
use stuffcloud_core::second_factor::{NO_PROOF, proof_is_ahead};
use stuffcloud_core::session::{
    MINUTE_MS, Role, SessionAge, SignedInWith, Timeouts, UserKind, latest_start,
};
use stuffcloud_core::token::Token;

use crate::admin_accounts::{is_disabled, revoke_own_invitations};
use crate::hosting_periods::{HostingMoves, follow_role};
use crate::provider_only::{FORGET_FUTURE_LOGIN, access_is_over, access_of};
use crate::required_factors::{hold_column, hold_from, hold_of};
use crate::second_factor::forget_challenges;
use crate::site_life::restart_grace_of_account;
use crate::tokens::{ApiToken, narrow_account_tokens, revoke_own_beyond};
use crate::{Database, DbError, without_waiting};

/// SHA-256 of a token, the only form in which tokens are stored. Its debug output does not show
/// it, so nothing that holds one can bring the hash of a live credential into a log (#348).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct TokenHash([u8; 32]);

impl fmt::Debug for TokenHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenHash(<redacted>)")
    }
}

impl From<[u8; 32]> for TokenHash {
    fn from(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl Deref for TokenHash {
    type Target = [u8; 32];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl FromSql for TokenHash {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        <[u8; 32]>::column_result(value).map(Self)
    }
}

/// A session's `last_seen_at` is written at most this often (milliseconds), so a busy client
/// does not turn every request into a database write. The idle timeout is therefore exact to
/// within this interval.
pub const TOUCH_INTERVAL_MS: i64 = 60_000;

/// Audit kind of user rows.
pub const USER_KIND: &str = "user";
/// Audit kind of session rows.
pub const SESSION_KIND: &str = "session";
/// Audit action of an authenticated request that the access policy refused (A-07). The row's
/// kind is the permission area (`admin:settings`), its key the level and the rule that refused
/// it (`write:insufficient_role`).
pub const ACCESS_DENIED: &str = "access.denied";
/// Audit action of an interactive login that was refused because the account is a service
/// account (A-07). The row's kind is `user`, its key the internal id.
pub const LOGIN_REFUSED: &str = "login.refused";

/// The hash under which a token is stored.
#[must_use]
pub fn token_hash(token: &Token) -> TokenHash {
    TokenHash(Sha256::digest(token.as_bytes()).into())
}

/// The audit actor for an account: its internal id, never its login name.
#[must_use]
pub fn actor(user_id: i64) -> String {
    format!("user:{user_id}")
}

/// The audit actor of a write that an account made through a browser session
/// (`user:<id>/session`). The credential is part of the actor, so a write of the account's
/// session can be told from one of a token of the account (ADR 0023 addendum, #299).
#[must_use]
pub fn session_actor(user_id: i64) -> String {
    format!("{}/session", actor(user_id))
}

/// The audit actor of a write that an account made with an API token
/// (`user:<id>/token:<token id>`): the id is the token's internal id, never its name, prefix or
/// secret, and it names the token to revoke when the write was not the account's own.
#[must_use]
pub fn token_actor(user_id: i64, token_id: i64) -> String {
    format!("{}/token:{token_id}", actor(user_id))
}

/// An account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// Internal id.
    pub id: i64,
    /// Login name (the natural key).
    pub login: String,
    /// Person or service account.
    pub kind: UserKind,
    /// Role.
    pub role: Role,
    /// Unix milliseconds.
    pub created_at: i64,
}

/// A valid session with its account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Internal id (in audit rows; never the token).
    pub id: i64,
    /// The account.
    pub user: User,
    /// Hash of the session token it was found or created with: a write of the session selects it by
    /// id and this hash ([`crate::caller`]).
    pub token_hash: TokenHash,
    /// Hash of the CSRF token bound to the session.
    pub csrf_hash: TokenHash,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Unix milliseconds of the last recorded use.
    pub last_seen_at: i64,
    /// When the person last entered the password (and second factor) again on this session, or
    /// confirmed a passkey (step-up, A-05); `None` when never. Whether it still counts is
    /// `stuffcloud_core::second_factor::step_up_active`; `NO_PROOF` (same module) when a lookup
    /// found the login or the step-up in the future and withdrew it (#331).
    pub stepped_up_at: Option<i64>,
    /// What is left to the account for lack of the second factor it needs, as stored now ([`crate::required_factors`]).
    pub hold: Hold,
}

/// Result of [`Database::find_session`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionLookup {
    /// The session is valid (its use was recorded when due and possible).
    Active(Session),
    /// The session existed but had expired; it is deleted now, or later when the write failed.
    Expired(SessionAge),
    /// No session has this token.
    Unknown,
}

/// The session that the request of a login presented: the one the new session replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresentedSession {
    /// Internal id of the session.
    pub id: i64,
    /// Hash of the session token the request presented.
    pub token_hash: TokenHash,
}

/// What [`Database::create_session`] stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSession {
    /// The account that logged in.
    pub user_id: i64,
    /// Hash of the new session token.
    pub token_hash: TokenHash,
    /// Hash of the new CSRF token.
    pub csrf_hash: TokenHash,
    /// The session the request presented, if any: it is ended, so a login never keeps a
    /// session id that existed before it (session fixation). It is selected by its id and the
    /// presented token: a login sent with a token that was rotated away since leaves the session,
    /// which belongs to whoever holds the new token, alone (#334).
    pub replaces: Option<PresentedSession>,
    /// The most sessions the account may hold (A-03): when the new one exceeds it, the oldest
    /// sessions of the account end (`session.evicted`). `None` only in tests.
    pub max_per_user: Option<usize>,
}

/// The new tokens of a session whose privilege changes (a second factor, A-05): what
/// [`Database::rotate_session`] stores, and what the operations that change a session's
/// privilege take to store it in their own transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rotation {
    /// Hash of the new session token.
    pub token_hash: TokenHash,
    /// Hash of the new CSRF token.
    pub csrf_hash: TokenHash,
}

/// Result of [`Database::set_role`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleChange {
    /// The role before.
    pub previous: Role,
    /// Sessions ended because the role changed (0 when it did not).
    pub ended_sessions: usize,
}

/// The columns [`Database::find_session`] reads: the session and its account.
type SessionRow = (
    i64,
    Vec<u8>,
    i64,
    i64,
    i64,
    String,
    String,
    String,
    i64,
    i64,
    Option<i64>,
);

/// Gives a session new tokens inside the caller's transaction, keeping its account and age
/// (the absolute timeout still counts from the login): the old token and the old CSRF token
/// stop working with the commit. `false` when the session does not exist.
pub(crate) fn rotate_in(
    conn: &Transaction<'_>,
    session_id: i64,
    rotation: &Rotation,
    now: i64,
) -> Result<bool, DbError> {
    let user_id: Option<i64> = conn
        .query_row(
            "SELECT user_id FROM sessions WHERE id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(user_id) = user_id else {
        return Ok(false);
    };
    let _rows = conn.execute(
        "UPDATE sessions SET token_hash = ?1, csrf_hash = ?2, last_seen_at = ?3 WHERE id = ?4",
        params![
            &rotation.token_hash[..],
            &rotation.csrf_hash[..],
            now,
            session_id
        ],
    )?;
    audit(
        conn,
        now,
        Some(&actor(user_id)),
        "session.rotated",
        SESSION_KIND,
        &session_id.to_string(),
    )?;
    Ok(true)
}

/// Adds a security event to the audit log.
pub(crate) fn audit(
    conn: &Transaction<'_>,
    now: i64,
    actor: Option<&str>,
    action: &str,
    kind: &str,
    key: &str,
) -> Result<(), DbError> {
    let _rows = conn.execute(
        "INSERT INTO audit_log (at, actor, action, kind, key, category)
         VALUES (?1, ?2, ?3, ?4, ?5, 'security')",
        params![now, actor, action, kind, key],
    )?;
    Ok(())
}

/// [`audit`], but at most once a minute for the same `action`, `kind` and `key`, for an event that somebody
/// can cause again and again. A row from the future (the clock was set back) holds nothing back.
/// Returns whether a row was written.
pub(crate) fn audit_sparsely(
    conn: &Transaction<'_>,
    now: i64,
    actor: Option<&str>,
    action: &str,
    kind: &str,
    key: &str,
) -> Result<bool, DbError> {
    // The index on `at` leaves the rows of one minute to look at.
    let is_noted: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM audit_log
                        WHERE at > ?1 AND at <= ?2 AND action = ?3 AND kind = ?4 AND key = ?5)",
        params![
            now.saturating_sub(MINUTE_MS),
            latest_start(now),
            action,
            kind,
            key
        ],
        |row| row.get(0),
    )?;
    if !is_noted {
        audit(conn, now, actor, action, kind, key)?;
    }
    Ok(!is_noted)
}

/// Adds a security event that changed one value: `event` is its action, kind and key, `values` the
/// value before and after. The values are names from a fixed set (roles, states) or numbers, never a text
/// somebody typed.
pub(crate) fn audit_change(
    conn: &Transaction<'_>,
    now: i64,
    actor: Option<&str>,
    event: (&str, &str, &str),
    values: (&str, &str),
) -> Result<(), DbError> {
    let _rows = conn.execute(
        "INSERT INTO audit_log (at, actor, action, kind, key, category, before, after)
         VALUES (?1, ?2, ?3, ?4, ?5, 'security', ?6, ?7)",
        params![now, actor, event.0, event.1, event.2, values.0, values.1],
    )?;
    Ok(())
}

/// Converts a stored hash; the table's CHECK constraint makes a wrong length impossible
/// unless the file was edited by hand.
fn hash_from(bytes: &[u8]) -> Result<TokenHash, DbError> {
    <[u8; 32]>::try_from(bytes)
        .map(TokenHash)
        .map_err(|_wrong| DbError::Corrupt("a stored hash is not 32 bytes"))
}

/// Builds a [`User`] from stored columns.
pub(crate) fn user_from(
    id: i64,
    login: String,
    kind: &str,
    role: &str,
    created_at: i64,
) -> Result<User, DbError> {
    Ok(User {
        id,
        login,
        kind: UserKind::parse(kind).map_err(|_unknown| DbError::Corrupt("unknown account kind"))?,
        role: Role::parse(role).map_err(|_unknown| DbError::Corrupt("unknown role"))?,
        created_at,
    })
}

/// Reads an account.
pub(crate) fn read_user(conn: &Connection, id: i64) -> Result<Option<User>, DbError> {
    let row: Option<(i64, String, String, String, i64)> = conn
        .query_row(
            "SELECT id, login, kind, role, created_at FROM users WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?;
    row.map(|(id, login, kind, role, created_at)| user_from(id, login, &kind, &role, created_at))
        .transpose()
}

/// Reads a session and its account by the hash of its token.
fn read_session_row(conn: &Connection, hash: &TokenHash) -> Result<Option<SessionRow>, DbError> {
    Ok(conn
        .query_row(
            concat!(
                "SELECT s.id, s.csrf_hash, s.created_at, s.last_seen_at,
                        u.id, u.login, u.kind, u.role, u.created_at, ",
                hold_column!(),
                ", s.stepped_up_at
                 FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.token_hash = ?1"
            ),
            [&hash[..]],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?,
                ))
            },
        )
        .optional()?)
}

/// Whether the use of a session or an API token is due to be recorded at `now`: the recorded one is
/// [`TOUCH_INTERVAL_MS`] old, or further than that in the future. The clock ran ahead then; left
/// alone, such a use would extend the idle timeout by as much (#357). Once recorded it is `now`, so
/// the next requests write nothing.
pub(crate) const fn touch_due(last_use_at: i64, now: i64) -> bool {
    now.saturating_sub(last_use_at) >= TOUCH_INTERVAL_MS
        || last_use_at.saturating_sub(now) > TOUCH_INTERVAL_MS
}

/// Whether a lookup of this session has to write: an expired session is deleted, a session
/// whose recorded use is out of date is touched ([`touch_due`]), and a login or step-up that
/// lies in the future is withdrawn ([`settle_session`]).
fn session_needs_write(row: &SessionRow, timeouts: &Timeouts, now: i64) -> bool {
    let (_id, _csrf, created_at, last_seen_at, .., stepped_up_at) = row;
    if !timeouts
        .evaluate(*created_at, *last_seen_at, now)
        .is_active()
    {
        return true;
    }
    touch_due(*last_seen_at, now) || proof_is_ahead(*created_at, *stepped_up_at, now)
}

/// The session of a stored row.
fn session_from(row: SessionRow, hash: &TokenHash) -> Result<Session, DbError> {
    let (
        id,
        csrf,
        created_at,
        last_seen_at,
        user_id,
        login,
        kind,
        role,
        user_created,
        hold,
        stepped_up,
    ) = row;
    Ok(Session {
        id,
        user: user_from(user_id, login, &kind, &role, user_created)?,
        token_hash: *hash,
        csrf_hash: hash_from(&csrf)?,
        created_at,
        last_seen_at,
        stepped_up_at: stepped_up,
        hold: hold_from(hold),
    })
}

/// The state of a session that was made and last used at `times`. `over`: its account logs in through the provider only, and the last
/// login there was too long ago ([`access_is_over`]); that ends a session like the absolute timeout.
const fn age_of(timeouts: &Timeouts, times: (i64, i64), over: bool, now: i64) -> SessionAge {
    if over {
        SessionAge::AbsoluteExpired
    } else {
        timeouts.evaluate(times.0, times.1, now)
    }
}

/// What a lookup answers when its write half failed: what the read alone says (#348). An expired
/// session is refused although its row is still there; a login or step-up in the future is worth
/// nothing although it could not be withdrawn; only the time of the last use is given up.
fn unsettled(
    (row, over): (SessionRow, bool),
    hash: &TokenHash,
    timeouts: &Timeouts,
    now: i64,
) -> Result<SessionLookup, DbError> {
    let mut session = session_from(row, hash)?;
    let age = age_of(
        timeouts,
        (session.created_at, session.last_seen_at),
        over,
        now,
    );
    if !age.is_active() {
        return Ok(SessionLookup::Expired(age));
    }
    if proof_is_ahead(session.created_at, session.stepped_up_at, now) {
        session.stepped_up_at = Some(NO_PROOF);
    }
    Ok(SessionLookup::Active(session))
}

/// The write half of [`Database::find_session`]: in a write transaction, looks the session up
/// again (it may have ended since the read) and deletes it when it has expired or records its
/// use when that is due. A login or step-up that lies in the future was made while the clock ran
/// ahead; it would make the session fresh once more when the time comes, so it is replaced by
/// [`NO_PROOF`] for good (#331): the person steps up again. A login through the provider that lies in the
/// future is forgotten for the same reason (ADR 0081).
fn settle_session(
    conn: &mut Connection,
    hash: &TokenHash,
    timeouts: &Timeouts,
    now: i64,
) -> Result<SessionLookup, DbError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(row) = read_session_row(&tx, hash)? else {
        return Ok(SessionLookup::Unknown);
    };
    let (id, _csrf, created_at, last_seen_at, user_id, ..) = &row;
    let (id, created_at, last_seen_at) = (*id, *created_at, *last_seen_at);
    let _forgotten = tx.execute(FORGET_FUTURE_LOGIN, [*user_id, latest_start(now)])?;
    let over = access_is_over(&tx, *user_id, now)?;
    let age = age_of(timeouts, (created_at, last_seen_at), over, now);
    if !age.is_active() {
        let _rows = tx.execute("DELETE FROM sessions WHERE id = ?1", [id])?;
        audit(
            &tx,
            now,
            None,
            "session.expired",
            SESSION_KIND,
            &id.to_string(),
        )?;
        tx.commit()?;
        return Ok(SessionLookup::Expired(age));
    }
    let mut session = session_from(row, hash)?;
    if touch_due(last_seen_at, now) {
        let _rows = tx.execute(
            "UPDATE sessions SET last_seen_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        session.last_seen_at = now;
    }
    if proof_is_ahead(created_at, session.stepped_up_at, now) {
        let _rows = tx.execute(
            "UPDATE sessions SET stepped_up_at = ?1 WHERE id = ?2",
            params![NO_PROOF, id],
        )?;
        session.stepped_up_at = Some(NO_PROOF);
    }
    tx.commit()?;
    Ok(SessionLookup::Active(session))
}

/// The ids a query of session ids returns, in its order.
fn session_ids(
    conn: &Connection,
    sql: &str,
    values: impl rusqlite::Params,
) -> Result<Vec<i64>, DbError> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(values, |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Deletes the sessions that have expired at `now` or begin in the future ([`latest_start`]), one audit row each: those of every account
/// (`None`, the periodic purge), or only those of one account (a login: the account's index
/// finds them, so the write lock is not held for a scan of every session, #307).
fn purge_expired(
    conn: &Transaction<'_>,
    timeouts: &Timeouts,
    now: i64,
    user_id: Option<i64>,
) -> Result<usize, DbError> {
    let created_before = now.saturating_sub(timeouts.absolute_ms);
    let seen_before = now.saturating_sub(timeouts.idle_ms);
    let created_after = latest_start(now);
    let expired = match user_id {
        None => session_ids(
            conn,
            "SELECT id FROM sessions
             WHERE created_at <= ?1 OR last_seen_at <= ?2 OR created_at > ?3 ORDER BY id",
            params![created_before, seen_before, created_after],
        )?,
        Some(user_id) => session_ids(
            conn,
            "SELECT id FROM sessions
             WHERE user_id = ?4 AND (created_at <= ?1 OR last_seen_at <= ?2 OR created_at > ?3)
             ORDER BY id",
            params![created_before, seen_before, created_after, user_id],
        )?,
    };
    for id in &expired {
        let _rows = conn.execute("DELETE FROM sessions WHERE id = ?1", [id])?;
        audit(
            conn,
            now,
            None,
            "session.expired",
            SESSION_KIND,
            &id.to_string(),
        )?;
    }
    Ok(expired.len())
}

/// Ends the oldest sessions of an account beyond the newest `keep` (the session cap of A-03),
/// one `session.evicted` row each; returns how many. The order is that of the ids, which is the one
/// they were made in: after the clock was set back, `created_at` would take a session of the
/// future for the newest and end the one that has just been made (#342).
fn evict_oldest(
    conn: &Transaction<'_>,
    user_id: i64,
    keep: usize,
    actor: &str,
    now: i64,
) -> Result<usize, DbError> {
    let keep = i64::try_from(keep).unwrap_or(i64::MAX);
    let evicted: Vec<i64> = {
        let mut statement = conn.prepare(
            "SELECT id FROM sessions WHERE user_id = ?1
             ORDER BY id DESC LIMIT -1 OFFSET ?2",
        )?;
        let rows = statement.query_map(params![user_id, keep], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for id in &evicted {
        let _rows = conn.execute("DELETE FROM sessions WHERE id = ?1", [id])?;
        audit(
            conn,
            now,
            Some(actor),
            "session.evicted",
            SESSION_KIND,
            &id.to_string(),
        )?;
    }
    Ok(evicted.len())
}

/// Ends every session of an account; returns how many.
pub(crate) fn end_all(
    tx: &Transaction<'_>,
    user_id: i64,
    actor: Option<&str>,
    action: &str,
    now: i64,
) -> Result<usize, DbError> {
    let ended = tx.execute("DELETE FROM sessions WHERE user_id = ?1", [user_id])?;
    if ended > 0 {
        audit(tx, now, actor, action, USER_KIND, &user_id.to_string())?;
    }
    Ok(ended)
}

/// Stores a new session inside the caller's transaction ([`Database::create_session`]): ends
/// the presented session, purges the account's expired sessions and ends its oldest beyond the
/// cap.
pub(crate) fn insert_session(
    tx: &Transaction<'_>,
    new: &NewSession,
    way: SignedInWith,
    timeouts: &Timeouts,
    now: i64,
) -> Result<Session, DbError> {
    let user = read_user(tx, new.user_id)?.ok_or(DbError::UnknownUser(new.user_id))?;
    if user.kind != UserKind::Person {
        return Err(DbError::NoInteractiveLogin(user.id));
    }
    if is_disabled(tx, user.id)? {
        return Err(DbError::AccountDisabled(user.id));
    }
    let hold = hold_of(tx, user.id)?;
    if hold == Hold::Locked {
        return Err(DbError::SecondFactorOverdue);
    }
    // The database refuses it too (migration 0038); this says so before anything else is done.
    if way != SignedInWith::Provider && access_of(tx, user.id)?.is_some() {
        return Err(DbError::ProviderOnly);
    }
    let actor = actor(user.id);
    let _purged = purge_expired(tx, timeouts, now, Some(user.id))?;
    if let Some(old) = new.replaces {
        let ended = tx.execute(
            "DELETE FROM sessions WHERE id = ?1 AND token_hash = ?2",
            params![old.id, &old.token_hash[..]],
        )?;
        if ended > 0 {
            audit(
                tx,
                now,
                Some(&actor),
                "session.replaced",
                SESSION_KIND,
                &old.id.to_string(),
            )?;
        }
    }
    let _rows = tx.execute(
        // The generator of SQLite is seeded by the system, and the name is no secret.
        "INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at,
                               public_id, signed_in_with)
         VALUES (?1, ?2, ?3, ?4, ?4, lower(hex(randomblob(16))), ?5)",
        params![
            &new.token_hash[..],
            &new.csrf_hash[..],
            user.id,
            now,
            way.as_str()
        ],
    )?;
    let id = tx.last_insert_rowid();
    audit(
        tx,
        now,
        Some(&actor),
        "session.created",
        SESSION_KIND,
        &id.to_string(),
    )?;
    if let Some(max) = new.max_per_user {
        let _evicted = evict_oldest(tx, user.id, max, &actor, now)?;
    }
    Ok(Session {
        id,
        user,
        token_hash: new.token_hash,
        csrf_hash: new.csrf_hash,
        created_at: now,
        last_seen_at: now,
        stepped_up_at: None,
        hold,
    })
}

/// Gives an account another role and ends what the old one leaves behind
/// ([`Database::set_role`] says what). Returns how many sessions ended, the live tokens revoked, and what it means for the sites.
pub(crate) fn change_role(
    tx: &Transaction<'_>,
    user: &User,
    role: Role,
    actor: Option<&str>,
    now: i64,
) -> Result<(usize, Vec<ApiToken>, HostingMoves), DbError> {
    let _rows = tx.execute(
        "UPDATE users SET role = ?1, updated_at = ?2,
             admin_until = CASE WHEN ?1 = 'admin' THEN NULL
                                WHEN role = 'admin' THEN ?2
                                ELSE admin_until END
         WHERE id = ?3",
        params![role.as_str(), now, user.id],
    )?;
    restart_grace_of_account(tx, user.id)?;
    audit_role(tx, user, role, actor, now)?;
    let hosting = follow_role(tx, user.id, actor, now)?;
    let ended = end_all(tx, user.id, actor, "session.ended_by_role_change", now)?;
    // A login that the password step started under the old role finishes under the new one
    // only after the password is given again.
    let _challenges = forget_challenges(tx, user.id)?;
    if role == Role::Admin {
        let _links = tx.execute(
            "DELETE FROM password_resets WHERE user_id = ?1 AND origin <> 'operator'",
            [user.id],
        )?;
    } else {
        // Nor does a demoted admin keep a link into somebody else's account.
        let _links = tx.execute(
            "DELETE FROM password_resets WHERE created_by = ?1",
            [user.id],
        )?;
        // And the invitations go: only an admin invites (#388).
        revoke_own_invitations(tx, user.id, actor, now)?;
    }
    // Its own tokens that reach beyond the role go for good (#388), and what the others made
    // beyond what they may do under the new role, also for other accounts (#320).
    let mut revoked = revoke_own_beyond(tx, user, role, actor, now)?;
    revoked.extend(narrow_account_tokens(tx, user.id, actor, now)?);
    Ok((ended, revoked, hosting))
}

/// Audits a new role of `user` as `user.role_changed`, with the one before and the one after.
pub(crate) fn audit_role(
    tx: &Transaction<'_>,
    user: &User,
    role: Role,
    actor: Option<&str>,
    now: i64,
) -> Result<(), DbError> {
    audit_change(
        tx,
        now,
        actor,
        ("user.role_changed", USER_KIND, &user.id.to_string()),
        (user.role.as_str(), role.as_str()),
    )
}

impl Database {
    /// Creates an account. The login rules and the flows that call this arrive with A-03
    /// (#33); the database only enforces that the login is unique.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] (for example a login that exists) or [`DbError::Poisoned`].
    pub fn create_user(
        &self,
        login: &str,
        kind: UserKind,
        role: Role,
        actor: Option<&str>,
        now: i64,
    ) -> Result<User, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute(
            "INSERT INTO users (login, kind, role, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
            params![login, kind.as_str(), role.as_str(), now],
        )?;
        let id = tx.last_insert_rowid();
        audit(&tx, now, actor, "user.created", USER_KIND, &id.to_string())?;
        tx.commit()?;
        Ok(User {
            id,
            login: login.to_owned(),
            kind,
            role,
            created_at: now,
        })
    }

    /// Reads an account.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn user(&self, id: i64) -> Result<Option<User>, DbError> {
        read_user(&*self.lock()?, id)
    }

    /// Changes the role of an account. A change of privilege ends every session of the
    /// account, and its open sign-in challenges too, so a session never carries a role it was
    /// not created with; the account logs in again. A promotion to admin also deletes the
    /// account's open reset link unless the operator's command line issued it: only such a link
    /// may reach an admin account (#147), and one issued before the promotion must not (#307).
    /// An admin who gets a lower role stays marked: only the operator's reset link works for the
    /// account, until [`Database::allow_reset_links`] (#388). The invitations it made go.
    /// A lower role also revokes every token of the account with a scope the role does not have,
    /// so a later promotion wakes none of them (#388), and every token that a token of the account
    /// made beyond what that token may do now, each with what it made, also for other accounts
    /// (#320). Setting the same role changes nothing and writes no audit row.
    ///
    /// It does not ask whether another admin is left: that is [`Database::put_person`], which the
    /// API and the command line use.
    ///
    /// # Errors
    ///
    /// [`DbError::UnknownUser`], [`DbError::Sqlite`], [`DbError::Corrupt`] or
    /// [`DbError::Poisoned`].
    pub fn set_role(
        &self,
        user_id: i64,
        role: Role,
        actor: Option<&str>,
        now: i64,
    ) -> Result<RoleChange, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let user = read_user(&tx, user_id)?.ok_or(DbError::UnknownUser(user_id))?;
        if user.role == role {
            return Ok(RoleChange {
                previous: role,
                ended_sessions: 0,
            });
        }
        let (ended_sessions, _revoked, _hosting) = change_role(&tx, &user, role, actor, now)?;
        tx.commit()?;
        Ok(RoleChange {
            previous: user.role,
            ended_sessions,
        })
    }

    /// Stores a new session after a successful login and ends the session the request
    /// presented ([`NewSession::replaces`]). The account's expired sessions are purged on the
    /// way, and its oldest sessions beyond [`NewSession::max_per_user`] end. It counts as a login with the password, as after a
    /// registration: the other ways have operations of their own.
    ///
    /// # Errors
    ///
    /// [`DbError::UnknownUser`], [`DbError::NoInteractiveLogin`] for a service account,
    /// [`DbError::AccountDisabled`] for a disabled one, [`DbError::SecondFactorOverdue`] for one whose time for a second factor is over,
    /// [`DbError::Sqlite`] (for example a token hash that exists), [`DbError::Corrupt`] or
    /// [`DbError::Poisoned`].
    pub fn create_session(
        &self,
        new: &NewSession,
        timeouts: &Timeouts,
        now: i64,
    ) -> Result<Session, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let session = insert_session(&tx, new, SignedInWith::Password, timeouts, now)?;
        tx.commit()?;
        Ok(session)
    }

    /// Looks up the session of a token hash at `now`. A valid session's use is recorded
    /// (at most every [`TOUCH_INTERVAL_MS`]); an expired one is deleted and audited, and so is one
    /// that began more than a minute in the future (the clock was set back since, #43). A login or
    /// step-up in the future stops counting for good.
    ///
    /// The lookup is a read-only (deferred) transaction first: an unknown token and a valid
    /// session that needs no touch never take the write lock, so a client that sends random
    /// cookies cannot queue up writers (also those of another process, such as `edge`). Only
    /// a touch, a withdrawal or a deletion opens a write transaction, which looks the row up again.
    ///
    /// That transaction never waits for a lock (`without_waiting`, #348), and when it fails the
    /// read decides: an expired session is refused, a login or step-up in the future counts for
    /// nothing, and any other session is valid with its last use as it was. The next lookup tries
    /// again. So a session in use can end by the idle timeout only when no lookup could write for
    /// that long, less [`TOUCH_INTERVAL_MS`]: it ends too early then. It ends too late only when
    /// its recorded use lies ahead (the clock was set back since) and no lookup can write that right.
    /// [`Database::find_session_noting`] says what went wrong.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`] when the session cannot
    /// be read.
    pub fn find_session(
        &self,
        hash: &TokenHash,
        timeouts: &Timeouts,
        now: i64,
    ) -> Result<SessionLookup, DbError> {
        self.find_session_noting(hash, timeouts, now, |_unsettled| {})
    }

    /// [`Database::find_session`], and `failed` gets the error of its write when that did not
    /// succeed (this crate logs nothing itself).
    ///
    /// # Errors
    ///
    /// As [`Database::find_session`].
    pub fn find_session_noting<F>(
        &self,
        hash: &TokenHash,
        timeouts: &Timeouts,
        now: i64,
        failed: F,
    ) -> Result<SessionLookup, DbError>
    where
        F: FnOnce(&DbError),
    {
        let mut conn = self.lock()?;
        let peeked = {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
            let row = match read_session_row(&tx, hash)? {
                Some(row) => {
                    let over = access_is_over(&tx, row.4, now)?;
                    Some((row, over))
                }
                None => None,
            };
            tx.commit()?;
            row
        };
        let Some((row, over)) = peeked else {
            return Ok(SessionLookup::Unknown);
        };
        if !over && !session_needs_write(&row, timeouts, now) {
            return Ok(SessionLookup::Active(session_from(row, hash)?));
        }
        match without_waiting(&mut conn, |conn| settle_session(conn, hash, timeouts, now))? {
            Ok(found) => Ok(found),
            Err(error) => {
                failed(&error);
                unsettled((row, over), hash, timeouts, now)
            }
        }
    }

    /// Whether `session`, as it was read before, is still there at `now` and belongs to the same account, which is not disabled. Another
    /// token does not matter: a step-up gives a session a new one, and it is the same session afterwards. The number of a
    /// session is never used again (`AUTOINCREMENT`), so no later login is taken for it.
    ///
    /// For something long that a request began and that is to end with the session, such as the copy of an account (ADR 0058).
    /// It is no use of the session: the idle timeout goes on.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn session_goes_on(
        &self,
        session: &Session,
        timeouts: &Timeouts,
        now: i64,
    ) -> Result<bool, DbError> {
        let conn = self.lock()?;
        let times: Option<(i64, i64)> = conn
            .query_row(
                "SELECT s.created_at, s.last_seen_at FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.id = ?1 AND u.id = ?2 AND u.disabled_at IS NULL",
                [session.id, session.user.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let over = access_is_over(&conn, session.user.id, now)?;
        Ok(times.is_some_and(|times| age_of(timeouts, times, over, now).is_active()))
    }

    /// Gives a session a new token and a new CSRF token, keeping its account and its age
    /// (the absolute timeout still counts from the login). Used when the privilege of the
    /// session changes (a second factor, A-05). `false` when the session does not exist.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn rotate_session(
        &self,
        session_id: i64,
        token_hash: &TokenHash,
        csrf_hash: &TokenHash,
        now: i64,
    ) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let rotation = Rotation {
            token_hash: *token_hash,
            csrf_hash: *csrf_hash,
        };
        if !rotate_in(&tx, session_id, &rotation, now)? {
            return Ok(false);
        }
        tx.commit()?;
        Ok(true)
    }

    /// Binds a new CSRF token to a session (when the browser lost its CSRF cookie). Not a
    /// security event: the session token is unchanged. `false` when the session does not
    /// exist.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn set_session_csrf(
        &self,
        session_id: i64,
        csrf_hash: &TokenHash,
    ) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let changed = tx.execute(
            "UPDATE sessions SET csrf_hash = ?1 WHERE id = ?2",
            params![&csrf_hash[..], session_id],
        )?;
        tx.commit()?;
        Ok(changed > 0)
    }

    /// Ends one session (logout). `false` when it does not exist.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn end_session(&self, session_id: i64, now: i64) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let user_id: Option<i64> = tx
            .query_row(
                "SELECT user_id FROM sessions WHERE id = ?1",
                [session_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(user_id) = user_id else {
            return Ok(false);
        };
        let _rows = tx.execute("DELETE FROM sessions WHERE id = ?1", [session_id])?;
        audit(
            &tx,
            now,
            Some(&actor(user_id)),
            "session.ended",
            SESSION_KIND,
            &session_id.to_string(),
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Deletes every session that has expired at `now` (at start-up and every
    /// `PURGE_INTERVAL` of the app; a login purges only its own account's).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn purge_expired_sessions(&self, timeouts: &Timeouts, now: i64) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let purged = purge_expired(&tx, timeouts, now, None)?;
        tx.commit()?;
        Ok(purged)
    }

    /// Adds one security event to the audit log (a refused request or login). Like every
    /// security row it holds internal ids only: `actor` is `user:<id>`, `kind` and `key` are
    /// rule names or ids, never a login name, address or token.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn record_security_event(
        &self,
        actor: Option<&str>,
        action: &str,
        kind: &str,
        key: &str,
        now: i64,
    ) -> Result<(), DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        audit(&tx, now, actor, action, kind, key)?;
        Ok(tx.commit()?)
    }

    /// The internal ids of the stored sessions of an account, oldest first.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn session_ids(&self, user_id: i64) -> Result<Vec<i64>, DbError> {
        let conn = self.lock()?;
        let mut statement =
            conn.prepare("SELECT id FROM sessions WHERE user_id = ?1 ORDER BY id")?;
        let ids = statement.query_map([user_id], |row| row.get(0))?;
        Ok(ids.collect::<Result<_, _>>()?)
    }

    /// The number of stored sessions of an account (all, expired ones included until they
    /// are purged).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn session_count(&self, user_id: i64) -> Result<usize, DbError> {
        let count: i64 = self.lock()?.query_row(
            "SELECT COUNT(*) FROM sessions WHERE user_id = ?1",
            [user_id],
            |row| row.get(0),
        )?;
        usize::try_from(count).map_err(|_negative| DbError::Corrupt("negative count"))
    }
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;
