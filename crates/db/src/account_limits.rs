//! The limits of single accounts (SPEC 8.4, SF53, ADR 0053 and 0061): what an admin sets for one person or service
//! account, what applies to it with the settings group `quotas`, and how much of it is used.
//!
//! - An account always has the resource: without a row it follows the instance in everything.
//! - A limit takes nothing away; it is looked at where something new is made ([`crate::sites`], [`crate::site_files`]) and
//!   at a publish.
//! - `quotas_of` is the one place that puts the two together. Whoever compares something of an account asks it.

use rusqlite::{Connection, OptionalExtension, params};
use stuffcloud_core::account::{Identifier, Login};
use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::body::canonical;
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::settings::Quotas;

use crate::accounts::read_record;
use crate::auth::{USER_KIND, audit_change};
use crate::site_keys::anonymous_quotas;
use crate::site_life::hosting_usage;
use crate::sites::{SiteUsage, names_of, quotas};
use crate::store::{Change, Preconditions, WriteContext, etag_for, finish};
use crate::{Database, DbError};

/// Audit action: an admin changed how many sites an account may have. The row has the number before
/// and after, or [`AS_THE_INSTANCE`].
pub const SITE_LIMIT_CHANGED: &str = "user.site_limit_changed";

/// The same for the megabytes of all its sites together.
pub const STORAGE_LIMIT_CHANGED: &str = "user.storage_limit_changed";

/// The same for the megabytes of one site.
pub const SITE_SIZE_LIMIT_CHANGED: &str = "user.site_size_limit_changed";

/// The same for the files of one site.
pub const SITE_FILES_LIMIT_CHANGED: &str = "user.site_files_limit_changed";

/// The same for the directories of one site.
pub const SITE_FOLDERS_LIMIT_CHANGED: &str = "user.site_folders_limit_changed";

/// What the audit row says where the account has no value of its own.
pub const AS_THE_INSTANCE: &str = "instance";

/// The limits of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitsOfAccount {
    /// Its internal id.
    pub user_id: i64,
    /// Its login name.
    pub login: String,
    /// What it has of its own.
    pub own: AccountLimits,
    /// When that was changed last (Unix milliseconds); `None` while it has nothing of its own.
    pub updated_at: Option<i64>,
    /// What applies to it now.
    pub in_effect: Quotas,
    /// How many names of sites it takes up: its sites and the names held for it.
    pub sites_used: u32,
    /// What the files of its sites use, those of new versions included.
    pub usage: SiteUsage,
}

impl LimitsOfAccount {
    /// The opaque value of the entity tag: it stands for the own limits only, so a new site does not
    /// get in the way of a write.
    #[must_use]
    pub fn etag(&self) -> String {
        etag_for(
            "account-limits",
            &self.user_id.to_string(),
            &canonical(&self.own),
        )
    }
}

/// Result of [`Database::put_account_limits`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitsWrite {
    /// The limits are as asked for (or would be, in a dry run).
    Written {
        /// `Updated` or `Unchanged`.
        change: Change,
        /// Before the write.
        previous: Box<LimitsOfAccount>,
        /// After it.
        current: Box<LimitsOfAccount>,
    },
    /// No account has this login name.
    NotFound,
    /// A precondition failed; nothing changed.
    PreconditionFailed,
}

/// The own limits of an account, and when they were changed.
pub(crate) fn own_limits(
    conn: &Connection,
    user_id: i64,
) -> Result<(AccountLimits, Option<i64>), DbError> {
    let row = conn
        .query_row(
            "SELECT sites, storage_megabytes, site_megabytes, site_files, site_folders, updated_at
             FROM account_limits WHERE user_id = ?1",
            [user_id],
            |row| {
                let own = AccountLimits {
                    sites: row.get(0)?,
                    storage_megabytes: row.get(1)?,
                    site_megabytes: row.get(2)?,
                    site_files: row.get(3)?,
                    site_folders: row.get(4)?,
                };
                Ok((own, Some(row.get(5)?)))
            },
        )
        .optional()?;
    Ok(row.unwrap_or_default())
}

/// What applies to an account now.
pub(crate) fn quotas_of(conn: &Connection, user_id: i64) -> Result<Quotas, DbError> {
    let (own, _changed) = own_limits(conn, user_id)?;
    Ok(own.over(&quotas(conn)?))
}

/// What applies to the owner of a site now; to one of nobody what the settings group `anonymous-sites` says.
pub(crate) fn quotas_of_owner(conn: &Connection, owner: Option<i64>) -> Result<Quotas, DbError> {
    owner.map_or_else(
        || anonymous_quotas(conn),
        |user_id| quotas_of(conn, user_id),
    )
}

