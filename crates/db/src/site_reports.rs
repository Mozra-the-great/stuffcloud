//! Reports about sites, what moderators do with them, and the block of a site (H-11, #55, ADR 0082).
//!
//! - **A case is everything that was reported about one site** until a moderator has dealt with it. So a site takes one line of the queue,
//!   however often it is reported.
//! - **What is kept has an end**: [`REPORTS_PER_CASE`] reports of a case, and [`REPORTS_KEPT`] of all open ones. Beyond that a report is only counted.
//!   The first one of each reason is kept beyond that, so nobody can fill the queue with one site to keep another one out, or a case with harmless
//!   reports to hide what others say. Those have an end too ([`REPORTS_MOST`]); then a report waits in its file.
//! - **Handled cases take no place of open ones.** They have an end of their own ([`HANDLED_KEPT`]), and the oldest go first.
//! - **The name of a site that is blocked or in an open case is held for nobody** when it is deleted ([`crate::sites`]).
//! - **A block is a condition next to the state of a site** ([`crate::routes`]). The state goes on without it, and nothing that the owner does ends it.
//!   Only [`Database::release_site`] does, or the end of the site.
//! - **A case goes** some time after it was handled ([`CASES_KEPT_MS`]) at the latest, or with the account of the owner. An open one waits as long as it takes.
//! - Who handled a case is in the audit log only, and what was reported is not in there.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use stuffcloud_core::api_token::DAY_MS;
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::moderation::{BlockQuery, CaseQuery, CaseState};
use stuffcloud_core::site_report::{Reason, Report, ReportId};
use stuffcloud_core::site_request::SiteQuery;

use crate::routes::answers_for_routes;
use crate::site_life::SiteStep;
use crate::sites::{SITE_KIND, SiteTarget, find, select_readable};
use crate::store::{Preconditions, WriteContext, audit, etag_for, finish};
use crate::{Database, DbError, Site, SitePage, Whose};

/// Audit kind of a case; the key is its id.
pub const REPORT_KIND: &str = "report";
/// Audit action: a moderator has dealt with a case.
pub const REPORT_HANDLED: &str = "report.handled";
/// Audit action: a moderator blocked a site.
pub const SITE_BLOCKED: &str = "site.blocked";
/// Audit action: a moderator released a blocked site.
pub const SITE_RELEASED: &str = "site.released";

/// The most reports that are kept of one case, besides the first one of each reason.
pub const REPORTS_PER_CASE: i64 = 20;

/// The most reports that are kept of all open cases. The first one of each reason in a case is kept beyond that.
pub const REPORTS_KEPT: i64 = 5_000;

/// The most reports of open cases altogether.
pub const REPORTS_MOST: i64 = 20_000;

/// The most reports that are kept of all handled cases. The case that was handled last stays.
pub const HANDLED_KEPT: i64 = 5_000;

/// How long a case is kept after it was handled: 183 days, half a year.
pub const CASES_KEPT_MS: i64 = 183 * DAY_MS;

/// The most cases that one call of [`Database::purge_cases`] deletes.
pub const CASE_PURGE_BATCH: usize = 200;

/// What became of a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// It is in the queue.
    Kept,
    /// There are enough about this site already, so it is only counted.
    Counted,
    /// It was in the queue before.
    Known,
    /// There is no site at its address.
    NoSite,
    /// It would have to be kept, and there is no place ([`REPORTS_MOST`]). Its file has to stay.
    Full,
}

/// A report as a moderator reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptReport {
    /// What is wrong.
    pub reason: Reason,
    /// What somebody wrote: plain text of a stranger.
    pub note: String,
    /// When (Unix milliseconds).
    pub reported_at: i64,
    /// How many others with this reason were only counted; not 0 only in the first report of a reason.
    pub not_kept: u64,
}

/// What a moderator did with a case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handling {
    /// When (Unix milliseconds).
    pub at: i64,
    /// Whether the site was blocked.
    pub taken_down: bool,
    /// What the moderator noted.
    pub note: String,
}

/// The reports about one site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportCase {
    /// Never used again.
    pub id: i64,
    /// The address of the site when it was reported first.
    pub address: String,
    /// When it was reported first (Unix milliseconds).
    pub opened_at: i64,
    /// When it was reported last.
    pub last_at: i64,
    /// The reports that are kept, the oldest first.
    pub reports: Vec<KeptReport>,
    /// What came of it; `None`: it is open.
    pub handling: Option<Handling>,
    /// The site as it is now with the login name of its owner; `None`: it is gone, or cannot be read.
    pub site: Option<(Site, Option<String>)>,
    /// Which report was the last one that is kept.
    last_report: i64,
}

