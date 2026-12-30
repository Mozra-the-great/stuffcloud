//! Local accounts (A-03, ADR 0005 addendum "local accounts"): passwords, registration,
//! invitations and password resets.
//!
//! - A password is stored as its Argon2id PHC string in `credentials` (kind `password`, at
//!   most one per account). This crate never sees a plaintext password; `app` hashes.
//! - Invitations and reset tokens are 32 random bytes held by their recipient; the database
//!   stores their SHA-256 hash ([`crate::token_hash`]). Both are single use: the row is deleted
//!   when it is redeemed, so a token can never be redeemed twice, even by two requests at the
//!   same time (each redemption runs in one write transaction).
//! - Every change is a security event in the audit log with internal ids only (`user:<id>`
//!   as the actor, an id as the key): no login name, e-mail address, token or address.
//! - A login checks the password outside any transaction (Argon2 is slow), so what it writes
//!   afterwards is conditional: [`Database::complete_password_login`] acts only while the stored
//!   hash is still the one the password was checked against. A reset or change that committed in
//!   between wins; the login starts nothing and never writes a new hash of the old password
//!   (#307). The second step ([`Database::complete_second_step`]) rests on the same rule: a reset
//!   or change ends the open challenges of the account in its own transaction. So does a password
//!   change ([`Database::change_password`], #327): it replaces only the password it was checked
//!   against.
//! - A reset link records where it came from ([`ResetOrigin`]): only the operator's command line
//!   reaches an admin account, and only a link the owner asked for is replaced by the owner's
//!   next request (#307).
//! - An invitation or a reset link that was made while the clock ran ahead is over once the clock is
//!   right again ([`latest_start`], #43), and it holds back no new reset mail.

use std::fmt;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use stuffcloud_core::account::{Email, Identifier, Login};
use stuffcloud_core::policy::Hold;
use stuffcloud_core::provider_only::ProviderAccess;
use stuffcloud_core::session::{HOUR_MS, Role, SignedInWith, Timeouts, UserKind, latest_start};
use stuffcloud_core::sign_in_change::SignInChange;

use crate::admin_accounts::is_disabled;
use crate::auth::{
    NewSession, Session, USER_KIND, User, actor, audit, audit_sparsely, end_all, insert_session,
    read_user, user_from,
};
use crate::edit_links::end_account_links;
use crate::factor_times::LOGIN_FACTOR_OVERDUE;
use crate::passkeys::{IsUsable, has_usable_passkey, second_step_on};
use crate::provider_only::access_of;
use crate::required_factors::hold_of;
use crate::second_factor::{
    LOGIN_SECOND_STEP_STARTED, forget_challenges, insert_challenge, is_active, purge_challenges,
    purge_pending_totp, purge_window_failures,
};
use crate::sign_in_changes::record as record_change;
use crate::tokens::revoke_account_tokens;
use crate::{Database, DbError, TokenHash};

/// Audit kind of invitation rows.
pub const INVITATION_KIND: &str = "invitation";

/// Most invitations that may be pending at once; creating more is refused, so a stolen admin
/// session cannot fill the database.
pub const MAX_PENDING_INVITATIONS: usize = 1000;

/// An account with its stored password, as the login needs it.
#[derive(Clone, PartialEq, Eq)]
pub struct PasswordRecord {
    /// The account.
    pub user: User,
    /// The Argon2id PHC string; `None` when the account has no password (a service account or
    /// one that only logs in through the identity provider).
    pub hash: Option<String>,
}

/// Leaves the password hash out.
impl fmt::Debug for PasswordRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordRecord")
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// What an account shows about itself (`GET /api/v1/account`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// The account.
    pub user: User,
    /// The e-mail address.
    pub email: Option<String>,
    /// Whether the account has a password.
    pub has_password: bool,
    /// What is known of it when it logs in through the provider only ([`crate::provider_only`]).
    pub provider_access: Option<ProviderAccess>,
}

/// An account to create.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct NewAccount<'a> {
    /// Login name.
    pub login: &'a Login,
    /// E-mail address.
    pub email: Option<&'a Email>,
    /// Role.
    pub role: Role,
    /// The Argon2id PHC string of the password.
    pub password_hash: &'a str,
}

/// Leaves the password hash out.
impl fmt::Debug for NewAccount<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewAccount")
            .field("login", &self.login)
            .field("email", &self.email)
            .field("role", &self.role)
            .finish_non_exhaustive()
    }
}

/// Result of [`Database::register`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Registration {
    /// The account was created (and the invitation, if any, used up).
    Created(User),
    /// Another account has this login name.
    LoginTaken,
    /// Another account has this e-mail address.
    EmailTaken,
    /// The invitation does not exist (any more) or has expired.
    InvitationInvalid,
    /// The invitation is for another e-mail address.
    InvitationForAnotherEmail,
}

