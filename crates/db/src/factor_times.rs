//! How long an account may lack the second factor that the instance asks of it (#566, ADR 0080). The count is
//! [`stuffcloud_core::factor_deadline`]; here are the rows and who writes them.
//!
//! - **Who lacks a factor is compared, not announced.** Every pass of [`Database::settle_factor_times`] looks at all accounts and
//!   writes what is new: whose count begins, goes on or stops. No write that gives or takes a factor, a role or a password has to
//!   say so, and neither has the settings group; a change counts up to a minute late.
//! - **Whether the time is over is asked with every request** (`is_over` in the query of the session, [`crate::required_factors`]) and by every write
//!   of a session, never copied anywhere. Only the clock of the count is written by the pass, so when no pass can write, nobody is locked
//!   who was not before.
//! - `over_at` and the audit row [`FACTOR_TIME_OVER`] only say when the app noticed it.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use stuffcloud_core::account::{Identifier, Login};
use stuffcloud_core::body::{Writable, parse_stored};
use stuffcloud_core::factor_deadline::{Counting, FactorTime, Need, until};
use stuffcloud_core::policy::Hold;
use stuffcloud_core::required_factor::RequiredFactor;
use stuffcloud_core::session::UserKind;
use stuffcloud_core::sign_in_change::NOTICE_ATTEMPT_MS;

use crate::accounts::read_record;
use crate::admin_accounts::{is_disabled, read_details};
use crate::auth::{USER_KIND, audit, end_all};
use crate::required_factors::{hold_of, lacks_factor, lacks_factor_column, needs_factor};
use crate::site_life::{ClockNames, clock, read_clock};
use crate::store::{Change, WriteContext, finish};
use crate::{AccountDetails, Database, DbError, Round};

/// Audit action: the time of an account for setting up a second factor is over.
pub const FACTOR_TIME_OVER: &str = "user.second_factor_overdue";
/// Audit action: somebody gave an account the whole time anew.
pub const FACTOR_TIME_RELEASED: &str = "user.second_factor_released";
/// Audit action: the sessions that a locked account had from before ended when it was released.
pub const FACTOR_TIME_SESSIONS_ENDED: &str = "session.ended_by_release";
/// Audit action of a login that proved who it is and was refused because of it, at most once a minute for an account.
pub const LOGIN_FACTOR_OVERDUE: &str = "login.second_factor_overdue";

/// The clock that counts only while the app runs.
const FACTOR_CLOCK: ClockNames = ("factor_clock_shows", "factor_clock_read_at");

/// Whether the time of the account `u` is over: [`FactorTime::is_over`] in SQL (a test compares the two).
macro_rules! is_over {
    () => {
        "EXISTS (SELECT 1 FROM factor_times f WHERE f.user_id = u.id
                 AND f.used_ms + coalesce(max(coalesce((SELECT CAST(i.value AS INTEGER) FROM instance_state i
                                                        WHERE i.name = 'factor_clock_shows'), 0) - f.running_from, 0), 0)
                     >= f.length_ms)"
    };
}

pub(crate) use is_over;

/// How much time an account has to set up a second factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactorDeadline {
    /// How much is left (milliseconds in which the app runs); 0: it is over.
    pub left: i64,
    /// When the clock was read last (Unix milliseconds).
    pub read_at: Option<i64>,
    /// Whether the account is locked for it. An admin whose time is over is not while nobody else could release them.
    pub locked: bool,
}

impl FactorDeadline {
    /// When the time is over if the app goes on running (Unix milliseconds).
    #[must_use]
    pub fn until(&self, now: i64) -> i64 {
        until(self.left, self.read_at, now)
    }
}

/// What one pass of [`Database::settle_factor_times`] did, counted in accounts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FactorPass {
    /// The count began, or began anew.
    pub begun: usize,
    /// The time is over.
    pub over: usize,
}

/// A reminder that is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactorReminder {
    /// The account.
    pub user_id: i64,
    /// When its time is over (Unix milliseconds).
    pub until: i64,
    /// How many attempts have failed.
    pub failures: usize,
    /// Names the attempt.
    mark: i64,
}

