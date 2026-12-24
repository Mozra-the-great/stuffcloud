//! The last changes to the ways an account is logged in to (ADR 0040): for its owner, on the account
//! page and by mail.
//!
//! `record` writes a row in the transaction of the change, so there is no change without one, and
//! decides there whether a mail is due ([`mailing`]). The mailer asks for the due ones
//! ([`Database::due_notices`]) and marks each when its attempt starts ([`Database::begin_notice`]);
//! nothing about the change waits for it, and a mail that waits for a retry waits here and holds nothing else
//! (ADR 0042).

use rusqlite::{Connection, Transaction, params};
use stuffcloud_core::sign_in_change::{
    KEPT_PER_KIND, MAIL_WINDOW_MS, Mailing, NOTICE_ATTEMPT_MS, NOTICE_MAX_AGE_MS, SignInChange,
    mailing,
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
    /// Names it for [`Database::begin_notice`] and [`Database::finish_notice`].
    pub id: i64,
    /// The account.
    pub user_id: i64,
    /// The change.
    pub change: RecordedChange,
    /// Whether it is the last mail about this kind for now.
    pub last: bool,
    /// How many attempts have failed.
    pub failures: usize,
}

/// Which mails are meant: first attempts and retries have places of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Round {
    /// Those nobody has tried yet.
    First,
    /// Those that failed before.
    Again,
}

/// The column `mail`.
const fn code(mailing: Mailing) -> i64 {
    match mailing {
        Mailing::Skip => 0,
        Mailing::Send => 1,
        Mailing::SendLast => 2,
    }
}

/// The kinds this release knows, as a JSON list to bind. A newer release may have written others before a step
/// back; they are left out here, as unknown scopes of a token are, so that one row does not stop every mail (#445).
fn known_kinds() -> String {
    // Fixed names of letters and underscores: nothing in them needs escaping.
    format!(
        "[\"{}\"]",
        SignInChange::ALL.map(SignInChange::as_str).join("\",\"")
    )
}

/// Whether the mail about a new or changed token of a service account is still to be sent to this account.
pub(crate) fn service_token_untold(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sign_in_changes
                        WHERE user_id = ?1 AND mail IN (1, 2) AND kind IN (?2, ?3))",
        params![
            user_id,
            SignInChange::ServiceTokenCreated.as_str(),
            SignInChange::ServiceTokenChanged.as_str(),
        ],
        |row| row.get(0),
    )?)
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

/// The last changes to the ways an account is logged in to, newest first, without those of an unknown kind.
pub(crate) fn read(conn: &Connection, user_id: i64) -> Result<Vec<RecordedChange>, DbError> {
    let mut statement =
        conn.prepare("SELECT kind, at FROM sign_in_changes WHERE user_id = ?1 ORDER BY id DESC")?;
    let rows = statement.query_map([user_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut changes = Vec::new();
    for row in rows {
        let (kind, at) = row?;
        changes.extend(SignInChange::parse(&kind).map(|kind| RecordedChange { kind, at }));
    }
    Ok(changes)
}

impl Database {
    /// The last changes to the ways an account is logged in to, newest first.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn sign_in_changes(&self, user_id: i64) -> Result<Vec<RecordedChange>, DbError> {
        read(&*self.lock()?, user_id)
    }

    /// Gives up the mails of the changes that are older than [`NOTICE_MAX_AGE_MS`], and says how many there were.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn expire_notices(&self, now: i64) -> Result<usize, DbError> {
        let oldest = now.saturating_sub(NOTICE_MAX_AGE_MS);
        let mut conn = self.lock()?;
        // Nearly always there is none, and then nothing is written.
        let any: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sign_in_changes WHERE mail IN (1, 2) AND at <= ?1)",
            [oldest],
            |row| row.get(0),
        )?;
        if !any {
            return Ok(0);
        }
        let tx = self.begin(&mut conn)?;
        let expired = tx.execute(
            "UPDATE sign_in_changes SET mail = 3 WHERE mail IN (1, 2) AND at <= ?1",
            [oldest],
        )?;
        tx.commit()?;
        Ok(expired)
    }

    /// At most `limit` changes whose first mail (or next retry) is due. The accounts take turns, each with its
    /// oldest one, so that one with many changes delays nobody. Nothing is marked: whoever makes an attempt
    /// says so when it starts ([`Database::begin_notice`]). A change that is older than
    /// [`NOTICE_MAX_AGE_MS`] is mailed no more, and one of an unknown kind takes nobody's turn.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn due_notices(
        &self,
        round: Round,
        limit: usize,
        now: i64,
    ) -> Result<Vec<DueNotice>, DbError> {
        let conn = self.lock()?;
        let due: Vec<(i64, i64, String, i64, i64, i64)> = conn
            .prepare(
                "SELECT id, user_id, kind, at, mail, failures FROM (
                     SELECT *, ROW_NUMBER() OVER (PARTITION BY user_id ORDER BY id) AS turn
                     FROM sign_in_changes
                     WHERE mail IN (1, 2) AND next_at <= ?1 AND at > ?2 AND (failures > 0) = ?3
                       AND kind IN (SELECT value FROM json_each(?5)))
                 ORDER BY turn, id LIMIT ?4",
            )?
            .query_map(
                params![
                    now,
                    now.saturating_sub(NOTICE_MAX_AGE_MS),
                    round == Round::Again,
                    i64::try_from(limit).unwrap_or(i64::MAX),
                    known_kinds(),
                ],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )?
            .collect::<Result<_, _>>()?;
        Ok(due
            .into_iter()
            .filter_map(|(id, user_id, kind, at, mail, failures)| {
                Some(DueNotice {
                    id,
                    user_id,
                    change: RecordedChange {
                        kind: SignInChange::parse(&kind)?,
                        at,
                    },
                    last: mail == code(Mailing::SendLast),
                    failures: usize::try_from(failures).unwrap_or(usize::MAX),
                })
            })
            .collect())
    }

    /// Marks that an attempt starts now: nobody else makes it for [`NOTICE_ATTEMPT_MS`], and the caller says what
    /// came of it ([`Database::finish_notice`]). `false`: it is not to be made any more, because somebody
    /// else made or began it since the change was read, or because the change has become too old.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn begin_notice(&self, notice: &DueNotice, now: i64) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let marked = tx.execute(
            "UPDATE sign_in_changes SET next_at = ?2
             WHERE id = ?1 AND mail IN (1, 2) AND next_at <= ?3 AND at > ?4 AND failures = ?5",
            params![
                notice.id,
                now.saturating_add(NOTICE_ATTEMPT_MS),
                now,
                now.saturating_sub(NOTICE_MAX_AGE_MS),
                i64::try_from(notice.failures).unwrap_or(i64::MAX),
            ],
        )?;
        tx.commit()?;
        Ok(marked == 1)
    }

    /// Says what came of an attempt: with `retry_at` it failed and the next one is due then, without it there is
    /// nothing more to do.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn finish_notice(&self, id: i64, retry_at: Option<i64>) -> Result<(), DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let _rows = match retry_at {
            Some(at) => tx.execute(
                "UPDATE sign_in_changes SET failures = failures + 1, next_at = ?2 WHERE id = ?1",
                params![id, at],
            )?,
            None => tx.execute("UPDATE sign_in_changes SET mail = 3 WHERE id = ?1", [id])?,
        };
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "sign_in_changes_tests.rs"]
mod tests;
