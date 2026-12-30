//! Deleting the account of a person (A-11, ADR 0045), by its owner, by an admin or on the host.
//!
//! - **One transaction takes everything**: the sessions, the tokens with what they made, the invitations and
//!   reset links, the sites, and with the row of the account whatever refers to it. A package that stores something of
//!   an account in a table refers to `users` with `ON DELETE CASCADE`, or deletes it in `erase`; what lies
//!   outside the database (files) is written down there to be removed. [`crate::account_data::TABLES`] and
//!   its tests see to it.
//! - **No file is left behind** (#527): while nobody deletes files, because hosting is switched off, an account that has any
//!   stays ([`SiteFiles`]). What the deletion writes down for removal is what is looked at, in the same transaction, so
//!   the two cannot disagree.
//! - **The rows of the audit log stay as they are.** They hold the number of the account and no name, and
//!   the row that led from the number to a person is gone. A number is never given out twice.
//! - **The last usable admin stays** (ADR 0033), whoever asks, and an admin deletes the own account as its owner,
//!   not as an admin.
//! - **The file is cleaned afterwards** ([`Database::remove_traces`]): the write-ahead log still has the old
//!   pages when the transaction is over. `instance_state` counts the deletions, so a crash loses none. The names of its
//!   sites outlive the account until their files are gone, or their hold is over; they are counted when they go. Everybody
//!   waits while the file is rebuilt, so that happens at most once in [`REBUILD_PAUSE_MS`].

use rusqlite::{Connection, Transaction, params};
use stuffcloud_core::account::{Identifier, Login};
use stuffcloud_core::admin_account::takes_the_last_admin;
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::session::{HOUR_MS, Role, UserKind};

use crate::account_data::identities;
use crate::accounts::{INVITATION_KIND, read_record};
use crate::admin_accounts::{another_usable_admin, close, live_links, read_details};
use crate::auth::{USER_KIND, audit};
use crate::routes::answers_for_routes;
use crate::sign_in_changes::service_token_untold;
use crate::sites::{delete_sites_of, files_wait_of, names_held_for};
use crate::store::{Preconditions, WriteContext, finish};
use crate::tokens::service_accounts_to_check;
use crate::totp_secrets::empty_log;
use crate::{AccountDetails, ApiToken, Database, DbError, Ended, LinkedIdentity};

/// Audit action of the sessions that end with their account.
const SESSIONS_ENDED: &str = "session.ended_by_deletion";
/// Audit action of a deleted account, the same as for a service account.
const DELETED: &str = "user.deleted";
/// The deletions so far that left traces ([`count_traces`]), in `instance_state`.
pub(crate) const TRACES_WRITTEN: &str = "deletions_written";
/// Those the file was rebuilt after. Their traces are gone once the write-ahead log is emptied.
const TRACES_REBUILT: &str = "deletions_rebuilt";
/// Those whose traces are out of the file.
const TRACES_REMOVED: &str = "deletions_removed";
/// When the last rebuild began (Unix milliseconds). It is written before, so a process that does not
/// survive the rebuild does not start with the next one.
const REBUILD_BEGUN: &str = "deletions_rebuild_begun";

/// The shortest time from one rebuild of the file to the next.
pub const REBUILD_PAUSE_MS: i64 = HOUR_MS;

/// What becomes of the files that a deletion writes down to be removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteFiles {
    /// Hosting is on: the app deletes them, at once or as soon as the storage can be used.
    Go,
    /// Hosting is switched off: nobody deletes them, so no account goes that would leave any.
    Stay,
}

/// What deleted accounts have left in the database file ([`Database::remove_traces`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Traces {
    /// Nothing.
    Gone,
    /// Something, for at most [`REBUILD_PAUSE_MS`]: the file was rebuilt a short time ago.
    Waiting,
    /// Something, until another process stops reading the database: it keeps the write-ahead log.
    Held,
}

/// What went with an account (or would).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedPerson {
    /// The account as it was.
    pub account: AccountDetails,
    /// The ways in that ended, without [`DeletedPerson::invitations_for_address`].
    pub ended: Ended,
    /// The pending invitations of others for the address of the account. Nobody confirmed the address, so this
    /// number is not for the owner of the account: it would say whether somebody invited the address.
    pub invitations_for_address: usize,
    /// The live tokens counted in it.
    pub revoked: Vec<ApiToken>,
    /// Its passkeys.
    pub passkeys: u64,
    /// Whether it had an authenticator app, also one that waited for its first code.
    pub authenticator_app: bool,
    /// Its recovery codes, used or not.
    pub recovery_codes: u64,
    /// Its links to identity providers.
    pub identities: Vec<LinkedIdentity>,
    /// The recorded changes to its ways to log in.
    pub sign_in_changes: u64,
    /// Its sites.
    pub sites: u64,
    /// The names it chose for sites, also for those it deleted before. They are held without an owner now, so
    /// nobody gets them for a while.
    pub held_names: usize,
    /// When it was an admin: the service accounts to look at. They stay, also those it made.
    pub service_accounts_to_check: Vec<String>,
    /// Whether a mail about a token of a service account had not been sent yet. It went with the account, and the
    /// token stays.
    pub service_token_untold: bool,
}