/// Result of [`Database::release_factor_time`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactorRelease {
    /// The account has the whole time again (or would have, in a dry run).
    Released {
        /// `Unchanged`: nothing was used up.
        change: Change,
        /// How many sessions from before ended: those of an account that was locked.
        ended_sessions: usize,
        /// The account after it.
        account: Box<AccountDetails>,
    },
    /// No account has this login name.
    NotFound,
    /// The account is a service account.
    ServiceAccount,
    /// It is the account that asks; nothing was written.
    OwnAccount,
}

/// The columns [`time_of`] reads, of the row `f`.
const TIME: &str = "f.length_ms, f.used_ms, f.running_from, f.stopped_from";

/// The count in the four columns from `first` on; `None`: there is no row.
fn time_of(row: &Row<'_>, first: usize) -> rusqlite::Result<Option<FactorTime>> {
    let column = |offset: usize| row.get::<_, Option<i64>>(first.saturating_add(offset));
    let (Some(length), Some(used)) = (column(0)?, column(1)?) else {
        return Ok(None);
    };
    let counting = match column(2)? {
        Some(from) => Counting::Since(from),
        None => column(3)?.map_or(Counting::Paused, Counting::StoppedSince),
    };
    Ok(Some(FactorTime {
        length,
        used,
        counting,
    }))
}

/// How much time the settings give. A group that nobody can read gives the usual time, as one that was never written.
fn given(conn: &Connection) -> Result<i64, DbError> {
    let body: Option<String> = conn
        .query_row(
            "SELECT body FROM resources WHERE kind = 'settings' AND key = ?1",
            [RequiredFactor::GROUP],
            |row| row.get(0),
        )
        .optional()?;
    let group = body
        .and_then(|body| parse_stored::<RequiredFactor>(&body))
        .filter(|group| group.validate().is_empty())
        .unwrap_or_default();
    Ok(group.deadline_ms())
}

/// How much time an account has; `None`: nobody asks a second factor of it. For one that has a factor it is what it would have
/// without it.
pub(crate) fn deadline_of(
    conn: &Connection,
    user_id: i64,
) -> Result<Option<FactorDeadline>, DbError> {
    if !needs_factor(conn, user_id)? {
        return Ok(None);
    }
    let stored = conn
        .query_row(
            &format!("SELECT {TIME} FROM factor_times f WHERE f.user_id = ?1"),
            [user_id],
            |row| time_of(row, 0),
        )
        .optional()?
        .flatten();
    let (length, clock) = (given(conn)?, clock(conn, FACTOR_CLOCK)?);
    // As the next pass will find it: a longer time counts at once.
    let time = FactorTime::look(
        stored,
        need_of(lacks_factor(conn, user_id)?, is_disabled(conn, user_id)?),
        length,
        clock.shows,
        clock.shows,
    );
    let runs = time.is_some_and(|time| matches!(time.counting, Counting::Since(_)));
    Ok(Some(FactorDeadline {
        left: time.map_or(length, |time| time.left(clock.shows)),
        read_at: clock.read_at.filter(|_at| stored.is_some() && runs),
        locked: hold_of(conn, user_id)? == Hold::Locked,
    }))
}

/// Writes a count. One that begins anew has its reminder before it.
fn write(tx: &Transaction<'_>, user_id: i64, time: &FactorTime, anew: bool) -> Result<(), DbError> {
    let (running, stopped) = match time.counting {
        Counting::Since(from) => (Some(from), None),
        Counting::StoppedSince(from) => (None, Some(from)),
        Counting::Paused => (None, None),
    };
    if anew {
        let _rows = tx.execute("DELETE FROM factor_times WHERE user_id = ?1", [user_id])?;
    }
    let _rows = tx.execute(
        "INSERT INTO factor_times (user_id, length_ms, used_ms, running_from, stopped_from)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (user_id) DO UPDATE SET
             length_ms = excluded.length_ms, used_ms = excluded.used_ms, running_from = excluded.running_from,
             stopped_from = excluded.stopped_from",
        params![user_id, time.length, time.used, running, stopped],
    )?;
    Ok(())
}

const fn need_of(lacks: bool, disabled: bool) -> Need {
    match (lacks, disabled) {
        (true, false) => Need::Lacks,
        (true, true) => Need::LacksDisabled,
        (false, _) => Need::Met,
    }
}

/// An account that lacks a factor, or has a count.
struct Counted {
    user_id: i64,
    need: Need,
    time: Option<FactorTime>,
    noticed: bool,
}

