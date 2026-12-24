//! The limits of single accounts (SPEC 8.4, SF53, ADR 0047 addendum): what an admin sets for one person or service
//! account, what applies to it with the settings group `quotas`, and how much of it is used.
//!
//! - An account always has the resource: without a row it follows the instance in everything.
//! - A limit takes nothing away; it is looked at where something new is made ([`crate::sites`]).

use rusqlite::{Connection, OptionalExtension, params};
use stuffcloud_core::account::{Identifier, Login};
use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::body::canonical;
use stuffcloud_core::etag::EntityTag;

use crate::accounts::read_record;
use crate::auth::{USER_KIND, audit_change};
use crate::sites::{names_of, quotas};
use crate::store::{Change, Preconditions, WriteContext, etag_for, finish};
use crate::{Database, DbError};

/// Audit action: an admin changed how many sites an account may have. The row has the number before
/// and after, or [`AS_THE_INSTANCE`].
pub const SITE_LIMIT_CHANGED: &str = "user.site_limit_changed";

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
    /// How many names of sites it may take up now.
    pub sites: u32,
    /// How many it does take up: its sites and the names held for it.
    pub sites_used: u32,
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
        previous: LimitsOfAccount,
        /// After it.
        current: LimitsOfAccount,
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
            "SELECT sites, updated_at FROM account_limits WHERE user_id = ?1",
            [user_id],
            |row| Ok((AccountLimits { sites: row.get(0)? }, Some(row.get(1)?))),
        )
        .optional()?;
    Ok(row.unwrap_or_default())
}

fn limits_of(
    conn: &Connection,
    user_id: i64,
    login: &str,
    now: i64,
) -> Result<LimitsOfAccount, DbError> {
    let (own, updated_at) = own_limits(conn, user_id)?;
    Ok(LimitsOfAccount {
        user_id,
        login: login.to_owned(),
        sites: own.sites_in(&quotas(conn)?),
        own,
        updated_at,
        sites_used: names_of(conn, user_id, None, now)?,
    })
}

fn find(conn: &Connection, login: &Login, now: i64) -> Result<Option<LimitsOfAccount>, DbError> {
    read_record(conn, &Identifier::Login(login.clone()))?
        .map(|record| limits_of(conn, record.user.id, &record.user.login, now))
        .transpose()
}

impl Database {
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
                "INSERT INTO account_limits (user_id, sites, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (user_id) DO UPDATE SET sites = excluded.sites, updated_at = excluded.updated_at",
                params![user_id, limits.sites, ctx.now],
            )?;
        }
        let said = |limits: &AccountLimits| {
            limits
                .sites
                .map_or_else(|| AS_THE_INSTANCE.to_owned(), |sites| sites.to_string())
        };
        audit_change(
            &tx,
            ctx.now,
            ctx.actor.as_deref(),
            (SITE_LIMIT_CHANGED, USER_KIND, &user_id.to_string()),
            (&said(&previous.own), &said(limits)),
        )?;
        let current = limits_of(&tx, user_id, &previous.login, ctx.now)?;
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