/// A pending invitation (never its token).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    /// Internal id (to revoke it).
    pub id: i64,
    /// The only e-mail address that may use it, if any.
    pub email: Option<String>,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Unix milliseconds.
    pub expires_at: i64,
    /// The login name of the account that made it, as it is now; `None` for the operator.
    pub created_by: Option<String>,
    /// The audit actor of its creation: the account and the credential it used. `None` for the
    /// operator, and when the row is gone (a clock that was set back, ADR 0035).
    pub actor: Option<String>,
}

/// The pending invitations at `?1` that began at `?2` or before, oldest first. The action is written out so that the partial index
/// of migration 0017 serves the look for the audit row (#399).
const PENDING_INVITATIONS: &str = "SELECT i.id, i.email, i.created_at, i.expires_at, u.login,
        (SELECT a.actor FROM audit_log a WHERE a.action = 'invitation.created'
            AND a.kind = 'invitation' AND a.key = CAST(i.id AS TEXT))
     FROM invitations i LEFT JOIN users u ON u.id = i.created_by
     WHERE i.expires_at > ?1 AND i.created_at <= ?2 ORDER BY i.id";

/// Result of [`Database::create_invitation`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvitationOutcome {
    /// Stored.
    Created(Invitation),
    /// [`MAX_PENDING_INVITATIONS`] are pending already.
    TooMany,
}

/// Result of [`Database::issue_password_reset`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResetIssue {
    /// The token is stored (any older one of the account is replaced).
    Issued(User),
    /// No account has this login name.
    UnknownUser,
    /// The account is a service account, which has no password.
    ServiceAccount,
    /// The account is an admin and the link was asked for through the API: reset links for
    /// admin accounts come only from the operator's command line, so a stolen admin session
    /// cannot take over another admin account (#147).
    AdminAccount,
    /// The account was an admin, is none now and the link was asked for through the API: lowering
    /// the role of an account first must not open it (#388).
    FormerAdmin,
    /// The account is disabled: a link would not work until it is enabled, and none is left
    /// waiting for that moment.
    Disabled,
}

/// Result of [`Database::issue_password_reset_for_mail`]. Everything but `Issued` means that no
/// mail is sent; the caller answers all of them alike, so the answer tells nothing about which
/// accounts exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailedReset {
    /// The token is stored (any older one of the account is replaced); send it to `email`.
    Issued {
        /// The account.
        user: User,
        /// The address stored for the account, the only one a mail may go to.
        email: String,
    },
    /// No account has this login name or address.
    UnknownUser,
    /// The account is a service account, which has no password.
    ServiceAccount,
    /// The account is or was an admin: its links come only from the operator's command line, so a
    /// hijacked mailbox is not enough to take over an admin account.
    AdminAccount,
    /// The account is disabled.
    Disabled,
    /// The account has no password: it logs in through the provider, and a mailbox must not become a
    /// second way in (ADR 0043). An admin or the operator can still issue a link.
    NoPassword,
    /// The account has no e-mail address.
    NoAddress,
    /// The account gets no mail now, and nothing is changed: a token was issued for it less than
    /// the cool-down ago, or [`MAX_MAILED_PER_HOUR`] mails were requested for it in the last hour,
    /// or a link of an admin or the operator for it is still valid (a request must not void it,
    /// [`ResetOrigin`]). Nobody can void the
    /// link in a person's inbox by asking again and again, nor flood the mailbox.
    Cooldown,
}

/// Most reset mails one account is sent in an hour (however many clients ask).
pub const MAX_MAILED_PER_HOUR: i64 = 3;

/// Where a password reset link came from (`password_resets.origin`, migration 0010, #307).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetOrigin {
    /// The operator's command line on the host: the only origin that reaches an admin account.
    Operator,
    /// An admin through the API.
    Admin,
    /// The account's owner asked for it by e-mail: the only origin the owner's next request may
    /// replace.
    SelfService,
}

impl ResetOrigin {
    /// The stored name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Admin => "admin",
            Self::SelfService => "self",
        }
    }

    /// The origin of a stored name.
    ///
    /// # Errors
    ///
    /// [`DbError::Corrupt`] for a name the table's CHECK constraint does not allow.
    pub fn parse(name: &str) -> Result<Self, DbError> {
        match name {
            "operator" => Ok(Self::Operator),
            "admin" => Ok(Self::Admin),
            "self" => Ok(Self::SelfService),
            _ => Err(DbError::Corrupt("unknown reset link origin")),
        }
    }

    /// Whether a link of this origin may set the password of an account; `operator_only`: it is or
    /// was an admin, so only the operator's link does (#147, #307, #388).
    #[must_use]
    pub fn reaches(self, operator_only: bool) -> bool {
        !operator_only || self == Self::Operator
    }
}

