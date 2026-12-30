//! The second factor of an account (A-05, SPEC 6, ADR 0020): the TOTP credential, recovery
//! codes, sign-in challenges and step-up.
//!
//! - The **TOTP secret** is the `data` of the account's `totp` credential, encrypted when the
//!   instance has a secrets key ([`crate::totp_secrets`], #350). It is read
//!   only to check a code and never leaves this crate: no function returns it after the
//!   enrolment, and no audit row or error mentions it. A credential is *pending* from the
//!   enrolment until a code of the app confirms it, *active* after.
//! - A code is accepted only for a time step later than `last_step` of the credential, and the
//!   step is stored in the same write transaction that checks the code, so a code works once
//!   even when two requests carry it at the same time (RFC 6238, section 5.2).
//! - **Recovery codes** are stored with a fresh random salt each and the SHA-256 over domain,
//!   salt and their 80 random bits ([`recovery_entry`]); a code is used up by setting `used_at`, in
//!   one statement that matches only an unused row, so it works once. A new set replaces the
//!   old one in one transaction. Rows made before migration `0006` have no salt and are checked
//!   as the unsalted hash they were (ADR 0020 addendum, #284).
//! - A **pending TOTP enrolment** expires after [`PENDING_TOTP_TTL_MS`] and can be confirmed
//!   only by the session that started it; a password change, a reset and a change of role end
//!   the open sign-in challenges of the account (`forget_challenges`).
//! - A **sign-in challenge** ([`Database::create_challenge`]) is what a password step hands out
//!   when the account has an active second factor. It holds the SHA-256 of an opaque token; a
//!   wrong code counts against it and the [`MAX_CHALLENGE_FAILURES`]th ends it, a right one ends
//!   it too (single use). A refused passkey counts against it as well
//!   ([`Database::refuse_second_passkey`], ADR 0041). [`Database::complete_second_step`] uses up the challenge and the code
//!   and starts the session in one transaction: when the session cannot be started, the code is
//!   still good and nothing is counted (#305).
//! - **Step-up** ([`Database::step_up`]) marks a session after the password (checked by `app`)
//!   and the second factor were entered again.
//! - **Wrong codes in a row** are counted on the credential (`failed_attempts`,
//!   `last_failed_at`, ADR 0020 addendum, #283): every wrong code or recovery code of a login or a
//!   step-up raises it in the transaction that checked it, a right second factor of either kind
//!   resets it, nothing else does (not a right password, not time, not a restart). The rule
//!   ([`stuffcloud_core::second_factor::standing`]) pauses and then locks the *authenticator
//!   app*; a recovery code is never held back by it. A blocked code is not checked and not
//!   counted. Every wrong one is an unsampled audit row, the lock one more.
//! - **A rolling cap** on wrong codes of the authenticator app (ADR 0020 addendum, #289): every
//!   wrong *code* (not a recovery code) is written to `second_factor_failures` with its time, and
//!   once [`CAP_WRONG_CODES`] of them are younger than [`CAP_WINDOW_MS`] no code is checked until
//!   the oldest of those is a day old ([`Blocked::Capped`]). A right second factor does not clear
//!   it, a restart does not forget it, and a recovery code is never held back by it. The rows go
//!   with the credential.
//! - **Rotation**: confirming, switching off and stepping up change what a session may do, so
//!   they store new tokens for it ([`Rotation`]) in their own transaction: the old token and
//!   the old CSRF token stop working with the commit that changes the privilege.
//! - Every change is a security event in the audit log with internal ids only: never a secret, a
//!   code, a hash, a login name or an address.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};
use stuffcloud_core::keyring::Unavailable;
use stuffcloud_core::recovery::{RecoveryCode, SALT_BYTES};
use stuffcloud_core::second_factor::{
    CAP_WINDOW_MS, CAP_WRONG_CODES, CHALLENGE_TTL_MS, FailureAlert, MAX_CHALLENGE_FAILURES,
    MAX_CHALLENGES_PER_USER, PENDING_TOTP_TTL_MS, SecondFactor, Standing, Window,
    alert as alert_after, in_window, next_failures, pending_totp_expired, standing,
};
use stuffcloud_core::session::{SignedInWith, Timeouts, latest_start, starts_ahead};
use stuffcloud_core::sign_in_change::SignInChange;
use stuffcloud_core::token::constant_time_eq;
use stuffcloud_core::totp::{Code, Secret, verify};
use zeroize::Zeroizing;

use crate::accounts::stored_password;
use crate::auth::{
    SESSION_KIND, USER_KIND, actor, audit, audit_sparsely, insert_session, rotate_in,
};
use crate::factor_times::deadline_of;
use crate::passkeys::{IsUsable, count_passkeys, remove_all, second_step_is_stuck, second_step_on};
use crate::provider_only::access_of;
use crate::sign_in_changes::record as record_change;
use crate::totp_secrets;
use crate::{Database, DbError, NewSession, Rotation, Session, TokenHash};

/// Audit action of a right password of an account with a second factor: the login waits for its second step.
/// At most once a minute for an account. Without a login after it (`session.created`), somebody may
/// know the password who has no second factor (#43).
pub const LOGIN_SECOND_STEP_STARTED: &str = "login.second_step_started";
/// Audit action of a wrong code at the confirmation of a new authenticator app, at most once a minute for an
/// account.
pub const TOTP_CONFIRMATION_FAILED: &str = "totp.confirmation_failed";
/// Audit action of a wrong second factor in the second step of a login (the row's key is the
/// account's internal id). Never sampled: it is the signal "password right, code wrong".
pub const LOGIN_SECOND_FACTOR_FAILED: &str = "login.second_factor_failed";
/// Audit action of a passkey that was refused as the second step of a login: "password right, passkey
/// wrong". Never sampled either (ADR 0041).
pub const LOGIN_SECOND_FACTOR_PASSKEY_FAILED: &str = "login.second_factor_passkey_failed";
/// Audit action of a wrong second factor in a step-up.
pub const STEP_UP_SECOND_FACTOR_FAILED: &str = "step_up.second_factor_failed";
/// Audit action of the wrong code that locked the authenticator app.
pub const SECOND_FACTOR_LOCKED: &str = "second_factor.locked";

/// The SHA-256 under which a recovery code is stored (with its salt).
pub type RecoveryHash = [u8; 32];

/// Mixed into the hash of a recovery code, so the hash of a code is never the hash of anything
/// else stored in this database.
const RECOVERY_DOMAIN: &[u8] = b"stuffcloud recovery code v1\0";

