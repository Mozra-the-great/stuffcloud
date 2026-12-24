//! The life of a site (H-05, ADR 0056): every change of its state, its end, the versions on their way in, and the
//! files that have to go.
//!
//! - **What is allowed is decided by [`stuffcloud_core::site_state`]**, with the row as it is in the transaction of the
//!   write. A transition writes the state, the times and the audit row together, or nothing.
//! - **The intention comes first.** The id of a draft is here before the store makes it, `publishing` before the store
//!   publishes it, and what has to be deleted before the store deletes it. So after a crash
//!   [`Database::publishes_to_finish`] and [`Database::site_removals`] say what to repeat, and repeating is safe.
//! - **A site is addressed by its id**, which is never used again: whoever looked at the owner of an id cannot hit the
//!   next site of that name.
//! - **Time deletes nothing for good on one reading of the clock.** Sites end by the clock of now; how long they are kept
//!   after that is counted by [`GraceClock`] (`instance_state`). It stands still for a site whose account is disabled or
//!   whose zone is switched off, because nobody could extend it, and starts anew when that is over.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use stuffcloud_core::hosting::{HostingDenial, Visibility};
use stuffcloud_core::lifetime::{End, Lifetime, LifetimeError};
use stuffcloud_core::site_state::{Event, GraceClock, Life, Moment, Refusal, SiteState, Version};
use stuffcloud_core::zone::Domain;

use crate::routes::answers_for_routes;
use crate::sites::{
    SITE_KIND, Site, SiteHost, SiteUsage, audit_site, decide, delete_in, lifetimes, remove_files,
    select,
};
use crate::store::{Change, WriteContext, audit, finish};
use crate::zones::read_zone;
use crate::{Database, DbError};

/// Audit action: a version of a site went online. The row has the state before and after when it changed.
pub const SITE_PUBLISHED: &str = "site.published";
/// Audit action: somebody took a site offline.
pub const SITE_UNPUBLISHED: &str = "site.unpublished";
/// Audit action: the end of a site has come.
pub const SITE_EXPIRED: &str = "site.expired";
/// Audit action: a site got another end, and its state stayed.
pub const SITE_END_CHANGED: &str = "site.end_changed";

/// What [`GraceClock::shows`], in `instance_state`.
const GRACE_CLOCK_SHOWS: &str = "grace_clock_shows";
/// [`GraceClock::read_at`].
const GRACE_CLOCK_READ_AT: &str = "grace_clock_read_at";

/// Result of a change of a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiteStep {
    /// `Updated` or `Unchanged`, and the site after it (or as it would be, in a dry run).
    Done(Change, Box<Site>),
    /// There is no such site, or the caller does not own it.
    NotFound,
    /// The caller may not host such a site here.
    Denied(HostingDenial),
    /// The site cannot have this lifetime.
    Lifetime(LifetimeError),
    /// The site is not in a state for this.
    Refused(Refusal),
}

/// What one pass of [`Database::settle_sites`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settled {
    /// Sites whose end had come.
    pub ended: usize,
    /// Sites that were kept long enough after their end and are deleted now.
    pub deleted: usize,
    /// Whether there may be more to do: call it again at once.
    pub more: bool,
    /// The settings group `lifetimes` cannot be read, so nothing was deleted.
    pub settings_broken: bool,
}

/// Files that have to go ([`Database::site_removals`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteRemoval {
    /// The id of the entry.
    pub id: i64,
    /// Site base and name of a deleted site, the key of its files in the store.
    pub site: Option<(String, String)>,
    /// The id of a draft in the store.
    pub draft: Option<String>,
    /// Since when (Unix milliseconds).
    pub requested_at: i64,
}

/// What an account uses for hosting (SPEC 8.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HostingUsage {
    /// Its sites, in every state.
    pub sites: u64,
    /// The drafts of them.
    pub drafts: u64,
    /// The published versions and the drafts together.
    pub usage: SiteUsage,
}

/// SQLite counts to `i64::MAX`, more than any disk holds.
fn stored(number: u64) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

