//! Accounts of a provider that log in to an account here (A-06, ADR 0043).
//!
//! What the provider said is checked before (`stuffcloud_oidc`), without the database. Every operation is
//! one write transaction, so two answers for the same person, a change of the settings and an admin who
//! disables the account at the same moment meet here:
//!
//! - **A person is issuer and subject.** Nothing here looks for an account by a name or an address: a new
//!   account gets the name that was chosen for it, or the login says that it is taken.
//! - **The provider sets the role** when the settings map groups: before the session starts, with everything a
//!   change of the role by an admin ends (`auth::change_role`). The last usable admin stays one, and the
//!   login is refused instead ([`ProviderLogin::LastAdmin`]).
//! - **The last way to log in stays**: an identity of the configured issuer is one, one of another issuer is
//!   not. The issuer is read from the settings in the same transaction.
//! - Linking and unlinking end the other sessions of the account and give the one that did it new
//!   tokens, like a passkey.

use std::fmt;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use stuffcloud_core::account::{Email, Login};
use stuffcloud_core::admin_account::takes_the_last_admin;
use stuffcloud_core::oidc::Oidc;
use stuffcloud_core::passkey::keeps_a_login;
use stuffcloud_core::policy::Hold;
use stuffcloud_core::second_factor::NO_PROOF;
use stuffcloud_core::session::{Role, SignedInWith, Timeouts};
use stuffcloud_core::sign_in_change::SignInChange;

use crate::accounts::{has_password, insert_person, taken};
use crate::admin_accounts::{another_usable_admin, is_disabled};
use crate::auth::{
    USER_KIND, actor, audit, audit_sparsely, change_role, end_all, insert_session, read_user,
    rotate_in,
};
use crate::factor_times::LOGIN_FACTOR_OVERDUE;
use crate::passkeys::{IsUsable, has_usable_passkey};
use crate::provider_only::{
    SESSIONS_ENDED_BY_PROVIDER_ONLY, access_is_over, mark, note_vouched, restricts_new_accounts,
};
use crate::required_factors::hold_of;
use crate::second_factor::{end_other_sessions, forget_challenges};
use crate::sign_in_changes::record as record_change;
use crate::store::{WriteContext, finish};
use crate::tokens::service_accounts_to_check;
use crate::{Database, DbError, NewSession, PresentedSession, Rotation, Session, User};

/// Kind of an identity in the audit log.
pub const IDENTITY_KIND: &str = "identity";

/// Audit action of a login through the provider that was refused because it would have taken the role from
/// the last usable admin. The row's kind is `user`, its key the internal id.
pub const LOGIN_REFUSED_LAST_ADMIN: &str = "login.refused_last_admin";

/// The audit actor of what an account changed by a login through the provider (`user:<id>/provider`): its
/// role comes from there, not from the person.
#[must_use]
pub fn provider_actor(user_id: i64) -> String {
    format!("{}/provider", actor(user_id))
}

/// An account of a provider that belongs to an account here.
#[derive(Clone, PartialEq, Eq)]
pub struct Identity {
    /// Internal id (in audit rows).
    pub id: i64,
    /// The account.
    pub user_id: i64,
    /// Who vouches for it.
    pub issuer: String,
    /// Whether that is the issuer of the settings: only then does it log in.
    pub usable: bool,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Unix milliseconds of the last login with it.
    pub last_login_at: Option<i64>,
}

/// Leaves the issuer out: the ids say enough in a log.
impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field("usable", &self.usable)
            .finish_non_exhaustive()
    }
}

/// What a checked ID token said, as far as it is stored or decides here.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ProviderPerson<'a> {
    /// The issuer.
    pub issuer: &'a str,
    /// The subject.
    pub subject: &'a str,
    /// The role the groups give; `None`: the settings map none, so the role here stays.
    pub role: Option<Role>,
    /// When the person last proved who they are, there (Unix milliseconds); `None`: not said.
    pub proven_at: Option<i64>,
}

/// Leaves the person out.
impl fmt::Debug for ProviderPerson<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderPerson")
            .field("role", &self.role)
            .finish_non_exhaustive()
    }
}

/// The account a first login makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProvidedAccount<'a> {
    /// The login name.
    pub login: &'a Login,
    /// The address, if the provider checked it. It is left out when another account has it.
    pub email: Option<&'a Email>,
    /// Whether the person chose the name with a ticket. What the provider said is up to ten minutes old then,
    /// so it makes a new account or nothing: it never sets the role of one that is there (#448).
    pub with_ticket: bool,
}