impl DeletedPerson {
    /// Whether somebody should look at the service accounts: what is left there may be the work of an intruder,
    /// and the owner of the account cannot see it any more.
    #[must_use]
    pub const fn leaves_service_accounts(&self) -> bool {
        self.service_token_untold || !self.service_accounts_to_check.is_empty()
    }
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
    /// It has files of sites and nobody would delete them ([`SiteFiles::Stay`]); nothing was deleted.
    FilesRemain,
}

fn count(conn: &Connection, sql: &str, user_id: i64) -> Result<u64, DbError> {
    let rows: i64 = conn.query_row(sql, [user_id], |row| row.get(0))?;
    u64::try_from(rows).map_err(|_| DbError::Corrupt("negative count"))
}

/// Deletes the invitations for the address of the account, whoever made them: nobody can accept one while the
/// account has the address, and afterwards it would keep the address and let its reader in again. The address may be
/// somebody else's; why their invitation goes all the same is in the addendum of ADR 0045.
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

/// Notes that this transaction leaves something of a deleted account in the free space of the file, for
/// [`Database::remove_traces`]. The deletion of the account does, and later each row about it that had to outlive it: the
/// name of a site whose files were still there, or a name that was held.
pub(crate) fn count_traces(tx: &Transaction<'_>) -> Result<(), DbError> {
    let _rows = tx.execute(
        "INSERT INTO instance_state (name, value) VALUES (?1, '1')
         ON CONFLICT (name) DO UPDATE SET value = CAST(value AS INTEGER) + 1",
        [TRACES_WRITTEN],
    )?;
    Ok(())
}

/// Deletes the account and all that belongs to it. `None`: it would leave files behind; the transaction has to be given up.
fn erase(
    tx: &Transaction<'_>,
    account: AccountDetails,
    files: SiteFiles,
    ctx: &WriteContext,
) -> Result<Option<DeletedPerson>, DbError> {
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
    let identities = identities(tx, user_id)?;
    let sign_in_changes = count(
        tx,
        "SELECT COUNT(*) FROM sign_in_changes WHERE user_id = ?1",
        user_id,
    )?;
    let service_token_untold = service_token_untold(tx, user_id)?;
    let sites = count(
        tx,
        "SELECT COUNT(*) FROM sites WHERE owner_id = ?1",
        user_id,
    )?;
    let (invitations, reset_links) = live_links(tx, ctx.now)?;
    let (sessions, revoked) = close(tx, user_id, actor, SESSIONS_ENDED, ctx.now)?;
    let (invitations_of_others, _links) = live_links(tx, ctx.now)?;
    if let Some(email) = &account.email {
        revoke_invitations_for(tx, email, ctx)?;
    }
    let held_before = names_held_for(tx, user_id, ctx.now)?.len();
    let held_now = delete_sites_of(tx, user_id, ctx)?;
    if files == SiteFiles::Stay && files_wait_of(tx, user_id)? {
        return Ok(None);
    }
    let (invitations_left, reset_links_left) = live_links(tx, ctx.now)?;
    // Whatever else refers to the account goes with this row.
    let _rows = tx.execute("DELETE FROM users WHERE id = ?1", [user_id])?;
    audit(tx, ctx.now, actor, DELETED, USER_KIND, &user_id.to_string())?;
    count_traces(tx)?;
    let service_accounts_to_check = if account.user.role == Role::Admin {
        service_accounts_to_check(tx, ctx.now)?
    } else {
        Vec::new()
    };
    Ok(Some(DeletedPerson {
        ended: Ended {
            sessions,
            tokens: revoked.len(),
            invitations: invitations.saturating_sub(invitations_of_others),
            reset_links: reset_links.saturating_sub(reset_links_left),
        },
        invitations_for_address: invitations_of_others.saturating_sub(invitations_left),
        account,
        revoked,
        passkeys,
        authenticator_app: authenticators > 0,
        recovery_codes,
        identities,
        sign_in_changes,
        sites,
        held_names: held_before.saturating_add(held_now),
        service_accounts_to_check,
        service_token_untold,
    }))
}

/// Deletes the account unless it is the last usable admin or would leave files behind. The admin comes first: that rule can be
/// met on the page, the other one needs the operator.
fn delete(
    tx: Transaction<'_>,
    account: AccountDetails,
    files: SiteFiles,
    ctx: &WriteContext,
) -> Result<PersonDeletion, DbError> {
    if takes_the_last_admin(
        account.is_usable_admin(),
        false,
        another_usable_admin(&tx, account.user.id)?,
    ) {
        return Ok(PersonDeletion::LastAdmin);
    }
    let Some(deleted) = erase(&tx, account, files, ctx)? else {
        return Ok(PersonDeletion::FilesRemain);
    };
    finish(tx, ctx.dry_run)?;
    if deleted.sites > 0 {
        answers_for_routes(ctx);
    }
    Ok(PersonDeletion::Deleted(Box::new(deleted)))
}