/// A recovery code as it is stored: a random salt of its own and the hash over domain, salt and
/// code. The salt is not a secret; it makes every code a separate 2^80 search, with no table
/// that works for two codes or two accounts. A fast hash is enough on top: the code has 80
/// random bits, and the one request that checks it is the one of a person without a phone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RecoveryEntry {
    /// The salt: fresh random bytes for this one code.
    pub salt: [u8; SALT_BYTES],
    /// The hash of domain, salt and code.
    pub hash: RecoveryHash,
}

impl std::fmt::Debug for RecoveryEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryEntry(..)")
    }
}

/// The SHA-256 over the domain, `salt` and the bytes of `code`. An empty salt is the unsalted hash
/// of the rows made before migration `0006`.
fn recovery_digest(salt: &[u8], code: &RecoveryCode) -> RecoveryHash {
    let mut hasher = Sha256::new();
    hasher.update(RECOVERY_DOMAIN);
    hasher.update(salt);
    hasher.update(code.as_bytes());
    hasher.finalize().into()
}

/// What is stored for a recovery code: `salt` (fresh random bytes, one set for every code) and
/// the hash that goes with it.
#[must_use]
pub fn recovery_entry(code: &RecoveryCode, salt: [u8; SALT_BYTES]) -> RecoveryEntry {
    RecoveryEntry {
        salt,
        hash: recovery_digest(&salt, code),
    }
}

/// Where an account stands with its TOTP credential.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotpState {
    /// There is none.
    Off,
    /// A secret was issued and no code confirmed it yet.
    Pending,
    /// A code confirmed it: the account needs a second factor to log in.
    Active,
}

/// What an account shows about its second factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecondFactorStatus {
    /// The state of the TOTP credential.
    pub totp: TotpState,
    /// When it was confirmed (Unix milliseconds); `None` unless active.
    pub enabled_at: Option<i64>,
    /// How many recovery codes are unused.
    pub recovery_codes_remaining: usize,
    /// When the current set of recovery codes was made (Unix milliseconds).
    pub recovery_codes_generated_at: Option<i64>,
    /// Wrong second factors in a row since the last right one (0 without a credential).
    pub failed_attempts: u32,
    /// When the latest of them was given (Unix milliseconds); `None` while the count is 0.
    pub last_failed_at: Option<i64>,
    /// How many passkeys the account has (of any relying party): one is enough for the second step.
    pub passkeys: usize,
    /// Whether the account needs a second factor, whether it has one or not ([`crate::required_factors`]).
    pub required: bool,
    /// Until when an account without a second factor has time to set one up (Unix milliseconds), or would have if it lost
    /// the one it has: a time that has passed when all of it is used up. `None`: nobody asks one of it ([`crate::factor_times`]).
    pub set_up_until: Option<i64>,
    /// Whether the account is locked, because that time is over (ADR 0080).
    pub locked: bool,
}

/// Result of [`Database::begin_totp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enrolment {
    /// The secret is stored as pending (an earlier pending secret is replaced).
    Started,
    /// The account has an active TOTP credential already: switch it off first.
    AlreadyActive,
    /// The secret has to be encrypted and the key cannot be used: nothing was changed.
    Unavailable(Unavailable),
}

/// Result of [`Database::confirm_totp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmation {
    /// The code was right: the credential is active and the recovery codes are stored. The other
    /// sessions of the account ended.
    Confirmed {
        /// How many other sessions ended.
        ended_sessions: usize,
    },
    /// There is no pending credential (none was started, or it is active already).
    NothingPending,
    /// The pending credential waited longer than [`PENDING_TOTP_TTL_MS`]: start again.
    Expired,
    /// The pending credential was started by another session (or before sessions were
    /// recorded): only the session that started it can confirm it.
    OtherSession,
    /// The code is wrong or outside the window ([`TOTP_CONFIRMATION_FAILED`]).
    WrongCode,
    /// The pending secret does not open, so no code could be checked: nothing was changed.
    Unavailable(Unavailable),
    /// The session that confirms ended meanwhile, so it cannot be given new tokens: nothing
    /// was changed.
    NoSession,
}

/// Result of [`Database::disable_totp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disabling {
    /// The credential, the recovery codes and the challenges are gone.
    Disabled,
    /// There was nothing to remove.
    NothingToDisable,
    /// A passkey that cannot be used here would keep the second step on, with nothing left to pass it: no
    /// usable passkey and no recovery code. Nothing was changed.
    LastSecondFactor,
    /// The session that disables ended meanwhile, so it cannot be given new tokens: nothing
    /// was changed.
    NoSession,
}

/// What a second factor that was accepted was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Used {
    /// A code of the authenticator app.
    Totp,
    /// A recovery code; this many are left.
    RecoveryCode {
        /// Unused codes after this one.
        remaining: usize,
    },
}

impl Used {
    /// How many recovery codes are left, when a recovery code was used: what the answer to a
    /// login and to a step-up tells the person (ADR 0020, decision 6).
    #[must_use]
    pub const fn recovery_codes_remaining(self) -> Option<usize> {
        match self {
            Self::Totp => None,
            Self::RecoveryCode { remaining } => Some(remaining),
        }
    }
}

/// A wrong second factor, as it was counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    /// Wrong second factors in a row including this one (at most the lock).
    pub failures: u32,
    /// What the owner of the account is to be told: set only by the failure that crosses a
    /// threshold, never twice for one crossing.
    pub alert: Option<FailureAlert>,
}

/// Why a TOTP code was not even checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    /// The wrong codes in a row have paused the authenticator app for this many more
    /// milliseconds (at least 1).
    Paused {
        /// Milliseconds until the next code is checked.
        wait_ms: i64,
    },
    /// The authenticator app is locked: only a recovery code (or the operator) helps.
    Locked,
    /// [`CAP_WRONG_CODES`] wrong codes were given within [`CAP_WINDOW_MS`], whatever the right
    /// second factors in between did to the count in a row: no code is checked for this many more
    /// milliseconds (at least 1), until the oldest of them is a day old. A recovery code works.
    /// When a pause that ends later holds as well, the answer is [`Blocked::Paused`].
    Capped {
        /// Milliseconds until the next code is checked.
        wait_ms: i64,
    },
    /// The stored secret does not open (the secrets key is lost or another one): a problem of the
    /// server, not of the code. A recovery code works.
    Unavailable(Unavailable),
}

