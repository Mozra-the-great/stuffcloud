//! The sessions of one account, to look at and to end one by one or all at once (#512, ADR 0075).
//!
//! A session has a random name for the outside (`public_id`). Its number ([`crate::Session::id`]) stays in the audit log, its token and
//! the hash of it are in no answer. The row is the same after a rotation, and so is the name.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use stuffcloud_core::account::Login;
use stuffcloud_core::session::{SignedInWith, Timeouts, UserKind};

use crate::auth::{SESSION_KIND, audit, end_all};
use crate::edit_links::end_account_links;
use crate::tokens::revoke_account_tokens;
use crate::{Along, Database, DbError, SignedOut, WriteContext};

/// The action in the audit log when a session was ended out of the list and not by a logout of its own.
pub const SESSION_ENDED_REMOTELY: &str = "session.ended_remotely";

/// A session as its owner sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedSession {
    /// Its number, never shown: to find the session that asks.
    pub id: i64,
    /// Its name for the outside.
    pub public_id: String,
    /// What proved the person at the login; `None` when it began before that was stored.
    pub signed_in_with: Option<SignedInWith>,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Its last recorded use, at most [`crate::TOUCH_INTERVAL_MS`] behind the real one.
    pub last_seen_at: i64,
}

/// Result of [`Database::sign_out_person`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonSignOut {
    /// All sessions of the account have ended.
    Done {
        /// The account.
        user_id: i64,
        /// How many, and what went along.
        ended: SignedOut,
    },
    /// Nobody has this login name.
    NotFound,
    /// It is a service account, which never has a session.
    ServiceAccount,
    /// It is the account that asks.
    OwnAccount,
}

/// A stored way of a login.
pub(crate) fn way_from(stored: Option<String>) -> Result<Option<SignedInWith>, DbError> {
    stored
        .map(|name| SignedInWith::parse(&name))
        .transpose()
        .map_err(|_unknown| DbError::Corrupt("unknown way of a login"))
}

fn listed(
    conn: &Connection,
    user_id: i64,
    timeouts: &Timeouts,
    now: i64,
) -> Result<Vec<ListedSession>, DbError> {
    let mut statement = conn.prepare(
        "SELECT id, public_id, signed_in_with, created_at, last_seen_at FROM sessions
         WHERE user_id = ?1 ORDER BY id DESC",
    )?;
    let rows = statement.query_map([user_id], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get(3)?,
            row.get(4)?,
        ))
    })?;
    let mut sessions = Vec::new();
    for row in rows {
        let (id, public_id, way, created_at, last_seen_at) = row?;
        if timeouts.evaluate(created_at, last_seen_at, now).is_active() {
            sessions.push(ListedSession {
                id,
                public_id,
                signed_in_with: way_from(way)?,
                created_at,
                last_seen_at,
            });
        }
    }
    Ok(sessions)
}

/// Ends every session of an account with what goes `along`. `actor` is the audit actor of the session events and `credential` the one of
/// the revocations and of the links that ended (#299).
pub(crate) fn sign_out_in(
    tx: &Transaction<'_>,
    user_id: i64,
    along: Along,
    (actor, credential): (Option<&str>, Option<&str>),
    now: i64,
) -> Result<SignedOut, DbError> {
    let sessions = end_all(tx, user_id, actor, "session.ended_all", now)?;
    let tokens = if along.tokens {
        revoke_account_tokens(tx, user_id, credential, now)?
    } else {
        Vec::new()
    };
    let edit_links = if along.edit_links {
        end_account_links(tx, user_id, credential, now)?
    } else {
        0
    };
    Ok(SignedOut {
        sessions,
        tokens,
        edit_links,
    })
}

impl Database {
    /// The sessions of an account that are valid at `now`, the newest first. There are never more than the cap of the deployment
    /// ([`crate::NewSession::max_per_user`]) was when the last one began.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn sessions_of(
        &self,
        user_id: i64,
        timeouts: &Timeouts,
        now: i64,
    ) -> Result<Vec<ListedSession>, DbError> {
        listed(&*self.lock()?, user_id, timeouts, now)
    }

    /// Ends the session of `user_id` with the name `public_id` and returns its number; `None` when the account has none of this name,
    /// whether or not somebody else has. `own` is the number of the session that asks: ending that one is a logout.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn end_session_of(
        &self,
        user_id: i64,
        public_id: &str,
        own: Option<i64>,
        actor: Option<&str>,
        now: i64,
    ) -> Result<Option<i64>, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let ended: Option<i64> = tx
            .query_row(
                "DELETE FROM sessions WHERE user_id = ?1 AND public_id = ?2 RETURNING id",
                params![user_id, public_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = ended {
            let action = if own == Some(id) {
                "session.ended"
            } else {
                SESSION_ENDED_REMOTELY
            };
            audit(&tx, now, actor, action, SESSION_KIND, &id.to_string())?;
            tx.commit()?;
        }
        Ok(ended)
    }

    /// Ends every session of the person `login` with what goes `along`, as `ctx.actor`, without disabling the account. `own_id` is the
    /// account that asks (`None` for the operator's command line): it signs itself out with [`Database::sign_out_everywhere`], which
    /// needs no confirmation.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn sign_out_person(
        &self,
        login: &Login,
        own_id: Option<i64>,
        along: Along,
        ctx: &WriteContext,
    ) -> Result<PersonSignOut, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let found: Option<(i64, String)> = tx
            .query_row(
                "SELECT id, kind FROM users WHERE login = ?1",
                [login.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((user_id, kind)) = found else {
            return Ok(PersonSignOut::NotFound);
        };
        if kind != UserKind::Person.as_str() {
            return Ok(PersonSignOut::ServiceAccount);
        }
        if own_id == Some(user_id) {
            return Ok(PersonSignOut::OwnAccount);
        }
        let actor = ctx.actor.as_deref();
        let ended = sign_out_in(&tx, user_id, along, (actor, actor), ctx.now)?;
        tx.commit()?;
        Ok(PersonSignOut::Done { user_id, ended })
    }
}

#[cfg(test)]
#[path = "sessions_tests.rs"]
mod tests;