/// The session a login starts, before it is known whose it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionStart {
    /// The hashes of its tokens.
    pub tokens: Rotation,
    /// The session the request presented ([`NewSession::replaces`]).
    pub replaces: Option<PresentedSession>,
    /// The cap ([`NewSession::max_per_user`]).
    pub max_per_user: Option<usize>,
}

/// Result of [`Database::complete_provider_login`]. Everything but `LoggedIn` changed nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderLogin {
    /// The session is started.
    LoggedIn {
        /// It.
        session: Session,
        /// When the login took the role of an admin away: the service accounts to look at, as for a
        /// demotion by an admin.
        service_accounts_to_check: Vec<String>,
    },
    /// No account belongs to this person and none was to be made, or the settings name another issuer now.
    Unknown,
    /// An account belongs to this person by now, and the answer of the provider is an old one
    /// ([`ProvidedAccount::with_ticket`]): they log in again.
    AlreadyLinked,
    /// None belongs to this person, and the login name of the new one is taken.
    LoginTaken,
    /// The account with this id is disabled.
    Disabled(i64),
    /// The groups would take the role from the account with this id, the last usable admin.
    LastAdmin(i64),
    /// The account lacks the second factor it needs, and its time to set one up is over (ADR 0080): no session starts. The role that the
    /// provider says is set all the same.
    FactorOverdue {
        /// The account.
        user_id: i64,
        /// As for [`ProviderLogin::LoggedIn`].
        service_accounts_to_check: Vec<String>,
    },
}

/// Result of [`Database::link_identity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityLink {
    /// Linked; the other sessions of the account ended.
    Linked(Identity),
    /// The person belongs to another account here; nothing was changed.
    Taken,
    /// The settings name another issuer now, or none; nothing was changed.
    NotConfigured,
    /// The account has an identity of this issuer already, this one or another; nothing was changed.
    AlreadyLinked,
    /// The session ended meanwhile; nothing was changed.
    NoSession,
}

/// Result of [`Database::unlink_identity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityUnlink {
    /// Removed (or would be, in a dry run).
    Unlinked(Identity),
    /// The account has no such identity.
    Unknown,
    /// It is the only way left to log in.
    LastLogin,
    /// The session ended meanwhile; nothing was changed.
    NoSession,
}

/// Result of [`Database::step_up_with_identity`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityStepUp {
    /// The session is stepped up and has new tokens.
    Accepted,
    /// The person at the provider is not the one of this account; nothing was changed.
    NotLinked,
    /// The session ended meanwhile; nothing was changed.
    NoSession,
}

/// The issuer of the settings group `oidc`, `None` when there is none.
fn configured_issuer(conn: &Connection) -> Result<Option<String>, DbError> {
    Ok(conn
        .query_row(
            "SELECT json_extract(body, '$.issuer') FROM resources
             WHERE kind = 'settings' AND key = ?1",
            [Oidc::GROUP],
            |row| row.get(0),
        )
        .optional()?)
}

/// The accounts that a write of the settings group `oidc` keeps from logging in through the provider, because
/// its issuer changes or goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LostLogins {
    /// How many are linked with the old issuer and not with the new one.
    pub accounts: u32,
    /// How many of them have neither a password nor a passkey. A passkey of another app address counts as one:
    /// the store does not know the address.
    pub without_other_login: u32,
}

/// The issuer in a document of the group; `None` also for one that is no document.
fn issuer_in(conn: &Connection, body: Option<&str>) -> Result<Option<String>, DbError> {
    Ok(conn.query_row(
        "SELECT CASE WHEN json_valid(?1) THEN json_extract(?1, '$.issuer') END",
        [body],
        |row| row.get(0),
    )?)
}

/// Who loses the login through the provider when the resource `kind`/`key` changes from the document `before` to
/// `after`; `None` for nobody, and for every other resource than the group `oidc`.
pub(crate) fn lost_logins(
    conn: &Connection,
    (kind, key): (&str, &str),
    before: Option<&str>,
    after: Option<&str>,
) -> Result<Option<LostLogins>, DbError> {
    if (kind, key) != ("settings", Oidc::GROUP) {
        return Ok(None);
    }
    let Some(old) = issuer_in(conn, before)? else {
        return Ok(None);
    };
    let lost = conn.query_row(
        "SELECT COUNT(*), COUNT(*) FILTER (WHERE
             NOT EXISTS (SELECT 1 FROM credentials c WHERE c.user_id = u.id AND c.kind = 'password')
             AND NOT EXISTS (SELECT 1 FROM passkeys p WHERE p.user_id = u.id))
         FROM users u
         WHERE EXISTS (SELECT 1 FROM oidc_identities i WHERE i.user_id = u.id AND i.issuer = ?1)
           AND NOT EXISTS (SELECT 1 FROM oidc_identities i WHERE i.user_id = u.id AND i.issuer = ?2)",
        params![old, issuer_in(conn, after)?],
        |row| {
            Ok(LostLogins {
                accounts: row.get(0)?,
                without_other_login: row.get(1)?,
            })
        },
    )?;
    Ok((lost.accounts > 0).then_some(lost))
}

