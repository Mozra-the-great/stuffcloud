//! Accounts that log in through the sign-in provider only (#526, ADR 0081): what an admin sets, and for how long such an account can be
//! used after its last login there ([`stuffcloud_core::provider_only`]).
//!
//! - **There is no other way in, rather than one that is switched off.** The restriction removes the password, the passkeys, the
//!   authenticator app, the recovery codes, the open sign-ins and the reset link. Triggers of the database (migration 0038) refuse
//!   to store any of them again, and a session that did not begin at the provider: [`DbError::ProviderOnly`], inside the transaction of
//!   whoever tries, so no way in has to remember to ask.
//! - **How long it lasts is asked with every request**, of what is stored (`access_is_over`): where a session and a token are looked up, and
//!   again inside each write ([`crate::caller`]). Nothing runs for it. A session that is over is deleted like one that timed out; a token
//!   waits for the next login.
//! - **A login that lies in the future is forgotten for good**, by the look-up that sees it and for every account by the cleaning
//!   ([`Database::forget_future_logins`]). It counts as none while it lies there, and would count after all when its time comes.
//! - **An admin with a password stays.** A restricted admin has none and is no usable admin, so [`Database::put_account_sign_in`] refuses to
//!   restrict one while there is no other. It asks and writes in one immediate transaction: of two admins at the same moment one stays.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use stuffcloud_core::account::{Identifier, Login};
use stuffcloud_core::body::parse_stored;
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::provider_only::{AccountSignIn, ProviderAccess, ProviderOnly};
use stuffcloud_core::session::{Role, UserKind, latest_start};
use stuffcloud_core::sign_in_change::SignInChange;

use crate::accounts::read_record;
use crate::admin_accounts::{another_usable_admin, read_details};
use crate::auth::{USER_KIND, audit, end_all};
use crate::identities::has_usable_identity;
use crate::passkeys::remove_all;
use crate::required_factors::needs_factor;
use crate::second_factor::forget_challenges;
use crate::sign_in_changes::record as record_change;
use crate::store::{Change, Preconditions, WriteContext, etag_for, finish};
use crate::tokens::{ApiToken, live_tokens_of, revoke_account_tokens};
use crate::{AccountDetails, Database, DbError};

/// Audit action: an account can log in through the provider only from now on.
pub const RESTRICTED_TO_PROVIDER: &str = "user.restricted_to_provider";
/// Audit action: that is over.
pub const PROVIDER_RESTRICTION_LIFTED: &str = "user.provider_restriction_lifted";
/// Audit action: its sessions ended with either.
pub const SESSIONS_ENDED_BY_PROVIDER_ONLY: &str = "session.ended_by_provider_only";

/// What the triggers of migration 0038 say.
pub(crate) const REFUSAL: &str = "provider-only";

/// Forgets when the provider last vouched for the account `?1` if that is later than `?2`, the [`latest_start`] of now: the clock ran
/// ahead then. The look-up of a session and that of a token do it when they see it, so it does not wait for the cleaning.
pub(crate) const FORGET_FUTURE_LOGIN: &str =
    "UPDATE users SET provider_seen_at = NULL WHERE id = ?1 AND provider_seen_at > ?2";

/// The ways to log in that the restriction removes, for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RemovedWays {
    /// The password.
    pub password: bool,
    /// The authenticator app.
    pub authenticator: bool,
    /// How many recovery codes that were not used yet.
    pub recovery_codes: usize,
    /// How many passkeys.
    pub passkeys: usize,
    /// Whether a password reset link for the account still worked.
    pub reset_link: bool,
}

/// Result of [`Database::put_account_sign_in`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInWrite {
    /// It is as asked for (or would be, in a dry run).
    Written {
        /// `Updated` or `Unchanged`.
        change: Change,
        /// The account before.
        previous: Box<AccountDetails>,
        /// The account after.
        current: Box<AccountDetails>,
        /// What the restriction removed.
        removed: RemovedWays,
        /// How many sessions ended.
        ended_sessions: usize,
        /// The live tokens that were revoked: only by lifting the restriction, and only while they waited.
        revoked: Vec<ApiToken>,
        /// How many of its live API tokens wait now for a login through the provider.
        waiting_tokens: usize,
        /// How many of its live API tokens did not wait when the restriction was lifted: they go on, and no longer depend on a login.
        continuing_tokens: usize,
        /// Whether the settings asked a second factor of it, which is the provider's business from now on.
        factor_left_to_provider: bool,
    },
    /// No account has this login name.
    NotFound,
    /// The account is a service account.
    ServiceAccount,
    /// A precondition failed; nothing changed.
    PreconditionFailed,
    /// It is an admin, and no other admin could log in with a password; nothing changed.
    LastAdmin,
    /// It is the account that asks; nothing changed.
    OwnAccount,
    /// It is not linked with the provider of the settings, so nobody could log in to it; nothing changed.
    NotLinked,
}

