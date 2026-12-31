//! The accounts of persons as an admin manages them (A-09, ADR 0033): the list with its filters,
//! the role and the state (`active` or `disabled`).
//!
//! Three rules hold after every write here, whatever else runs at the same time, because the check
//! and the write are one immediate transaction:
//!
//! - An instance that has a usable admin keeps one ([`takes_the_last_admin`]): a person with the
//!   role `admin`, active, with a password.
//! - A disabled account has no session, no API token, no open sign-in challenge, no reset link (for
//!   it or issued by it) and no invitation it created. They end in the transaction that disables it; nothing brings them
//!   back when the account is enabled again.
//! - A disabled account gets none of them: `is_disabled` is asked where a session starts
//!   (`auth::insert_session`, whatever proved who it is) and where a token is written
//!   (`tokens`), and the password of a disabled account is read as if it had none
//!   (`accounts::read_record`, `accounts::stored_password`), so its login fails like one of an
//!   account that does not exist. Its passkeys stay too and are answered like removed ones
//!   (`Database::complete_passkey_login`).

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use stuffcloud_core::account::{Identifier, Login};
use stuffcloud_core::admin_account::{
    AccountQuery, AccountState, AdminAccountSpec, takes_the_last_admin,
};
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::provider_only::ProviderAccess;
use stuffcloud_core::session::{Role, UserKind, latest_start};

use crate::accounts::{INVITATION_KIND, read_record};
use crate::auth::{USER_KIND, audit, audit_change, change_role, end_all, user_from};
use crate::factor_times::{FactorDeadline, deadline_of};
use crate::hosting_periods::HostingMoves;
use crate::passkeys::second_step_on;
use crate::provider_only::access_of;
use crate::routes::{answers_for_routes, moved_sites, owns_sites, served_sites};
use crate::second_factor::forget_challenges;
use crate::site_life::restart_grace_of_account;
use crate::store::{Change, Preconditions, WriteContext, etag_for, finish};
use crate::tokens::{ApiToken, revoke_account_tokens, service_accounts_to_check};
use crate::{Database, DbError, User};

/// Kind of a person's account in entity tags.
const ACCOUNT_KIND: &str = "account";

/// A person's account as an admin sees it. It holds no password hash, only whether there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountDetails {
    /// The account.
    pub user: User,
    /// Its e-mail address.
    pub email: Option<String>,
    /// When it changed last (Unix milliseconds).
    pub updated_at: i64,
    /// When it was disabled; `None`: it is active.
    pub disabled_at: Option<i64>,
    /// Whether it has a password (also while it is disabled).
    pub has_password: bool,
    /// Whether its password alone does not log in: it has an active authenticator app or a passkey.
    pub second_factor: bool,
    /// When it last stopped being an admin; `None`: it never was one, is one now, or the operator
    /// allowed reset links again ([`Database::allow_reset_links`]).
    pub admin_until: Option<i64>,
    /// How much time it has to set up the second factor it needs and lacks; `None`: it lacks none.
    pub factor_deadline: Option<FactorDeadline>,
    /// What is known of it when it logs in through the provider only; `None`: it does not have to (ADR 0081).
    pub provider_access: Option<ProviderAccess>,
}

impl AccountDetails {
    /// The writable shape.
    #[must_use]
    pub fn spec(&self) -> AdminAccountSpec {
        AdminAccountSpec {
            role: self.user.role,
            state: if self.disabled_at.is_some() {
                AccountState::Disabled
            } else {
                AccountState::Active
            },
        }
    }

    /// The entity tag (without quotes): it depends on the account, its role and its state. The id is part of
    /// it, because the login name of a deleted account is free again: a tag of the old account must not
    /// allow a write to the new one (ADR 0045).
    #[must_use]
    pub fn etag(&self) -> String {
        let spec = self.spec();
        etag_for(
            ACCOUNT_KIND,
            &self.user.login,
            &format!(
                "{} {} {}",
                self.user.id,
                spec.role.as_str(),
                spec.state.as_str()
            ),
        )
    }

    pub(crate) fn is_usable_admin(&self) -> bool {
        self.spec().is_usable_admin(self.has_password)
    }
}

/// A page of accounts, ordered by login name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountPage {
    /// The accounts.
    pub accounts: Vec<AccountDetails>,
    /// The login name to continue after, when there are more.
    pub next: Option<String>,
}