/// Whether the settings name `issuer`: they may have changed since the login began.
fn is_configured(conn: &Connection, issuer: &str) -> Result<bool, DbError> {
    Ok(configured_issuer(conn)?.as_deref() == Some(issuer))
}

/// The identities of an account, oldest first.
fn identities_of(conn: &Connection, user_id: i64) -> Result<Vec<Identity>, DbError> {
    let configured = configured_issuer(conn)?;
    let from = |row: &Row<'_>| {
        let issuer: String = row.get(1)?;
        Ok(Identity {
            id: row.get(0)?,
            user_id,
            usable: configured.as_ref() == Some(&issuer),
            issuer,
            created_at: row.get(2)?,
            last_login_at: row.get(3)?,
        })
    };
    let mut statement = conn.prepare(
        "SELECT id, issuer, created_at, last_login_at FROM oidc_identities
         WHERE user_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map([user_id], from)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Whether an account can log in through the provider of the settings, with another identity than
/// `except`.
pub(crate) fn has_usable_identity(
    conn: &Connection,
    user_id: i64,
    except: Option<i64>,
) -> Result<bool, DbError> {
    Ok(identities_of(conn, user_id)?
        .iter()
        .any(|identity| identity.usable && Some(identity.id) != except))
}

/// The identity of a person at a provider: its id and the account it belongs to.
fn find(conn: &Connection, issuer: &str, subject: &str) -> Result<Option<(i64, i64)>, DbError> {
    Ok(conn
        .query_row(
            "SELECT id, user_id FROM oidc_identities WHERE issuer = ?1 AND subject = ?2",
            [issuer, subject],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// Stores that a person belongs to an account, audited as `identity.linked`. Returns its id.
fn insert(
    tx: &Transaction<'_>,
    user_id: i64,
    person: &ProviderPerson<'_>,
    now: i64,
) -> Result<i64, DbError> {
    let _rows = tx.execute(
        "INSERT INTO oidc_identities (user_id, issuer, subject, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![user_id, person.issuer, person.subject, now],
    )?;
    let id = tx.last_insert_rowid();
    note(tx, now, user_id, "identity.linked", id)?;
    Ok(id)
}

/// Audits what an account did with an identity.
fn note(
    tx: &Transaction<'_>,
    now: i64,
    user_id: i64,
    action: &str,
    id: i64,
) -> Result<(), DbError> {
    let who = actor(user_id);
    audit(tx, now, Some(&who), action, IDENTITY_KIND, &id.to_string())
}

/// What the groups of a login do to the role of an account.
enum RoleOfLogin {
    /// It is as they say now; the service accounts to look at when an admin was demoted.
    Settled(Vec<String>),
    /// They would take the last usable admin; nothing was changed.
    LastAdmin,
}

/// Gives `user` the role the provider says, by the rules of a change by an admin (ADR 0033, ADR 0037).
fn settle_role(
    tx: &Transaction<'_>,
    user: &User,
    role: Option<Role>,
    now: i64,
) -> Result<RoleOfLogin, DbError> {
    let Some(role) = role.filter(|role| *role != user.role) else {
        return Ok(RoleOfLogin::Settled(Vec::new()));
    };
    // The account is an active person here, so the password is what is left of "usable".
    let password = has_password(tx, user.id)?;
    if takes_the_last_admin(
        user.role == Role::Admin && password,
        role == Role::Admin && password,
        another_usable_admin(tx, user.id)?,
    ) {
        return Ok(RoleOfLogin::LastAdmin);
    }
    let _ended = change_role(tx, user, role, Some(&provider_actor(user.id)), now)?;
    Ok(RoleOfLogin::Settled(if user.role == Role::Admin {
        service_accounts_to_check(tx, now)?
    } else {
        Vec::new()
    }))
}

impl Database {
    /// The identities of an account, oldest first.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn identities(&self, user_id: i64) -> Result<Vec<Identity>, DbError> {
        identities_of(&*self.lock()?, user_id)
    }

    /// Logs a person of the provider in. When no account belongs to them, `create` is made (without a
    /// password) and linked; without it the login is refused. The role is set first, then the session starts.
    /// The login counts as a step-up from the moment the person proved who they are at the provider
    /// ([`ProviderPerson::proven_at`]), and as none when that is not known.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn complete_provider_login(
        &self,
        person: &ProviderPerson<'_>,
        create: Option<&ProvidedAccount<'_>>,
        start: &SessionStart,
        timeouts: &Timeouts,
        now: i64,
    ) -> Result<ProviderLogin, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if !is_configured(&tx, person.issuer)? {
            return Ok(ProviderLogin::Unknown);
        }
        let known = find(&tx, person.issuer, person.subject)?;
        let (id, user_id) = match (known, create) {
            (Some(_known), Some(account)) if account.with_ticket => {
                return Ok(ProviderLogin::AlreadyLinked);
            }
            (Some(known), _) => known,
            (None, None) => return Ok(ProviderLogin::Unknown),
            (None, Some(account)) => {
                if taken(&tx, "login", account.login.as_str())? {
                    return Ok(ProviderLogin::LoginTaken);
                }
                let email = match account.email {
                    Some(email) if !taken(&tx, "email", email.as_str())? => Some(email),
                    _ => None,
                };
                // Without a role yet, so that the one the groups give has its audit row.
                let created = insert_person(&tx, account.login, email, Role::User, None, now)?;
                if restricts_new_accounts(&tx)? {
                    mark(
                        &tx,
                        created.id,
                        true,
                        Some(&provider_actor(created.id)),
                        now,
                    )?;
                }
                (insert(&tx, created.id, person, now)?, created.id)
            }
        };
        if is_disabled(&tx, user_id)? {
            return Ok(ProviderLogin::Disabled(user_id));
        }
        let user = read_user(&tx, user_id)?.ok_or(DbError::UnknownUser(user_id))?;
        let service_accounts_to_check = match settle_role(&tx, &user, person.role, now)? {
            RoleOfLogin::Settled(names) => names,
            RoleOfLogin::LastAdmin => return Ok(ProviderLogin::LastAdmin(user_id)),
        };
        // After the role, which decides whether a factor is asked for. The new role stays, whatever becomes of the login.
        if hold_of(&tx, user_id)? == Hold::Locked {
            let _is_noted = audit_sparsely(
                &tx,
                now,
                Some(&actor(user_id)),
                LOGIN_FACTOR_OVERDUE,
                USER_KIND,
                &user_id.to_string(),
            )?;
            tx.commit()?;
            return Ok(ProviderLogin::FactorOverdue {
                user_id,
                service_accounts_to_check,
            });
        }
        let _rows = tx.execute(
            "UPDATE oidc_identities SET last_login_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        note(&tx, now, user_id, "identity.login", id)?;
        // A session that was over for want of this login does not come back with it. A token does: it says that it waits.
        if access_is_over(&tx, user_id, now)? {
            let _ended = end_all(&tx, user_id, None, SESSIONS_ENDED_BY_PROVIDER_ONLY, now)?;
        }
        note_vouched(&tx, user_id, now)?;
        let new = NewSession {
            user_id,
            token_hash: start.tokens.token_hash,
            csrf_hash: start.tokens.csrf_hash,
            replaces: start.replaces,
            max_per_user: start.max_per_user,
        };
        let mut session = insert_session(&tx, &new, SignedInWith::Provider, timeouts, now)?;
        // Without a mark the login itself would count, and it proves nothing about when.
        let mark = person.proven_at.map_or(NO_PROOF, |at| at.min(now));
        let _rows = tx.execute(
            "UPDATE sessions SET stepped_up_at = ?1 WHERE id = ?2",
            params![mark, session.id],
        )?;
        session.stepped_up_at = Some(mark);
        tx.commit()?;
        Ok(ProviderLogin::LoggedIn {
            session,
            service_accounts_to_check,
        })
    }

    /// Links a person of the provider to the account `user_id` for its session `session_id`, which asked
    /// for it after a fresh step-up. Every other session of the account ends and this one gets new tokens.
    ///
    /// # Errors
    ///
    /// [`DbError::CredentialEnded`], [`DbError::Sqlite`] (also for an unknown account) or
    /// [`DbError::Poisoned`].
    pub fn link_identity(
        &self,
        user_id: i64,
        person: &ProviderPerson<'_>,
        session_id: i64,
        rotation: &Rotation,
        now: i64,
    ) -> Result<IdentityLink, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if !is_configured(&tx, person.issuer)? {
            return Ok(IdentityLink::NotConfigured);
        }
        if find(&tx, person.issuer, person.subject)?.is_some_and(|(_id, owner)| owner != user_id) {
            return Ok(IdentityLink::Taken);
        }
        if identities_of(&tx, user_id)?
            .iter()
            .any(|identity| identity.issuer == person.issuer)
        {
            return Ok(IdentityLink::AlreadyLinked);
        }
        let id = insert(&tx, user_id, person, now)?;
        note_vouched(&tx, user_id, now)?;
        record_change(&tx, user_id, SignInChange::ProviderLinked, now)?;
        let _ended = end_other_sessions(&tx, user_id, Some(session_id), now)?;
        if !rotate_in(&tx, session_id, rotation, now)? {
            return Ok(IdentityLink::NoSession);
        }
        let linked = identities_of(&tx, user_id)?
            .into_iter()
            .find(|identity| identity.id == id)
            .ok_or(DbError::Corrupt("an identity is gone after it was stored"))?;
        tx.commit()?;
        Ok(IdentityLink::Linked(linked))
    }

    /// Removes an identity, unless it is the last way to log in: the account has no password, no passkey
    /// that `is_usable` and no other identity of the configured issuer. Every session of the account ends
    /// except `keep`, which gets new tokens.
    ///
    /// # Errors
    ///
    /// [`DbError::CredentialEnded`], [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn unlink_identity(
        &self,
        user_id: i64,
        id: i64,
        is_usable: IsUsable<'_>,
        keep: Option<(i64, Rotation)>,
        ctx: &WriteContext,
    ) -> Result<IdentityUnlink, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(previous) = identities_of(&tx, user_id)?
            .into_iter()
            .find(|identity| identity.id == id)
        else {
            return Ok(IdentityUnlink::Unknown);
        };
        if !keeps_a_login(
            has_password(&tx, user_id)?,
            has_usable_passkey(&tx, user_id, is_usable, None)?,
            has_usable_identity(&tx, user_id, Some(id))?,
        ) {
            return Ok(IdentityUnlink::LastLogin);
        }
        let _rows = tx.execute("DELETE FROM oidc_identities WHERE id = ?1", [id])?;
        audit(
            &tx,
            ctx.now,
            ctx.actor.as_deref(),
            "identity.unlinked",
            IDENTITY_KIND,
            &id.to_string(),
        )?;
        record_change(&tx, user_id, SignInChange::ProviderUnlinked, ctx.now)?;
        let _ended = forget_challenges(&tx, user_id)?;
        let _ended = end_other_sessions(&tx, user_id, keep.map(|(session, _)| session), ctx.now)?;
        if let Some((session, rotation)) = keep
            && !rotate_in(&tx, session, &rotation, ctx.now)?
        {
            return Ok(IdentityUnlink::NoSession);
        }
        finish(tx, ctx.dry_run)?;
        Ok(IdentityUnlink::Unlinked(previous))
    }

    /// Marks a session of the account `user_id` as stepped up since `proven_at`, when the person proved
    /// who they are at the provider, and gives it new tokens. The person has to be the one of the account.
    ///
    /// # Errors
    ///
    /// [`DbError::CredentialEnded`], [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn step_up_with_identity(
        &self,
        user_id: i64,
        session_id: i64,
        (issuer, subject): (&str, &str),
        proven_at: i64,
        rotation: &Rotation,
        now: i64,
    ) -> Result<IdentityStepUp, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let configured = is_configured(&tx, issuer)?;
        let known = find(&tx, issuer, subject)?.filter(|(_id, owner)| *owner == user_id);
        let Some((id, _owner)) = known.filter(|_known| configured) else {
            return Ok(IdentityStepUp::NotLinked);
        };
        note(&tx, now, user_id, "identity.step_up", id)?;
        note_vouched(&tx, user_id, now)?;
        let marked = tx.execute(
            "UPDATE sessions SET stepped_up_at = ?1 WHERE id = ?2 AND user_id = ?3",
            params![proven_at.min(now), session_id, user_id],
        )?;
        if marked != 1 || !rotate_in(&tx, session_id, rotation, now)? {
            return Ok(IdentityStepUp::NoSession);
        }
        tx.commit()?;
        Ok(IdentityStepUp::Accepted)
    }
}

#[cfg(test)]
#[path = "identities_tests.rs"]
mod tests;