fn state_number(conn: &Connection, name: &str) -> Result<Option<i64>, DbError> {
    Ok(conn
        .query_row(
            "SELECT CAST(value AS INTEGER) FROM instance_state WHERE name = ?1",
            [name],
            |row| row.get(0),
        )
        .optional()?)
}

/// The grace clock as it was read last.
fn grace_clock(conn: &Connection) -> Result<GraceClock, DbError> {
    Ok(GraceClock {
        shows: state_number(conn, GRACE_CLOCK_SHOWS)?.unwrap_or_default(),
        read_at: state_number(conn, GRACE_CLOCK_READ_AT)?,
    })
}

/// Reads the grace clock at `now`.
fn read_grace_clock(tx: &Transaction<'_>, now: i64) -> Result<GraceClock, DbError> {
    let clock = grace_clock(tx)?.read(now);
    for (name, value) in [(GRACE_CLOCK_SHOWS, clock.shows), (GRACE_CLOCK_READ_AT, now)] {
        let _rows = tx.execute(
            "INSERT INTO instance_state (name, value) VALUES (?1, CAST(?2 AS TEXT))
             ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            params![name, value],
        )?;
    }
    Ok(clock)
}

fn site_of(conn: &Connection, id: i64) -> Result<Option<Site>, DbError> {
    Ok(select(conn, "WHERE s.id = ?1", [id])?.pop())
}

/// The site `id` if `host` owns it. That of nobody belongs to every anonymous caller as far as this layer knows.
fn own_site(conn: &Connection, id: i64, host: &SiteHost<'_>) -> Result<Option<Site>, DbError> {
    Ok(site_of(conn, id)?.filter(|site| site.owner_id == host.user_id()))
}

/// What `host` may do with a site like this one in its zone, as of now.
fn grant(
    conn: &Connection,
    site: &Site,
    host: &SiteHost<'_>,
) -> Result<Result<bool, HostingDenial>, DbError> {
    let visibility: Visibility = site.visibility;
    let domain = Domain::parse(&site.zone)
        .map_err(|_wrong| DbError::Corrupt("the key of a zone is no domain"))?;
    let zone = read_zone(conn, &domain)?.ok_or(DbError::Corrupt("a site has no zone"))?;
    Ok(decide(conn, &zone, host, visibility)?.map(|grant| grant.permanent))
}

/// The audit action of a transition; `None` for one that only the version on its way in takes part in.
fn action(event: Event, before: &Life, after: &Life) -> Option<&'static str> {
    if before.state != after.state || event == Event::FinishPublish {
        return match after.state {
            SiteState::Draft => None,
            SiteState::Published => Some(SITE_PUBLISHED),
            SiteState::Expired => Some(SITE_EXPIRED),
            SiteState::Unpublished => Some(SITE_UNPUBLISHED),
        };
    }
    match event {
        Event::SetEnd(_) => Some(SITE_END_CHANGED),
        // It was offline already.
        Event::Tick => Some(SITE_EXPIRED),
        _ => None,
    }
}

