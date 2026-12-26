//! Passkeys (A-04, SPEC 6, ADR 0031): what is kept of them and every change they cause.
//!
//! The signatures are checked before (`stuffcloud_passkey`), without the database; what a check
//! read may be old by the time it is written, so each write reads the passkey once more in its
//! own transaction: a passkey that was removed meanwhile logs nobody in, and a counter that
//! another request moved past the one of this signature refuses it.
//!
//! - **A passkey switches the second step on** (`second_step_on`): the password alone no longer
//!   logs in, whatever the app address is now. The first second factor of an account comes with
//!   recovery codes; they go with the last one.
//! - **A login with a passkey** needs nothing else. When it answers a password step, it also uses
//!   up that challenge.
//! - **The last way to log in stays**: a passkey is not removed when the account has no password,
//!   no other passkey that can log in now ([`IsUsable`]) and no account at the provider ([`crate::identities`]). The rule is checked in the transaction that
//!   removes, so parallel requests cannot remove two passkeys that each looked like not the last.
//! - Adding or removing a passkey ends the other sessions of the account and gives the one that did
//!   it new tokens, like every change of the second factor.
//! - Every change and every use is a security event with internal ids only.

use std::fmt;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::passkey::{MAX_PASSKEYS_PER_ACCOUNT, PasskeyId, PasskeyName, keeps_a_login};
use stuffcloud_core::session::{SignedInWith, Timeouts, latest_start};
use stuffcloud_core::sign_in_change::SignInChange;

use crate::accounts::has_password;
use crate::admin_accounts::is_disabled;
use crate::auth::{actor, audit, insert_session, rotate_in};
use crate::identities::has_usable_identity;
use crate::second_factor::{
    end_other_sessions, forget_challenges, is_active, refuse_passkey_in, remaining_codes,
    reset_failures, store_recovery_codes,
};
use crate::sign_in_changes::record as record_change;
use crate::store::{Change, Preconditions, WriteContext, etag_for, finish};
use crate::{Database, DbError, NewSession, RecoveryEntry, Rotation, Session, TokenHash};

/// Kind of a passkey in the audit log and in its entity tag.
pub const PASSKEY_KIND: &str = "passkey";

/// Audit action of a signature whose counter did not grow: the authenticator may be cloned.
pub const PASSKEY_COUNTER_REGRESSED: &str = "passkey.counter_regressed";

/// A stored passkey.
#[derive(Clone, PartialEq, Eq)]
pub struct Passkey {
    /// Internal id (in audit rows).
    pub id: i64,
    /// The account.
    pub user_id: i64,
    /// The key of the resource.
    pub public_id: PasskeyId,
    /// What the authenticator calls it.
    pub credential_id: Vec<u8>,
    /// The public key (COSE).
    pub public_key: Vec<u8>,
    /// The user handle it was made with.
    pub user_handle: Vec<u8>,
    /// The relying party it was made for.
    pub rp_id: String,
    /// What the person calls it.
    pub name: String,
    /// The counter of its last signature.
    pub sign_count: u32,
    /// Whether it can be synced.
    pub backup_eligible: bool,
    /// Whether it was synced at its last use.
    pub backed_up: bool,
    /// How its authenticator can be reached.
    pub transports: Vec<String>,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Unix milliseconds of the last rename (or the creation).
    pub updated_at: i64,
    /// Unix milliseconds of the last login or step-up with it.
    pub last_used_at: Option<i64>,
}

/// Leaves the user handle, the key and the credential id out.
impl fmt::Debug for Passkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Passkey")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Passkey {
    /// The opaque value of the strong entity tag: of what a client can write, so a login does not
    /// change it.
    #[must_use]
    pub fn etag(&self) -> String {
        etag_for(PASSKEY_KIND, &self.public_id.to_string(), &self.name)
    }

    fn entity_tag(&self) -> Option<EntityTag> {
        EntityTag::strong(&self.etag()).ok()
    }
}