/// What a login does once the password matched ([`Database::complete_password_login`]).
#[derive(Clone, Copy)]
pub struct CheckedLogin<'a> {
    /// The session to start when the account has no second factor.
    pub session: &'a NewSession,
    /// The hash of the challenge token to open when it has one.
    pub challenge: &'a TokenHash,
    /// The stored hash the password was checked against.
    pub verified: &'a str,
    /// A new hash of the password with the current parameters, when the stored one was made
    /// with other ones.
    pub rehash: Option<&'a str>,
    /// Which passkeys can log in now: whether one of the account can be the second step.
    pub is_usable: IsUsable<'a>,
}

/// Says whose login it is and leaves every hash out.
impl fmt::Debug for CheckedLogin<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CheckedLogin")
            .field("user_id", &self.session.user_id)
            .finish_non_exhaustive()
    }
}

/// What can be the second step of an account besides a recovery code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecondStepMethods {
    /// A code of the authenticator app.
    pub totp: bool,
    /// A passkey that can log in now.
    pub passkey: bool,
}

/// Result of [`Database::complete_password_login`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordLogin {
    /// The account has no second factor: the session is started.
    Session(Session),
    /// The account has a second factor: the challenge is open until `expires_at` (Unix
    /// milliseconds); nothing is logged in yet.
    Challenge {
        /// When the challenge expires.
        expires_at: i64,
        /// What the second step can be.
        methods: SecondStepMethods,
    },
    /// The password changed after it was checked (a reset or a change committed in between):
    /// nothing was written, the login failed.
    PasswordChanged,
    /// The account lacks the second factor it needs, and its time to set one up is over (ADR 0080): no session starts. Only an
    /// admin or the operator changes that.
    FactorOverdue,
}

/// The stored password (its PHC string) of an account, if it has one. A disabled account counts as
/// one without a password, also when it was disabled after the password was checked.
pub(crate) fn stored_password(conn: &Connection, user_id: i64) -> Result<Option<String>, DbError> {
    Ok(conn
        .query_row(
            "SELECT c.data FROM credentials c JOIN users u ON u.id = c.user_id
             WHERE c.user_id = ?1 AND c.kind = 'password' AND u.disabled_at IS NULL",
            [user_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// Whether an account has a password, also while it is disabled: what is left of the account, not who
/// may log in now ([`stored_password`]).
pub(crate) fn has_password(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM credentials WHERE user_id = ?1 AND kind = 'password')",
        [user_id],
        |row| row.get(0),
    )?)
}

/// Result of [`Database::change_password`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordChange {
    /// The new password is stored.
    Changed {
        /// Other sessions of the account that ended.
        ended_sessions: usize,
    },
    /// The stored password is no longer the one that was checked: nothing was written.
    PasswordChanged,
}

/// Reads an account and its password by login name or e-mail address. The password of a disabled
/// account is not returned: its login then does what one of an account without a password does, with
/// the same answer after the same work.
pub(crate) fn read_record(
    conn: &Connection,
    identifier: &Identifier,
) -> Result<Option<PasswordRecord>, DbError> {
    let (column, value) = match identifier {
        Identifier::Login(login) => ("login", login.as_str()),
        Identifier::Email(email) => ("email", email.as_str()),
    };
    let sql = format!(
        "SELECT u.id, u.login, u.kind, u.role, u.created_at, c.data
         FROM users u LEFT JOIN credentials c
              ON c.user_id = u.id AND c.kind = 'password' AND u.disabled_at IS NULL
         WHERE u.{column} = ?1"
    );
    let row: Option<(i64, String, String, String, i64, Option<String>)> = conn
        .query_row(&sql, [value], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .optional()?;
    row.map(|(id, login, kind, role, created_at, hash)| {
        Ok(PasswordRecord {
            user: user_from(id, login, &kind, &role, created_at)?,
            hash,
        })
    })
    .transpose()
}

/// Whether a value of a `users` column is taken.
pub(crate) fn taken(conn: &Connection, column: &str, value: &str) -> Result<bool, DbError> {
    Ok(conn.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM users WHERE {column} = ?1)"),
        [value],
        |row| row.get(0),
    )?)
}

/// Inserts an account with its password, audited as `user.created` by `actor` (the account
/// itself when `None`).
pub(crate) fn insert_account(
    tx: &Transaction<'_>,
    account: &NewAccount<'_>,
    actor_override: Option<&str>,
    now: i64,
) -> Result<User, DbError> {
    let user = insert_person(
        tx,
        account.login,
        account.email,
        account.role,
        actor_override,
        now,
    )?;
    let _rows = tx.execute(
        "INSERT INTO credentials (user_id, kind, data, created_at) VALUES (?1, 'password', ?2, ?3)",
        params![user.id, account.password_hash, now],
    )?;
    Ok(user)
}