/// What ended with a write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ended {
    /// Browser sessions of the account.
    pub sessions: usize,
    /// Live API tokens: those of the account and what they made, also for other accounts.
    pub tokens: usize,
    /// Pending invitations.
    pub invitations: usize,
    /// Password reset links that still worked: those for the account and those it made for others.
    pub reset_links: usize,
}

/// Sites of an account that a change of its state takes off the web or puts back (SF54, ADR 0050). A site that is not
/// served anyway, for example in a disabled zone, is in neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MovedSites {
    /// How many go offline, because the account is disabled.
    pub offline: u64,
    /// How many come back, because it is enabled.
    pub online: u64,
}

/// Result of [`Database::put_person`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonWrite {
    /// The write went ahead (or would have, in a dry run).
    Written {
        /// `Updated` or `Unchanged`; a write never creates an account.
        change: Change,
        /// The account before.
        previous: Box<AccountDetails>,
        /// The account after.
        current: Box<AccountDetails>,
        /// What ended.
        ended: Ended,
        /// The live tokens counted in it.
        revoked: Vec<ApiToken>,
        /// Its sites that went offline or came back.
        sites: MovedSites,
        /// Its published sites that it may not host any more, or may host again, because of the new role.
        hosting: HostingMoves,
        /// When an admin lost the powers of one: the service accounts to look at, as they are after the
        /// change. They stay, also those the account made.
        service_accounts_to_check: Vec<String>,
    },
    /// No account has this login name.
    NotFound,
    /// The account is a service account.
    ServiceAccount,
    /// A precondition failed; nothing was written.
    PreconditionFailed,
    /// The write would leave the instance without a usable admin; nothing was written.
    LastAdmin,
    /// The write would change the account that sends it; nothing was written.
    OwnAccount,
}

/// The columns [`details`] reads.
const SELECT: &str = "SELECT u.id, u.login, u.kind, u.role, u.created_at, u.email, u.updated_at,
            u.disabled_at, u.admin_until,
            EXISTS (SELECT 1 FROM credentials c WHERE c.user_id = u.id AND c.kind = 'password')
     FROM users u";

/// An account row as SQLite returns it, before its values are checked.
type RawAccount = (
    i64,
    String,
    String,
    String,
    i64,
    Option<String>,
    i64,
    Option<i64>,
    Option<i64>,
    bool,
);

fn raw(row: &Row<'_>) -> rusqlite::Result<RawAccount> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
    ))
}

fn details(conn: &Connection, row: RawAccount) -> Result<AccountDetails, DbError> {
    let (
        id,
        login,
        kind,
        role,
        created_at,
        email,
        updated_at,
        disabled_at,
        admin_until,
        has_password,
    ) = row;
    let second_factor = second_step_on(conn, id)?;
    Ok(AccountDetails {
        user: user_from(id, login, &kind, &role, created_at)?,
        email,
        updated_at,
        disabled_at,
        has_password,
        second_factor,
        admin_until,
        factor_deadline: deadline_of(conn, id)?.filter(|_deadline| !second_factor),
        provider_access: access_of(conn, id)?,
    })
}

pub(crate) fn read_details(conn: &Connection, id: i64) -> Result<AccountDetails, DbError> {
    let row = conn
        .query_row(&format!("{SELECT} WHERE u.id = ?1"), [id], raw)
        .optional()?
        .ok_or(DbError::UnknownUser(id))?;
    details(conn, row)
}

/// Whether the account is disabled; `false` when there is none.
pub(crate) fn is_disabled(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ?1 AND disabled_at IS NOT NULL)",
        [user_id],
        |row| row.get(0),
    )?)
}

/// Whether a usable admin other than `user_id` exists: [`AdminAccountSpec::is_usable_admin`] of a
/// person, in SQL (a test compares the two for every combination).
pub(crate) fn another_usable_admin(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM users u
             JOIN credentials c ON c.user_id = u.id AND c.kind = 'password'
             WHERE u.id <> ?1 AND u.kind = 'person' AND u.role = 'admin'
               AND u.disabled_at IS NULL)",
        [user_id],
        |row| row.get(0),
    )?)
}

