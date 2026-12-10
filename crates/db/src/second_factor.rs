//! The second factor of an account (A-05, SPEC 6, ADR 0020): the TOTP credential, recovery
//! codes, sign-in challenges and step-up.
//!
//! - The **TOTP secret** is the `data` of the account's `totp` credential, in base32. It is read
//!   only to check a code and never leaves this crate: no function returns it after the
//!   enrolment, and no audit row or error mentions it. A credential is *pending* from the
//!   enrolment until a code of the app confirms it, *active* after.
//! - A code is accepted only for a time step later than `last_step` of the credential, and the
//!   step is stored in the same write transaction that checks the code, so a code works once
//!   even when two requests carry it at the same time (RFC 6238, section 5.2).
//! - **Recovery codes** are stored as the SHA-256 of their 80 random bits ([`recovery_hash`]); a
//!   code is used up by setting `used_at`, in one statement that matches only an unused row, so
//!   it works once. A new set replaces the old one in one transaction.
//! - A **sign-in challenge** ([`Database::create_challenge`]) is what a password step hands out
//!   when the account has an active second factor. It holds the SHA-256 of an opaque token; a
//!   wrong code counts against it and the [`MAX_CHALLENGE_FAILURES`]th ends it, a right one ends
//!   it too (single use).
//! - **Step-up** ([`Database::step_up`]) marks a session after the password (checked by `app`)
//!   and the second factor were entered again.
//! - **Wrong codes in a row** are counted on the credential (`failed_attempts`,
//!   `last_failed_at`, ADR 0020 addendum, #283): every wrong code or recovery code of a login or a
//!   step-up raises it in the transaction that checked it, a right second factor of either kind
//!   resets it, nothing else does (not a right password, not time, not a restart). The rule
//!   ([`stuffcloud_core::second_factor::standing`]) pauses and then locks the *authenticator
//!   app*; a recovery code is never held back by it. A blocked code is not checked and not
//!   counted. Every wrong one is an unsampled audit row, the lock one more.
//! - **Rotation**: confirming, switching off and stepping up change what a session may do, so
//!   they store new tokens for it ([`Rotation`]) in their own transaction: the old token and
//!   the old CSRF token stop working with the commit that changes the privilege.
//! - Every change is a security event in the audit log with internal ids only: never a secret, a
//!   code, a hash, a login name or an address.

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use stuffcloud_core::recovery::RecoveryCode;
use stuffcloud_core::second_factor::{
    CHALLENGE_TTL_MS, FailureAlert, MAX_CHALLENGE_FAILURES, MAX_CHALLENGES_PER_USER, SecondFactor,
    Standing, alert as alert_after, next_failures, standing,
};
use stuffcloud_core::totp::{Code, Secret, verify};

use crate::auth::{SESSION_KIND, USER_KIND, actor, audit, rotate_in};
use crate::{Database, DbError, Rotation, TokenHash};

/// Audit action of a wrong second factor in the second step of a login (the row's key is the
/// account's internal id). Never sampled: it is the signal "password right, code wrong".
pub const LOGIN_SECOND_FACTOR_FAILED: &str = "login.second_factor_failed";
/// Audit action of a wrong second factor in a step-up.
pub const STEP_UP_SECOND_FACTOR_FAILED: &str = "step_up.second_factor_failed";
/// Audit action of the wrong code that locked the authenticator app.
pub const SECOND_FACTOR_LOCKED: &str = "second_factor.locked";

/// The SHA-256 of a recovery code, the only form in which it is stored.
pub type RecoveryHash = [u8; 32];

/// Mixed into the hash of a recovery code, so the hash of a code is never the hash of anything
/// else stored in this database.
const RECOVERY_DOMAIN: &[u8] = b"stuffcloud recovery code v1\0";

/// The hash under which a recovery code is stored. A fast hash is enough: the code has 80
/// random bits, so no offline guess gets anywhere near it.
#[must_use]
pub fn recovery_hash(code: &RecoveryCode) -> RecoveryHash {
    let mut hasher = Sha256::new();
    hasher.update(RECOVERY_DOMAIN);
    hasher.update(code.as_bytes());
    hasher.finalize().into()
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
}

/// Result of [`Database::begin_totp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enrolment {
    /// The secret is stored as pending (an earlier pending secret is replaced).
    Started,
    /// The account has an active TOTP credential already: switch it off first.
    AlreadyActive,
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
    /// The code is wrong or outside the window.
    WrongCode,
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