/// Result of checking a second factor of an account that has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactorOutcome {
    /// Accepted (a TOTP step or a recovery code is used up now); the count of wrong ones is 0.
    Accepted(Used),
    /// Wrong, used before, or outside the window; counted.
    Rejected(Failure),
    /// A TOTP code that was not checked and not counted.
    Blocked(Blocked),
}

/// Result of [`Database::complete_second_step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecondStep {
    /// The second factor was accepted, the challenge is used up and the session is started.
    LoggedIn {
        /// The new session.
        session: Session,
        /// What was accepted.
        used: Used,
    },
    /// The code was wrong and is counted; the challenge stays (unless this was its last try).
    Rejected(Failure),
    /// A TOTP code of an account whose authenticator app is paused or locked: not checked, not
    /// counted; the challenge stays as it was.
    Blocked(Blocked),
    /// The account has no such challenge, it expired, ran out of tries or was ended by a change
    /// of the password or the role, or the account has no second factor any more.
    Unknown,
}

/// Result of [`Database::step_up`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepUpOutcome {
    /// The session is marked now.
    Granted {
        /// The second factor that was accepted; `None` for an account without one.
        used: Option<Used>,
    },
    /// The account has an active second factor and none was given.
    SecondFactorRequired,
    /// The second factor was wrong; counted.
    Rejected(Failure),
    /// A TOTP code of an account whose authenticator app is paused or locked: not checked, not
    /// counted.
    Blocked(Blocked),
    /// The stored password is no longer the one that was checked; nothing was checked or changed.
    PasswordChanged,
    /// The session does not exist any more.
    NoSession,
}

/// Counts the unused recovery codes of an account.
pub(crate) fn remaining_codes(conn: &Connection, user_id: i64) -> Result<usize, DbError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM recovery_codes WHERE user_id = ?1 AND used_at IS NULL",
        [user_id],
        |row| row.get(0),
    )?;
    usize::try_from(count).map_err(|_negative| DbError::Corrupt("negative count"))
}

/// Whether the account has an active TOTP credential.
pub(crate) fn is_active(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM credentials
                        WHERE user_id = ?1 AND kind = 'totp' AND confirmed_at IS NOT NULL)",
        [user_id],
        |row| row.get(0),
    )?)
}

/// Opens a sign-in challenge inside the caller's transaction ([`Database::create_challenge`]);
/// returns when it expires.
pub(crate) fn insert_challenge(
    conn: &Transaction<'_>,
    user_id: i64,
    token_hash: &TokenHash,
    now: i64,
) -> Result<i64, DbError> {
    let _purged = purge_challenges(conn, now)?;
    let expires_at = now.saturating_add(CHALLENGE_TTL_MS);
    let _rows = conn.execute(
        "INSERT INTO second_factor_challenges (token_hash, user_id, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![&token_hash[..], user_id, now, expires_at],
    )?;
    let keep = i64::try_from(MAX_CHALLENGES_PER_USER).unwrap_or(i64::MAX);
    let _rows = conn.execute(
        "DELETE FROM second_factor_challenges
         WHERE user_id = ?1 AND id NOT IN (
             SELECT id FROM second_factor_challenges WHERE user_id = ?1
             ORDER BY id DESC LIMIT ?2)",
        params![user_id, keep],
    )?;
    Ok(expires_at)
}

/// Replaces the recovery codes of an account.
pub(crate) fn store_recovery_codes(
    conn: &Transaction<'_>,
    user_id: i64,
    entries: &[RecoveryEntry],
    now: i64,
) -> Result<(), DbError> {
    let _rows = conn.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [user_id])?;
    for entry in entries {
        let _rows = conn.execute(
            "INSERT INTO recovery_codes (user_id, code_hash, salt, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![user_id, &entry.hash[..], &entry.salt[..], now],
        )?;
    }
    Ok(())
}