/// Lets `event` happen to a site, and writes what follows from it.
fn step(
    tx: &Transaction<'_>,
    site: Site,
    event: Event,
    ctx: &WriteContext,
) -> Result<SiteStep, DbError> {
    let before = site.life();
    let at = Moment {
        now: ctx.now,
        grace: grace_clock(tx)?.shows,
    };
    let after = match before.after(event, at) {
        Ok(after) => after,
        Err(refusal) => return Ok(SiteStep::Refused(refusal)),
    };
    if after == before {
        return Ok(SiteStep::Done(Change::Unchanged, Box::new(site)));
    }
    let of_site = |life: Life| Life {
        version: None,
        ..life
    };
    if of_site(before) != of_site(after) || event == Event::FinishPublish {
        // The first time it is online counts for its name (ADR 0055).
        let _rows = tx.execute(
            "UPDATE sites SET state = ?2, expires_at = ?3, grace_from = ?4, updated_at = ?5,
                    first_published_at = coalesce(first_published_at, CASE WHEN ?6 THEN ?5 END)
             WHERE id = ?1",
            params![
                site.id,
                after.state.as_str(),
                after.expires_at,
                after.grace_from,
                ctx.now,
                after.is_served()
            ],
        )?;
    }
    if after.version != before.version {
        let _rows = match after.version {
            None => tx.execute("DELETE FROM site_drafts WHERE site_id = ?1", [site.id])?,
            Some(version) => {
                let (state, goes_online, end) = match version {
                    Version::Draft => ("draft", true, None),
                    Version::Publishing { goes_online, end } => ("publishing", goes_online, end),
                };
                tx.execute(
                    "UPDATE site_drafts SET state = ?2, goes_online = ?3, sets_end = ?4, ends_at = ?5, updated_at = ?6
                     WHERE site_id = ?1",
                    params![
                        site.id,
                        state,
                        goes_online,
                        end.is_some(),
                        end.and_then(End::millis),
                        ctx.now
                    ],
                )?
            }
        };
    }
    if let Some(action) = action(event, &before, &after) {
        if before.state == after.state {
            audit(tx, ctx, action, SITE_KIND, &site.id.to_string())?;
        } else {
            let states = (before.state.as_str(), after.state.as_str());
            audit_site(tx, ctx, action, site.id, states)?;
        }
    }
    let site = site_of(tx, site.id)?.ok_or(DbError::Corrupt("a site is gone after its change"))?;
    Ok(SiteStep::Done(Change::Updated, Box::new(site)))
}

/// Commits a step that was done and rolls back every other one.
fn close(tx: Transaction<'_>, step: SiteStep, ctx: &WriteContext) -> Result<SiteStep, DbError> {
    if matches!(step, SiteStep::Done(..)) {
        finish(tx, ctx.dry_run)?;
    }
    Ok(step)
}

/// As [`close`], for a step whose answer says whether the site is served now.
fn close_served(
    tx: Transaction<'_>,
    step: SiteStep,
    ctx: &WriteContext,
) -> Result<SiteStep, DbError> {
    let step = close(tx, step, ctx)?;
    if matches!(step, SiteStep::Done(..) | SiteStep::NotFound) {
        answers_for_routes(ctx);
    }
    Ok(step)
}

/// Lets the grace start anew for the sites of an account that is enabled again: nobody could extend them so far.
pub(crate) fn restart_grace_of_account(tx: &Transaction<'_>, user_id: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "UPDATE sites SET grace_from = ?2 WHERE owner_id = ?1 AND grace_from IS NOT NULL",
        [user_id, grace_clock(tx)?.shows],
    )?;
    Ok(())
}

/// The same for the sites of a zone that is switched on again.
pub(crate) fn restart_grace_of_zone(tx: &Transaction<'_>, zone_id: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "UPDATE sites SET grace_from = ?2 WHERE zone_id = ?1 AND grace_from IS NOT NULL",
        [zone_id, grace_clock(tx)?.shows],
    )?;
    Ok(())
}

