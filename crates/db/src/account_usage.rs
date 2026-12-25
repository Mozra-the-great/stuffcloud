//! What the accounts use of their storage, the most first, for an admin (#50, ADR 0062): the list behind
//! `GET /api/v1/admin/usage`. The numbers and the limits of an account are those of [`crate::account_limits`].

use rusqlite::params;
use stuffcloud_core::account::Login;
use stuffcloud_core::account_usage::{UsageCursor, UsageQuery};
use stuffcloud_core::settings::BYTES_PER_ENTRY;

use crate::account_limits::{LimitsOfAccount, limits_of};
use crate::{Database, DbError};

/// A page of the accounts, sorted by what their sites use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsagePage {
    /// The accounts.
    pub accounts: Vec<LimitsOfAccount>,
    /// Where to go on, when there are more.
    pub next: Option<UsageCursor>,
}

/// All accounts with the storage of their sites, as the limit counts it: the sites and their new versions, and `?1` bytes
/// for each file and directory. `?2` and `?3` are the end of the page before, `?4` is how many.
const LIST: &str = "WITH used AS (
        SELECT s.owner_id AS user_id,
               sum(s.bytes + coalesce(d.bytes, 0)
                   + ?1 * (s.files + s.folders + coalesce(d.files, 0) + coalesce(d.folders, 0))) AS storage
        FROM sites s LEFT JOIN site_drafts d ON d.site_id = s.id
        WHERE s.owner_id IS NOT NULL GROUP BY s.owner_id),
     accounts AS (
        SELECT u.id, u.login, coalesce(used.storage, 0) AS storage
        FROM users u LEFT JOIN used ON used.user_id = u.id)
     SELECT id, login, storage FROM accounts
     WHERE ?2 IS NULL OR storage < ?2 OR (storage = ?2 AND login > ?3)
     ORDER BY storage DESC, login LIMIT ?4";

impl Database {
    /// A page of all accounts, of persons and of programs, at `now`. What an account uses can change between two pages; then
    /// it can be on both or on none.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] (also for settings that cannot be read) or [`DbError::Poisoned`].
    pub fn account_usage(&self, query: &UsageQuery, now: i64) -> Result<UsagePage, DbError> {
        // Nothing else of the app writes meanwhile. A command on the host can: an account that it deletes has zeros then.
        let conn = self.lock()?;
        let after = query.after.as_ref();
        let limit = usize::from(query.limit);
        let mut found = conn
            .prepare(LIST)?
            .query_map(
                params![
                    i64::try_from(BYTES_PER_ENTRY).unwrap_or(i64::MAX),
                    after.map(|after| after.storage),
                    after.map(|after| after.login.as_str()),
                    // One more says whether there is another page.
                    query.limit.saturating_add(1)
                ],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?
            .collect::<Result<Vec<(i64, String, i64)>, _>>()?;
        let more = found.len() > limit;
        found.truncate(limit);
        let next = match found.last() {
            Some((_id, login, storage)) if more => Some(UsageCursor {
                storage: *storage,
                login: Login::parse(login)
                    .map_err(|_wrong| DbError::Corrupt("an account has no login name"))?,
            }),
            _ => None,
        };
        let accounts = found
            .into_iter()
            .map(|(id, login, _storage)| limits_of(&conn, id, &login, now))
            .collect::<Result<_, _>>()?;
        Ok(UsagePage { accounts, next })
    }
}

#[cfg(test)]
#[path = "account_usage_tests.rs"]
mod tests;