/// Whether the preconditions are about this account as it is now.
fn allowed(account: &AccountDetails, preconditions: &Preconditions) -> bool {
    preconditions.allow(EntityTag::strong(&account.etag()).ok().as_ref())
}

/// A number in `instance_state`; 0 when it is not there.
fn number(conn: &Connection, name: &str) -> Result<i64, DbError> {
    Ok(conn.query_row(
        "SELECT COALESCE((SELECT CAST(value AS INTEGER) FROM instance_state WHERE name = ?1), 0)",
        [name],
        |row| row.get(0),
    )?)
}

fn set_number(tx: &Transaction<'_>, name: &str, value: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "INSERT INTO instance_state (name, value) VALUES (?1, CAST(?2 AS TEXT))
         ON CONFLICT (name) DO UPDATE SET value = excluded.value",
        params![name, value],
    )?;
    Ok(())
}

/// Whether a rebuild that began at `begun` is too short ago at `now` for the next one. One from the future does not
/// count: the clock was set back.
const fn rebuilt_lately(begun: i64, now: i64) -> bool {
    begun <= now && now.saturating_sub(begun) < REBUILD_PAUSE_MS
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
        files: SiteFiles,
        ctx: &WriteContext,
    ) -> Result<PersonDeletion, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(record) = read_record(&tx, &Identifier::Login(login.clone()))? else {
            // Perhaps deleted a moment ago, with its sites.
            answers_for_routes(ctx);
            return Ok(PersonDeletion::NotFound);
        };
        if record.user.kind != UserKind::Person {
            return Ok(PersonDeletion::ServiceAccount);
        }
        let account = read_details(&tx, record.user.id)?;
        if !allowed(&account, preconditions) {
            return Ok(PersonDeletion::PreconditionFailed);
        }
        if own_id == Some(account.user.id) {
            return Ok(PersonDeletion::OwnAccount);
        }
        delete(tx, account, files, ctx)
    }

    /// Deletes the account of the person who asks. `preconditions` say which account they mean: a browser can have
    /// the session of another one by now.
    ///
    /// # Errors
    ///
    /// As [`Database::delete_person`], and [`DbError::UnknownUser`].
    pub fn delete_own_account(
        &self,
        user_id: i64,
        preconditions: &Preconditions,
        files: SiteFiles,
        ctx: &WriteContext,
    ) -> Result<PersonDeletion, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let account = read_details(&tx, user_id)?;
        if account.user.kind != UserKind::Person {
            return Ok(PersonDeletion::ServiceAccount);
        }
        if !allowed(&account, preconditions) {
            return Ok(PersonDeletion::PreconditionFailed);
        }
        delete(tx, account, files, ctx)
    }

    /// Removes what deleted accounts left in the file: rebuilds the database without its free space, at most
    /// once in [`REBUILD_PAUSE_MS`], and empties the write-ahead log. Does nothing when nothing was deleted since.
    /// When another process kept the log, the next call only empties that.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] (for example when the disk is full or another process writes for longer
    /// than [`crate::BUSY_TIMEOUT`]) or [`DbError::Poisoned`]. The data is intact and the clean-up is
    /// still to do.
    pub fn remove_traces(&self, now: i64) -> Result<Traces, DbError> {
        let mut conn = self.lock()?;
        // Counted, not set to "clean": another process may delete an account meanwhile.
        let written = number(&conn, TRACES_WRITTEN)?;
        let mut rebuilt = number(&conn, TRACES_REBUILT)?;
        if written > rebuilt && !rebuilt_lately(number(&conn, REBUILD_BEGUN)?, now) {
            let tx = self.begin(&mut conn)?;
            set_number(&tx, REBUILD_BEGUN, now)?;
            tx.commit()?;
            self.rebuild(&mut conn)?;
            let tx = self.begin(&mut conn)?;
            set_number(&tx, TRACES_REBUILT, written)?;
            tx.commit()?;
            rebuilt = written;
        }
        if rebuilt > number(&conn, TRACES_REMOVED)? {
            if empty_log(&conn)? {
                return Ok(Traces::Held);
            }
            let tx = self.begin(&mut conn)?;
            set_number(&tx, TRACES_REMOVED, rebuilt)?;
            tx.commit()?;
        }
        if number(&conn, TRACES_WRITTEN)? > rebuilt {
            Ok(Traces::Waiting)
        } else {
            Ok(Traces::Gone)
        }
    }
}

#[cfg(test)]
#[path = "account_deletion_tests.rs"]
mod tests;
