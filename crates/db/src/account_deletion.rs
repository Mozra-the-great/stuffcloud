//! Deleting the account of a person (A-11, ADR 0045), by its owner, by an admin or on the host.
//!
//! - **One transaction takes everything**: the sessions, the tokens with what they made, the invitations and
//!   reset links, the sites, and with the row of the account whatever refers to it. A package that stores something of
//!   an account in a table refers to `users` with `ON DELETE CASCADE`, or deletes it in `erase`; what lies
//!   outside the database (files) is written down there to be removed. [`crate::account_data::TABLES`] and
//!   its tests see to it.
//! - **The rows of the audit log stay as they are.** They hold the number of the account and no name, and
//!   the row that led from the number to a person is gone. A number is never given out twice.
//! - **The last usable admin stays** (ADR 0033), whoever asks, and an admin deletes the own account as its owner,
//!   not as an admin.
//! - **The file is cleaned afterwards** ([`Database::remove_traces`]): the write-ahead log still has the old
//!   pages when the transaction is over. `instance_state` counts the deletions, so a crash loses none.

use rusqlite::{Connection, Transaction, params};
use stuffcloud_core::account::{Identifier, Login};
use stuffcloud_core::admin_account::takes_the_last_admin;
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::session::{Role, UserKind};

use crate::accounts::{INVITATION_KIND, read_record};
use crate::admin_accounts::{another_usable_admin, close, live_links, read_details};
use crate::auth::{USER_KIND, audit};
use crate::sites::delete_sites_of;
use crate::store::{Preconditions, WriteContext, finish};
use crate::tokens::service_accounts_to_check;
use crate::{AccountDetails, ApiToken, Database, DbError, Ended};

/// Audit action of the sessions that end with their account.
const SESSIONS_ENDED: &str = "session.ended_by_deletion";
/// Audit action of a deleted account, the same as for a service account.
const DELETED: &str = "user.deleted";
/// The deletions so far, in `instance_state`.
const TRACES_WRITTEN: &str = "deletions_written";
/// Those whose traces are out of the file.
const TRACES_REMOVED: &str = "deletions_removed";

/// What went with an account (or would).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedPerson {
    /// The account as it was.
    pub account: AccountDetails,
    /// The ways in that ended.
    pub ended: Ended,
    /// The live tokens counted in it.
    pub revoked: Vec<ApiToken>,
    /// Its passkeys.
    pub passkeys: u64,
    /// Whether it had an authenticator app, also one that waited for its first code.
    pub authenticator_app: bool,
    /// Its recovery codes, used or not.
    pub recovery_codes: u64,
    /// Its links to identity providers.
    pub identities: u64,
    /// The recorded changes to its ways to log in.
    pub sign_in_changes: u64,
    /// Its sites. The names it chose are held without an owner now, so nobody gets them for a while.
    pub sites: u64,
    /// When it was an admin: the service accounts to look at. They stay, also those it made.
    pub service_accounts_to_check: Vec<String>,
}

/// Result of a deletion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonDeletion {
    /// The account is gone (or would be, in a dry run).
    Deleted(Box<DeletedPerson>),
    /// No account has this login name.
    NotFound,
    /// The account is a service account.
    ServiceAccount,
    /// A precondition failed; nothing was deleted.
    PreconditionFailed,
    /// It is the last usable admin; nothing was deleted.
    LastAdmin,
    /// It is the account that sends the request, as an admin; nothing was deleted.
    OwnAccount,
}

fn count(conn: &Connection, sql: &str, user_id: i64) -> Result<u64, DbError> {
    let rows: i64 = conn.query_row(sql, [user_id], |row| row.get(0))?;
    u64::try_from(rows).map_err(|_| DbError::Corrupt("negative count"))
}