/// What [`Database::add_passkey`] stores.
#[derive(Clone, PartialEq, Eq)]
pub struct NewPasskey {
    /// The account.
    pub user_id: i64,
    /// A fresh public id.
    pub public_id: PasskeyId,
    /// The credential id.
    pub credential_id: Vec<u8>,
    /// The public key (COSE).
    pub public_key: Vec<u8>,
    /// The user handle of the ceremony.
    pub user_handle: Vec<u8>,
    /// The relying party of the ceremony.
    pub rp_id: String,
    /// The name.
    pub name: PasskeyName,
    /// The counter.
    pub sign_count: u32,
    /// Whether it can be synced.
    pub backup_eligible: bool,
    /// Whether it is synced.
    pub backed_up: bool,
    /// How its authenticator can be reached.
    pub transports: Vec<&'static str>,
}

/// Says whose passkey it is and what it is called.
impl fmt::Debug for NewPasskey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewPasskey")
            .field("user_id", &self.user_id)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Result of [`Database::add_passkey`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasskeyAddition {
    /// Stored; the other sessions of the account ended.
    Added {
        /// The passkey.
        passkey: Box<Passkey>,
        /// Whether the recovery codes were stored: it is the first second factor.
        recovery_codes: bool,
    },
    /// The credential is registered already (for this account or another one).
    Exists,
    /// The account has [`MAX_PASSKEYS_PER_ACCOUNT`] passkeys.
    LimitReached,
    /// The session ended meanwhile; nothing was changed.
    NoSession,
}

/// Result of [`Database::rename_passkey`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasskeyRename {
    /// Written (or would be, in a dry run).
    Written {
        /// `Updated` or `Unchanged`.
        change: Change,
        /// The passkey before.
        previous: Box<Passkey>,
        /// The passkey after.
        current: Box<Passkey>,
    },
    /// The account has no such passkey.
    Unknown,
    /// `If-Match` / `If-None-Match` failed.
    PreconditionFailed,
}

/// Result of [`Database::delete_passkey`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasskeyRemoval {
    /// Removed (or would be, in a dry run).
    Deleted {
        /// The passkey that is gone.
        previous: Box<Passkey>,
    },
    /// The account has no such passkey.
    Unknown,
    /// `If-Match` / `If-None-Match` failed.
    PreconditionFailed,
    /// It is the only way left to log in.
    LastLogin,
    /// A passkey that cannot be used here would keep the second step on, with nothing left to pass it: no
    /// app, no other passkey, no recovery code.
    LastSecondFactor,
    /// The session ended meanwhile; nothing was changed.
    NoSession,
}

/// A checked signature of a passkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasskeyUse {
    /// Internal id of the passkey.
    pub passkey_id: i64,
    /// The account the signature was checked for.
    pub user_id: i64,
    /// The counter of the signature.
    pub sign_count: u32,
    /// Whether the passkey is synced now.
    pub backed_up: bool,
}

/// Result of [`Database::complete_passkey_login`] and [`Database::step_up_with_passkey`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasskeyUseOutcome<T> {
    /// Accepted.
    Accepted(T),
    /// The passkey was removed since it was read, or its account is disabled; nothing was changed.
    Gone,
    /// Another signature with this counter or a later one was accepted since; recorded.
    CounterRegressed,
    /// The password step this login belongs to is over (used, expired, or ended by a change of the
    /// password); nothing was changed.
    ChallengeOver,
    /// The session of the step-up ended; nothing was changed.
    NoSession,
}

/// Whether a stored passkey can log in now: it was made for the current app address and its
/// signatures can be checked. The caller knows both, this crate neither.
pub type IsUsable<'a> = &'a dyn Fn(&Passkey) -> bool;

/// The columns of a passkey, in the order [`passkey_from`] reads them.
const COLUMNS: &str = "id, user_id, public_id, credential_id, public_key, user_handle, rp_id, name,
    sign_count, backup_eligible, backed_up, transports, created_at, updated_at, last_used_at";