/// Inserts an account without a password, audited as [`insert_account`] does.
pub(crate) fn insert_person(
    tx: &Transaction<'_>,
    login: &Login,
    email: Option<&Email>,
    role: Role,
    actor_override: Option<&str>,
    now: i64,
) -> Result<User, DbError> {
    let _rows = tx.execute(
        "INSERT INTO users (login, kind, role, email, created_at, updated_at)
         VALUES (?1, 'person', ?2, ?3, ?4, ?4)",
        params![login.as_str(), role.as_str(), email.map(Email::as_str), now],
    )?;
    let id = tx.last_insert_rowid();
    let own = actor(id);
    audit(
        tx,
        now,
        Some(actor_override.unwrap_or(&own)),
        "user.created",
        USER_KIND,
        &id.to_string(),
    )?;
    Ok(User {
        id,
        login: login.as_str().to_owned(),
        kind: UserKind::Person,
        role,
        created_at: now,
    })
}

/// The invitation of a token hash, if it is still valid at `now`.
fn valid_invitation(
    conn: &Connection,
    hash: &TokenHash,
    now: i64,
) -> Result<Option<(i64, Option<String>)>, DbError> {
    Ok(conn
        .query_row(
            "SELECT id, email FROM invitations
             WHERE token_hash = ?1 AND expires_at > ?2 AND created_at <= ?3",
            params![&hash[..], now, latest_start(now)],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// Whether the stored password of an account is exactly `expected` (a PHC string: every hash
/// has its own salt, so an equal string is the same password set by the same write).
pub(crate) fn password_is(
    conn: &Connection,
    user_id: i64,
    expected: &str,
) -> Result<bool, DbError> {
    Ok(stored_password(conn, user_id)?.as_deref() == Some(expected))
}

/// Whether only the operator's reset link works for the account: it is an admin, or it was one and
/// the operator has not taken the mark away (#388). Otherwise an admin who may not reset another
/// admin's password would lower the role first, set it, and raise the role again.
pub(crate) fn operator_only(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM users
                        WHERE id = ?1 AND (role = 'admin' OR admin_until IS NOT NULL))",
        [user_id],
        |row| row.get(0),
    )?)
}

