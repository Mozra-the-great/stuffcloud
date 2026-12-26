//! Writes on behalf of a caller: the credential a request authenticated with has to hold when
//! its write runs, not only when the request arrived (#327).
//!
//! A request is authenticated once, before its body is read. A client that holds back the last
//! byte, or a slow password check, puts seconds between that and the write, and a password reset,
//! "log out everywhere", a rotation or a revocation can commit in between. So a handler writes
//! through [`Database::acting_as`]: every write transaction of that handle first looks the
//! credential up, inside the transaction, and is refused with [`DbError::CredentialEnded`] when it
//! is gone. A dry run opens the same transaction and is refused too. The check sits in the one
//! function that opens write transactions (`Database::begin`), so a write that is added later has it.
//! Helpers that write take a `Transaction` and not a `Connection`, so the compiler refuses a write
//! that did not go through it (#342).
//!
//! A credential is selected by its id **and** the hash of the token the request presented, as a
//! token's own writes are since #317: a request made with an old token does nothing after a rotation.
//!
//! A token can also lose permissions and live on: its scopes are narrowed, or the role of its
//! account is lowered. The request was let in with what the token could do then, so it carries those
//! permissions ([`Credential::Token`]), and a write is refused with [`DbError::PermissionsReduced`]
//! when the token no longer has every one of them (#334). Without it a service account could send
//! `role: admin` for itself, hold the request open while it is demoted, and undo the demotion. A
//! session needs no such list: a change of the role ends every session of the account in the same
//! transaction ([`Database::set_role`]).

use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use stuffcloud_core::scope::{Scopes, beyond};
use stuffcloud_core::session::UserKind;

use crate::auth::User;
use crate::edit_links::{ActingLink, still_opens};
use crate::tokens::{ActingToken, acting_row, effective_scopes};
use crate::{Database, DbError, TokenHash};

/// The browser session that sends a write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActingSession {
    /// Internal id of the session.
    pub id: i64,
    /// SHA-256 of the session token the request presented ([`crate::token_hash`]).
    pub token_hash: TokenHash,
    /// When the session ends at the latest (its absolute timeout, Unix milliseconds).
    pub expires_at: i64,
}

/// What a request authenticated with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    /// A browser session.
    Session(ActingSession),
    /// An API token.
    Token {
        /// The token and the secret the request presented.
        token: ActingToken,
        /// What the token was allowed to do when the request was authenticated: its scopes within
        /// the role of its account.
        permissions: Scopes,
    },
    /// The edit link of a text (ADR 0069).
    EditLink(ActingLink),
}

/// Which kind of credential ended while its request ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialKind {
    /// A browser session: logged out, ended by a reset or a change, rotated or expired.
    Session,
    /// An API token: revoked, rotated or expired.
    Token,
    /// An edit link: withdrawn, replaced, or its text is not served any more.
    EditLink,
}

impl CredentialKind {
    /// The name in error messages.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Token => "API token",
            Self::EditLink => "edit link",
        }
    }
}

/// The caller of a handle and the time of its write.
#[derive(Debug)]
pub(crate) struct Acting {
    credential: Credential,
    now: i64,
    /// Whether a check found that the token may do less ([`Database::lost_permissions`]).
    reduced: AtomicBool,
}

impl Acting {
    /// Refuses when the credential no longer holds, or no longer allows what it did.
    fn check(&self, conn: &Connection) -> Result<(), DbError> {
        match &self.credential {
            Credential::Session(session) => {
                let holds = self.now < session.expires_at
                    && conn
                        .query_row(
                            "SELECT 1 FROM sessions WHERE id = ?1 AND token_hash = ?2",
                            params![session.id, &session.token_hash[..]],
                            |_row| Ok(()),
                        )
                        .optional()?
                        .is_some();
                if holds {
                    Ok(())
                } else {
                    Err(DbError::CredentialEnded(CredentialKind::Session))
                }
            }
            Credential::EditLink(link) => {
                if still_opens(conn, link, self.now)? {
                    Ok(())
                } else {
                    Err(DbError::CredentialEnded(CredentialKind::EditLink))
                }
            }
            Credential::Token { token, permissions } => {
                let row = acting_row(conn, token, self.now)?
                    .ok_or(DbError::CredentialEnded(CredentialKind::Token))?;
                let may = effective_scopes(&row.owner, &row.scopes);
                if beyond(may.as_set(), permissions.iter()).is_empty() {
                    Ok(())
                } else {
                    self.reduced.store(true, Ordering::Relaxed);
                    Err(DbError::PermissionsReduced)
                }
            }
        }
    }
}