/// The settings group, or its defaults when there is none or nobody can read it.
fn group(conn: &Connection) -> Result<ProviderOnly, DbError> {
    let body: Option<String> = conn
        .query_row(
            "SELECT body FROM resources WHERE kind = 'settings' AND key = ?1",
            [ProviderOnly::GROUP],
            |row| row.get(0),
        )
        .optional()?;
    Ok(body
        .and_then(|body| parse_stored(&body))
        .unwrap_or_default())
}

/// Whether an account that a first login through the provider makes belongs to the provider alone.
pub(crate) fn restricts_new_accounts(conn: &Connection) -> Result<bool, DbError> {
    Ok(group(conn)?.new_accounts)
}

/// What is known of an account that logs in through the provider only; `None` for every other one.
pub(crate) fn access_of(
    conn: &Connection,
    user_id: i64,
) -> Result<Option<ProviderAccess>, DbError> {
    let times = conn
        .query_row(
            "SELECT provider_only_since, provider_seen_at FROM users
             WHERE id = ?1 AND provider_only_since IS NOT NULL",
            [user_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((since, vouched_at)) = times else {
        return Ok(None);
    };
    Ok(Some(ProviderAccess {
        since,
        vouched_at,
        lasts: group(conn)?.access_ms(),
    }))
}

/// Whether the account can be used no longer without a new login through the provider: its sessions are over, its tokens wait.
pub(crate) fn access_is_over(conn: &Connection, user_id: i64, now: i64) -> Result<bool, DbError> {
    Ok(access_of(conn, user_id)?.is_some_and(|access| access.is_over(now)))
}

/// [`access_is_over`] of the account behind a session; `false` when there is no such session.
pub(crate) fn session_access_is_over(
    conn: &Connection,
    session_id: i64,
    now: i64,
) -> Result<bool, DbError> {
    let user_id = conn
        .query_row(
            "SELECT user_id FROM sessions WHERE id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .optional()?;
    user_id.map_or(Ok(false), |user_id| access_is_over(conn, user_id, now))
}

/// How many live API tokens of the account wait for a login through the provider.
fn waiting_tokens(conn: &Connection, user_id: i64, now: i64) -> Result<usize, DbError> {
    if access_is_over(conn, user_id, now)? {
        Ok(live_tokens_of(conn, user_id, now)?.len())
    } else {
        Ok(0)
    }
}

/// Writes down that the provider has just said who the person is.
pub(crate) fn note_vouched(tx: &Transaction<'_>, user_id: i64, now: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "UPDATE users SET provider_seen_at = ?1 WHERE id = ?2",
        params![now, user_id],
    )?;
    Ok(())
}

/// Sets or lifts the restriction, with its audit row. It removes nothing.
pub(crate) fn mark(
    tx: &Transaction<'_>,
    user_id: i64,
    provider_only: bool,
    actor: Option<&str>,
    now: i64,
) -> Result<(), DbError> {
    let (since, action) = if provider_only {
        (Some(now), RESTRICTED_TO_PROVIDER)
    } else {
        (None, PROVIDER_RESTRICTION_LIFTED)
    };
    let _rows = tx.execute(
        "UPDATE users SET provider_only_since = ?1, updated_at = ?2 WHERE id = ?3",
        params![since, now, user_id],
    )?;
    audit(tx, now, actor, action, USER_KIND, &user_id.to_string())
}

/// Removes every way in but the provider, and says what it was.
fn remove_ways(tx: &Transaction<'_>, user_id: i64, now: i64) -> Result<RemovedWays, DbError> {
    // An authenticator app that was not confirmed yet is none, and goes too.
    let (password, authenticator, recovery_codes, reset_link): (bool, bool, i64, bool) = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM credentials WHERE user_id = ?1 AND kind = 'password'),
                    EXISTS (SELECT 1 FROM credentials
                            WHERE user_id = ?1 AND kind = 'totp' AND confirmed_at IS NOT NULL),
                    (SELECT COUNT(*) FROM recovery_codes WHERE user_id = ?1 AND used_at IS NULL),
                    EXISTS (SELECT 1 FROM password_resets
                            WHERE user_id = ?1 AND expires_at > ?2 AND created_at <= ?3)",
            params![user_id, now, latest_start(now)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
    let _rows = tx.execute("DELETE FROM credentials WHERE user_id = ?1", [user_id])?;
    let _rows = tx.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [user_id])?;
    let _rows = tx.execute("DELETE FROM password_resets WHERE user_id = ?1", [user_id])?;
    let _challenges = forget_challenges(tx, user_id)?;
    Ok(RemovedWays {
        password,
        authenticator,
        recovery_codes: usize::try_from(recovery_codes)
            .map_err(|_negative| DbError::Corrupt("negative count"))?,
        passkeys: remove_all(tx, user_id)?,
        reset_link,
    })
}

/// The entity tag of how an account logs in (without quotes). The id is in it, because the login name of a deleted account is free again.
#[must_use]
pub fn sign_in_etag(account: &AccountDetails) -> String {
    etag_for(
        "account-sign-in",
        &account.user.id.to_string(),
        if account.provider_access.is_some() {
            "provider"
        } else {
            "any"
        },
    )
}

impl Database {
    /// What is known of an account that logs in through the provider only; `None` for every other one.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn provider_access(&self, user_id: i64) -> Result<Option<ProviderAccess>, DbError> {
        access_of(&*self.lock()?, user_id)
    }

    /// Forgets every login through the provider that lies in the future at `now`, of restricted accounts and of all others, and returns
    /// of how many accounts. It was made while the clock ran ahead, or the clock is behind now; either way the person logs in
    /// once more. Left there it would count when its time comes, for somebody who is perhaps locked at the provider by then.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn forget_future_logins(&self, now: i64) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let forgotten = tx.execute(
            "UPDATE users SET provider_seen_at = NULL WHERE provider_seen_at > ?1",
            [latest_start(now)],
        )?;
        tx.commit()?;
        Ok(forgotten)
    }

    /// Restricts the account of a person to the login through the provider, or lifts that. `own_id` is the account that asks: it may not
    /// change itself (`None` for the operator's command line).
    ///
    /// The restriction removes every other way in for good and ends all sessions. The API tokens stay, and work for as long after the
    /// last login through the provider as the settings say. Lifting it gives nothing back: the account has its link with the provider,
    /// and a reset link can give it a password. Its sessions end, and tokens that waited are revoked, so nothing comes back that nobody
    /// logged in for.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn put_account_sign_in(
        &self,
        login: &Login,
        spec: AccountSignIn,
        own_id: Option<i64>,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<SignInWrite, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(record) = read_record(&tx, &Identifier::Login(login.clone()))? else {
            return Ok(SignInWrite::NotFound);
        };
        if record.user.kind != UserKind::Person {
            return Ok(SignInWrite::ServiceAccount);
        }
        let user_id = record.user.id;
        let previous = Box::new(read_details(&tx, user_id)?);
        let tag = EntityTag::strong(&sign_in_etag(&previous)).ok();
        if !preconditions.allow(tag.as_ref()) {
            return Ok(SignInWrite::PreconditionFailed);
        }
        let now = ctx.now;
        if previous.provider_access.is_some() == spec.provider_only {
            return Ok(SignInWrite::Written {
                change: Change::Unchanged,
                current: previous.clone(),
                previous,
                removed: RemovedWays::default(),
                ended_sessions: 0,
                revoked: Vec::new(),
                waiting_tokens: waiting_tokens(&tx, user_id, now)?,
                continuing_tokens: 0,
                factor_left_to_provider: false,
            });
        }
        // Not only the last usable one: an admin without a password would else be left alone with the provider, too.
        if spec.provider_only
            && previous.user.role == Role::Admin
            && !another_usable_admin(&tx, user_id)?
        {
            return Ok(SignInWrite::LastAdmin);
        }
        if own_id == Some(user_id) {
            return Ok(SignInWrite::OwnAccount);
        }
        if spec.provider_only && !has_usable_identity(&tx, user_id, None)? {
            return Ok(SignInWrite::NotLinked);
        }
        let actor = ctx.actor.as_deref();
        let was_over = access_is_over(&tx, user_id, now)?;
        let factor_left_to_provider = spec.provider_only && needs_factor(&tx, user_id)?;
        let removed = if spec.provider_only {
            remove_ways(&tx, user_id, now)?
        } else {
            RemovedWays::default()
        };
        mark(&tx, user_id, spec.provider_only, actor, now)?;
        let ended_sessions = end_all(&tx, user_id, actor, SESSIONS_ENDED_BY_PROVIDER_ONLY, now)?;
        let revoked = if was_over {
            revoke_account_tokens(&tx, user_id, actor, now)?
        } else {
            Vec::new()
        };
        let waiting_tokens = waiting_tokens(&tx, user_id, now)?;
        // Those that waited are gone.
        let continuing_tokens = if spec.provider_only {
            0
        } else {
            live_tokens_of(&tx, user_id, now)?.len()
        };
        let news = if spec.provider_only {
            SignInChange::ProviderOnlyOn
        } else {
            SignInChange::ProviderOnlyOff
        };
        record_change(&tx, user_id, news, now)?;
        let current = Box::new(read_details(&tx, user_id)?);
        finish(tx, ctx.dry_run)?;
        Ok(SignInWrite::Written {
            change: Change::Updated,
            previous,
            current,
            removed,
            ended_sessions,
            revoked,
            waiting_tokens,
            continuing_tokens,
            factor_left_to_provider,
        })
    }
}

#[cfg(test)]
#[path = "provider_only_tests.rs"]
mod tests;