impl Database {
    /// The site with this id.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn site_by_id(&self, id: i64) -> Result<Option<Site>, DbError> {
        site_of(&*self.lock()?, id)
    }

    /// Notes a new version of a site, before the store makes the draft `draft` for it: an id that the caller has drawn
    /// and that was never used. The caller must be allowed to host there now. What is published stays as it is.
    ///
    /// An anonymous caller owns every site without an account here: whoever calls this has checked which one is meant.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`]. Every refusal is an outcome.
    pub fn start_version(
        &self,
        id: i64,
        draft: &str,
        host: &SiteHost<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = own_site(&tx, id, host)? else {
            return Ok(SiteStep::NotFound);
        };
        if let Err(denial) = grant(&tx, &site, host)? {
            return Ok(SiteStep::Denied(denial));
        }
        let at = Moment {
            now: ctx.now,
            grace: 0,
        };
        if let Err(refusal) = site.life().after(Event::StartVersion, at) {
            return Ok(SiteStep::Refused(refusal));
        }
        let _rows = tx.execute(
            "INSERT INTO site_drafts (site_id, draft, state, created_at, updated_at)
             VALUES (?1, ?2, 'draft', ?3, ?3)",
            params![id, draft, ctx.now],
        )?;
        let site = site_of(&tx, id)?.ok_or(DbError::Corrupt("a site is gone after its change"))?;
        close(tx, SiteStep::Done(Change::Updated, Box::new(site)), ctx)
    }

    /// Notes what the draft of a site uses, or is about to: with the numbers noted before the bytes are taken, uploads
    /// that run at once see each other ([`Database::hosting_usage`]). `false`: the site has no such draft, or it is
    /// being published.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn note_draft_usage(
        &self,
        id: i64,
        draft: &str,
        usage: &SiteUsage,
        now: i64,
    ) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let rows = tx.execute(
            "UPDATE site_drafts SET bytes = ?3, files = ?4, folders = ?5, updated_at = ?6
             WHERE site_id = ?1 AND draft = ?2 AND state = 'draft'",
            params![
                id,
                draft,
                stored(usage.bytes),
                stored(usage.files),
                stored(usage.folders),
                now
            ],
        )?;
        tx.commit()?;
        Ok(rows == 1)
    }

    /// Drops the new version of a site; its draft goes to [`Database::site_removals`]. Who may do that is up to the
    /// caller.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn drop_version(&self, id: i64, ctx: &WriteContext) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = site_of(&tx, id)? else {
            return Ok(SiteStep::NotFound);
        };
        let before = site.clone();
        let step = step(&tx, site, Event::DropVersion, ctx)?;
        if matches!(step, SiteStep::Done(..)) {
            remove_files(&tx, &before, false, ctx.now)?;
        }
        close(tx, step, ctx)
    }

    /// Notes that the draft of a site is about to be published. Call it right before the publish in the store, in the
    /// task that goes on to [`Database::finish_publish`] or [`Database::fail_publish`] whatever becomes of the request
    /// (ADR 0049, addenda). The caller must be allowed to host there now, as with [`Database::start_version`].
    ///
    /// `lifetime` gives the site a new end, counted from now; `None` keeps the one it has, which is refused for a site
    /// that was never published or is over. The site gets the new end with the version: a publish that fails leaves it
    /// the old one. Whoever sets another end meanwhile ([`Database::set_lifetime`]) is heard.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`], and [`DbError::Corrupt`] when the settings group `lifetimes` cannot be read. Every
    /// refusal is an outcome.
    pub fn begin_publish(
        &self,
        id: i64,
        draft: &str,
        lifetime: Option<Lifetime>,
        host: &SiteHost<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = own_site(&tx, id, host)? else {
            return Ok(SiteStep::NotFound);
        };
        let permanent = match grant(&tx, &site, host)? {
            Ok(permanent) => permanent,
            Err(denial) => return Ok(SiteStep::Denied(denial)),
        };
        if !has_draft(&site, draft) {
            return Ok(SiteStep::Refused(Refusal::NoVersion));
        }
        let end = match lifetime {
            None => None,
            Some(chosen) => match lifetimes(&tx)?.end(chosen, permanent, ctx.now) {
                Ok(end) => Some(end),
                Err(error) => return Ok(SiteStep::Lifetime(error)),
            },
        };
        let step = step(&tx, site, Event::BeginPublish { end }, ctx)?;
        close(tx, step, ctx)
    }

    /// Notes that the store has published the draft, or says that it is gone, which means the same after
    /// [`Database::begin_publish`]. `usage` is what the store counts in the site now. The site is online, unless
    /// somebody took it offline meanwhile or its end has passed.
    ///
    /// `NotFound`: the site was deleted meanwhile; [`Database::site_removals`] has its files. Called again, it is
    /// refused with [`Refusal::NotPublishing`] and changes nothing.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn finish_publish(
        &self,
        id: i64,
        draft: &str,
        usage: &SiteUsage,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = site_of(&tx, id)? else {
            return close_served(tx, SiteStep::NotFound, ctx);
        };
        if !has_draft(&site, draft) {
            return Ok(SiteStep::Refused(Refusal::NotPublishing));
        }
        let _rows = tx.execute(
            "UPDATE sites SET bytes = ?2, files = ?3, folders = ?4 WHERE id = ?1",
            params![
                id,
                stored(usage.bytes),
                stored(usage.files),
                stored(usage.folders)
            ],
        )?;
        let step = step(&tx, site, Event::FinishPublish, ctx)?;
        close_served(tx, step, ctx)
    }

    /// Notes that the store has refused to publish the draft, which is there as before. Not after an error that says
    /// nothing about it, such as a failing disk: then the publish is repeated (ADR 0049, last addendum).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn fail_publish(
        &self,
        id: i64,
        draft: &str,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = site_of(&tx, id)? else {
            return Ok(SiteStep::NotFound);
        };
        if !has_draft(&site, draft) {
            return Ok(SiteStep::Refused(Refusal::NotPublishing));
        }
        let step = step(&tx, site, Event::FailPublish, ctx)?;
        close(tx, step, ctx)
    }

    /// Takes a site offline, also one that is being published at this moment. Its files stay, and its lifetime goes on.
    /// Who may do that is up to the caller.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn take_site_down(&self, id: i64, ctx: &WriteContext) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let step = match site_of(&tx, id)? {
            Some(site) => step(&tx, site, Event::TakeDown, ctx)?,
            None => SiteStep::NotFound,
        };
        close_served(tx, step, ctx)
    }

    /// Puts a site of `host` online again that was taken offline, with the version it has. The caller must be allowed
    /// to host there now.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`]. Every refusal is an outcome.
    pub fn put_site_up(
        &self,
        id: i64,
        host: &SiteHost<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = own_site(&tx, id, host)? else {
            return close_served(tx, SiteStep::NotFound, ctx);
        };
        if let Err(denial) = grant(&tx, &site, host)? {
            return Ok(SiteStep::Denied(denial));
        }
        let step = step(&tx, site, Event::PutUp, ctx)?;
        close_served(tx, step, ctx)
    }

    /// Gives a site of `host` another end, counted from now, earlier or later than the one it has. A site that is over
    /// is online again, unless somebody took it offline. The caller must be allowed to host there now.
    ///
    /// # Errors
    ///
    /// As [`Database::begin_publish`]. Every refusal is an outcome.
    pub fn set_lifetime(
        &self,
        id: i64,
        lifetime: Lifetime,
        host: &SiteHost<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = own_site(&tx, id, host)? else {
            return close_served(tx, SiteStep::NotFound, ctx);
        };
        let permanent = match grant(&tx, &site, host)? {
            Ok(permanent) => permanent,
            Err(denial) => return Ok(SiteStep::Denied(denial)),
        };
        let end = match lifetimes(&tx)?.end(lifetime, permanent, ctx.now) {
            Ok(end) => end,
            Err(error) => return Ok(SiteStep::Lifetime(error)),
        };
        let step = step(&tx, site, Event::SetEnd(end), ctx)?;
        close_served(tx, step, ctx)
    }

    /// Does what the time asks for: takes the sites offline whose end has come, and deletes those that were kept long
    /// enough after it, at most `limit` of each. Everything in one transaction, so a pass that is cut off has done
    /// nothing, and one too many changes nothing. Call it every minute, and again at once while there is
    /// [`more`](Settled::more).
    ///
    /// It is what reads the grace clock, so without these passes nothing is deleted.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn settle_sites(&self, now: i64, limit: u32) -> Result<Settled, DbError> {
        let ctx = WriteContext {
            now,
            actor: None,
            dry_run: false,
        };
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let mut settled = Settled::default();
        let due = select(
            &tx,
            "WHERE s.expires_at <= ?1 AND s.grace_from IS NULL AND s.state <> 'draft'
             ORDER BY s.expires_at, s.id LIMIT ?2",
            params![now, limit],
        )?;
        let kept: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM sites WHERE grace_from IS NOT NULL)",
            [],
            |row| row.get(0),
        )?;
        if due.is_empty() && !kept {
            return Ok(settled);
        }
        let clock = read_grace_clock(&tx, now)?;
        for site in due {
            if let SiteStep::Done(Change::Updated, _site) = step(&tx, site, Event::Tick, &ctx)? {
                settled.ended = settled.ended.saturating_add(1);
            }
        }
        match lifetimes(&tx) {
            Ok(lifetimes) => {
                let longest_kept = select(
                    &tx,
                    "LEFT JOIN users u ON u.id = s.owner_id
                     WHERE s.grace_from IS NOT NULL AND z.enabled = 1 AND u.disabled_at IS NULL
                     ORDER BY s.grace_from, s.id LIMIT ?1",
                    [limit],
                )?;
                for site in longest_kept {
                    if site.life().grace_is_over(clock.shows, lifetimes.grace_ms()) {
                        delete_in(&tx, &site, &ctx)?;
                        settled.deleted = settled.deleted.saturating_add(1);
                    }
                }
            }
            Err(DbError::Corrupt(_what)) => settled.settings_broken = true,
            Err(error) => return Err(error),
        }
        tx.commit()?;
        let full = usize::try_from(limit).unwrap_or(usize::MAX);
        settled.more = settled.ended.max(settled.deleted) >= full;
        Ok(settled)
    }

    /// The sites whose publish has begun and not come to an end, by id and after the site `after`. At the start, and
    /// after an error that says nothing, the publish in the store is repeated for each of them.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn publishes_to_finish(&self, after: i64, limit: u32) -> Result<Vec<Site>, DbError> {
        select(
            &*self.lock()?,
            "WHERE d.state = 'publishing' AND s.id > ?1 ORDER BY s.id LIMIT ?2",
            params![after, limit],
        )
    }

    /// The sites with a new version, being published or not, by id and after the site `after`.
    /// [`SiteVersion::updated_at`](crate::SiteVersion::updated_at) says since when nobody touched it.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn sites_with_drafts(&self, after: i64, limit: u32) -> Result<Vec<Site>, DbError> {
        select(
            &*self.lock()?,
            "WHERE d.site_id > ?1 ORDER BY d.site_id LIMIT ?2",
            params![after, limit],
        )
    }

    /// The files that have to go, by id and after the entry `after`. For each: discard the draft in the store until
    /// that is `Ok`, **then** remove the site until that is `Ok`, then [`Database::removal_done`]. In this order a publish
    /// of the draft that is still running can bring nothing back.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn site_removals(&self, after: i64, limit: u32) -> Result<Vec<SiteRemoval>, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, site_base, name, draft, requested_at FROM site_removals
             WHERE id > ?1 ORDER BY id LIMIT ?2",
        )?;
        let rows = statement.query_map(params![after, limit], |row| {
            let (base, name): (Option<String>, Option<String>) = (row.get(1)?, row.get(2)?);
            Ok(SiteRemoval {
                id: row.get(0)?,
                site: base.zip(name),
                draft: row.get(3)?,
                requested_at: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Forgets an entry of [`Database::site_removals`] whose files are gone. From now on somebody else can have the name,
    /// unless it is held. `false`: there is no such entry any more.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn removal_done(&self, id: i64) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let rows = tx.execute("DELETE FROM site_removals WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(rows == 1)
    }

    /// What an account uses for hosting. Its limits are [`Database::account_limits`]; nothing is compared here.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn hosting_usage(&self, user_id: i64) -> Result<HostingUsage, DbError> {
        let numbers: [i64; 5] = self.lock()?.query_row(
            "SELECT count(*), count(d.site_id), coalesce(sum(s.bytes + coalesce(d.bytes, 0)), 0),
                    coalesce(sum(s.files + coalesce(d.files, 0)), 0),
                    coalesce(sum(s.folders + coalesce(d.folders, 0)), 0)
             FROM sites s LEFT JOIN site_drafts d ON d.site_id = s.id WHERE s.owner_id = ?1",
            [user_id],
            |row| {
                Ok([
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ])
            },
        )?;
        let [sites, drafts, bytes, files, folders] =
            numbers.map(|number| u64::try_from(number).unwrap_or_default());
        Ok(HostingUsage {
            sites,
            drafts,
            usage: SiteUsage {
                bytes,
                files,
                folders,
            },
        })
    }
}

/// Whether the version of the site on its way in is this one.
fn has_draft(site: &Site, draft: &str) -> bool {
    site.version
        .as_ref()
        .is_some_and(|version| version.draft == draft)
}

#[cfg(test)]
#[path = "site_life_tests.rs"]
mod tests;