/// Uses up the unused recovery code of an account that `code` is, if there is one: `Some` with
/// how many are left. Every unused row is checked with its own salt (a row without one is the
/// unsalted hash of before migration `0006`); the row is then set to used in one statement that
/// matches only an unused row (and must change exactly one, else `None`), so two requests with one
/// code cannot both pass.
fn redeem_recovery(
    tx: &Transaction<'_>,
    user_id: i64,
    code: &RecoveryCode,
    now: i64,
) -> Result<Option<Used>, DbError> {
    let mut statement = tx.prepare(
        "SELECT id, salt, code_hash FROM recovery_codes WHERE user_id = ?1 AND used_at IS NULL",
    )?;
    let unused = statement
        .query_map([user_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<Vec<u8>>>(1)?,
                row.get::<_, Vec<u8>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let Some((id, ..)) = unused.iter().find(|(_id, salt, hash)| {
        constant_time_eq(
            &recovery_digest(salt.as_deref().unwrap_or_default(), code),
            hash,
        )
    }) else {
        return Ok(None);
    };
    // The caller holds the write lock of an IMMEDIATE transaction, so the row found above is
    // still unused here and the statement changes exactly one row. Anything else means somebody
    // else got there first (or the row is gone): the code is not accepted (defence in depth).
    let rows = tx.execute(
        "UPDATE recovery_codes SET used_at = ?1 WHERE id = ?2 AND used_at IS NULL",
        params![now, id],
    )?;
    if rows != 1 {
        return Ok(None);
    }
    audit(
        tx,
        now,
        Some(&actor(user_id)),
        "recovery_code.used",
        USER_KIND,
        &user_id.to_string(),
    )?;
    Ok(Some(Used::RecoveryCode {
        remaining: remaining_codes(tx, user_id)?,
    }))
}

/// Ends the sessions of an account except `keep`, with one audit row when any ended.
pub(crate) fn end_other_sessions(
    conn: &Transaction<'_>,
    user_id: i64,
    keep: Option<i64>,
    now: i64,
) -> Result<usize, DbError> {
    let ended = conn.execute(
        "DELETE FROM sessions WHERE user_id = ?1 AND id IS NOT ?2",
        params![user_id, keep],
    )?;
    if ended > 0 {
        audit(
            conn,
            now,
            Some(&actor(user_id)),
            "session.ended_by_second_factor_change",
            USER_KIND,
            &user_id.to_string(),
        )?;
    }
    Ok(ended)
}

/// The TOTP credential of an account as the check of a second factor needs it.
struct Credential {
    id: i64,
    data: Zeroizing<String>,
    last_step: Option<i64>,
    failures: u32,
    last_failed_at: Option<i64>,
}

/// The columns of [`Credential`] as the database returns them: id, secret, last step, count of wrong
/// ones in a row and the moment of the last one.
type CredentialRow = (i64, Zeroizing<String>, Option<i64>, i64, Option<i64>);

/// The active TOTP credential of an account, `None` when it has none (or only a pending one).
fn load_credential(conn: &Connection, user_id: i64) -> Result<Option<Credential>, DbError> {
    let row: Option<CredentialRow> = conn
        .query_row(
            "SELECT id, data, last_step, failed_attempts, last_failed_at FROM credentials
             WHERE user_id = ?1 AND kind = 'totp' AND confirmed_at IS NOT NULL",
            [user_id],
            |row| {
                Ok((
                    row.get(0)?,
                    Zeroizing::new(row.get(1)?),
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?;
    row.map(|(id, data, last_step, failures, last_failed_at)| {
        Ok(Credential {
            id,
            data,
            last_step,
            failures: u32::try_from(failures)
                .map_err(|_range| DbError::Corrupt("a stored failure count is out of range"))?,
            last_failed_at,
        })
    })
    .transpose()
}

/// Counts a wrong second factor: raises the count (it stops at the lock), writes the audit row
/// `event` and, when the count reaches the lock, `second_factor.locked`. An account without an
/// authenticator app (its second factor is a passkey) has nothing to count on and nothing to
/// guess but the 80 random bits of a recovery code: only the audit row is written.
fn record_failure(
    tx: &Transaction<'_>,
    user_id: i64,
    credential: Option<&Credential>,
    event: &str,
    now: i64,
) -> Result<Failure, DbError> {
    let who = actor(user_id);
    let key = user_id.to_string();
    audit(tx, now, Some(&who), event, USER_KIND, &key)?;
    let Some(credential) = credential else {
        return Ok(Failure {
            failures: 0,
            alert: None,
        });
    };
    let failures = next_failures(credential.failures);
    let _rows = tx.execute(
        "UPDATE credentials SET failed_attempts = ?1, last_failed_at = ?2
         WHERE user_id = ?3 AND kind = 'totp'",
        params![failures, now, user_id],
    )?;
    let alert = alert_after(credential.failures, failures);
    if alert == Some(FailureAlert::Locked) {
        audit(tx, now, Some(&who), SECOND_FACTOR_LOCKED, USER_KIND, &key)?;
    }
    Ok(Failure { failures, alert })
}

/// A right second factor: the count of wrong ones starts again.
pub(crate) fn reset_failures(tx: &Transaction<'_>, user_id: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "UPDATE credentials SET failed_attempts = 0, last_failed_at = NULL
         WHERE user_id = ?1 AND kind = 'totp'",
        [user_id],
    )?;
    Ok(())
}

/// The times of the newest wrong codes of the authenticator app of a credential (at most
/// [`CAP_WRONG_CODES`], newest first), as [`in_window`] takes them.
fn window_failures(conn: &Connection, credential_id: i64) -> Result<Vec<i64>, DbError> {
    let newest = i64::try_from(CAP_WRONG_CODES).unwrap_or(i64::MAX);
    let mut statement = conn.prepare(
        "SELECT at FROM second_factor_failures WHERE credential_id = ?1
         ORDER BY at DESC LIMIT ?2",
    )?;
    let times = statement
        .query_map(params![credential_id, newest], |row| row.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(times)
}

/// Writes a wrong code of the authenticator app to the window. The rows a day old or older are
/// deleted first (they count for nothing any more), so with the cap, which refuses to check a
/// code while ten rows are younger than a day, a credential never holds more than ten.
fn note_window_failure(tx: &Transaction<'_>, credential_id: i64, now: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "DELETE FROM second_factor_failures WHERE credential_id = ?1 AND at <= ?2",
        params![credential_id, now.saturating_sub(CAP_WINDOW_MS)],
    )?;
    let _rows = tx.execute(
        "INSERT INTO second_factor_failures (credential_id, at) VALUES (?1, ?2)",
        params![credential_id, now],
    )?;
    Ok(())
}

/// Why a code of the authenticator app is not checked at `now`, if it is not: locked (the count
/// in a row), or capped (the rolling window) or paused (the wait after the latest wrong code),
/// whichever ends later (#291): a retry after the wait of the answer is checked. An equal wait is
/// the cap.
///
/// Wrong codes in the future (the clock was set back since) become ones at `now`, also in the
/// database, so the pause (#331) and the cap (#342) run down from here and are never longer than
/// their rules say.
fn blocked_totp(
    tx: &Transaction<'_>,
    credential: &Credential,
    now: i64,
) -> Result<Option<Blocked>, DbError> {
    let _rows = tx.execute(
        "UPDATE credentials SET last_failed_at = ?1 WHERE id = ?2 AND last_failed_at > ?1",
        params![now, credential.id],
    )?;
    let _rows = tx.execute(
        "UPDATE second_factor_failures SET at = ?1 WHERE credential_id = ?2 AND at > ?1",
        params![now, credential.id],
    )?;
    let pause = match standing(
        credential.failures,
        credential.last_failed_at.unwrap_or(0),
        now,
    ) {
        Standing::Locked => return Ok(Some(Blocked::Locked)),
        Standing::Paused { wait_ms } => Some(wait_ms),
        Standing::Open => None,
    };
    let cap = in_window(&window_failures(tx, credential.id)?, now).wait_ms;
    Ok(match (cap, pause) {
        (Some(cap), Some(pause)) if pause > cap => Some(Blocked::Paused { wait_ms: pause }),
        (Some(wait_ms), _) => Some(Blocked::Capped { wait_ms }),
        (None, Some(wait_ms)) => Some(Blocked::Paused { wait_ms }),
        (None, None) => None,
    })
}

/// Checks a second factor against the credential of an account and uses it up when it is right.
/// A wrong one is counted under the audit action `event` (a wrong code also in the rolling
/// window); a TOTP code of an account whose authenticator app is paused, capped or locked is
/// neither checked nor counted, a recovery code is always checked. Without an authenticator app
/// (`credential` is `None`: the account has passkeys) every code of one is wrong. Must run in a write
/// transaction: the check, the use and the count are one step, and the caller commits after a
/// wrong one too. A code whose secret does not open with the keys of `db` is not checked either
/// ([`Blocked::Unavailable`]).
fn consume_factor(
    db: &Database,
    tx: &Transaction<'_>,
    user_id: i64,
    credential: Option<&Credential>,
    factor: &SecondFactor,
    event: &str,
    now: i64,
) -> Result<FactorOutcome, DbError> {
    let accepted = match (factor, credential) {
        (SecondFactor::Totp(_), None) => None,
        (SecondFactor::Totp(code), Some(credential)) => {
            if let Some(blocked) = blocked_totp(tx, credential, now)? {
                return Ok(FactorOutcome::Blocked(blocked));
            }
            let cipher = db.cipher();
            let secret = match totp_secrets::open(
                cipher.as_deref(),
                user_id,
                credential.id,
                &credential.data,
            )? {
                Ok(secret) => secret,
                Err(reason) => {
                    return Ok(FactorOutcome::Blocked(Blocked::Unavailable(reason)));
                }
            };
            match verify(&secret, now.div_euclid(1000), *code, credential.last_step) {
                None => None,
                Some(step) => {
                    let updated = tx.execute(
                        "UPDATE credentials SET last_step = ?1, last_used_at = ?2
                         WHERE user_id = ?3 AND kind = 'totp'
                           AND (last_step IS NULL OR last_step < ?1)",
                        params![step, now, user_id],
                    )?;
                    (updated == 1).then_some(Used::Totp)
                }
            }
        }
        (SecondFactor::Recovery(code), _) => redeem_recovery(tx, user_id, code, now)?,
    };
    if let Some(used) = accepted {
        reset_failures(tx, user_id)?;
        Ok(FactorOutcome::Accepted(used))
    } else {
        let failure = record_failure(tx, user_id, credential, event, now)?;
        // Only a checked wrong *code* is a guess at the six digits; a wrong recovery code is
        // counted in a row but never held back (80 random bits).
        if let (SecondFactor::Totp(_), Some(credential)) = (factor, credential) {
            note_window_failure(tx, credential.id, now)?;
        }
        Ok(FactorOutcome::Rejected(failure))
    }
}

/// Deletes the sign-in challenges that have expired at `now` or begin in the future ([`latest_start`]);
/// returns how many.
pub(crate) fn purge_challenges(conn: &Transaction<'_>, now: i64) -> Result<usize, DbError> {
    Ok(conn.execute(
        "DELETE FROM second_factor_challenges WHERE expires_at <= ?1 OR created_at > ?2",
        [now, latest_start(now)],
    )?)
}

/// Deletes the pending TOTP credentials that ran out at `now` (a secret nobody confirmed does not
/// stay in the database); returns how many. The boundary is [`pending_totp_expired`]: a credential
/// started exactly [`PENDING_TOTP_TTL_MS`] ago is gone, and so is one from the future.
pub(crate) fn purge_pending_totp(conn: &Transaction<'_>, now: i64) -> Result<usize, DbError> {
    Ok(conn.execute(
        "DELETE FROM credentials
         WHERE kind = 'totp' AND confirmed_at IS NULL AND (created_at <= ?1 OR created_at > ?2)",
        [now.saturating_sub(PENDING_TOTP_TTL_MS), latest_start(now)],
    )?)
}

/// Deletes the wrong codes of the rolling window that are a day old or older at `now` (they
/// count for nothing); returns how many.
pub(crate) fn purge_window_failures(conn: &Transaction<'_>, now: i64) -> Result<usize, DbError> {
    Ok(conn.execute(
        "DELETE FROM second_factor_failures WHERE at <= ?1",
        [now.saturating_sub(CAP_WINDOW_MS)],
    )?)
}

/// Ends the open sign-in challenges of an account. A change of the password or of the role
/// ends them too: a challenge is the proof that the password was right, and a phished code must
/// not outlive the password it was phished for (ADR 0020 addendum, #284). Returns how many.
pub(crate) fn forget_challenges(conn: &Transaction<'_>, user_id: i64) -> Result<usize, DbError> {
    Ok(conn.execute(
        "DELETE FROM second_factor_challenges WHERE user_id = ?1",
        [user_id],
    )?)
}

/// Checks `factor` against the open challenge of `user_id` with this token hash, inside the
/// caller's transaction ([`Database::complete_second_step`]): a right factor is used up and ends
/// the challenge, a wrong one counts against both. `None` when there is nothing to check: no such
/// challenge of this account, an expired one, or no second factor any more (such a challenge is
/// deleted). The caller commits, whatever the outcome.
fn settle_challenge(
    db: &Database,
    tx: &Transaction<'_>,
    user_id: i64,
    challenge: &TokenHash,
    factor: &SecondFactor,
    now: i64,
) -> Result<Option<FactorOutcome>, DbError> {
    let row: Option<(i64, i64, i64, u32)> = tx
        .query_row(
            "SELECT id, created_at, expires_at, failures FROM second_factor_challenges
             WHERE token_hash = ?1 AND user_id = ?2",
            params![&challenge[..], user_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((id, created_at, expires_at, failures)) = row else {
        return Ok(None);
    };
    // Expired, from the future, or the account switched its second factor off since: nothing to check.
    let is_over = now >= expires_at || starts_ahead(created_at, now);
    let outcome = if is_over || !second_step_on(tx, user_id)? {
        None
    } else {
        Some(consume_factor(
            db,
            tx,
            user_id,
            load_credential(tx, user_id)?.as_ref(),
            factor,
            LOGIN_SECOND_FACTOR_FAILED,
            now,
        )?)
    };
    match outcome {
        Some(FactorOutcome::Blocked(_)) => {}
        Some(FactorOutcome::Rejected(_)) => count_against_challenge(tx, id, failures)?,
        // Used up by a right factor, or it cannot work any more.
        Some(FactorOutcome::Accepted(_)) | None => {
            let _rows = tx.execute("DELETE FROM second_factor_challenges WHERE id = ?1", [id])?;
        }
    }
    Ok(outcome)
}

/// Writes the row of a passkey that was refused as the second step, and counts it against the open
/// challenge. `false`, and nothing is written: the challenge is over. The caller commits.
pub(crate) fn refuse_passkey_in(
    tx: &Transaction<'_>,
    user_id: i64,
    challenge: &TokenHash,
    now: i64,
) -> Result<bool, DbError> {
    let open: Option<(i64, u32)> = tx
        .query_row(
            "SELECT id, failures FROM second_factor_challenges
             WHERE token_hash = ?1 AND user_id = ?2 AND expires_at > ?3 AND created_at <= ?4",
            params![&challenge[..], user_id, now, latest_start(now)],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((id, failures)) = open else {
        return Ok(false);
    };
    count_against_challenge(tx, id, failures)?;
    audit(
        tx,
        now,
        Some(&actor(user_id)),
        LOGIN_SECOND_FACTOR_PASSKEY_FAILED,
        USER_KIND,
        &user_id.to_string(),
    )?;
    Ok(true)
}

/// Counts a wrong factor against the challenge `id`, which had `failures` before. The last one it takes
/// uses it up.
fn count_against_challenge(tx: &Transaction<'_>, id: i64, failures: u32) -> Result<(), DbError> {
    let failures = failures.saturating_add(1);
    let _rows = if failures < MAX_CHALLENGE_FAILURES {
        tx.execute(
            "UPDATE second_factor_challenges SET failures = ?1 WHERE id = ?2",
            params![failures, id],
        )?
    } else {
        tx.execute("DELETE FROM second_factor_challenges WHERE id = ?1", [id])?
    };
    Ok(())
}

/// [`Database::second_factor_status`] on a connection.
pub(crate) fn status(
    conn: &Connection,
    user_id: i64,
    now: i64,
) -> Result<SecondFactorStatus, DbError> {
    let credential: Option<(Option<i64>, i64, Option<i64>, i64)> = conn
        .query_row(
            "SELECT confirmed_at, failed_attempts, last_failed_at, created_at FROM credentials
             WHERE user_id = ?1 AND kind = 'totp'",
            [user_id],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?
        // A pending credential that ran out is as good as none.
        .filter(|(confirmed_at, _failures, _last, started)| {
            confirmed_at.is_some() || !pending_totp_expired(*started, now)
        });
    let (totp, enabled_at, failed_attempts, last_failed_at) = match credential {
        None => (TotpState::Off, None, 0, None),
        Some((None, failures, last, _started)) => (TotpState::Pending, None, failures, last),
        Some((Some(at), failures, last, _started)) => (TotpState::Active, Some(at), failures, last),
    };
    let generated_at: Option<i64> = conn.query_row(
        "SELECT MAX(created_at) FROM recovery_codes WHERE user_id = ?1",
        [user_id],
        |row| row.get(0),
    )?;
    let deadline = deadline_of(conn, user_id)?;
    Ok(SecondFactorStatus {
        totp,
        enabled_at,
        recovery_codes_remaining: remaining_codes(conn, user_id)?,
        recovery_codes_generated_at: generated_at,
        failed_attempts: u32::try_from(failed_attempts)
            .map_err(|_range| DbError::Corrupt("a stored failure count is out of range"))?,
        last_failed_at,
        passkeys: count_passkeys(conn, user_id)?,
        required: deadline.is_some(),
        set_up_until: deadline.map(|deadline| deadline.until(now)),
        locked: deadline.is_some_and(|deadline| deadline.locked),
    })
}

impl Database {
    /// What the account shows about its second factor at `now`. A pending authenticator that
    /// waited longer than [`PENDING_TOTP_TTL_MS`] counts as none: it can no longer be confirmed.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn second_factor_status(
        &self,
        user_id: i64,
        now: i64,
    ) -> Result<SecondFactorStatus, DbError> {
        status(&*self.lock()?, user_id, now)
    }

    /// The wrong codes of the authenticator app of the account in the rolling window at `now`
    /// (ADR 0020 addendum, #289): how many, and when the cap is reached, how long no code is
    /// checked. An empty window for an account without an active authenticator.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn wrong_codes_in_window(&self, user_id: i64, now: i64) -> Result<Window, DbError> {
        let conn = self.lock()?;
        let Some(credential) = load_credential(&conn, user_id)? else {
            return Ok(Window::default());
        };
        Ok(in_window(&window_failures(&conn, credential.id)?, now))
    }

    /// Records that a passkey was refused as the second step after the password step `challenge` of the
    /// account: with an audit row that nothing holds back, and as a failure of the challenge like a wrong
    /// code, so the rows of one password step are bounded (ADR 0041). `false`, and nothing is written:
    /// the challenge is over.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn refuse_second_passkey(
        &self,
        user_id: i64,
        challenge: &TokenHash,
        now: i64,
    ) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if !refuse_passkey_in(&tx, user_id, challenge, now)? {
            return Ok(false);
        }
        tx.commit()?;
        Ok(true)
    }

    /// Whether a login of the account needs a second step: it has an active authenticator app or a
    /// passkey.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn has_second_factor(&self, user_id: i64) -> Result<bool, DbError> {
        second_step_on(&*self.lock()?, user_id)
    }

    /// Stores a new TOTP secret as pending, bound to the `session` that started it (only that
    /// session can confirm it, and only within [`PENDING_TOTP_TTL_MS`]); an earlier pending secret
    /// is replaced. An account with an active credential must switch it off first
    /// ([`Enrolment::AlreadyActive`]). The secret is encrypted when the instance has a secrets key,
    /// and not stored at all when that key cannot be used ([`Enrolment::Unavailable`]).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] (also for an unknown account), [`DbError::Cipher`] or
    /// [`DbError::Poisoned`].
    pub fn begin_totp(
        &self,
        user_id: i64,
        secret: &Secret,
        session: Option<i64>,
        now: i64,
    ) -> Result<Enrolment, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if is_active(&tx, user_id)? {
            return Ok(Enrolment::AlreadyActive);
        }
        let _rows = tx.execute(
            "DELETE FROM credentials WHERE user_id = ?1 AND kind = 'totp'",
            [user_id],
        )?;
        let _rows = tx.execute(
            "INSERT INTO credentials (user_id, kind, data, created_at, enrolment_session_id)
             VALUES (?1, 'totp', '', ?2, ?3)",
            params![user_id, now, session],
        )?;
        // The ciphertext is bound to the id the row just got.
        let id = tx.last_insert_rowid();
        let cipher = self.cipher();
        if let Err(reason) = totp_secrets::store(&tx, cipher.as_deref(), user_id, id, secret)? {
            return Ok(Enrolment::Unavailable(reason));
        }
        audit(
            &tx,
            now,
            Some(&actor(user_id)),
            "totp.enrolment_started",
            USER_KIND,
            &user_id.to_string(),
        )?;
        tx.commit()?;
        Ok(Enrolment::Started)
    }

    /// Confirms the pending TOTP credential with a code of the app: it becomes active, the
    /// recovery codes `entries` replace any older ones, and every session of the account except
    /// `keep` ends (a stolen session must not outlive the second factor). The code's step is
    /// recorded, so it does not work again as a login code. With a `rotation`, the kept session
    /// gets new tokens in the same transaction (a copy of its old token is as dead as the other
    /// sessions); [`Confirmation::NoSession`] when it is gone, and then nothing changed.
    ///
    /// `keep` is the session that confirms. It has to be the one that started the enrolment
    /// ([`Confirmation::OtherSession`] otherwise), and the enrolment must be younger than
    /// [`PENDING_TOTP_TTL_MS`] ([`Confirmation::Expired`]): a secret that lingers, or a
    /// confirmation from a session that did not start it, activates nothing.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn confirm_totp(
        &self,
        user_id: i64,
        code: &Code,
        entries: &[RecoveryEntry],
        keep: Option<i64>,
        rotation: Option<&Rotation>,
        now: i64,
    ) -> Result<Confirmation, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let pending: Option<(i64, Zeroizing<String>, i64, Option<i64>)> = tx
            .query_row(
                "SELECT id, data, created_at, enrolment_session_id FROM credentials
                 WHERE user_id = ?1 AND kind = 'totp' AND confirmed_at IS NULL",
                [user_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        Zeroizing::new(row.get(1)?),
                        row.get(2)?,
                        row.get(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, data, started, started_by)) = pending else {
            return Ok(Confirmation::NothingPending);
        };
        if pending_totp_expired(started, now) {
            return Ok(Confirmation::Expired);
        }
        if started_by != keep {
            return Ok(Confirmation::OtherSession);
        }
        let cipher = self.cipher();
        let secret = match totp_secrets::open(cipher.as_deref(), user_id, id, &data)? {
            Ok(secret) => secret,
            Err(reason) => return Ok(Confirmation::Unavailable(reason)),
        };
        let Some(step) = verify(&secret, now.div_euclid(1000), *code, None) else {
            // The row is the result of this attempt: keep it.
            let _is_noted = audit_sparsely(
                &tx,
                now,
                Some(&actor(user_id)),
                TOTP_CONFIRMATION_FAILED,
                USER_KIND,
                &user_id.to_string(),
            )?;
            tx.commit()?;
            return Ok(Confirmation::WrongCode);
        };
        let _rows = tx.execute(
            "UPDATE credentials SET confirmed_at = ?1, last_step = ?2, last_used_at = ?1
             WHERE user_id = ?3 AND kind = 'totp'",
            params![now, step, user_id],
        )?;
        store_recovery_codes(&tx, user_id, entries, now)?;
        let who = actor(user_id);
        audit(
            &tx,
            now,
            Some(&who),
            "totp.enabled",
            USER_KIND,
            &user_id.to_string(),
        )?;
        record_change(&tx, user_id, SignInChange::TotpOn, now)?;
        let ended_sessions = end_other_sessions(&tx, user_id, keep, now)?;
        if let (Some(id), Some(rotation)) = (keep, rotation)
            && !rotate_in(&tx, id, rotation, now)?
        {
            return Ok(Confirmation::NoSession);
        }
        tx.commit()?;
        Ok(Confirmation::Confirmed { ended_sessions })
    }

    /// Switches the second factor off: the TOTP credential (pending or active), the recovery
    /// codes and the open challenges go, and every session except `keep` ends. With a
    /// `rotation`, the kept session gets new tokens in the same transaction
    /// ([`Disabling::NoSession`] when it is gone, and then nothing changed).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn disable_totp(
        &self,
        user_id: i64,
        is_usable: IsUsable<'_>,
        keep: Option<i64>,
        rotation: Option<&Rotation>,
        now: i64,
    ) -> Result<Disabling, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(was_active) = remove_second_factor(&tx, user_id)? else {
            return Ok(Disabling::NothingToDisable);
        };
        if was_active && second_step_is_stuck(&tx, user_id, is_usable)? {
            return Ok(Disabling::LastSecondFactor);
        }
        audit(
            &tx,
            now,
            Some(&actor(user_id)),
            "totp.disabled",
            USER_KIND,
            &user_id.to_string(),
        )?;
        // Abandoning an enrolment that no code confirmed changes nobody's protection.
        if was_active {
            record_change(&tx, user_id, SignInChange::TotpOff, now)?;
            let _ended = end_other_sessions(&tx, user_id, keep, now)?;
        }
        if let (Some(id), Some(rotation)) = (keep, rotation)
            && !rotate_in(&tx, id, rotation, now)?
        {
            return Ok(Disabling::NoSession);
        }
        tx.commit()?;
        Ok(Disabling::Disabled)
    }

    /// Switches the second factor of an account off for its operator (the command line: the
    /// person lost the app or the passkeys, and the recovery codes): the authenticator app, every
    /// passkey, the recovery codes and the open challenges go, and every
    /// session of the account ends, because nobody knows who holds them. `false` when there was
    /// nothing to remove.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn reset_second_factor(&self, user_id: i64, now: i64) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        // The passkeys first: with the last of both, the recovery codes go.
        let passkeys = remove_all(&tx, user_id)?;
        let totp = remove_second_factor(&tx, user_id)?.is_some();
        if passkeys == 0 && !totp {
            return Ok(false);
        }
        let key = user_id.to_string();
        if totp {
            audit(&tx, now, None, "totp.reset_by_operator", USER_KIND, &key)?;
        }
        if passkeys > 0 {
            // `remove_second_factor` did this only if there was an authenticator app.
            let _rows = tx.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [user_id])?;
            let _rows = forget_challenges(&tx, user_id)?;
            audit(
                &tx,
                now,
                None,
                "passkeys.reset_by_operator",
                USER_KIND,
                &key,
            )?;
        }
        record_change(&tx, user_id, SignInChange::SecondFactorReset, now)?;
        let _ended = end_other_sessions(&tx, user_id, None, now)?;
        tx.commit()?;
        Ok(true)
    }

    /// Replaces the recovery codes of an account with a second factor by `entries`; the
    /// old ones stop working. `false` when the account has neither an active authenticator app nor a
    /// passkey.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn regenerate_recovery_codes(
        &self,
        user_id: i64,
        entries: &[RecoveryEntry],
        now: i64,
    ) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if !second_step_on(&tx, user_id)? {
            return Ok(false);
        }
        store_recovery_codes(&tx, user_id, entries, now)?;
        audit(
            &tx,
            now,
            Some(&actor(user_id)),
            "recovery_codes.regenerated",
            USER_KIND,
            &user_id.to_string(),
        )?;
        record_change(&tx, user_id, SignInChange::RecoveryCodesRenewed, now)?;
        tx.commit()?;
        Ok(true)
    }

    /// Opens a sign-in challenge for an account whose password was right: stores the hash of
    /// its token, forgets the expired challenges and the oldest ones beyond
    /// [`MAX_CHALLENGES_PER_USER`]. Returns when it expires (Unix milliseconds).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] (for example a token hash that exists) or [`DbError::Poisoned`].
    pub fn create_challenge(
        &self,
        user_id: i64,
        token_hash: &TokenHash,
        now: i64,
    ) -> Result<i64, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let expires_at = insert_challenge(&tx, user_id, token_hash, now)?;
        tx.commit()?;
        Ok(expires_at)
    }

    /// The account an open challenge belongs to; `None` for an unknown, expired or used-up one.
    /// Nothing is counted or changed.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn challenge_owner(
        &self,
        token_hash: &TokenHash,
        now: i64,
    ) -> Result<Option<i64>, DbError> {
        Ok(self
            .lock()?
            .query_row(
                "SELECT user_id FROM second_factor_challenges
                 WHERE token_hash = ?1 AND expires_at > ?2 AND created_at <= ?3",
                params![&token_hash[..], now, latest_start(now)],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The second step of a login: checks `factor` against the challenge of a token hash and, when
    /// it is right, starts the session `new`. A right factor ends the challenge; a wrong one counts
    /// against it, and the [`MAX_CHALLENGE_FAILURES`]th ends it. The challenge has to be one of the
    /// account of `new`.
    ///
    /// The check, the use of the code, the count and the session are **one** write transaction
    /// (#305): when the session cannot be stored, the code and the challenge are as they were. The
    /// transaction also makes a check of the password superfluous here (#307): every change and
    /// reset of the password ends the account's challenges in its own transaction, so a
    /// challenge that is still there proves the password it was opened for.
    ///
    /// # Errors
    ///
    /// As [`Database::create_session`]; nothing was changed then.
    pub fn complete_second_step(
        &self,
        challenge: &TokenHash,
        factor: &SecondFactor,
        new: &NewSession,
        timeouts: &Timeouts,
        now: i64,
    ) -> Result<SecondStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let result = match settle_challenge(self, &tx, new.user_id, challenge, factor, now)? {
            Some(FactorOutcome::Accepted(used)) => SecondStep::LoggedIn {
                session: insert_session(&tx, new, SignedInWith::Password, timeouts, now)?,
                used,
            },
            Some(FactorOutcome::Rejected(failure)) => SecondStep::Rejected(failure),
            Some(FactorOutcome::Blocked(blocked)) => SecondStep::Blocked(blocked),
            None => SecondStep::Unknown,
        };
        tx.commit()?;
        Ok(result)
    }

    /// Marks a session as stepped up at `now` (the password was checked by the caller): an
    /// account with a second factor must give a code or a recovery code too (a passkey steps up
    /// alone, [`Database::step_up_with_passkey`]). A right code is used up like at
    /// a login, a wrong one is counted like at a login (the transaction commits the count).
    /// With a `rotation`, the session gets new tokens in the same transaction, so a copy of
    /// its old token never counts as stepped up ([`StepUpOutcome::NoSession`] when the session
    /// is gone, and then nothing changed).
    ///
    /// `verified` is the stored hash the password was checked against (`None`: the account has no
    /// password). When it is no longer the stored one, a change or a reset committed since the
    /// check: no code is checked or used up and the session stays as it was
    /// ([`StepUpOutcome::PasswordChanged`], #327).
    ///
    /// # Errors
    ///
    /// [`DbError::ProviderOnly`], [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn step_up(
        &self,
        session_id: i64,
        user_id: i64,
        verified: Option<&str>,
        factor: Option<&SecondFactor>,
        rotation: Option<&Rotation>,
        now: i64,
    ) -> Result<StepUpOutcome, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if stored_password(&tx, user_id)?.as_deref() != verified {
            return Ok(StepUpOutcome::PasswordChanged);
        }
        // It confirms at the provider, whatever a caller took for a check of the password it does not have (ADR 0081).
        if access_of(&tx, user_id)?.is_some() {
            return Err(DbError::ProviderOnly);
        }
        let mut accepted = None;
        if second_step_on(&tx, user_id)? {
            let Some(factor) = factor else {
                return Ok(StepUpOutcome::SecondFactorRequired);
            };
            match consume_factor(
                self,
                &tx,
                user_id,
                load_credential(&tx, user_id)?.as_ref(),
                factor,
                STEP_UP_SECOND_FACTOR_FAILED,
                now,
            )? {
                FactorOutcome::Accepted(used) => accepted = Some(used),
                FactorOutcome::Rejected(failure) => {
                    // The count and its audit row are the result of this attempt: keep them.
                    tx.commit()?;
                    return Ok(StepUpOutcome::Rejected(failure));
                }
                FactorOutcome::Blocked(blocked) => {
                    // Nothing was counted; what is kept is a corrected time (`blocked_totp`).
                    tx.commit()?;
                    return Ok(StepUpOutcome::Blocked(blocked));
                }
            }
        }
        let marked = tx.execute(
            "UPDATE sessions SET stepped_up_at = ?1 WHERE id = ?2 AND user_id = ?3",
            params![now, session_id, user_id],
        )?;
        if marked != 1 {
            return Ok(StepUpOutcome::NoSession);
        }
        if let Some(rotation) = rotation {
            // The session exists: the update above matched it inside this write transaction, so
            // nothing can end it before the commit.
            let _exists = rotate_in(&tx, session_id, rotation, now)?;
        }
        audit(
            &tx,
            now,
            Some(&actor(user_id)),
            "step_up.granted",
            SESSION_KIND,
            &session_id.to_string(),
        )?;
        tx.commit()?;
        Ok(StepUpOutcome::Granted { used: accepted })
    }
}

/// Removes the TOTP credential, the recovery codes and the challenges of an account. `None`
/// when there was no credential, otherwise whether it was active.
fn remove_second_factor(tx: &Transaction<'_>, user_id: i64) -> Result<Option<bool>, DbError> {
    let was_active = is_active(tx, user_id)?;
    let removed = tx.execute(
        "DELETE FROM credentials WHERE user_id = ?1 AND kind = 'totp'",
        [user_id],
    )?;
    if removed == 0 {
        return Ok(None);
    }
    // The codes are the way in when a passkey is lost, too.
    if !second_step_on(tx, user_id)? {
        let _rows = tx.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [user_id])?;
    }
    let _rows = forget_challenges(tx, user_id)?;
    Ok(Some(was_active))
}

#[cfg(test)]
#[path = "second_factor_tests.rs"]
mod tests;