impl ReportCase {
    /// The opaque value of its strong entity tag. It changes with a new report that is kept and when the case is handled.
    #[must_use]
    pub fn etag(&self) -> String {
        let handled = self.handling.as_ref().map(|handling| handling.at);
        let body = format!("{} {handled:?}", self.last_report);
        etag_for(REPORT_KIND, &self.id.to_string(), &body)
    }
}

/// A page of cases.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CasePage {
    /// The cases.
    pub cases: Vec<ReportCase>,
    /// The id after which the next page continues; `None` on the last one.
    pub next: Option<i64>,
}

/// Result of [`Database::handle_case`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaseStep {
    /// It is handled now (or would be, in a dry run).
    Done(Box<ReportCase>),
    /// There is no such case.
    NotFound,
    /// It is not what the caller saw.
    PreconditionFailed,
    /// Somebody was here before.
    AlreadyHandled,
    /// The site to block is gone.
    SiteGone,
}

struct RawCase {
    case: ReportCase,
    site_id: i64,
}

const SELECT_CASE: &str =
    "SELECT id, address, opened_at, last_at, handled_at, taken_down, note, site_id
     FROM report_cases";

fn raw_case(row: &Row<'_>) -> rusqlite::Result<RawCase> {
    let handling = match row.get(4)? {
        Some(at) => Some(Handling {
            at,
            taken_down: row.get(5)?,
            note: row.get(6)?,
        }),
        None => None,
    };
    Ok(RawCase {
        case: ReportCase {
            id: row.get(0)?,
            address: row.get(1)?,
            opened_at: row.get(2)?,
            last_at: row.get(3)?,
            reports: Vec::new(),
            handling,
            site: None,
            last_report: 0,
        },
        site_id: row.get(7)?,
    })
}

