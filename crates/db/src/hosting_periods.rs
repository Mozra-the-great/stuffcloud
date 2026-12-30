//! The seven days that a site stays online after its owner lost the right to host it where it is (#525, ADR 0078). The count is
//! [`stuffcloud_core::hosting_period`]; here are the rows and who writes them.
//!
//! - **The right is compared, not announced.** `sync` looks at who may host in a zone and writes what is new. A write of a zone
//!   or of a role calls it in its own transaction, so its answer can say what follows. [`Database::settle_hosting`] does it for all
//!   sites in every pass, so no way to lose or to get the right is missed, whoever adds one, and neither are the sites from before.
//! - **Every site of an owner without the right has a row**, in whatever state it is: a version that was being published at
//!   that moment is served for the same time as the others.
//! - **What the web server serves depends on `over_after`** ([`crate::routes`]), and the hooks of the connection notice every write
//!   to the table.
//! - **Neither a disabled account nor a zone that is switched off is a lost right.** Those take the site offline by themselves, and
//!   the count goes on or not as if they were not there.
//! - The state of the site and its own end stay as they are, and nothing is deleted.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use rusqlite::{Row, Transaction, params};
use stuffcloud_core::hosting_period::{
    CLOCK_STEP_MS, HostingPeriod, LossCause, Reading, Right, STAYS_ONLINE_MS,
};
use stuffcloud_core::session::Role;
use stuffcloud_core::sign_in_change::NOTICE_ATTEMPT_MS;
use stuffcloud_core::zone::Zone;

use crate::site_life::{ClockNames, clock, grace_clock, read_clock};
use crate::sites::SITE_KIND;
use crate::store::{WriteContext, audit};
use crate::zones::read_readable_zones;
use crate::{Database, DbError, Round};

/// Audit action: the owner of a site lost the right to host it; the seven days begin, or go on.
pub const SITE_HOSTING_LOST: &str = "site.hosting_lost";
/// Audit action: the seven days are over, and the site is offline.
pub const SITE_HOSTING_ENDED: &str = "site.hosting_ended";
/// Audit action: the seven days were not over; the clock was ahead.
pub const SITE_HOSTING_RESUMED: &str = "site.hosting_resumed";
/// Audit action: the owner has the right again.
pub const SITE_HOSTING_RETURNED: &str = "site.hosting_returned";

/// The clock that counts only while the app runs.
const HOSTING_CLOCK: ClockNames = ("hosting_clock_shows", "hosting_clock_read_at");

/// What a site says about the right that its owner lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostingLoss {
    /// What took it away.
    pub cause: LossCause,
    /// Since when (Unix milliseconds).
    pub since: i64,
    /// From when on the site is offline.
    pub until: i64,
    /// Whether it is offline for this.
    pub over: bool,
}

/// What a change means for the published sites. Those that are offline anyway are not counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HostingMoves {
    /// How many go offline after some days, because their owners may not host them any more.
    pub lost_sites: u64,
    /// How many accounts they belong to.
    pub lost_accounts: u64,
    /// When the first of them goes offline, and when the last.
    pub until: Option<(i64, i64)>,
    /// How many stay or come back, because their owners may host them again.
    pub returned_sites: u64,
    /// How many accounts these belong to.
    pub returned_accounts: u64,
}

/// What one pass of [`Database::settle_hosting`] did, counted in sites.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HostingPass {
    /// What the pass found that no write had said.
    pub found: HostingMoves,
    /// The time was over.
    pub ended: usize,
    /// The time was not over: the clock had been ahead.
    pub resumed: usize,
}

/// A mail that is due: to one account, about all of its sites that begin their days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostingNotice {
    /// The account.
    pub user_id: i64,
    /// How many of its sites are online and go offline.
    pub sites: u64,
    /// When the first of them does.
    pub until: i64,
    /// How many attempts have failed.
    pub failures: usize,
    /// Names the rows it is about.
    mark: i64,
}

/// Whose rights to compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Of the owners of sites in this zone.
    Zone(i64),
    /// Of this account.
    Account(i64),
    /// Of everybody.
    All,
}