/// The passkey of a row; `None` for a public id that is no id (the file was edited by hand).
fn passkey_from(row: &Row<'_>) -> rusqlite::Result<Option<Passkey>> {
    let public_id: String = row.get(2)?;
    let transports: String = row.get(11)?;
    let Some(public_id) = PasskeyId::parse(&public_id) else {
        return Ok(None);
    };
    Ok(Some(Passkey {
        id: row.get(0)?,
        user_id: row.get(1)?,
        public_id,
        credential_id: row.get(3)?,
        public_key: row.get(4)?,
        user_handle: row.get(5)?,
        rp_id: row.get(6)?,
        name: row.get(7)?,
        sign_count: row.get(8)?,
        backup_eligible: row.get(9)?,
        backed_up: row.get(10)?,
        transports: transports.split_whitespace().map(str::to_owned).collect(),
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
        last_used_at: row.get(14)?,
    }))
}

/// The passkeys a condition selects, oldest first.
pub(crate) fn select(
    conn: &Connection,
    condition: &str,
    values: impl rusqlite::Params,
) -> Result<Vec<Passkey>, DbError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM passkeys WHERE {condition} ORDER BY id"
    ))?;
    let rows = statement
        .query_map(values, passkey_from)?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|passkey| passkey.ok_or(DbError::Corrupt("a stored passkey id is not valid")))
        .collect()
}

/// One passkey of an account.
fn find(conn: &Connection, user_id: i64, id: PasskeyId) -> Result<Option<Passkey>, DbError> {
    Ok(select(
        conn,
        "user_id = ?1 AND public_id = ?2",
        params![user_id, id.to_string()],
    )?
    .pop())
}

/// How many passkeys an account has.
pub(crate) fn count_passkeys(conn: &Connection, user_id: i64) -> Result<usize, DbError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM passkeys WHERE user_id = ?1",
        [user_id],
        |row| row.get(0),
    )?;
    Ok(usize::try_from(count).unwrap_or(usize::MAX))
}

/// Whether an account has a passkey that can log in now, other than the one with the internal id
/// `except`.
pub(crate) fn has_usable_passkey(
    conn: &Connection,
    user_id: i64,
    is_usable: IsUsable<'_>,
    except: Option<i64>,
) -> Result<bool, DbError> {
    let stored = select(
        conn,
        "user_id = ?1 AND id IS NOT ?2",
        params![user_id, except],
    )?;
    Ok(stored.iter().any(is_usable))
}

/// Whether a login with the password needs a second step: the account has an active authenticator
/// app or a passkey. A passkey counts whether it can log in or not: a change of the app address
/// must not quietly take the second step off an account (its recovery codes still work).
pub(crate) fn second_step_on(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(is_active(conn, user_id)? || count_passkeys(conn, user_id)? > 0)
}

/// Whether a login with the password would ask for a second step that nothing can pass: the step is on
/// ([`second_step_on`]), and there is no app, no usable passkey and no recovery code left.
pub(crate) fn second_step_is_stuck(
    conn: &Connection,
    user_id: i64,
    is_usable: IsUsable<'_>,
) -> Result<bool, DbError> {
    Ok(second_step_on(conn, user_id)?
        && !is_active(conn, user_id)?
        && !has_usable_passkey(conn, user_id, is_usable, None)?
        && remaining_codes(conn, user_id)? == 0)
}

/// Removes every passkey of an account for the operator; returns how many.
pub(crate) fn remove_all(tx: &Transaction<'_>, user_id: i64) -> Result<usize, DbError> {
    Ok(tx.execute("DELETE FROM passkeys WHERE user_id = ?1", [user_id])?)
}

