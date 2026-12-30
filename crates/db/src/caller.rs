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
//!
//! Both also carry whether their account lacked the second factor it needs ([`crate::required_factors`],
//! ADR 0077). One that lacks it now and did not then may write nothing any more
//! ([`DbError::SecondFactorMissing`]); one that lacked it then came in through a route that is open for that. A session
//! whose account was locked meanwhile, because its time for that is over (ADR 0080), may not go on either
//! ([`DbError::SecondFactorOverdue`]).
//!
//! An account that logs in through the provider only can be used for some days after its last login there ([`crate::provider_only`],
//! ADR 0081). When they are over, a session of it has ended and a token of it waits: neither writes ([`DbError::CredentialEnded`]).

use std::sync::OnceLock;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use stuffcloud_core::policy::Hold;
use stuffcloud_core::scope::{Scopes, beyond};
use stuffcloud_core::session::UserKind;

use crate::auth::User;
use crate::edit_links::{ActingLink, still_opens};
use crate::provider_only::{access_is_over, session_access_is_over};
use crate::required_factors::session_hold;
use crate::site_keys::{ActingKey, key_holds};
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
    /// What was left to its account for lack of a second factor when the request was authenticated.
    pub held: Hold,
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
        /// Whether the owner of the token lacked the second factor it needs then.
        lacked_factor: bool,
    },
    /// The edit link of a text (ADR 0069).
    EditLink(ActingLink),
    /// The key of a site without an account (ADR 0083).
    SiteKey(ActingKey),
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
    /// The key of a site without an account: the site is gone.
    SiteKey,
}

impl CredentialKind {
    /// The name in error messages.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Token => "API token",
            Self::EditLink => "edit link",
            Self::SiteKey => "site key",
        }
    }
}

/// What the caller of a handle lost while its request ran, although its credential is still there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// The API token may do less ([`DbError::PermissionsReduced`]).
    Permissions,
    /// The account has to set up a second factor first ([`DbError::SecondFactorMissing`]).
    SecondFactor,
    /// The time for that is over ([`DbError::SecondFactorOverdue`]).
    SecondFactorTime,
}

/// The caller of a handle and the time of its write.
#[derive(Debug)]
pub(crate) struct Acting {
    credential: Credential,
    now: i64,
    /// What a check found first ([`Database::lost`]).
    lost: OnceLock<Lost>,
}

impl Acting {
    /// Refuses when the credential no longer holds, or no longer allows what it did.
    fn check(&self, conn: &Connection) -> Result<(), DbError> {
        match &self.credential {
            Credential::Session(session) => {
                let hold = session_hold(conn, session.id, &session.token_hash[..])?
                    .filter(|_hold| self.now < session.expires_at)
                    .ok_or(DbError::CredentialEnded(CredentialKind::Session))?;
                if session_access_is_over(conn, session.id, self.now)? {
                    return Err(DbError::CredentialEnded(CredentialKind::Session));
                }
                self.check_hold(CredentialKind::Session, hold, session.held)
            }
            Credential::EditLink(link) => {
                if still_opens(conn, link, self.now)? {
                    Ok(())
                } else {
                    Err(DbError::CredentialEnded(CredentialKind::EditLink))
                }
            }
            Credential::SiteKey(key) => {
                if key_holds(conn, key)? {
                    Ok(())
                } else {
                    Err(DbError::CredentialEnded(CredentialKind::SiteKey))
                }
            }
            Credential::Token {
                token,
                permissions,
                lacked_factor,
            } => {
                let row = acting_row(conn, token, self.now)?
                    .ok_or(DbError::CredentialEnded(CredentialKind::Token))?;
                if access_is_over(conn, row.owner.id, self.now)? {
                    return Err(DbError::CredentialEnded(CredentialKind::Token));
                }
                let may = effective_scopes(&row.owner, &row.scopes);
                if !beyond(may.as_set(), permissions.iter()).is_empty() {
                    let _first = self.lost.get_or_init(|| Lost::Permissions);
                    return Err(DbError::PermissionsReduced);
                }
                // A token is not told which of the two holds it is.
                let hold = |lacks| {
                    if lacks { Hold::SettingUp } else { Hold::None }
                };
                self.check_hold(
                    CredentialKind::Token,
                    hold(row.owner_lacks_factor),
                    hold(*lacked_factor),
                )
            }
        }
    }

    /// Refuses when less is left to the account `now` than was `then`.
    fn check_hold(&self, kind: CredentialKind, now: Hold, then: Hold) -> Result<(), DbError> {
        if now <= then {
            return Ok(());
        }
        let (lost, error) = if now == Hold::Locked {
            (Lost::SecondFactorTime, DbError::SecondFactorOverdue)
        } else {
            (Lost::SecondFactor, DbError::SecondFactorMissing(kind))
        };
        let _first = self.lost.get_or_init(|| lost);
        Err(error)
    }
}

impl Database {
    /// The same database for the writes of a request that `credential` authenticated, at `now`:
    /// each of them is refused with [`DbError::CredentialEnded`], and changes nothing, when the
    /// credential has ended by then, and with [`DbError::PermissionsReduced`] when it is a token
    /// that may do less than it did, or [`DbError::SecondFactorMissing`] when its account has to set up
    /// a second factor since, or [`DbError::SecondFactorOverdue`] when its time for that is over since (see the module documentation). Reads are not checked.
    #[must_use]
    pub fn acting_as(&self, credential: Credential, now: i64) -> Self {
        Self {
            conn: std::sync::Arc::clone(&self.conn),
            acting: Some(Acting {
                credential,
                now,
                lost: OnceLock::new(),
            }),
            cipher: std::sync::Arc::clone(&self.cipher),
            unsettled_at: std::sync::Arc::clone(&self.unsettled_at),
        }
    }

    /// Checks the credential of [`Database::acting_as`] without a write, for a request that is about
    /// to do something that is no write but must not happen for a caller who is gone, such as a
    /// check of a password (#342). A handle without a caller has nothing to check.
    ///
    /// # Errors
    ///
    /// [`DbError::CredentialEnded`], [`DbError::PermissionsReduced`], [`DbError::SecondFactorMissing`],
    /// [`DbError::SecondFactorOverdue`], [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn check_caller(&self) -> Result<(), DbError> {
        let conn = self.lock()?;
        self.acting
            .as_ref()
            .map_or(Ok(()), |acting| acting.check(&conn))
    }

    /// Why something this handle was asked to do was refused with [`DbError::PermissionsReduced`],
    /// [`DbError::SecondFactorMissing`] or [`DbError::SecondFactorOverdue`]. Whoever records such refusals asks the handle, because the
    /// operation may have turned the error into one of its own (#354). `None` for a handle without
    /// a caller.
    #[must_use]
    pub fn lost(&self) -> Option<Lost> {
        self.acting.as_ref()?.lost.get().copied()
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
    /// token of a service account, for an edit link and for the key of a site, which say nothing about who has them.
    pub(crate) fn person_acting(&self, conn: &Connection) -> Result<Option<i64>, DbError> {
        let Some(acting) = &self.acting else {
            return Ok(None);
        };
        match &acting.credential {
            Credential::EditLink(_) | Credential::SiteKey(_) => Ok(None),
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
            Some(Credential::Token { .. } | Credential::EditLink(_) | Credential::SiteKey(_)) => {
                Ok(None)
            }
            None => Ok((owner.kind == UserKind::Person).then_some(owner.id)),
        }
    }
}

#[cfg(test)]
#[path = "caller_tests.rs"]
mod tests;