/// The columns [`period_of`] reads, of the row `h`.
const PERIOD: &str = "h.used_ms, h.lost_at, h.lost_from, h.over_after, h.back_at, h.seen_ms";

/// The period in the six columns from `first` on; `None`: there is no row.
fn period_of(row: &Row<'_>, first: usize) -> rusqlite::Result<Option<HostingPeriod>> {
    let column = |offset: usize| row.get::<_, Option<i64>>(first.saturating_add(offset));
    let Some(used) = column(0)? else {
        return Ok(None);
    };
    let right = match (column(1)?, column(2)?, column(4)?) {
        (Some(since), Some(from), _) => Right::Lost {
            since,
            from,
            over_after: column(3)?,
        },
        (_, _, back) => Right::Back {
            at: back.unwrap_or_default(),
            seen: column(5)?.unwrap_or(used),
        },
    };
    Ok(Some(HostingPeriod { used, right }))
}

/// Writes a period that has begun, or goes on. A new row has no mail.
fn write(
    tx: &Transaction<'_>,
    site_id: i64,
    cause: LossCause,
    period: &HostingPeriod,
) -> Result<(), DbError> {
    let Right::Lost {
        since,
        from,
        over_after,
    } = period.right
    else {
        return Ok(());
    };
    let _rows = tx.execute(
        "INSERT INTO hosting_periods (site_id, cause, used_ms, lost_at, lost_from, over_after)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (site_id) DO UPDATE SET
             cause = excluded.cause, used_ms = excluded.used_ms, lost_at = excluded.lost_at,
             lost_from = excluded.lost_from, over_after = excluded.over_after, back_at = NULL, seen_ms = NULL",
        params![
            site_id,
            cause.as_str(),
            period.used,
            since,
            from,
            over_after
        ],
    )?;
    Ok(())
}

/// Writes that the owner has the right again.
fn write_back(tx: &Transaction<'_>, site_id: i64, period: &HostingPeriod) -> Result<(), DbError> {
    if let Right::Back { at, seen } = period.right {
        let _rows = tx.execute(
            "UPDATE hosting_periods SET used_ms = ?2, lost_at = NULL, lost_from = NULL, over_after = NULL, back_at = ?3,
                 seen_ms = ?4
             WHERE site_id = ?1",
            params![site_id, period.used, at, seen],
        )?;
    }
    Ok(())
}

/// A site whose row does not say what the rights say.
struct Differing {
    id: i64,
    published: bool,
    period: Option<HostingPeriod>,
}

