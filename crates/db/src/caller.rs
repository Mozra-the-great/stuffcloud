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
//!
//! A credential is selected by its id **and** the hash of the token the request presented, as a
//! token's own writes are since #317: a request made with an old token does nothing after a rotation.

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use crate::tokens::{ActingToken, acting_row};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Credential {
    /// A browser session.
    Session(ActingSession),
    /// An API token.
    Token(ActingToken),
}

/// Which kind of credential ended while its request ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialKind {
    /// A browser session: logged out, ended by a reset or a change, rotated or expired.
    Session,
    /// An API token: revoked, rotated or expired.
    Token,
}

impl CredentialKind {
    /// The name in error messages.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Token => "API token",
        }
    }
}

/// The caller of a handle and the time of its write.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Acting {
    credential: Credential,
    now: i64,
}

impl Acting {
    /// Refuses when the credential no longer holds.
    fn check(&self, conn: &Connection) -> Result<(), DbError> {
        let (kind, holds) = match &self.credential {
            Credential::Session(session) => (
                CredentialKind::Session,
                self.now < session.expires_at
                    && conn
                        .query_row(
                            "SELECT 1 FROM sessions WHERE id = ?1 AND token_hash = ?2",
                            params![session.id, &session.token_hash[..]],
                            |_row| Ok(()),
                        )
                        .optional()?
                        .is_some(),
            ),
            Credential::Token(token) => (
                CredentialKind::Token,
                acting_row(conn, token, self.now)?.is_some(),
            ),
        };
        if holds {
            Ok(())
        } else {
            Err(DbError::CredentialEnded(kind))
        }
    }
}

impl Database {
    /// The same database for the writes of a request that `credential` authenticated, at `now`:
    /// each of them is refused with [`DbError::CredentialEnded`], and changes nothing, when the
    /// credential has ended by then (see the module documentation). Reads are not checked.
    #[must_use]
    pub fn acting_as(&self, credential: Credential, now: i64) -> Self {
        Self {
            conn: std::sync::Arc::clone(&self.conn),
            acting: Some(Acting { credential, now }),
        }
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
}

#[cfg(test)]
#[path = "caller_tests.rs"]
mod tests;