/// The reset link of a token hash and its account, when it is valid at `now` and its origin
/// reaches the account ([`ResetOrigin::reaches`]).
fn valid_reset(
    conn: &Connection,
    hash: &TokenHash,
    now: i64,
) -> Result<Option<(i64, User)>, DbError> {
    let found: Option<(i64, i64, String)> = conn
        .query_row(
            "SELECT id, user_id, origin FROM password_resets
             WHERE token_hash = ?1 AND expires_at > ?2 AND created_at <= ?3",
            params![&hash[..], now, latest_start(now)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((id, user_id, origin)) = found else {
        return Ok(None);
    };
    let user = read_user(conn, user_id)?.ok_or(DbError::UnknownUser(user_id))?;
    Ok(ResetOrigin::parse(&origin)?
        .reaches(operator_only(conn, user_id)?)
        .then_some((id, user)))
}

/// Replaces the password of an account (or adds one).
fn store_password(
    conn: &Transaction<'_>,
    user_id: i64,
    hash: &str,
    now: i64,
) -> Result<(), DbError> {
    let _rows = conn.execute(
        "INSERT INTO credentials (user_id, kind, data, created_at) VALUES (?1, 'password', ?2, ?3)
         ON CONFLICT (user_id) WHERE kind = 'password' DO UPDATE SET data = excluded.data,
             created_at = excluded.created_at, last_used_at = NULL",
        params![user_id, hash, now],
    )?;
    let _rows = conn.execute(
        "UPDATE users SET updated_at = ?1 WHERE id = ?2",
        params![now, user_id],
    )?;
    Ok(())
}

/// The write of a new password, in the caller's transaction ([`Database::set_password`]).
fn replace_password(
    tx: &Transaction<'_>,
    user_id: i64,
    hash: &str,
    keep: Option<i64>,
    now: i64,
) -> Result<usize, DbError> {
    if read_user(tx, user_id)?.is_none() {
        return Err(DbError::UnknownUser(user_id));
    }
    store_password(tx, user_id, hash, now)?;
    let _resets = tx.execute("DELETE FROM password_resets WHERE user_id = ?1", [user_id])?;
    // A challenge proves "the password was right": the old password's proof ends with it.
    let _challenges = forget_challenges(tx, user_id)?;
    let who = actor(user_id);
    audit(
        tx,
        now,
        Some(&who),
        "password.changed",
        USER_KIND,
        &user_id.to_string(),
    )?;
    record_change(tx, user_id, SignInChange::PasswordChanged, now)?;
    let ended = tx.execute(
        "DELETE FROM sessions WHERE user_id = ?1 AND id IS NOT ?2",
        params![user_id, keep],
    )?;
    if ended > 0 {
        audit(
            tx,
            now,
            Some(&who),
            "session.ended_by_password_change",
            USER_KIND,
            &user_id.to_string(),
        )?;
    }
    Ok(ended)
}

impl Database {
    /// The account a login form names, with its password.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn password_record(
        &self,
        identifier: &Identifier,
    ) -> Result<Option<PasswordRecord>, DbError> {
        read_record(&*self.lock()?, identifier)
    }

    /// The stored password (its PHC string) of an account by its internal id; `None` when the
    /// account has none or does not exist.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn password_hash(&self, user_id: i64) -> Result<Option<String>, DbError> {
        stored_password(&*self.lock()?, user_id)
    }

    /// An account by login name.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn user_by_login(&self, login: &Login) -> Result<Option<User>, DbError> {
        Ok(
            read_record(&*self.lock()?, &Identifier::Login(login.clone()))?
                .map(|record| record.user),
        )
    }

    /// What an account shows about itself.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn profile(&self, user_id: i64) -> Result<Option<Profile>, DbError> {
        let conn = self.lock()?;
        let Some(user) = read_user(&conn, user_id)? else {
            return Ok(None);
        };
        let (email, has_password): (Option<String>, bool) = conn.query_row(
            "SELECT email, EXISTS (SELECT 1 FROM credentials
                                   WHERE user_id = ?1 AND kind = 'password')
             FROM users WHERE id = ?1",
            [user_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(Some(Profile {
            user,
            email,
            has_password,
            provider_access: access_of(&conn, user_id)?,
        }))
    }

    /// Registers an account (sign-up). With an invitation, the invitation must be valid at
    /// `now` (and, if it names an e-mail address, the account must have that address); it is
    /// used up in the same transaction. The invitation is checked before the login name and
    /// the address, so without a valid invitation nothing can be learnt about existing
    /// accounts.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]; refusals are [`Registration`] values.
    pub fn register(
        &self,
        account: &NewAccount<'_>,
        invitation: Option<&TokenHash>,
        now: i64,
    ) -> Result<Registration, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let used = match invitation {
            None => None,
            Some(hash) => match valid_invitation(&tx, hash, now)? {
                None => return Ok(Registration::InvitationInvalid),
                Some((_id, Some(email)))
                    if Some(email.as_str()) != account.email.map(Email::as_str) =>
                {
                    return Ok(Registration::InvitationForAnotherEmail);
                }
                Some((id, _email)) => Some(id),
            },
        };
        if taken(&tx, "login", account.login.as_str())? {
            return Ok(Registration::LoginTaken);
        }
        if let Some(email) = account.email
            && taken(&tx, "email", email.as_str())?
        {
            return Ok(Registration::EmailTaken);
        }
        let created = insert_account(&tx, account, None, now)?;
        if let Some(id) = used {
            let _rows = tx.execute("DELETE FROM invitations WHERE id = ?1", [id])?;
            audit(
                &tx,
                now,
                Some(&actor(created.id)),
                "invitation.used",
                INVITATION_KIND,
                &id.to_string(),
            )?;
        }
        tx.commit()?;
        Ok(Registration::Created(created))
    }

    /// Completes a login whose password matched, in one write transaction, but only while the
    /// stored hash is still `login.verified`: records the time of use and the new hash
    /// (`login.rehash`), then opens the challenge when the account has a second factor, which is noted as
    /// [`LOGIN_SECOND_STEP_STARTED`] at most once a minute, or starts the session when it has none.
    /// It starts none when the time to set one up is over ([`PasswordLogin::FactorOverdue`]). When the password changed after it was checked (a reset or
    /// a change committed during the slow check), nothing is written and the login fails
    /// ([`PasswordLogin::PasswordChanged`]): it neither starts a session for the old password nor
    /// overwrites the new password with a hash of the old one (#307).
    ///
    /// # Errors
    ///
    /// [`DbError::UnknownUser`], [`DbError::NoInteractiveLogin`], [`DbError::Sqlite`],
    /// [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn complete_password_login(
        &self,
        login: &CheckedLogin<'_>,
        timeouts: &Timeouts,
        now: i64,
    ) -> Result<PasswordLogin, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let user_id = login.session.user_id;
        if !password_is(&tx, user_id, login.verified)? {
            return Ok(PasswordLogin::PasswordChanged);
        }
        let _rows = tx.execute(
            "UPDATE credentials SET last_used_at = ?1, data = coalesce(?2, data)
             WHERE user_id = ?3 AND kind = 'password'",
            params![now, login.rehash, user_id],
        )?;
        let outcome = if second_step_on(&tx, user_id)? {
            // Whoever stops here knows the password: the trace of it for the owner and the admin (#43).
            let _is_noted = audit_sparsely(
                &tx,
                now,
                Some(&actor(user_id)),
                LOGIN_SECOND_STEP_STARTED,
                USER_KIND,
                &user_id.to_string(),
            )?;
            PasswordLogin::Challenge {
                expires_at: insert_challenge(&tx, user_id, login.challenge, now)?,
                methods: SecondStepMethods {
                    totp: is_active(&tx, user_id)?,
                    passkey: has_usable_passkey(&tx, user_id, login.is_usable, None)?,
                },
            }
        } else if hold_of(&tx, user_id)? == Hold::Locked {
            // The trace of it for the admin: somebody knows the password.
            let _is_noted = audit_sparsely(
                &tx,
                now,
                Some(&actor(user_id)),
                LOGIN_FACTOR_OVERDUE,
                USER_KIND,
                &user_id.to_string(),
            )?;
            PasswordLogin::FactorOverdue
        } else {
            PasswordLogin::Session(insert_session(
                &tx,
                login.session,
                SignedInWith::Password,
                timeouts,
                now,
            )?)
        };
        tx.commit()?;
        Ok(outcome)
    }

    /// Sets the password of an account, whatever it was: for set-up and tests. A person's change
    /// is [`Database::change_password`]. Deletes the account's open reset token (a link issued
    /// before the change must not undo it) and its open sign-in challenges (a code phished for the
    /// old password must not finish a login), and ends its sessions except `keep`. Returns how
    /// many sessions ended.
    ///
    /// # Errors
    ///
    /// [`DbError::UnknownUser`], [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn set_password(
        &self,
        user_id: i64,
        hash: &str,
        keep: Option<i64>,
        now: i64,
    ) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let ended = replace_password(&tx, user_id, hash, keep, now)?;
        tx.commit()?;
        Ok(ended)
    }

    /// Changes the password of an account from `verified`, the stored hash the current password
    /// was checked against, to `hash`; the rest as [`Database::set_password`], with `keep` as the
    /// session the change was made from. When another change or a reset committed since the check,
    /// nothing is written ([`PasswordChange::PasswordChanged`]): the later password stays (#327).
    ///
    /// # Errors
    ///
    /// [`DbError::UnknownUser`], [`DbError::CredentialEnded`], [`DbError::Sqlite`] or
    /// [`DbError::Poisoned`].
    pub fn change_password(
        &self,
        user_id: i64,
        verified: &str,
        hash: &str,
        keep: Option<i64>,
        now: i64,
    ) -> Result<PasswordChange, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if !password_is(&tx, user_id, verified)? {
            return Ok(PasswordChange::PasswordChanged);
        }
        let ended_sessions = replace_password(&tx, user_id, hash, keep, now)?;
        tx.commit()?;
        Ok(PasswordChange::Changed { ended_sessions })
    }

    /// Stores an invitation. `by` is the admin's internal id and the audit actor, the admin and
    /// the credential they used (`stuffcloud_db::auth::session_actor` or `token_actor`); `None`
    /// for the operator's command line, whose invitations end with nobody's role.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn create_invitation(
        &self,
        hash: &TokenHash,
        email: Option<&Email>,
        by: Option<(i64, &str)>,
        expires_at: i64,
        now: i64,
    ) -> Result<InvitationOutcome, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let pending: i64 = tx.query_row(
            "SELECT COUNT(*) FROM invitations WHERE expires_at > ?1 AND created_at <= ?2",
            [now, latest_start(now)],
            |row| row.get(0),
        )?;
        if usize::try_from(pending).unwrap_or(usize::MAX) >= MAX_PENDING_INVITATIONS {
            return Ok(InvitationOutcome::TooMany);
        }
        let _rows = tx.execute(
            "INSERT INTO invitations (token_hash, email, created_by, created_at, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                &hash[..],
                email.map(Email::as_str),
                by.map(|(admin_id, _actor)| admin_id),
                now,
                expires_at
            ],
        )?;
        let id = tx.last_insert_rowid();
        audit(
            &tx,
            now,
            by.map(|(_admin_id, actor)| actor),
            "invitation.created",
            INVITATION_KIND,
            &id.to_string(),
        )?;
        let created_by = tx
            .query_row(
                "SELECT login FROM users WHERE id = ?1",
                [by.map(|(admin_id, _actor)| admin_id)],
                |row| row.get(0),
            )
            .optional()?;
        tx.commit()?;
        Ok(InvitationOutcome::Created(Invitation {
            id,
            email: email.map(|email| email.as_str().to_owned()),
            created_at: now,
            expires_at,
            created_by,
            actor: by.map(|(_admin_id, actor)| actor.to_owned()),
        }))
    }

    /// The invitations that are still valid at `now`, oldest first.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn pending_invitations(&self, now: i64) -> Result<Vec<Invitation>, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(PENDING_INVITATIONS)?;
        let rows = statement.query_map([now, latest_start(now)], |row| {
            Ok(Invitation {
                id: row.get(0)?,
                email: row.get(1)?,
                created_at: row.get(2)?,
                expires_at: row.get(3)?,
                created_by: row.get(4)?,
                actor: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Revokes an invitation as `actor` (the admin and the credential they used, `None` for the
    /// operator); `false` when
    /// there is none with this id.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn revoke_invitation(
        &self,
        id: i64,
        actor: Option<&str>,
        now: i64,
    ) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let deleted = tx.execute("DELETE FROM invitations WHERE id = ?1", [id])?;
        if deleted > 0 {
            audit(
                &tx,
                now,
                actor,
                "invitation.revoked",
                INVITATION_KIND,
                &id.to_string(),
            )?;
        }
        tx.commit()?;
        Ok(deleted > 0)
    }

    /// Stores a password reset token for an account (replacing an older one). `requested_by` is
    /// the admin who asked for it and the audit actor of the request (the account and the
    /// credential it used, `user:<id>/session` or `user:<id>/token:<id>`, #299, #317), `None`
    /// for the operator's command line; only the command line may issue one for an admin
    /// account or one that was an admin ([`ResetIssue::AdminAccount`],
    /// [`ResetIssue::FormerAdmin`]). The link records its origin
    /// ([`ResetOrigin::Operator`] or [`ResetOrigin::Admin`], #307).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn issue_password_reset(
        &self,
        login: &Login,
        hash: &TokenHash,
        requested_by: Option<(i64, &str)>,
        expires_at: i64,
        now: i64,
    ) -> Result<ResetIssue, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(record) = read_record(&tx, &Identifier::Login(login.clone()))? else {
            return Ok(ResetIssue::UnknownUser);
        };
        let user = record.user;
        if user.kind != UserKind::Person {
            return Ok(ResetIssue::ServiceAccount);
        }
        if user.role == Role::Admin && requested_by.is_some() {
            return Ok(ResetIssue::AdminAccount);
        }
        if requested_by.is_some() && operator_only(&tx, user.id)? {
            return Ok(ResetIssue::FormerAdmin);
        }
        if is_disabled(&tx, user.id)? {
            return Ok(ResetIssue::Disabled);
        }
        let created_by = requested_by.map(|(admin_id, _actor)| admin_id);
        let _rows = tx.execute(
            "INSERT INTO password_resets
                 (token_hash, user_id, created_by, created_at, expires_at, origin)
             VALUES (?1, ?2, ?3, ?4, ?5, CASE WHEN ?3 IS NULL THEN 'operator' ELSE 'admin' END)
             ON CONFLICT (user_id) DO UPDATE SET token_hash = excluded.token_hash,
                 origin = excluded.origin,
                 created_by = excluded.created_by, created_at = excluded.created_at,
                 expires_at = excluded.expires_at",
            params![&hash[..], user.id, created_by, now, expires_at],
        )?;
        audit(
            &tx,
            now,
            requested_by.map(|(_admin_id, actor)| actor),
            "password.reset_issued",
            USER_KIND,
            &user.id.to_string(),
        )?;
        tx.commit()?;
        Ok(ResetIssue::Issued(user))
    }

    /// Stores a password reset token for the account a person named when they asked for a link
    /// by e-mail (self-service, A-10): `identifier` is the typed login name or address. Only a
    /// person's account that is not and was not an admin, has an address, got no token within `cooldown_ms`
    /// and has no valid link of origin `operator` or `admin` gets one ([`MailedReset`]; such a
    /// link answers like the cool-down); an older token of origin `self` is replaced. What lies in the
    /// future (the clock was set back since) holds nothing back. The audit
    /// row names the account by id and no actor (nobody is logged in).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn issue_password_reset_for_mail(
        &self,
        identifier: &Identifier,
        hash: &TokenHash,
        expires_at: i64,
        now: i64,
        cooldown_ms: i64,
    ) -> Result<MailedReset, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(record) = read_record(&tx, identifier)? else {
            return Ok(MailedReset::UnknownUser);
        };
        let user = record.user;
        if user.kind != UserKind::Person {
            return Ok(MailedReset::ServiceAccount);
        }
        if operator_only(&tx, user.id)? {
            return Ok(MailedReset::AdminAccount);
        }
        if is_disabled(&tx, user.id)? {
            return Ok(MailedReset::Disabled);
        }
        let email: Option<String> =
            tx.query_row("SELECT email FROM users WHERE id = ?1", [user.id], |row| {
                row.get(0)
            })?;
        let Some(email) = email else {
            return Ok(MailedReset::NoAddress);
        };
        if !has_password(&tx, user.id)? {
            return Ok(MailedReset::NoPassword);
        }
        let latest = latest_start(now);
        let recent: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM password_resets
                            WHERE user_id = ?1 AND created_at > ?2 AND created_at <= ?3)",
            params![user.id, now.saturating_sub(cooldown_ms), latest],
            |row| row.get(0),
        )?;
        if recent {
            return Ok(MailedReset::Cooldown);
        }
        // A valid link of the operator or an admin is never voided by a request (#307: the
        // operator's link has no `created_by` either, so the origin decides).
        let issued_link: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM password_resets
                            WHERE user_id = ?1 AND origin <> 'self' AND expires_at > ?2
                              AND created_at <= ?3)",
            params![user.id, now, latest],
            |row| row.get(0),
        )?;
        if issued_link {
            return Ok(MailedReset::Cooldown);
        }
        let asked: i64 = tx.query_row(
            "SELECT COUNT(*) FROM audit_log
             WHERE action = 'password.reset_requested' AND kind = ?1 AND key = ?2 AND at > ?3
               AND at <= ?4",
            params![
                USER_KIND,
                user.id.to_string(),
                now.saturating_sub(HOUR_MS),
                latest
            ],
            |row| row.get(0),
        )?;
        if asked >= MAX_MAILED_PER_HOUR {
            return Ok(MailedReset::Cooldown);
        }
        let _rows = tx.execute(
            "INSERT INTO password_resets
                 (token_hash, user_id, created_by, created_at, expires_at, origin)
             VALUES (?1, ?2, NULL, ?3, ?4, 'self')
             ON CONFLICT (user_id) DO UPDATE SET token_hash = excluded.token_hash,
                 created_by = NULL, created_at = excluded.created_at,
                 expires_at = excluded.expires_at, origin = 'self'",
            params![&hash[..], user.id, now, expires_at],
        )?;
        audit(
            &tx,
            now,
            None,
            "password.reset_requested",
            USER_KIND,
            &user.id.to_string(),
        )?;
        tx.commit()?;
        Ok(MailedReset::Issued { user, email })
    }

    /// The account a password reset token is for, when the token is valid at `now` and its
    /// origin reaches the account ([`ResetOrigin::reaches`]: an admin account only by the
    /// operator's link), to check the new password against the account before it is redeemed.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn password_reset_target(
        &self,
        hash: &TokenHash,
        now: i64,
    ) -> Result<Option<Profile>, DbError> {
        let found = valid_reset(&*self.lock()?, hash, now)?;
        match found {
            Some((_id, user)) => self.profile(user.id),
            None => Ok(None),
        }
    }

    /// Redeems a password reset token: when it is valid at `now` and its origin reaches the
    /// account ([`ResetOrigin::reaches`]: a link of an admin or the owner issued before a
    /// promotion to admin does not, #307), sets the password, deletes the
    /// token and the account's open sign-in challenges, ends every session of the account and
    /// revokes every API token of it and what they made (a reset is what a person does when a
    /// credential may be lost, and a thief's token would outlive it). The edit links of its texts end only
    /// with `end_edit_links`: whoever has one is not signed in (ADR 0069). `None` when the token is
    /// unknown, used or expired.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn redeem_password_reset(
        &self,
        hash: &TokenHash,
        password_hash: &str,
        end_edit_links: bool,
        now: i64,
    ) -> Result<Option<User>, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some((id, user)) = valid_reset(&tx, hash, now)? else {
            return Ok(None);
        };
        let user_id = user.id;
        let _rows = tx.execute("DELETE FROM password_resets WHERE id = ?1", [id])?;
        store_password(&tx, user_id, password_hash, now)?;
        let _challenges = forget_challenges(&tx, user_id)?;
        let who = actor(user_id);
        audit(
            &tx,
            now,
            Some(&who),
            "password.reset",
            USER_KIND,
            &user_id.to_string(),
        )?;
        record_change(&tx, user_id, SignInChange::PasswordReset, now)?;
        let _ended = end_all(
            &tx,
            user_id,
            Some(&who),
            "session.ended_by_password_reset",
            now,
        )?;
        let _revoked = revoke_account_tokens(&tx, user_id, Some(&who), now)?;
        if end_edit_links {
            let _links = end_account_links(&tx, user_id, Some(&who), now)?;
        }
        tx.commit()?;
        Ok(Some(user))
    }

    /// Deletes the invitations, reset tokens, sign-in challenges, pending TOTP enrolments and
    /// wrong codes of the rolling window that have expired at `now`, and of the first four also those that
    /// begin in the future ([`latest_start`]), which would work again when their time comes; returns how
    /// many.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn purge_expired_tokens(&self, now: i64) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let latest = latest_start(now);
        let invitations = tx.execute(
            "DELETE FROM invitations WHERE expires_at <= ?1 OR created_at > ?2",
            [now, latest],
        )?;
        let resets = tx.execute(
            "DELETE FROM password_resets WHERE expires_at <= ?1 OR created_at > ?2",
            [now, latest],
        )?;
        let challenges = purge_challenges(&tx, now)?;
        let pending = purge_pending_totp(&tx, now)?;
        let window = purge_window_failures(&tx, now)?;
        tx.commit()?;
        Ok(invitations
            .saturating_add(resets)
            .saturating_add(challenges)
            .saturating_add(pending)
            .saturating_add(window))
    }
}

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "accounts_login_tests.rs"]
mod login_tests;