fn counted(tx: &Transaction<'_>) -> Result<Vec<Counted>, DbError> {
    let mut statement = tx.prepare_cached(&format!(
        "SELECT id, lacks, disabled_at IS NOT NULL, length_ms, used_ms, running_from, stopped_from, over_at IS NOT NULL
         FROM (SELECT u.id, u.disabled_at, {lacks} AS lacks, {TIME}, f.over_at
               FROM users u LEFT JOIN factor_times f ON f.user_id = u.id WHERE u.kind = 'person')
         WHERE lacks OR length_ms IS NOT NULL ORDER BY id",
        lacks = lacks_factor_column!()
    ))?;
    let rows = statement.query_map([], |row| {
        Ok(Counted {
            user_id: row.get(0)?,
            need: need_of(row.get(1)?, row.get(2)?),
            time: time_of(row, 3)?,
            noticed: row.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

const _: () = assert!(2 * NOTICE_ATTEMPT_MS == 2_400_000);

/// The accounts whose reminder is due when the time of day is `?1` and the count is not over: of the account `?2` or of all.
/// No wait is longer than [`NOTICE_ATTEMPT_MS`]: a time later than twice that comes from a clock that was ahead, and is not waited
/// for. The room between the two is for a clock that is set back a little during an attempt: the reminder does not go out twice.
const DUE: &str = "FROM factor_times f JOIN users u ON u.id = f.user_id
     WHERE f.mail = 1 AND NOT f.mail_next_at BETWEEN ?1 + 1 AND ?1 + 2400000 AND f.running_from IS NOT NULL AND u.disabled_at IS NULL
       AND (?2 IS NULL OR u.id = ?2)";

impl Database {
    /// Compares the counts with who lacks the second factor it needs, writes what is new, and moves the clock that counts while the
    /// app runs. Everything in one transaction. Call it every minute, but **not while nobody can set up a factor** (the key for the
    /// secrets of authenticator apps cannot be used, and there are no passkeys): then no time passes.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn settle_factor_times(&self, now: i64) -> Result<FactorPass, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let mut pass = FactorPass::default();
        let accounts = counted(&tx)?;
        if accounts.is_empty() {
            return Ok(pass);
        }
        let length = given(&tx)?;
        let was = clock(&tx, FACTOR_CLOCK)?.shows;
        let shows = read_clock(&tx, FACTOR_CLOCK, now)?.shows;
        for account in accounts {
            let user_id = account.user_id;
            let after = FactorTime::look(account.time, account.need, length, was, shows);
            let Some(time) = after else {
                let _rows = tx.execute("DELETE FROM factor_times WHERE user_id = ?1", [user_id])?;
                continue;
            };
            let anew = time == FactorTime::begin(length, shows) && account.time != after;
            if account.time != after {
                write(&tx, user_id, &time, anew)?;
            }
            if anew {
                pass.begun = pass.begun.saturating_add(1);
            } else if account.need == Need::Lacks && !account.noticed && time.is_over(shows) {
                pass.over = pass.over.saturating_add(1);
                let _rows = tx.execute(
                    "UPDATE factor_times SET over_at = ?2 WHERE user_id = ?1",
                    [user_id, now],
                )?;
                audit(
                    &tx,
                    now,
                    None,
                    FACTOR_TIME_OVER,
                    USER_KIND,
                    &user_id.to_string(),
                )?;
            }
        }
        tx.commit()?;
        Ok(pass)
    }

    /// Gives a person the whole time to set up a second factor anew, as `ctx.actor`: what an admin does for somebody who is locked.
    /// `own_id` is the account that asks (`None` for the operator's command line): nobody does it for themselves.
    /// The sessions of an account that is locked end. It forgets the count, whether it is over or not; the next pass begins a new one when the account still lacks a factor.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn release_factor_time(
        &self,
        login: &Login,
        own_id: Option<i64>,
        ctx: &WriteContext,
    ) -> Result<FactorRelease, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(record) = read_record(&tx, &Identifier::Login(login.clone()))? else {
            return Ok(FactorRelease::NotFound);
        };
        if record.user.kind != UserKind::Person {
            return Ok(FactorRelease::ServiceAccount);
        }
        let user_id = record.user.id;
        if own_id == Some(user_id) {
            return Ok(FactorRelease::OwnAccount);
        }
        // Whoever was logged in before could only log out. With the new time these sessions could set up a factor, and nobody knows whose
        // they are.
        let ended = if hold_of(&tx, user_id)? == Hold::Locked {
            end_all(
                &tx,
                user_id,
                ctx.actor.as_deref(),
                FACTOR_TIME_SESSIONS_ENDED,
                ctx.now,
            )?
        } else {
            0
        };
        let forgotten = tx.execute("DELETE FROM factor_times WHERE user_id = ?1", [user_id])?;
        let change = if forgotten > 0 {
            audit(
                &tx,
                ctx.now,
                ctx.actor.as_deref(),
                FACTOR_TIME_RELEASED,
                USER_KIND,
                &user_id.to_string(),
            )?;
            Change::Updated
        } else {
            Change::Unchanged
        };
        let account = read_details(&tx, user_id)?;
        finish(tx, ctx.dry_run)?;
        Ok(FactorRelease::Released {
            change,
            ended_sessions: ended,
            account: Box::new(account),
        })
    }

    /// The accounts, at most `limit`, to which a reminder is due: their time is nearly over.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn due_factor_reminders(
        &self,
        round: Round,
        limit: usize,
        now: i64,
    ) -> Result<Vec<i64>, DbError> {
        let conn = self.lock()?;
        let shows = clock(&conn, FACTOR_CLOCK)?.shows;
        let mut statement = conn.prepare(&format!(
            "SELECT u.id, {TIME} {DUE} AND (f.mail_failures > 0) = ?3 ORDER BY f.running_from, u.id"
        ))?;
        let rows = statement
            .query_map(params![now, None::<i64>, round == Round::Again], |row| {
                Ok((row.get(0)?, time_of(row, 1)?))
            })?;
        let mut due = Vec::new();
        for row in rows {
            let (user_id, time): (i64, Option<FactorTime>) = row?;
            if due.len() < limit && time.is_some_and(|time| time.reminds(shows)) {
                due.push(user_id);
            }
        }
        Ok(due)
    }

    /// Marks that an attempt to remind an account starts now, and says what to tell it. Nobody else makes the attempt for
    /// [`NOTICE_ATTEMPT_MS`]; the caller says what came of it ([`Database::finish_factor_reminder`]). `None`: nothing is due any more.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn begin_factor_reminder(
        &self,
        user_id: i64,
        now: i64,
    ) -> Result<Option<FactorReminder>, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let clock = clock(&tx, FACTOR_CLOCK)?;
        let found = tx
            .query_row(
                &format!("SELECT f.mail_failures, {TIME} {DUE}"),
                [now, user_id],
                |row| Ok((row.get::<_, i64>(0)?, time_of(row, 1)?)),
            )
            .optional()?;
        // The factor may be there since the last pass.
        let lacks = lacks_factor(&tx, user_id)?;
        let Some((failures, Some(time))) = found.filter(|_found| lacks) else {
            return Ok(None);
        };
        if !time.reminds(clock.shows) {
            return Ok(None);
        }
        let mark = now.saturating_add(NOTICE_ATTEMPT_MS);
        let _rows = tx.execute(
            "UPDATE factor_times SET mail_next_at = ?2 WHERE user_id = ?1",
            [user_id, mark],
        )?;
        tx.commit()?;
        Ok(Some(FactorReminder {
            user_id,
            until: until(time.left(clock.shows), clock.read_at, now),
            failures: usize::try_from(failures).unwrap_or_default(),
            mark,
        }))
    }

    /// Says what came of an attempt: with `retry_at` it failed and the next one is due then, without it there is nothing more to do.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn finish_factor_reminder(
        &self,
        reminder: &FactorReminder,
        retry_at: Option<i64>,
    ) -> Result<(), DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let failures = reminder.failures.saturating_add(1);
        let _rows = tx.execute(
            "UPDATE factor_times
             SET mail = CASE WHEN ?3 IS NULL THEN 2 ELSE 1 END,
                 mail_failures = CASE WHEN ?3 IS NULL THEN mail_failures ELSE ?4 END,
                 mail_next_at = coalesce(?3, mail_next_at)
             WHERE user_id = ?1 AND mail = 1 AND mail_next_at = ?2",
            params![
                reminder.user_id,
                reminder.mark,
                retry_at,
                i64::try_from(failures).unwrap_or(i64::MAX)
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "factor_times_tests.rs"]
mod tests;