/// The login name of the owner of a site.
fn owner_of(conn: &Connection, site: &Site) -> Result<Option<String>, DbError> {
    Ok(conn
        .query_row(
            "SELECT login FROM users WHERE id = ?1",
            [site.owner_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The rest of a case: its reports and its site.
fn whole(conn: &Connection, raw: RawCase) -> Result<ReportCase, DbError> {
    let mut case = raw.case;
    let mut statement = conn.prepare(
        "SELECT id, reason, note, reported_at, not_kept FROM site_reports WHERE case_id = ?1 ORDER BY id",
    )?;
    let mut rows = statement.query([case.id])?;
    while let Some(row) = rows.next()? {
        case.last_report = row.get(0)?;
        let reason: String = row.get(1)?;
        case.reports.push(KeptReport {
            // The table lets no other in.
            reason: Reason::parse(&reason).unwrap_or(Reason::Other),
            note: row.get(2)?,
            reported_at: row.get(3)?,
            not_kept: u64::try_from(row.get::<_, i64>(4)?).unwrap_or_default(),
        });
    }
    let (sites, _unreadable) = select_readable(conn, "WHERE s.id = ?1", [raw.site_id])?;
    case.site = match sites.into_iter().next() {
        Some(site) => {
            let owner = owner_of(conn, &site)?;
            Some((site, owner))
        }
        None => None,
    };
    Ok(case)
}

fn case_with(conn: &Connection, id: i64) -> Result<Option<RawCase>, DbError> {
    Ok(conn
        .query_row(&format!("{SELECT_CASE} WHERE id = ?1"), [id], raw_case)
        .optional()?)
}

/// The site at a host and its owner.
fn site_at(conn: &Connection, host: &str) -> Result<Option<(i64, Option<i64>)>, DbError> {
    let Some((name, base)) = host.split_once('.') else {
        return Ok(None);
    };
    Ok(conn
        .query_row(
            "SELECT s.id, s.owner_id FROM sites s JOIN zones z ON z.id = s.zone_id
             WHERE z.site_base = ?1 AND s.name = ?2",
            [base, name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// The open case about a site, a new one when there is none.
fn open_case(
    tx: &Transaction<'_>,
    host: &str,
    (site_id, owner_id): (i64, Option<i64>),
    at: i64,
) -> Result<i64, DbError> {
    let open = tx
        .query_row(
            "SELECT id FROM report_cases WHERE site_id = ?1 AND handled_at IS NULL",
            [site_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = open {
        return Ok(id);
    }
    Ok(tx.query_row(
        "INSERT INTO report_cases (site_id, owner_id, address, opened_at, last_at)
         VALUES (?1, ?2, ?3, ?4, ?4) RETURNING id",
        params![site_id, owner_id, host, at],
        |row| row.get(0),
    )?)
}

/// Whether reports about the site wait for a moderator.
pub(crate) fn has_open_case(conn: &Connection, site_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM report_cases WHERE site_id = ?1 AND handled_at IS NULL)",
        [site_id],
        |row| row.get(0),
    )?)
}

/// The first report of a case with this reason.
fn first_of(tx: &Transaction<'_>, case: i64, reason: Reason) -> Result<Option<i64>, DbError> {
    Ok(tx.query_row(
        "SELECT min(id) FROM site_reports WHERE case_id = ?1 AND reason = ?2",
        params![case, reason.as_str()],
        |row| row.get(0),
    )?)
}

/// Deletes the handled cases that are too many, the oldest first, but never `last`.
fn trim_handled(tx: &Transaction<'_>, last: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "DELETE FROM report_cases WHERE id IN (
             SELECT id FROM (
                 SELECT id, sum(size) OVER (ORDER BY id = ?1 DESC, handled_at DESC, id DESC) AS total
                 FROM (SELECT c.id, c.handled_at, count(r.id) AS size
                       FROM report_cases c JOIN site_reports r ON r.case_id = c.id
                       WHERE c.handled_at IS NOT NULL GROUP BY c.id))
             WHERE total > ?2 AND id <> ?1)",
        [last, HANDLED_KEPT],
    )?;
    Ok(())
}

impl Database {
    /// Takes a report over that `edge` left in the file `id`. When this returns, it is in the database, and the file can go, except after
    /// [`Taken::Full`].
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]. Then the file has to stay.
    pub fn take_report(&self, id: ReportId, report: &Report, now: i64) -> Result<Taken, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let file_id = id.to_bytes();
        let known: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM site_reports WHERE file_id = ?1)",
            [&file_id[..]],
            |row| row.get(0),
        )?;
        if known {
            return Ok(Taken::Known);
        }
        let Some(site) = site_at(&tx, &report.host)? else {
            return Ok(Taken::NoSite);
        };
        // A clock of `edge` that is ahead makes no report of tomorrow.
        let at = report.at.min(now);
        let case = open_case(&tx, &report.host, site, at)?;
        let (here, all): (i64, i64) = tx.query_row(
            "SELECT (SELECT count(*) FROM site_reports WHERE case_id = ?1),
                    (SELECT count(*) FROM site_reports r JOIN report_cases c ON c.id = r.case_id WHERE c.handled_at IS NULL)",
            [case],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let first = first_of(&tx, case, report.reason)?;
        if first.is_none() && all >= REPORTS_MOST {
            return Ok(Taken::Full);
        }
        let _rows = tx.execute(
            "UPDATE report_cases SET last_at = max(last_at, ?2) WHERE id = ?1",
            [case, at],
        )?;
        // One that is the first of its reason has none to be counted in.
        let counted_in = first.filter(|_first| here >= REPORTS_PER_CASE || all >= REPORTS_KEPT);
        if let Some(first) = counted_in {
            let _rows = tx.execute(
                "UPDATE site_reports SET not_kept = not_kept + 1 WHERE id = ?1",
                [first],
            )?;
        } else {
            let _rows = tx.execute(
                "INSERT INTO site_reports (case_id, file_id, reason, note, reported_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![case, &file_id[..], report.reason.as_str(), report.note, at],
            )?;
        }
        tx.commit()?;
        Ok(counted_in.map_or(Taken::Kept, |_first| Taken::Counted))
    }

    /// A page of the queue: the open cases, the oldest first, or the handled ones, the newest first.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn cases_page(&self, query: &CaseQuery) -> Result<CasePage, DbError> {
        let conn = self.lock()?;
        let (condition, first) = match query.state {
            CaseState::Open => ("handled_at IS NULL AND id > ?1 ORDER BY id", i64::MIN),
            CaseState::Handled => (
                "handled_at IS NOT NULL AND id < ?1 ORDER BY id DESC",
                i64::MAX,
            ),
        };
        let mut statement = conn.prepare(&format!("{SELECT_CASE} WHERE {condition} LIMIT ?2"))?;
        // One more than asked for tells whether there is another page.
        let most = i64::from(query.limit).saturating_add(1);
        let mut raw: Vec<RawCase> = statement
            .query_map(params![query.after.unwrap_or(first), most], raw_case)?
            .collect::<Result<_, _>>()?;
        let limit = usize::from(query.limit);
        let more = raw.len() > limit;
        raw.truncate(limit);
        let cases = raw
            .into_iter()
            .map(|raw| whole(&conn, raw))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(CasePage {
            next: cases.last().filter(|_last| more).map(|last| last.id),
            cases,
        })
    }

    /// One case.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn report_case(&self, id: i64) -> Result<Option<ReportCase>, DbError> {
        let conn = self.lock()?;
        case_with(&conn, id)?
            .map(|raw| whole(&conn, raw))
            .transpose()
    }

    /// How many cases wait for a moderator.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn open_cases(&self) -> Result<u64, DbError> {
        let open: i64 = self.lock()?.query_row(
            "SELECT count(*) FROM report_cases WHERE handled_at IS NULL",
            [],
            |row| row.get(0),
        )?;
        Ok(u64::try_from(open).unwrap_or_default())
    }

    /// Notes what came of a case, and blocks its site when `take_down`. The oldest handled cases go when there are too many.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn handle_case(
        &self,
        id: i64,
        preconditions: &Preconditions,
        (take_down, note): (bool, &str),
        ctx: &WriteContext,
    ) -> Result<CaseStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(raw) = case_with(&tx, id)? else {
            return Ok(CaseStep::NotFound);
        };
        let site_id = raw.site_id;
        let case = whole(&tx, raw)?;
        if case.handling.is_some() {
            return Ok(CaseStep::AlreadyHandled);
        }
        if !preconditions.allow(EntityTag::strong(&case.etag()).ok().as_ref()) {
            return Ok(CaseStep::PreconditionFailed);
        }
        if take_down && !block(&tx, site_id, ctx)? {
            return Ok(CaseStep::SiteGone);
        }
        let _rows = tx.execute(
            "UPDATE report_cases SET handled_at = ?2, taken_down = ?3, note = ?4 WHERE id = ?1",
            params![id, ctx.now, take_down, note],
        )?;
        audit(&tx, ctx, REPORT_HANDLED, REPORT_KIND, &id.to_string())?;
        trim_handled(&tx, id)?;
        let Some(raw) = case_with(&tx, id)? else {
            return Ok(CaseStep::NotFound);
        };
        let after = whole(&tx, raw)?;
        finish(tx, ctx.dry_run)?;
        if take_down {
            answers_for_routes(ctx);
        }
        Ok(CaseStep::Done(Box::new(after)))
    }

    /// A page of the blocked sites, by id. A row that cannot be read is named and hides no other.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn blocked_sites(&self, query: &BlockQuery) -> Result<SitePage, DbError> {
        let query = SiteQuery {
            after: query.after,
            limit: query.limit,
            hosting: None,
        };
        self.sites_where("b.site_id IS NOT NULL", Whose::Everybody, &query)
    }

    /// Ends the block of a site. It is online again when nothing else keeps it offline. A site that is not blocked is an outcome of its own:
    /// [`SiteStep::NotFound`].
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn release_site(
        &self,
        target: SiteTarget<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, &target, Whose::Everybody)? {
            Ok(site) => site,
            Err(refused) => return Ok(refused),
        };
        let blocks = tx.execute("DELETE FROM site_blocks WHERE site_id = ?1", [site.id])?;
        if blocks == 0 {
            return Ok(SiteStep::NotFound);
        }
        audit(&tx, ctx, SITE_RELEASED, SITE_KIND, &site.id.to_string())?;
        finish(tx, ctx.dry_run)?;
        answers_for_routes(ctx);
        let after = Site {
            blocked_at: None,
            ..site
        };
        Ok(SiteStep::Done(crate::Change::Updated, Box::new(after)))
    }

    /// Deletes the cases that were handled before `cutoff`, at most [`CASE_PURGE_BATCH`] of them, and returns how many.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn purge_cases(&self, cutoff: i64) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let batch = i64::try_from(CASE_PURGE_BATCH).unwrap_or(i64::MAX);
        let removed = tx.execute(
            "DELETE FROM report_cases WHERE id IN (
                 SELECT id FROM report_cases WHERE handled_at < ?1 ORDER BY handled_at, id LIMIT ?2)",
            params![cutoff, batch],
        )?;
        tx.commit()?;
        Ok(removed)
    }
}

/// Blocks a site, also one that this build cannot read. `false`: there is none.
fn block(tx: &Transaction<'_>, site_id: i64, ctx: &WriteContext) -> Result<bool, DbError> {
    let is_there: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sites WHERE id = ?1)",
        [site_id],
        |row| row.get(0),
    )?;
    if !is_there {
        return Ok(false);
    }
    let blocks = tx.execute(
        "INSERT INTO site_blocks (site_id, blocked_at) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        [site_id, ctx.now],
    )?;
    if blocks > 0 {
        audit(tx, ctx, SITE_BLOCKED, SITE_KIND, &site_id.to_string())?;
    }
    Ok(true)
}

#[cfg(test)]
#[path = "site_reports_tests.rs"]
mod tests;