impl Database {
    /// The same database for the writes of a request that `credential` authenticated, at `now`:
    /// each of them is refused with [`DbError::CredentialEnded`], and changes nothing, when the
    /// credential has ended by then, and with [`DbError::PermissionsReduced`] when it is a token
    /// that may do less than it did (see the module documentation). Reads are not checked.
    #[must_use]
    pub fn acting_as(&self, credential: Credential, now: i64) -> Self {
        Self {
            conn: std::sync::Arc::clone(&self.conn),
            acting: Some(Acting {
                credential,
                now,
                reduced: AtomicBool::new(false),
            }),
            cipher: std::sync::Arc::clone(&self.cipher),
        }
    }

    /// Checks the credential of [`Database::acting_as`] without a write, for a request that is about
    /// to do something that is no write but must not happen for a caller who is gone, such as a
    /// check of a password (#342). A handle without a caller has nothing to check.
    ///
    /// # Errors
    ///
    /// [`DbError::CredentialEnded`], [`DbError::PermissionsReduced`], [`DbError::Sqlite`],
    /// [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn check_caller(&self) -> Result<(), DbError> {
        let conn = self.lock()?;
        self.acting
            .as_ref()
            .map_or(Ok(()), |acting| acting.check(&conn))
    }

    /// Whether something this handle was asked to do was refused with
    /// [`DbError::PermissionsReduced`]. Whoever records such refusals asks the handle, because the
    /// operation may have turned the error into one of its own (#354). Never for a handle without
    /// a caller.
    #[must_use]
    pub fn lost_permissions(&self) -> bool {
        self.acting
            .as_ref()
            .is_some_and(|acting| acting.reduced.load(Ordering::Relaxed))
    }

    /// Opens a write transaction: the only way the operations of this crate do it, because it is
    /// where the caller of [`Database::acting_as`] is checked.
    pub(crate) fn begin<'c>(&self, conn: &'c mut Connection) -> Result<Transaction<'c>, DbError> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(acting) = &self.acting {
            acting.check(&tx)?;
        }
        Ok(tx)
    }

    /// The person whose session or API token this handle writes with; `None` for the operator, for a
    /// token of a service account, and for an edit link, which says nothing about who has it.
    pub(crate) fn person_acting(&self, conn: &Connection) -> Result<Option<i64>, DbError> {
        let Some(acting) = &self.acting else {
            return Ok(None);
        };
        match &acting.credential {
            Credential::EditLink(_) => Ok(None),
            Credential::Session(session) => Ok(conn
                .query_row(
                    "SELECT user_id FROM sessions WHERE id = ?1",
                    [session.id],
                    |row| row.get(0),
                )
                .optional()?),
            Credential::Token { token, .. } => Ok(acting_row(conn, token, acting.now)?
                .filter(|row| row.owner.kind == UserKind::Person)
                .map(|row| row.owner.id)),
        }
    }

    /// Who is told of a token of `owner` that this handle makes or widens (ADR 0042): the person whose
    /// session does it, also when the token is one of a service account, because it is their session that may
    /// have been copied; or the owner, when the operator does it for a person. A token that makes another
    /// one tells nobody: what it makes lies within it and is revoked with it.
    pub(crate) fn person_to_tell(
        &self,
        conn: &Connection,
        owner: &User,
    ) -> Result<Option<i64>, DbError> {
        match self.acting.as_ref().map(|acting| &acting.credential) {
            Some(Credential::Session(_)) => self.person_acting(conn),
            Some(Credential::Token { .. } | Credential::EditLink(_)) => Ok(None),
            None => Ok((owner.kind == UserKind::Person).then_some(owner.id)),
        }
    }
}

#[cfg(test)]
#[path = "caller_tests.rs"]
mod tests;