/// Writes the use of a passkey: its counter, its backup state and the time. The row is read again
/// inside the transaction, see the module documentation. A regressed counter is recorded; the
/// caller commits that.
fn record_use(
    tx: &Transaction<'_>,
    used: &PasskeyUse,
    event: &str,
    now: i64,
) -> Result<PasskeyUseOutcome<()>, DbError> {
    let stored: Option<u32> = tx
        .query_row(
            "SELECT sign_count FROM passkeys WHERE id = ?1 AND user_id = ?2",
            params![used.passkey_id, used.user_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(stored) = stored else {
        return Ok(PasskeyUseOutcome::Gone);
    };
    let who = actor(used.user_id);
    let key = used.passkey_id.to_string();
    if stored != 0 && used.sign_count <= stored {
        audit(
            tx,
            now,
            Some(&who),
            PASSKEY_COUNTER_REGRESSED,
            PASSKEY_KIND,
            &key,
        )?;
        return Ok(PasskeyUseOutcome::CounterRegressed);
    }
    let _rows = tx.execute(
        "UPDATE passkeys SET sign_count = ?1, backed_up = ?2, last_used_at = ?3 WHERE id = ?4",
        params![used.sign_count, used.backed_up, now, used.passkey_id],
    )?;
    // The strongest factor the account has was right: the wrong codes in a row are over.
    reset_failures(tx, used.user_id)?;
    audit(tx, now, Some(&who), event, PASSKEY_KIND, &key)?;
    Ok(PasskeyUseOutcome::Accepted(()))
}

impl Database {
    /// The passkeys of an account, oldest first.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn passkeys(&self, user_id: i64) -> Result<Vec<Passkey>, DbError> {
        select(&*self.lock()?, "user_id = ?1", [user_id])
    }

    /// One passkey of an account.
    ///
    /// # Errors
    ///
    /// As [`Database::passkeys`].
    pub fn passkey(&self, user_id: i64, id: PasskeyId) -> Result<Option<Passkey>, DbError> {
        find(&*self.lock()?, user_id, id)
    }

    /// The passkey a credential id belongs to, of whichever account: how a login without a name
    /// finds it.
    ///
    /// # Errors
    ///
    /// As [`Database::passkeys`].
    pub fn passkey_by_credential(&self, credential_id: &[u8]) -> Result<Option<Passkey>, DbError> {
        Ok(select(&*self.lock()?, "credential_id = ?1", [credential_id])?.pop())
    }

    /// Stores a passkey for the session `session_id`, which started the ceremony after a fresh
    /// step-up. Every other session of the account ends and this one gets new tokens. When it is
    /// the first second factor of the account, `recovery` is stored too.
    ///
    /// # Errors
    ///
    /// [`DbError::CredentialEnded`], [`DbError::Sqlite`] (also for an unknown account),
    /// [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn add_passkey(
        &self,
        new: &NewPasskey,
        recovery: &[RecoveryEntry],
        session_id: i64,
        rotation: &Rotation,
        now: i64,
    ) -> Result<PasskeyAddition, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if !select(&tx, "credential_id = ?1", [&new.credential_id])?.is_empty() {
            return Ok(PasskeyAddition::Exists);
        }
        if count_passkeys(&tx, new.user_id)? >= MAX_PASSKEYS_PER_ACCOUNT {
            return Ok(PasskeyAddition::LimitReached);
        }
        let first = !second_step_on(&tx, new.user_id)?;
        let _rows = tx.execute(
            "INSERT INTO passkeys (user_id, public_id, credential_id, public_key, user_handle,
                 rp_id, name, sign_count, backup_eligible, backed_up, transports, created_at,
                 updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
            params![
                new.user_id,
                new.public_id.to_string(),
                new.credential_id,
                new.public_key,
                new.user_handle,
                new.rp_id,
                new.name.as_str(),
                new.sign_count,
                new.backup_eligible,
                new.backed_up,
                new.transports.join(" "),
                now
            ],
        )?;
        let id = tx.last_insert_rowid();
        audit(
            &tx,
            now,
            Some(&actor(new.user_id)),
            "passkey.added",
            PASSKEY_KIND,
            &id.to_string(),
        )?;
        record_change(&tx, new.user_id, SignInChange::PasskeyAdded, now)?;
        if first {
            store_recovery_codes(&tx, new.user_id, recovery, now)?;
        }
        let _ended = end_other_sessions(&tx, new.user_id, Some(session_id), now)?;
        if !rotate_in(&tx, session_id, rotation, now)? {
            return Ok(PasskeyAddition::NoSession);
        }
        let passkey = find(&tx, new.user_id, new.public_id)?
            .ok_or(DbError::Corrupt("a passkey is gone after it was stored"))?;
        tx.commit()?;
        Ok(PasskeyAddition::Added {
            passkey: Box::new(passkey),
            recovery_codes: first,
        })
    }

    /// Renames a passkey.
    ///
    /// # Errors
    ///
    /// [`DbError::CredentialEnded`], [`DbError::Sqlite`], [`DbError::Corrupt`] or
    /// [`DbError::Poisoned`].
    pub fn rename_passkey(
        &self,
        user_id: i64,
        id: PasskeyId,
        name: &PasskeyName,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<PasskeyRename, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(previous) = find(&tx, user_id, id)? else {
            return Ok(PasskeyRename::Unknown);
        };
        if !preconditions.allow(previous.entity_tag().as_ref()) {
            return Ok(PasskeyRename::PreconditionFailed);
        }
        if previous.name == name.as_str() {
            return Ok(PasskeyRename::Written {
                change: Change::Unchanged,
                current: Box::new(previous.clone()),
                previous: Box::new(previous),
            });
        }
        let _rows = tx.execute(
            "UPDATE passkeys SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![name.as_str(), ctx.now, previous.id],
        )?;
        audit(
            &tx,
            ctx.now,
            ctx.actor.as_deref(),
            "passkey.renamed",
            PASSKEY_KIND,
            &previous.id.to_string(),
        )?;
        finish(tx, ctx.dry_run)?;
        let current = Passkey {
            name: name.as_str().to_owned(),
            updated_at: ctx.now,
            ..previous.clone()
        };
        Ok(PasskeyRename::Written {
            change: Change::Updated,
            previous: Box::new(previous),
            current: Box::new(current),
        })
    }

    /// Removes a passkey, unless it is the last way to log in: the account has no password, no
    /// other passkey that `is_usable` and no identity of the provider in the settings. Every session of the account ends except
    /// `keep`, which gets new tokens; the open password steps end too, and with the last second
    /// factor the recovery codes go.
    ///
    /// # Errors
    ///
    /// [`DbError::CredentialEnded`], [`DbError::Sqlite`], [`DbError::Corrupt`] or
    /// [`DbError::Poisoned`].
    pub fn delete_passkey(
        &self,
        user_id: i64,
        id: PasskeyId,
        is_usable: IsUsable<'_>,
        preconditions: &Preconditions,
        keep: Option<(i64, Rotation)>,
        ctx: &WriteContext,
    ) -> Result<PasskeyRemoval, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(previous) = find(&tx, user_id, id)? else {
            return Ok(PasskeyRemoval::Unknown);
        };
        if !preconditions.allow(previous.entity_tag().as_ref()) {
            return Ok(PasskeyRemoval::PreconditionFailed);
        }
        let others = has_usable_passkey(&tx, user_id, is_usable, Some(previous.id))?;
        // A disabled account keeps its password for the day it is enabled again.
        if !keeps_a_login(
            has_password(&tx, user_id)?,
            others,
            has_usable_identity(&tx, user_id, None)?,
        ) {
            return Ok(PasskeyRemoval::LastLogin);
        }
        let _rows = tx.execute("DELETE FROM passkeys WHERE id = ?1", [previous.id])?;
        // One that is of no use here can always go: it may be what keeps the step on.
        if is_usable(&previous) && second_step_is_stuck(&tx, user_id, is_usable)? {
            return Ok(PasskeyRemoval::LastSecondFactor);
        }
        audit(
            &tx,
            ctx.now,
            ctx.actor.as_deref(),
            "passkey.removed",
            PASSKEY_KIND,
            &previous.id.to_string(),
        )?;
        record_change(&tx, user_id, SignInChange::PasskeyRemoved, ctx.now)?;
        if !second_step_on(&tx, user_id)? {
            let _rows = tx.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [user_id])?;
        }
        let _ended = forget_challenges(&tx, user_id)?;
        let _ended = end_other_sessions(&tx, user_id, keep.map(|(session, _)| session), ctx.now)?;
        if let Some((session, rotation)) = keep
            && !rotate_in(&tx, session, &rotation, ctx.now)?
        {
            return Ok(PasskeyRemoval::NoSession);
        }
        finish(tx, ctx.dry_run)?;
        Ok(PasskeyRemoval::Deleted {
            previous: Box::new(previous),
        })
    }

    /// Starts the session `new` for a checked signature. `challenge` is the password step the
    /// passkey completes, if it was started for one: it has to be open still, and a right passkey uses
    /// it up. A counter that went back is a failure of it, with the row of a refused second step in
    /// the same transaction (ADR 0041).
    /// The passkey of a disabled account is answered like one that was removed
    /// ([`PasskeyUseOutcome::Gone`]): it stays, but it logs nobody in.
    ///
    /// # Errors
    ///
    /// As [`Database::create_session`].
    pub fn complete_passkey_login(
        &self,
        used: &PasskeyUse,
        challenge: Option<&TokenHash>,
        new: &NewSession,
        timeouts: &Timeouts,
        now: i64,
    ) -> Result<PasskeyUseOutcome<Session>, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if is_disabled(&tx, used.user_id)? {
            return Ok(PasskeyUseOutcome::Gone);
        }
        let outcome = match record_use(&tx, used, "passkey.login", now)? {
            PasskeyUseOutcome::Accepted(()) => {
                if let Some(challenge) = challenge {
                    let ended = tx.execute(
                        "DELETE FROM second_factor_challenges
                         WHERE token_hash = ?1 AND user_id = ?2 AND expires_at > ?3
                           AND created_at <= ?4",
                        params![&challenge[..], used.user_id, now, latest_start(now)],
                    )?;
                    if ended == 0 {
                        return Ok(PasskeyUseOutcome::ChallengeOver);
                    }
                }
                PasskeyUseOutcome::Accepted(insert_session(
                    &tx,
                    new,
                    SignedInWith::Passkey,
                    timeouts,
                    now,
                )?)
            }
            PasskeyUseOutcome::CounterRegressed => {
                if let Some(challenge) = challenge
                    && !refuse_passkey_in(&tx, used.user_id, challenge, now)?
                {
                    return Ok(PasskeyUseOutcome::ChallengeOver);
                }
                PasskeyUseOutcome::CounterRegressed
            }
            _ => return Ok(PasskeyUseOutcome::Gone),
        };
        tx.commit()?;
        Ok(outcome)
    }

    /// Marks a session as stepped up at `now` for a checked signature of a passkey of its account
    /// and gives it new tokens.
    ///
    /// # Errors
    ///
    /// [`DbError::CredentialEnded`], [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn step_up_with_passkey(
        &self,
        session_id: i64,
        used: &PasskeyUse,
        rotation: &Rotation,
        now: i64,
    ) -> Result<PasskeyUseOutcome<()>, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let outcome = record_use(&tx, used, "passkey.step_up", now)?;
        if outcome == PasskeyUseOutcome::Accepted(()) {
            let marked = tx.execute(
                "UPDATE sessions SET stepped_up_at = ?1 WHERE id = ?2 AND user_id = ?3",
                params![now, session_id, used.user_id],
            )?;
            if marked != 1 || !rotate_in(&tx, session_id, rotation, now)? {
                return Ok(PasskeyUseOutcome::NoSession);
            }
        }
        tx.commit()?;
        Ok(outcome)
    }
}

#[cfg(test)]
#[path = "passkeys_tests.rs"]
mod tests;