/// The sites of an owner in a zone whose rows say something else than `has`: whether the owner has the right.
fn differing(
    tx: &Transaction<'_>,
    zone_id: i64,
    owner_id: i64,
    has: bool,
) -> Result<Vec<Differing>, DbError> {
    let mut statement = tx.prepare_cached(&format!(
        "SELECT s.id, s.state = 'published', {PERIOD}
         FROM sites s LEFT JOIN hosting_periods h ON h.site_id = s.id
         WHERE s.zone_id = ?1 AND s.owner_id = ?2 AND (h.lost_at IS NOT NULL) = ?3 ORDER BY s.id"
    ))?;
    let rows = statement.query_map(params![zone_id, owner_id, has], |row| {
        Ok(Differing {
            id: row.get(0)?,
            published: row.get(1)?,
            period: period_of(row, 2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Lets the days of a site begin, or go on. Its owner is told when they begin, and not each time they go on.
fn lose(
    tx: &Transaction<'_>,
    site: &Differing,
    cause: LossCause,
    at: Reading,
    ctx: &WriteContext,
) -> Result<HostingPeriod, DbError> {
    let goes_on = site.period.is_some_and(|before| before.goes_on(at.now));
    let period = HostingPeriod::lose(site.period, at);
    write(tx, site.id, cause, &period)?;
    if !goes_on {
        let _rows = tx.execute(
            "UPDATE hosting_periods SET mail = 1, mail_failures = 0, mail_next_at = 0 WHERE site_id = ?1",
            [site.id],
        )?;
    }
    let key = site.id.to_string();
    audit(tx, ctx, SITE_HOSTING_LOST, SITE_KIND, &key)?;
    if period.is_over() {
        audit(tx, ctx, SITE_HOSTING_ENDED, SITE_KIND, &key)?;
    }
    Ok(period)
}

/// Notes that the owner of a site has the right again. How long it is kept after its own end counts from now on: nobody could
/// extend it before (ADR 0056).
fn give_back(
    tx: &Transaction<'_>,
    site: &Differing,
    at: Reading,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    // There is one: only a site with a period that runs differs from an owner who has the right.
    if let Some(period) = site.period {
        write_back(tx, site.id, &period.give_back(at))?;
    }
    let _rows = tx.execute(
        "UPDATE sites SET grace_from = ?2 WHERE id = ?1 AND grace_from IS NOT NULL",
        params![site.id, grace_clock(tx)?.shows],
    )?;
    audit(
        tx,
        ctx,
        SITE_HOSTING_RETURNED,
        SITE_KIND,
        &site.id.to_string(),
    )
}

/// Compares the rows of the sites in `scope` with who may host, and writes what is new: `cause` took the rights away that are
/// gone; `None` lets no days begin, and only writes who has the right again. A zone or a role that this build cannot read says nothing, so its sites stay as they are.
pub(crate) fn sync(
    tx: &Transaction<'_>,
    scope: Scope,
    cause: Option<LossCause>,
    ctx: &WriteContext,
) -> Result<HostingMoves, DbError> {
    let (zone_id, user_id) = match scope {
        Scope::Zone(id) => (Some(id), None),
        Scope::Account(id) => (None, Some(id)),
        Scope::All => (None, None),
    };
    let owners: Vec<(i64, i64, String, String)> = tx
        .prepare_cached(
            "SELECT DISTINCT s.zone_id, u.id, u.login, u.role FROM sites s JOIN users u ON u.id = s.owner_id
             WHERE (?1 IS NULL OR s.zone_id = ?1) AND (?2 IS NULL OR u.id = ?2) ORDER BY s.zone_id, u.id",
        )?
        .query_map([zone_id, user_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut moves = HostingMoves::default();
    if owners.is_empty() {
        return Ok(moves);
    }
    let (zones, _unreadable) = read_readable_zones(tx)?;
    let at = Reading {
        now: ctx.now,
        shows: clock(tx, HOSTING_CLOCK)?.shows,
    };
    let (mut losers, mut winners) = (BTreeSet::new(), BTreeSet::new());
    for (zone_id, owner_id, login, role) in owners {
        let zone = zones.iter().find(|zone| zone.stored.id == zone_id);
        let (Some(zone), Ok(role)) = (zone, Role::parse(&role)) else {
            continue;
        };
        let has = Zone::policy(&zone.zone).admits(&login, role);
        if !has && cause.is_none() {
            continue;
        }
        for site in differing(tx, zone_id, owner_id, has)? {
            let until = match cause {
                Some(cause) if !has => lose(tx, &site, cause, at, ctx)?.until(),
                _ => {
                    give_back(tx, &site, at, ctx)?;
                    None
                }
            };
            if !site.published {
                continue;
            }
            if let Some(until) = until {
                moves.lost_sites = moves.lost_sites.saturating_add(1);
                let _new = losers.insert(owner_id);
                let (first, last) = moves.until.unwrap_or((until, until));
                moves.until = Some((first.min(until), last.max(until)));
            } else {
                moves.returned_sites = moves.returned_sites.saturating_add(1);
                let _new = winners.insert(owner_id);
            }
        }
    }
    let count = |accounts: &BTreeSet<i64>| u64::try_from(accounts.len()).unwrap_or(u64::MAX);
    moves.lost_accounts = count(&losers);
    moves.returned_accounts = count(&winners);
    Ok(moves)
}

/// The same for the sites of an account that has another role now.
pub(crate) fn follow_role(
    tx: &Transaction<'_>,
    user_id: i64,
    actor: Option<&str>,
    now: i64,
) -> Result<HostingMoves, DbError> {
    let ctx = WriteContext {
        now,
        actor: actor.map(str::to_owned),
        dry_run: false,
    };
    sync(tx, Scope::Account(user_id), Some(LossCause::Role), &ctx)
}

const _: () = assert!(2 * NOTICE_ATTEMPT_MS == 2_400_000);

/// The sites whose mail is due at `?1`, of the account `?2` or of all. One whose days are over or whose owner has the right again needs
/// none any more, and nobody reads the mail of an account that is disabled.
/// No wait is longer than [`NOTICE_ATTEMPT_MS`]: a time later than twice that comes from a clock that was ahead, and is not waited
/// for. The room between the two is for a clock that is set back a little during an attempt: the mail does not go out twice.
const DUE: &str =
    "FROM hosting_periods h JOIN sites s ON s.id = h.site_id JOIN users u ON u.id = s.owner_id
     WHERE h.mail = 1 AND NOT h.mail_next_at BETWEEN ?1 + 1 AND ?1 + 2400000 AND h.over_after IS NULL AND h.ends_at > ?1
       AND s.state = 'published' AND u.disabled_at IS NULL AND (?2 IS NULL OR u.id = ?2)";

impl Database {
    /// Does what the time asks for with the sites whose owners may not host them: lets their days begin where no write has said so,
    /// takes those offline whose days are over, and brings those back that a clock took offline which was ahead. Everything in
    /// one transaction. Call it every minute, and at the start before anything is served.
    ///
    /// It is what moves the clock that counts while the app runs.
    ///
    /// `begins`: whether days may begin of which no write has said so. Not soon after a start: the clock of a device without a battery is
    /// right only once the network has set it, and days that began before that would be over at once. For the same reason a pass without it
    /// neither corrects a return that lies in the future nor forgets one that is long ago.
    ///
    /// When it fails, [`Database::serving`] leaves out the sites whose days are over at `now`, until a pass succeeds.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn settle_hosting(&self, now: i64, begins: bool) -> Result<HostingPass, DbError> {
        let pass = self.settle_all(now, begins);
        self.unsettled_at
            .store(if pass.is_ok() { i64::MIN } else { now }, Ordering::SeqCst);
        pass
    }

    fn settle_all(&self, now: i64, begins: bool) -> Result<HostingPass, DbError> {
        let ctx = WriteContext {
            now,
            actor: None,
            dry_run: false,
        };
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let mut pass = HostingPass {
            found: sync(&tx, Scope::All, begins.then_some(LossCause::Unknown), &ctx)?,
            ..HostingPass::default()
        };
        let future = if begins {
            now.saturating_add(CLOCK_STEP_MS)
        } else {
            i64::MAX
        };
        let running: Vec<(i64, HostingPeriod)> = tx
            .prepare(&format!(
                "SELECT h.site_id, {PERIOD} FROM hosting_periods h WHERE h.lost_at IS NOT NULL OR h.back_at > ?1 ORDER BY h.site_id"
            ))?
            .query_map([future], |row| Ok((row.get(0)?, period_of(row, 1)?)))?
            .filter_map(|row| match row {
                Ok((id, period)) => period.map(|period| Ok((id, period))),
                Err(error) => Some(Err(error)),
            })
            .collect::<Result<_, _>>()?;
        if !running.is_empty() {
            let last = clock(&tx, HOSTING_CLOCK)?.read_at;
            let at = Reading {
                now,
                shows: read_clock(&tx, HOSTING_CLOCK, now)?.shows,
            };
            for (site_id, before) in running {
                let after = before.look(at, last);
                if after == before {
                    continue;
                }
                let Right::Lost { over_after, .. } = after.right else {
                    write_back(&tx, site_id, &after)?;
                    continue;
                };
                let _rows = tx.execute(
                    "UPDATE hosting_periods SET over_after = ?2 WHERE site_id = ?1",
                    params![site_id, over_after],
                )?;
                let action = if after.is_over() {
                    pass.ended = pass.ended.saturating_add(1);
                    SITE_HOSTING_ENDED
                } else {
                    pass.resumed = pass.resumed.saturating_add(1);
                    SITE_HOSTING_RESUMED
                };
                audit(&tx, &ctx, action, SITE_KIND, &site_id.to_string())?;
            }
        }
        // Who has had the right for so long gets the whole time anew, so nothing has to be known any more.
        if begins {
            let _rows = tx.execute(
                "DELETE FROM hosting_periods WHERE back_at <= ?1",
                [now.saturating_sub(STAYS_ONLINE_MS)],
            )?;
        }
        tx.commit()?;
        Ok(pass)
    }

    /// The accounts, at most `limit`, to which a mail about sites that go offline is due.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn due_hosting_notices(
        &self,
        round: Round,
        limit: usize,
        now: i64,
    ) -> Result<Vec<i64>, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(&format!(
            "SELECT u.id {DUE} GROUP BY u.id HAVING (max(h.mail_failures) > 0) = ?3
             ORDER BY min(h.site_id) LIMIT ?4"
        ))?;
        let rows = statement.query_map(
            params![
                now,
                None::<i64>,
                round == Round::Again,
                i64::try_from(limit).unwrap_or(i64::MAX)
            ],
            |row| row.get(0),
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Marks that an attempt to tell an account starts now, and says what to tell it. Nobody else makes the attempt for
    /// [`NOTICE_ATTEMPT_MS`]; the caller says what came of it ([`Database::finish_hosting_notice`]). `None`: nothing is due any more.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn begin_hosting_notice(
        &self,
        user_id: i64,
        now: i64,
    ) -> Result<Option<HostingNotice>, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let (sites, until, failures): (i64, Option<i64>, Option<i64>) = tx.query_row(
            &format!("SELECT count(*), min(h.ends_at), max(h.mail_failures) {DUE}"),
            [now, user_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let Some(until) = until else {
            return Ok(None);
        };
        let mark = now.saturating_add(NOTICE_ATTEMPT_MS);
        let _rows = tx.execute(
            &format!(
                "UPDATE hosting_periods SET mail_next_at = ?3 WHERE site_id IN (SELECT h.site_id {DUE})"
            ),
            [now, user_id, mark],
        )?;
        tx.commit()?;
        Ok(Some(HostingNotice {
            user_id,
            sites: u64::try_from(sites).unwrap_or_default(),
            until,
            failures: failures
                .and_then(|failures| usize::try_from(failures).ok())
                .unwrap_or_default(),
            mark,
        }))
    }

    /// Says what came of an attempt: with `retry_at` it failed and the next one is due then, without it there is nothing more to
    /// do.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn finish_hosting_notice(
        &self,
        notice: &HostingNotice,
        retry_at: Option<i64>,
    ) -> Result<(), DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let failures = notice.failures.saturating_add(1);
        let _rows = tx.execute(
            "UPDATE hosting_periods
             SET mail = CASE WHEN ?3 IS NULL THEN 2 ELSE 1 END,
                 mail_failures = CASE WHEN ?3 IS NULL THEN mail_failures ELSE ?4 END,
                 mail_next_at = coalesce(?3, mail_next_at)
             WHERE mail = 1 AND mail_next_at = ?2 AND site_id IN (SELECT id FROM sites WHERE owner_id = ?1)",
            params![
                notice.user_id,
                notice.mark,
                retry_at,
                i64::try_from(failures).unwrap_or(i64::MAX)
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// What the columns of a site say about the right that its owner lost; `None` while there is none to speak of.
pub(crate) fn loss_of(
    cause: Option<&str>,
    since: Option<i64>,
    until: Option<i64>,
    over: bool,
) -> Option<HostingLoss> {
    Some(HostingLoss {
        cause: LossCause::from_stored(cause?),
        since: since?,
        until: until?,
        over,
    })
}

#[cfg(test)]
#[path = "hosting_periods_tests.rs"]
mod tests;