/// The numbers that differ, as the audit log has them: the action, the number before and the one after.
fn differences(
    before: &AccountLimits,
    after: &AccountLimits,
) -> impl Iterator<Item = (&'static str, String, String)> {
    let said =
        |limit: Option<u32>| limit.map_or_else(|| AS_THE_INSTANCE.to_owned(), |n| n.to_string());
    [
        (SITE_LIMIT_CHANGED, before.sites, after.sites),
        (
            STORAGE_LIMIT_CHANGED,
            before.storage_megabytes,
            after.storage_megabytes,
        ),
        (
            SITE_SIZE_LIMIT_CHANGED,
            before.site_megabytes,
            after.site_megabytes,
        ),
        (
            SITE_FILES_LIMIT_CHANGED,
            before.site_files,
            after.site_files,
        ),
        (
            SITE_FOLDERS_LIMIT_CHANGED,
            before.site_folders,
            after.site_folders,
        ),
    ]
    .into_iter()
    .filter(|(_action, before, after)| before != after)
    .map(move |(action, before, after)| (action, said(before), said(after)))
}

pub(crate) fn limits_of(
    conn: &Connection,
    user_id: i64,
    login: &str,
    now: i64,
) -> Result<LimitsOfAccount, DbError> {
    let (own, updated_at) = own_limits(conn, user_id)?;
    Ok(LimitsOfAccount {
        user_id,
        login: login.to_owned(),
        in_effect: own.over(&quotas(conn)?),
        own,
        updated_at,
        sites_used: names_of(conn, user_id, None, now)?,
        usage: hosting_usage(conn, Some(user_id))?.usage,
    })
}

fn find(conn: &Connection, login: &Login, now: i64) -> Result<Option<LimitsOfAccount>, DbError> {
    read_record(conn, &Identifier::Login(login.clone()))?
        .map(|record| limits_of(conn, record.user.id, &record.user.login, now))
        .transpose()
}

impl Database {
    /// What applies to the owner of a site now; to one of nobody what the settings group `anonymous-sites` says.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] when the group cannot be read, or [`DbError::Poisoned`].
    pub fn quotas_for(&self, owner: Option<i64>) -> Result<Quotas, DbError> {
        quotas_of_owner(&*self.lock()?, owner)
    }

    /// What applies to an account without limits of its own: the settings group `quotas`.
    ///
    /// # Errors
    ///
    /// As [`Database::quotas_for`].
    pub fn quotas(&self) -> Result<Quotas, DbError> {
        quotas(&*self.lock()?)
    }

    /// The limits of a person or a service account at `now`; `None` when no account has the login name.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] (also for settings that cannot be read) or
    /// [`DbError::Poisoned`].
    pub fn account_limits(
        &self,
        login: &Login,
        now: i64,
    ) -> Result<Option<LimitsOfAccount>, DbError> {
        let conn = self.lock()?;
        find(&conn, login, now)
    }

    /// Sets the own limits of an account. Nothing that it has is taken away.
    ///
    /// # Errors
    ///
    /// As [`Database::account_limits`]. Every refusal is an outcome.
    pub fn put_account_limits(
        &self,
        login: &Login,
        limits: &AccountLimits,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<LimitsWrite, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(previous) = find(&tx, login, ctx.now)? else {
            return Ok(LimitsWrite::NotFound);
        };
        if !preconditions.allow(EntityTag::strong(&previous.etag()).ok().as_ref()) {
            return Ok(LimitsWrite::PreconditionFailed);
        }
        let previous = Box::new(previous);
        if previous.own == *limits {
            return Ok(LimitsWrite::Written {
                change: Change::Unchanged,
                current: previous.clone(),
                previous,
            });
        }
        let user_id = previous.user_id;
        if *limits == AccountLimits::default() {
            let _rows = tx.execute("DELETE FROM account_limits WHERE user_id = ?1", [user_id])?;
        } else {
            let _rows = tx.execute(
                "INSERT OR REPLACE INTO account_limits
                     (user_id, sites, storage_megabytes, site_megabytes, site_files, site_folders, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    user_id,
                    limits.sites,
                    limits.storage_megabytes,
                    limits.site_megabytes,
                    limits.site_files,
                    limits.site_folders,
                    ctx.now
                ],
            )?;
        }
        for (action, before, after) in differences(&previous.own, limits) {
            audit_change(
                &tx,
                ctx.now,
                ctx.actor.as_deref(),
                (action, USER_KIND, &user_id.to_string()),
                (&before, &after),
            )?;
        }
        let current = Box::new(limits_of(&tx, user_id, &previous.login, ctx.now)?);
        finish(tx, ctx.dry_run)?;
        Ok(LimitsWrite::Written {
            change: Change::Updated,
            previous,
            current,
        })
    }
}

#[cfg(test)]
#[path = "account_limits_tests.rs"]
mod tests;