/// How many invitations and how many reset links work at `now`.
pub(crate) fn live_links(conn: &Connection, now: i64) -> Result<(usize, usize), DbError> {
    let (invitations, reset_links): (i64, i64) = conn.query_row(
        "SELECT (SELECT COUNT(*) FROM invitations WHERE expires_at > ?1 AND created_at <= ?2),
                (SELECT COUNT(*) FROM password_resets
                 WHERE expires_at > ?1 AND created_at <= ?2)",
        [now, latest_start(now)],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let count = |number| usize::try_from(number).map_err(|_| DbError::Corrupt("negative count"));
    Ok((count(invitations)?, count(reset_links)?))
}

/// Whether a change takes the powers of an admin from an account: a lower role, or disabling it.
fn ends_an_admin(before: AdminAccountSpec, after: AdminAccountSpec) -> bool {
    before != after
        && before.role == Role::Admin
        && !(after.role == Role::Admin && after.state == AccountState::Active)
}

/// Deletes the invitations an account created, with a session or with a token, one
/// `invitation.revoked` row each.
pub(crate) fn revoke_own_invitations(
    tx: &Transaction<'_>,
    user_id: i64,
    actor: Option<&str>,
    now: i64,
) -> Result<(), DbError> {
    let ids: Vec<i64> = {
        let mut statement =
            tx.prepare("SELECT id FROM invitations WHERE created_by = ?1 ORDER BY id")?;
        let rows = statement.query_map([user_id], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for id in ids {
        let _rows = tx.execute("DELETE FROM invitations WHERE id = ?1", [id])?;
        audit(
            tx,
            now,
            actor,
            "invitation.revoked",
            INVITATION_KIND,
            &id.to_string(),
        )?;
    }
    Ok(())
}

/// Ends every way into an account that was just disabled or is being deleted, and what it left behind to
/// get in by. `sessions_ended` is the audit action for its sessions. Returns how many sessions and which
/// live tokens went.
pub(crate) fn close(
    tx: &Transaction<'_>,
    user_id: i64,
    actor: Option<&str>,
    sessions_ended: &str,
    now: i64,
) -> Result<(usize, Vec<ApiToken>), DbError> {
    let sessions = end_all(tx, user_id, actor, sessions_ended, now)?;
    let _challenges = forget_challenges(tx, user_id)?;
    // The links the account issued for others go too: it holds their secrets.
    let _links = tx.execute(
        "DELETE FROM password_resets WHERE user_id = ?1 OR created_by = ?1",
        [user_id],
    )?;
    let tokens = revoke_account_tokens(tx, user_id, actor, now)?;
    revoke_own_invitations(tx, user_id, actor, now)?;
    Ok((sessions, tokens))
}

/// Writes the state of an account and its audit row, `user.disabled` or `user.enabled`.
fn change_state(
    tx: &Transaction<'_>,
    user_id: i64,
    before: AccountState,
    after: AccountState,
    actor: Option<&str>,
    now: i64,
) -> Result<(), DbError> {
    let (disabled_at, action) = match after {
        AccountState::Active => (None, "user.enabled"),
        AccountState::Disabled => (Some(now), "user.disabled"),
    };
    let _rows = tx.execute(
        "UPDATE users SET disabled_at = ?1, updated_at = ?2 WHERE id = ?3",
        params![disabled_at, now, user_id],
    )?;
    if after == AccountState::Active {
        restart_grace_of_account(tx, user_id)?;
    }
    audit_change(
        tx,
        now,
        actor,
        (action, USER_KIND, &user_id.to_string()),
        (before.as_str(), after.as_str()),
    )
}

/// What the web server has to hear after a change of an account, once it is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    /// Nothing.
    Nothing,
    /// The answer says whether its sites are served.
    Answers,
    /// Sites may have gone offline or come back.
    Moved,
}

impl Signal {
    pub(crate) fn send(self, ctx: &WriteContext) {
        match self {
            Self::Nothing => {}
            Self::Answers => answers_for_routes(ctx),
            Self::Moved => moved_sites(ctx),
        }
    }
}

const fn refused(why: PersonWrite) -> (PersonWrite, Signal) {
    (why, Signal::Nothing)
}

/// Disables an account because of what it hosted, by the rules of [`Database::put_person`]. The caller ends the transaction.
pub(crate) fn ban_person(
    tx: &Transaction<'_>,
    user_id: i64,
    own_id: Option<i64>,
    ctx: &WriteContext,
) -> Result<(PersonWrite, Signal), DbError> {
    let disabled = |before| AdminAccountSpec {
        state: AccountState::Disabled,
        ..before
    };
    write_person(
        tx,
        user_id,
        disabled,
        own_id,
        &Preconditions::default(),
        ctx,
    )
}

/// The change behind [`Database::put_person`], in a transaction that the caller ends when it is [`PersonWrite::Written`].
fn write_person(
    tx: &Transaction<'_>,
    user_id: i64,
    spec: impl FnOnce(AdminAccountSpec) -> AdminAccountSpec,
    own_id: Option<i64>,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<(PersonWrite, Signal), DbError> {
    let previous = read_details(tx, user_id)?;
    if previous.user.kind != UserKind::Person {
        return Ok(refused(PersonWrite::ServiceAccount));
    }
    let tag = EntityTag::strong(&previous.etag()).ok();
    if !preconditions.allow(tag.as_ref()) {
        return Ok(refused(PersonWrite::PreconditionFailed));
    }
    let before = previous.spec();
    let spec = spec(before);
    // The answer says whether its sites are served, so it is none while one of them may be, also when nothing
    // changes (ADR 0050). A new role of an active account only says so when it takes sites offline or brings them back at once.
    let about_sites =
        (before == spec || spec.state != before.state || spec.state == AccountState::Disabled)
            && owns_sites(tx, user_id)?;
    if before == spec {
        let signal = if about_sites {
            Signal::Answers
        } else {
            Signal::Nothing
        };
        let written = PersonWrite::Written {
            change: Change::Unchanged,
            current: Box::new(previous.clone()),
            previous: Box::new(previous),
            ended: Ended::default(),
            revoked: Vec::new(),
            sites: MovedSites::default(),
            hosting: HostingMoves::default(),
            service_accounts_to_check: Vec::new(),
        };
        return Ok((written, signal));
    }
    if takes_the_last_admin(
        previous.is_usable_admin(),
        spec.is_usable_admin(previous.has_password),
        another_usable_admin(tx, user_id)?,
    ) {
        return Ok(refused(PersonWrite::LastAdmin));
    }
    if own_id == Some(user_id) {
        return Ok(refused(PersonWrite::OwnAccount));
    }
    let actor = ctx.actor.as_deref();
    let (invitations, reset_links) = live_links(tx, ctx.now)?;
    let mut ended = Ended::default();
    let mut revoked = Vec::new();
    let mut hosting = HostingMoves::default();
    let served_before = served_sites(tx, user_id)?;
    if before.role != spec.role {
        let (sessions, tokens, moves) = change_role(tx, &previous.user, spec.role, actor, ctx.now)?;
        hosting = moves;
        ended.sessions = sessions;
        revoked = tokens;
    }
    if before.state != spec.state {
        change_state(tx, user_id, before.state, spec.state, actor, ctx.now)?;
    }
    let served_after = served_sites(tx, user_id)?;
    if spec.state == AccountState::Disabled {
        let (sessions, tokens) = close(tx, user_id, actor, "session.ended_by_disabling", ctx.now)?;
        ended.sessions = ended.sessions.saturating_add(sessions);
        revoked.extend(tokens);
    }
    ended.tokens = revoked.len();
    let (invitations_left, reset_links_left) = live_links(tx, ctx.now)?;
    ended.invitations = invitations.saturating_sub(invitations_left);
    ended.reset_links = reset_links.saturating_sub(reset_links_left);
    // In this transaction, so that none that is made at the same moment is missed (#414).
    let service_accounts_to_check = if ends_an_admin(before, spec) {
        service_accounts_to_check(tx, ctx.now)?
    } else {
        Vec::new()
    };
    let current = read_details(tx, user_id)?;
    let signal = if about_sites || served_before != served_after {
        Signal::Moved
    } else {
        Signal::Nothing
    };
    let written = PersonWrite::Written {
        change: Change::Updated,
        previous: Box::new(previous),
        current: Box::new(current),
        ended,
        revoked,
        sites: MovedSites {
            offline: served_before.saturating_sub(served_after),
            online: served_after.saturating_sub(served_before),
        },
        hosting,
        service_accounts_to_check,
    };
    Ok((written, signal))
}

impl Database {
    /// The account of a person by login name; `None` for a service account too.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn person(&self, login: &Login) -> Result<Option<AccountDetails>, DbError> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                &format!("{SELECT} WHERE u.login = ?1 AND u.kind = 'person'"),
                [login.as_str()],
                raw,
            )
            .optional()?;
        row.map(|row| details(&conn, row)).transpose()
    }

    /// A page of the persons' accounts that match `query`, ordered by login name.
    ///
    /// The page continues after a login name, not after a count, so an account that is created or
    /// goes in between moves no other one over the edge of a page. It walks the unique index of
    /// the login names and stops at the end of the page. A search compares the text with
    /// `instr`, which knows no pattern characters; it reads at most every account once.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn persons(&self, query: &AccountQuery) -> Result<AccountPage, DbError> {
        let conn = self.lock()?;
        let limit = usize::from(query.limit);
        let mut statement = conn.prepare(&format!("{SELECT} {LIST_CONDITION}"))?;
        let rows = statement.query_map(
            params![
                query.after.as_deref().unwrap_or_default(),
                query.search,
                query.role.map(Role::as_str),
                query.state.map(|state| state == AccountState::Disabled),
                i64::from(query.limit).saturating_add(1),
            ],
            raw,
        )?;
        let mut accounts = rows
            .map(|row| details(&conn, row?))
            .collect::<Result<Vec<_>, _>>()?;
        let more = accounts.len() > limit;
        accounts.truncate(limit);
        let next = accounts
            .last()
            .filter(|_last| more)
            .map(|last| last.user.login.clone());
        Ok(AccountPage { accounts, next })
    }

    /// Takes the mark of a former admin away as the operator (`ctx.actor` is `None`), so reset links
    /// of an admin and by mail work for the account again (#388). Audited as `user.reset_allowed`.
    /// Only the command line on the host calls it: with a route, an admin would do it before the
    /// link, and the mark would protect nobody. `None`: no person has this login name; otherwise
    /// the account after it and whether anything changed.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn allow_reset_links(
        &self,
        login: &Login,
        ctx: &WriteContext,
    ) -> Result<Option<(Change, AccountDetails)>, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let user = read_record(&tx, &Identifier::Login(login.clone()))?.map(|record| record.user);
        let Some(user) = user.filter(|user| user.kind == UserKind::Person) else {
            return Ok(None);
        };
        let marked = tx.execute(
            "UPDATE users SET admin_until = NULL, updated_at = ?1
             WHERE id = ?2 AND admin_until IS NOT NULL",
            params![ctx.now, user.id],
        )?;
        if marked > 0 {
            audit(
                &tx,
                ctx.now,
                ctx.actor.as_deref(),
                "user.reset_allowed",
                USER_KIND,
                &user.id.to_string(),
            )?;
        }
        let current = read_details(&tx, user.id)?;
        finish(tx, ctx.dry_run)?;
        let change = if marked > 0 {
            Change::Updated
        } else {
            Change::Unchanged
        };
        Ok(Some((change, current)))
    }

    /// Sets the role and the state of a person's account as `ctx.actor`. `own_id` is the account
    /// that sends the write: it may not change itself (`None` for the operator's command line).
    ///
    /// A change of the role follows [`Database::set_role`]. Disabling ends every session, API
    /// token (with what it made), open sign-in challenge, reset link and invitation of the
    /// account; enabling gives nothing of it back. Its sites are served only while it is active; they are not
    /// changed for that ([`crate::routes`]). A write that would take the last usable admin
    /// from the instance is refused, whoever sends it.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn put_person(
        &self,
        login: &Login,
        spec: AdminAccountSpec,
        own_id: Option<i64>,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<PersonWrite, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(record) = read_record(&tx, &Identifier::Login(login.clone()))? else {
            return Ok(PersonWrite::NotFound);
        };
        let user_id = record.user.id;
        let (written, signal) =
            write_person(&tx, user_id, |_before| spec, own_id, preconditions, ctx)?;
        if matches!(written, PersonWrite::Written { .. }) {
            finish(tx, ctx.dry_run)?;
            signal.send(ctx);
        }
        Ok(written)
    }
}

/// The condition of [`Database::persons`]: `?1` the login name to continue after (empty: from the
/// start), `?2` the search, `?3` the role, `?4` whether it is disabled, `?5` how many.
const LIST_CONDITION: &str = "WHERE u.kind = 'person' AND u.login > ?1
       AND (?2 IS NULL OR instr(u.login, ?2) > 0 OR instr(u.email, ?2) > 0)
       AND (?3 IS NULL OR u.role = ?3)
       AND (?4 IS NULL OR (u.disabled_at IS NOT NULL) = ?4)
     ORDER BY u.login LIMIT ?5";

#[cfg(test)]
#[path = "admin_accounts_tests.rs"]
mod tests;