/// Deletes the invitations for the address of the account, whoever made them: nobody can accept one while the
/// account has the address, and afterwards it would keep the address and let its reader in again.
fn revoke_invitations_for(
    tx: &Transaction<'_>,
    email: &str,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    let ids: Vec<i64> = tx
        .prepare("SELECT id FROM invitations WHERE email = ?1 ORDER BY id")?
        .query_map([email], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for id in ids {
        let _rows = tx.execute("DELETE FROM invitations WHERE id = ?1", [id])?;
        audit(
            tx,
            ctx.now,
            ctx.actor.as_deref(),
            "invitation.revoked",
            INVITATION_KIND,
            &id.to_string(),
        )?;
    }
    Ok(())
}

/// Deletes the account and all that belongs to it.
fn erase(
    tx: &Transaction<'_>,
    account: AccountDetails,
    ctx: &WriteContext,
) -> Result<DeletedPerson, DbError> {
    let user_id = account.user.id;
    let actor = ctx.actor.as_deref();
    let passkeys = count(
        tx,
        "SELECT COUNT(*) FROM passkeys WHERE user_id = ?1",
        user_id,
    )?;
    let authenticators = count(
        tx,
        "SELECT COUNT(*) FROM credentials WHERE user_id = ?1 AND kind = 'totp'",
        user_id,
    )?;
    let recovery_codes = count(
        tx,
        "SELECT COUNT(*) FROM recovery_codes WHERE user_id = ?1",
        user_id,
    )?;
    let identities = count(
        tx,
        "SELECT COUNT(*) FROM oidc_identities WHERE user_id = ?1",
        user_id,
    )?;
    let sign_in_changes = count(
        tx,
        "SELECT COUNT(*) FROM sign_in_changes WHERE user_id = ?1",
        user_id,
    )?;
    let sites = count(
        tx,
        "SELECT COUNT(*) FROM sites WHERE owner_id = ?1",
        user_id,
    )?;
    let (invitations, reset_links) = live_links(tx, ctx.now)?;
    let (sessions, revoked) = close(tx, user_id, actor, SESSIONS_ENDED, ctx.now)?;
    if let Some(email) = &account.email {
        revoke_invitations_for(tx, email, ctx)?;
    }
    delete_sites_of(tx, user_id, ctx)?;
    let (invitations_left, reset_links_left) = live_links(tx, ctx.now)?;
    // Whatever else refers to the account goes with this row.
    let _rows = tx.execute("DELETE FROM users WHERE id = ?1", [user_id])?;
    audit(tx, ctx.now, actor, DELETED, USER_KIND, &user_id.to_string())?;
    let _rows = tx.execute(
        "INSERT INTO instance_state (name, value) VALUES (?1, '1')
         ON CONFLICT (name) DO UPDATE SET value = CAST(value AS INTEGER) + 1",
        [TRACES_WRITTEN],
    )?;
    let service_accounts_to_check = if account.user.role == Role::Admin {
        service_accounts_to_check(tx, ctx.now)?
    } else {
        Vec::new()
    };
    Ok(DeletedPerson {
        ended: Ended {
            sessions,
            tokens: revoked.len(),
            invitations: invitations.saturating_sub(invitations_left),
            reset_links: reset_links.saturating_sub(reset_links_left),
        },
        account,
        revoked,
        passkeys,
        authenticator_app: authenticators > 0,
        recovery_codes,
        identities,
        sign_in_changes,
        sites,
        service_accounts_to_check,
    })
}

/// Deletes the account unless it is the last usable admin.
fn delete(
    tx: Transaction<'_>,
    account: AccountDetails,
    ctx: &WriteContext,
) -> Result<PersonDeletion, DbError> {
    if takes_the_last_admin(
        account.is_usable_admin(),
        false,
        another_usable_admin(&tx, account.user.id)?,
    ) {
        return Ok(PersonDeletion::LastAdmin);
    }
    let deleted = erase(&tx, account, ctx)?;
    finish(tx, ctx.dry_run)?;
    Ok(PersonDeletion::Deleted(Box::new(deleted)))
}

/// How many deletions there were, and whether some of them may still have traces in the file.
fn traces(conn: &Connection) -> Result<(i64, bool), DbError> {
    let number = |name: &str| -> Result<i64, DbError> {
        Ok(conn.query_row(
            "SELECT COALESCE((SELECT CAST(value AS INTEGER) FROM instance_state WHERE name = ?1), 0)",
            [name],
            |row| row.get(0),
        )?)
    };
    let written = number(TRACES_WRITTEN)?;
    Ok((written, written > number(TRACES_REMOVED)?))
}

impl Database {
    /// Deletes the account of a person for an admin or the operator. `own_id` is the account that sends
    /// the request (`None` for the operator): it deletes itself with [`Database::delete_own_account`].
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`], [`DbError::Poisoned`], and what [`crate::caller`] refuses.
    pub fn delete_person(
        &self,
        login: &Login,
        own_id: Option<i64>,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<PersonDeletion, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(record) = read_record(&tx, &Identifier::Login(login.clone()))? else {
            return Ok(PersonDeletion::NotFound);
        };
        if record.user.kind != UserKind::Person {
            return Ok(PersonDeletion::ServiceAccount);
        }
        let account = read_details(&tx, record.user.id)?;
        let tag = EntityTag::strong(&account.etag()).ok();
        if !preconditions.allow(tag.as_ref()) {
            return Ok(PersonDeletion::PreconditionFailed);
        }
        if own_id == Some(account.user.id) {
            return Ok(PersonDeletion::OwnAccount);
        }
        delete(tx, account, ctx)
    }

    /// Deletes the account of the person who asks.
    ///
    /// # Errors
    ///
    /// As [`Database::delete_person`], and [`DbError::UnknownUser`].
    pub fn delete_own_account(
        &self,
        user_id: i64,
        ctx: &WriteContext,
    ) -> Result<PersonDeletion, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let account = read_details(&tx, user_id)?;
        if account.user.kind != UserKind::Person {
            return Ok(PersonDeletion::ServiceAccount);
        }
        delete(tx, account, ctx)
    }

    /// Removes what deleted accounts left in the file: rebuilds the database without its free space and
    /// empties the write-ahead log. Does nothing when nothing was deleted since. Returns whether some may still
    /// be there, because another process reads the database; the next call tries again.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] (for example when the disk is full or another process writes for longer
    /// than [`crate::BUSY_TIMEOUT`]) or [`DbError::Poisoned`]. The data is intact and the clean-up is
    /// still to do.
    pub fn remove_traces(&self) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let (written, left) = traces(&conn)?;
        if !left {
            return Ok(false);
        }
        if self.rebuild(&mut conn)? {
            return Ok(true);
        }
        // Counted, not set to "clean": another process may have deleted an account meanwhile.
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute(
            "INSERT INTO instance_state (name, value) VALUES (?1, CAST(?2 AS TEXT))
             ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            params![TRACES_REMOVED, written],
        )?;
        let (_written, left) = traces(&tx)?;
        tx.commit()?;
        Ok(left)
    }
}

#[cfg(test)]
#[path = "account_deletion_tests.rs"]
mod tests;
