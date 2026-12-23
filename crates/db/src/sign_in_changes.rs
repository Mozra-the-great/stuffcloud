//! The last changes to the ways an account is logged in to (ADR 0040): for its owner, on the account
//! page and by mail.
//!
//! `record` writes a row in the transaction of the change, so there is no change without one, and
//! decides there whether a mail is due ([`mailing`]). The mailer takes the due ones
//! ([`Database::take_due_notices`]); nothing about the change waits for it.

use rusqlite::{Transaction, params};
use stuffcloud_core::sign_in_change::{
    KEPT_PER_KIND, MAIL_WINDOW_MS, Mailing, SignInChange, mailing,
};

use crate::{Database, DbError};

/// A change as the owner sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedChange {
    /// What changed.
    pub kind: SignInChange,
    /// When (Unix milliseconds).
    pub at: i64,
}

/// A change its owner is to be told of by mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DueNotice {
    /// The account.
    pub user_id: i64,
    /// The change.
    pub change: RecordedChange,
    /// Whether it is the last mail about this kind for now.
    pub last: bool,
}

/// The column `mail`.
const fn code(mailing: Mailing) -> i64 {
    match mailing {
        Mailing::Skip => 0,
        Mailing::Send => 1,
        Mailing::SendLast => 2,
    }
}

fn kind_of(name: &str) -> Result<SignInChange, DbError> {
    SignInChange::parse(name).ok_or(DbError::Corrupt("a sign-in change has an unknown kind"))
}

/// Records a change in the transaction that makes it, and forgets the older ones of its kind. Those
/// that were mailed within the window stay: they are what the limit counts.
pub(crate) fn record(
    tx: &Transaction<'_>,
    user_id: i64,
    kind: SignInChange,
    now: i64,
) -> Result<(), DbError> {
    let since = now.saturating_sub(MAIL_WINDOW_MS);
    // A row from the future (the clock was set back) counts for nothing: it must not silence a mail.
    let sent: u32 = tx.query_row(
        "SELECT COUNT(*) FROM sign_in_changes
         WHERE user_id = ?1 AND kind = ?2 AND mail > 0 AND at > ?3 AND at <= ?4",
        params![user_id, kind.as_str(), since, now],
        |row| row.get(0),
    )?;
    let _rows = tx.execute(
        "INSERT INTO sign_in_changes (user_id, kind, at, mail) VALUES (?1, ?2, ?3, ?4)",
        params![user_id, kind.as_str(), now, code(mailing(sent))],
    )?;
    let _rows = tx.execute(
        "DELETE FROM sign_in_changes
         WHERE user_id = ?1 AND kind = ?2 AND NOT (mail > 0 AND at > ?3)
           AND id NOT IN (SELECT id FROM sign_in_changes WHERE user_id = ?1 AND kind = ?2
                          ORDER BY id DESC LIMIT ?4)",
        params![user_id, kind.as_str(), since, KEPT_PER_KIND],
    )?;
    Ok(())
}

impl Database {
    /// The last changes to the ways an account is logged in to, newest first.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn sign_in_changes(&self, user_id: i64) -> Result<Vec<RecordedChange>, DbError> {
        let conn = self.lock()?;
        let mut statement = conn
            .prepare("SELECT kind, at FROM sign_in_changes WHERE user_id = ?1 ORDER BY id DESC")?;
        let rows = statement.query_map([user_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        rows.map(|row| {
            let (kind, at) = row?;
            Ok(RecordedChange {
                kind: kind_of(&kind)?,
                at,
            })
        })
        .collect()
    }

    /// Takes at most `limit` changes a mail is due for, oldest first: each is given out once.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn take_due_notices(&self, limit: usize) -> Result<Vec<DueNotice>, DbError> {
        let mut conn = self.lock()?;
        let due: Vec<(i64, i64, String, i64, i64)> = conn
            .prepare(
                "SELECT id, user_id, kind, at, mail FROM sign_in_changes
                 WHERE mail IN (1, 2) ORDER BY id LIMIT ?1",
            )?
            .query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        // Nearly always there is none, and then nothing is written.
        let Some((newest, ..)) = due.last() else {
            return Ok(Vec::new());
        };
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute(
            "UPDATE sign_in_changes SET mail = 3 WHERE mail IN (1, 2) AND id <= ?1",
            [newest],
        )?;
        tx.commit()?;
        due.into_iter()
            .map(|(_id, user_id, kind, at, mail)| {
                Ok(DueNotice {
                    user_id,
                    change: RecordedChange {
                        kind: kind_of(&kind)?,
                        at,
                    },
                    last: mail == code(Mailing::SendLast),
                })
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "sign_in_changes_tests.rs"]
mod tests;