/// Result of [`Database::complete_challenge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChallengeOutcome {
    /// The second factor was accepted and the challenge is used up: log this account in.
    Accepted {
        /// The account.
        user_id: i64,
        /// What was accepted.
        used: Used,
    },
    /// The code was wrong and is counted; the challenge stays (unless this was its last try).
    Rejected {
        /// The account.
        user_id: i64,
        /// How it was counted.
        failure: Failure,
    },
    /// A TOTP code of an account whose authenticator app is paused or locked: not checked, not
    /// counted; the challenge stays as it was.
    Blocked {
        /// The account.
        user_id: i64,
        /// Why.
        blocked: Blocked,
    },
    /// There is no such challenge, it expired, ran out of tries, or the account has no second
    /// factor any more.
    Unknown,
}

/// Result of [`Database::step_up`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepUpOutcome {
    /// The session is marked now.
    Granted,
    /// The account has an active second factor and none was given.
    SecondFactorRequired,
    /// The second factor was wrong; counted.
    Rejected(Failure),
    /// A TOTP code of an account whose authenticator app is paused or locked: not checked, not
    /// counted.
    Blocked(Blocked),
    /// The session does not exist any more.
    NoSession,
}

/// Counts the unused recovery codes of an account.
fn remaining_codes(conn: &Connection, user_id: i64) -> Result<usize, DbError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM recovery_codes WHERE user_id = ?1 AND used_at IS NULL",
        [user_id],
        |row| row.get(0),
    )?;
    usize::try_from(count).map_err(|_negative| DbError::Corrupt("negative count"))
}

/// Whether the account has an active TOTP credential.
fn is_active(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM credentials
                        WHERE user_id = ?1 AND kind = 'totp' AND confirmed_at IS NOT NULL)",
        [user_id],
        |row| row.get(0),
    )?)
}

/// Replaces the recovery codes of an account.
fn store_recovery_codes(
    conn: &Connection,
    user_id: i64,
    hashes: &[RecoveryHash],
    now: i64,
) -> Result<(), DbError> {
    let _rows = conn.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [user_id])?;
    for hash in hashes {
        let _rows = conn.execute(
            "INSERT INTO recovery_codes (user_id, code_hash, created_at) VALUES (?1, ?2, ?3)",
            params![user_id, &hash[..], now],
        )?;
    }
    Ok(())
}

/// Ends the sessions of an account except `keep`, with one audit row when any ended.
fn end_other_sessions(
    conn: &Connection,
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
    data: String,
    last_step: Option<i64>,
    failures: u32,
    last_failed_at: Option<i64>,
}

/// The active TOTP credential of an account, `None` when it has none (or only a pending one).
fn load_credential(conn: &Connection, user_id: i64) -> Result<Option<Credential>, DbError> {
    let row: Option<(String, Option<i64>, i64, Option<i64>)> = conn
        .query_row(
            "SELECT data, last_step, failed_attempts, last_failed_at FROM credentials
             WHERE user_id = ?1 AND kind = 'totp' AND confirmed_at IS NOT NULL",
            [user_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    row.map(|(data, last_step, failures, last_failed_at)| {
        Ok(Credential {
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
/// `event` and, when the count reaches the lock, `second_factor.locked`.
fn record_failure(
    tx: &Transaction<'_>,
    user_id: i64,
    credential: &Credential,
    event: &str,
    now: i64,
) -> Result<Failure, DbError> {
    let failures = next_failures(credential.failures);
    let _rows = tx.execute(
        "UPDATE credentials SET failed_attempts = ?1, last_failed_at = ?2
         WHERE user_id = ?3 AND kind = 'totp'",
        params![failures, now, user_id],
    )?;
    let who = actor(user_id);
    let key = user_id.to_string();
    audit(tx, now, Some(&who), event, USER_KIND, &key)?;
    let alert = alert_after(credential.failures, failures);
    if alert == Some(FailureAlert::Locked) {
        audit(tx, now, Some(&who), SECOND_FACTOR_LOCKED, USER_KIND, &key)?;
    }
    Ok(Failure { failures, alert })
}

/// A right second factor: the count of wrong ones starts again.
fn reset_failures(tx: &Transaction<'_>, user_id: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "UPDATE credentials SET failed_attempts = 0, last_failed_at = NULL
         WHERE user_id = ?1 AND kind = 'totp'",
        [user_id],
    )?;
    Ok(())
}

/// Checks a second factor against the credential of an account and uses it up when it is right.
/// A wrong one is counted under the audit action `event`; a TOTP code of an account whose
/// authenticator app is paused or locked is neither checked nor counted, a recovery code is
/// always checked. Must run in a write transaction: the check, the use and the count are one
/// step, and the caller commits after a wrong one too.
fn consume_factor(
    tx: &Transaction<'_>,
    user_id: i64,
    credential: &Credential,
    factor: &SecondFactor,
    event: &str,
    now: i64,
) -> Result<FactorOutcome, DbError> {
    let accepted = match factor {
        SecondFactor::Totp(code) => {
            match standing(
                credential.failures,
                credential.last_failed_at.unwrap_or(0),
                now,
            ) {
                Standing::Open => {}
                Standing::Paused { wait_ms } => {
                    return Ok(FactorOutcome::Blocked(Blocked::Paused { wait_ms }));
                }
                Standing::Locked => return Ok(FactorOutcome::Blocked(Blocked::Locked)),
            }
            let secret = Secret::parse(&credential.data)
                .map_err(|_bad| DbError::Corrupt("a stored TOTP secret is not valid"))?;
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
        SecondFactor::Recovery(code) => {
            let used = tx.execute(
                "UPDATE recovery_codes SET used_at = ?1
                 WHERE user_id = ?2 AND code_hash = ?3 AND used_at IS NULL",
                params![now, user_id, &recovery_hash(code)[..]],
            )?;
            if used == 1 {
                audit(
                    tx,
                    now,
                    Some(&actor(user_id)),
                    "recovery_code.used",
                    USER_KIND,
                    &user_id.to_string(),
                )?;
                Some(Used::RecoveryCode {
                    remaining: remaining_codes(tx, user_id)?,
                })
            } else {
                None
            }
        }
    };
    match accepted {
        Some(used) => {
            reset_failures(tx, user_id)?;
            Ok(FactorOutcome::Accepted(used))
        }
        None => Ok(FactorOutcome::Rejected(record_failure(
            tx, user_id, credential, event, now,
        )?)),
    }
}

/// Deletes the sign-in challenges that have expired at `now`; returns how many.
pub(crate) fn purge_challenges(conn: &Connection, now: i64) -> Result<usize, DbError> {
    Ok(conn.execute(
        "DELETE FROM second_factor_challenges WHERE expires_at <= ?1",
        [now],
    )?)
}

impl Database {
    /// What the account shows about its second factor.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn second_factor_status(&self, user_id: i64) -> Result<SecondFactorStatus, DbError> {
        let conn = self.lock()?;
        let credential: Option<(Option<i64>, i64, Option<i64>)> = conn
            .query_row(
                "SELECT confirmed_at, failed_attempts, last_failed_at FROM credentials
                 WHERE user_id = ?1 AND kind = 'totp'",
                [user_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let (totp, enabled_at, failed_attempts, last_failed_at) = match credential {
            None => (TotpState::Off, None, 0, None),
            Some((None, failures, last)) => (TotpState::Pending, None, failures, last),
            Some((Some(at), failures, last)) => (TotpState::Active, Some(at), failures, last),
        };
        let generated_at: Option<i64> = conn.query_row(
            "SELECT MAX(created_at) FROM recovery_codes WHERE user_id = ?1",
            [user_id],
            |row| row.get(0),
        )?;
        Ok(SecondFactorStatus {
            totp,
            enabled_at,
            recovery_codes_remaining: remaining_codes(&conn, user_id)?,
            recovery_codes_generated_at: generated_at,
            failed_attempts: u32::try_from(failed_attempts)
                .map_err(|_range| DbError::Corrupt("a stored failure count is out of range"))?,
            last_failed_at,
        })
    }

    /// Whether the account has an active second factor (a login needs it).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn has_second_factor(&self, user_id: i64) -> Result<bool, DbError> {
        is_active(&*self.lock()?, user_id)
    }

    /// Stores a new TOTP secret as pending; an earlier pending secret is replaced. An account
    /// with an active credential must switch it off first ([`Enrolment::AlreadyActive`]).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] (also for an unknown account) or [`DbError::Poisoned`].
    pub fn begin_totp(
        &self,
        user_id: i64,
        secret: &Secret,
        now: i64,
    ) -> Result<Enrolment, DbError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if is_active(&tx, user_id)? {
            return Ok(Enrolment::AlreadyActive);
        }
        let _rows = tx.execute(
            "DELETE FROM credentials WHERE user_id = ?1 AND kind = 'totp'",
            [user_id],
        )?;
        let _rows = tx.execute(
            "INSERT INTO credentials (user_id, kind, data, created_at) VALUES (?1, 'totp', ?2, ?3)",
            params![user_id, secret.to_base32(), now],
        )?;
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
    /// recovery codes `hashes` replace any older ones, and every session of the account except
    /// `keep` ends (a stolen session must not outlive the second factor). The code's step is
    /// recorded, so it does not work again as a login code. With a `rotation`, the kept session
    /// gets new tokens in the same transaction (a copy of its old token is as dead as the other
    /// sessions); [`Confirmation::NoSession`] when it is gone, and then nothing changed.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn confirm_totp(
        &self,
        user_id: i64,
        code: &Code,
        hashes: &[RecoveryHash],
        keep: Option<i64>,
        rotation: Option<&Rotation>,
        now: i64,
    ) -> Result<Confirmation, DbError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let pending: Option<String> = tx
            .query_row(
                "SELECT data FROM credentials
                 WHERE user_id = ?1 AND kind = 'totp' AND confirmed_at IS NULL",
                [user_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(data) = pending else {
            return Ok(Confirmation::NothingPending);
        };
        let secret = Secret::parse(&data)
            .map_err(|_bad| DbError::Corrupt("a stored TOTP secret is not valid"))?;
        let Some(step) = verify(&secret, now.div_euclid(1000), *code, None) else {
            return Ok(Confirmation::WrongCode);
        };
        let _rows = tx.execute(
            "UPDATE credentials SET confirmed_at = ?1, last_step = ?2, last_used_at = ?1
             WHERE user_id = ?3 AND kind = 'totp'",
            params![now, step, user_id],
        )?;
        store_recovery_codes(&tx, user_id, hashes, now)?;
        let who = actor(user_id);
        audit(
            &tx,
            now,
            Some(&who),
            "totp.enabled",
            USER_KIND,
            &user_id.to_string(),
        )?;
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
        keep: Option<i64>,
        rotation: Option<&Rotation>,
        now: i64,
    ) -> Result<Disabling, DbError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(was_active) = remove_second_factor(&tx, user_id)? else {
            return Ok(Disabling::NothingToDisable);
        };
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
    /// person lost the app and the recovery codes): like [`Database::disable_totp`], and every
    /// session of the account ends, because nobody knows who holds them. `false` when there was
    /// nothing to remove.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn reset_second_factor(&self, user_id: i64, now: i64) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if remove_second_factor(&tx, user_id)?.is_none() {
            return Ok(false);
        }
        audit(
            &tx,
            now,
            None,
            "totp.reset_by_operator",
            USER_KIND,
            &user_id.to_string(),
        )?;
        let _ended = end_other_sessions(&tx, user_id, None, now)?;
        tx.commit()?;
        Ok(true)
    }

    /// Replaces the recovery codes of an account with an active second factor by `hashes`; the
    /// old ones stop working. `false` when the account has no active second factor.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn regenerate_recovery_codes(
        &self,
        user_id: i64,
        hashes: &[RecoveryHash],
        now: i64,
    ) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !is_active(&tx, user_id)? {
            return Ok(false);
        }
        store_recovery_codes(&tx, user_id, hashes, now)?;
        audit(
            &tx,
            now,
            Some(&actor(user_id)),
            "recovery_codes.regenerated",
            USER_KIND,
            &user_id.to_string(),
        )?;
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
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let _purged = purge_challenges(&tx, now)?;
        let expires_at = now.saturating_add(CHALLENGE_TTL_MS);
        let _rows = tx.execute(
            "INSERT INTO second_factor_challenges (token_hash, user_id, created_at, expires_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![&token_hash[..], user_id, now, expires_at],
        )?;
        let keep = i64::try_from(MAX_CHALLENGES_PER_USER).unwrap_or(i64::MAX);
        let _rows = tx.execute(
            "DELETE FROM second_factor_challenges
             WHERE user_id = ?1 AND id NOT IN (
                 SELECT id FROM second_factor_challenges WHERE user_id = ?1
                 ORDER BY id DESC LIMIT ?2)",
            params![user_id, keep],
        )?;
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
                 WHERE token_hash = ?1 AND expires_at > ?2",
                params![&token_hash[..], now],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The second step of a login: checks `factor` against the challenge of a token hash. A right
    /// factor ends the challenge; a wrong one counts against it, and the
    /// [`MAX_CHALLENGE_FAILURES`]th ends it. The check, the use of a code and the count are one
    /// write transaction.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn complete_challenge(
        &self,
        token_hash: &TokenHash,
        factor: &SecondFactor,
        now: i64,
    ) -> Result<ChallengeOutcome, DbError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row: Option<(i64, i64, i64, u32)> = tx
            .query_row(
                "SELECT id, user_id, expires_at, failures FROM second_factor_challenges
                 WHERE token_hash = ?1",
                [&token_hash[..]],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((id, user_id, expires_at, failures)) = row else {
            return Ok(ChallengeOutcome::Unknown);
        };
        // Expired, or the account switched its second factor off since: nothing to check.
        let credential = if now >= expires_at {
            None
        } else {
            load_credential(&tx, user_id)?
        };
        let outcome = credential
            .map(|credential| {
                consume_factor(
                    &tx,
                    user_id,
                    &credential,
                    factor,
                    LOGIN_SECOND_FACTOR_FAILED,
                    now,
                )
            })
            .transpose()?;
        let result = match outcome {
            Some(FactorOutcome::Accepted(used)) => {
                let _rows =
                    tx.execute("DELETE FROM second_factor_challenges WHERE id = ?1", [id])?;
                ChallengeOutcome::Accepted { user_id, used }
            }
            Some(FactorOutcome::Blocked(blocked)) => ChallengeOutcome::Blocked { user_id, blocked },
            Some(FactorOutcome::Rejected(failure)) => {
                let failures = failures.saturating_add(1);
                if failures >= MAX_CHALLENGE_FAILURES {
                    let _rows =
                        tx.execute("DELETE FROM second_factor_challenges WHERE id = ?1", [id])?;
                } else {
                    let _rows = tx.execute(
                        "UPDATE second_factor_challenges SET failures = ?1 WHERE id = ?2",
                        params![failures, id],
                    )?;
                }
                ChallengeOutcome::Rejected { user_id, failure }
            }
            None => {
                let _rows =
                    tx.execute("DELETE FROM second_factor_challenges WHERE id = ?1", [id])?;
                ChallengeOutcome::Unknown
            }
        };
        tx.commit()?;
        Ok(result)
    }

    /// Marks a session as stepped up at `now` (the password was checked by the caller): an
    /// account with an active second factor must give one too. A right code is used up like at
    /// a login, a wrong one is counted like at a login (the transaction commits the count).
    /// With a `rotation`, the session gets new tokens in the same transaction, so a copy of
    /// its old token never counts as stepped up ([`StepUpOutcome::NoSession`] when the session
    /// is gone, and then nothing changed).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn step_up(
        &self,
        session_id: i64,
        user_id: i64,
        factor: Option<&SecondFactor>,
        rotation: Option<&Rotation>,
        now: i64,
    ) -> Result<StepUpOutcome, DbError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(credential) = load_credential(&tx, user_id)? {
            let Some(factor) = factor else {
                return Ok(StepUpOutcome::SecondFactorRequired);
            };
            match consume_factor(
                &tx,
                user_id,
                &credential,
                factor,
                STEP_UP_SECOND_FACTOR_FAILED,
                now,
            )? {
                FactorOutcome::Accepted(_used) => {}
                FactorOutcome::Rejected(failure) => {
                    // The count and its audit row are the result of this attempt: keep them.
                    tx.commit()?;
                    return Ok(StepUpOutcome::Rejected(failure));
                }
                FactorOutcome::Blocked(blocked) => return Ok(StepUpOutcome::Blocked(blocked)),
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
        Ok(StepUpOutcome::Granted)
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
    let _rows = tx.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [user_id])?;
    let _rows = tx.execute(
        "DELETE FROM second_factor_challenges WHERE user_id = ?1",
        [user_id],
    )?;
    Ok(Some(was_active))
}

#[cfg(test)]
#[path = "second_factor_tests.rs"]
mod tests;
