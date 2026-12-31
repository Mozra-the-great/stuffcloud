//! The life of a site (H-05, ADR 0056): every change of its state, its end, the versions on their way in, and the
//! files that have to go.
//!
//! - **What is allowed is decided by [`stuffcloud_core::site_state`]**, with the row as it is in the transaction of the
//!   write. A transition writes the state, the times and the audit row together, or nothing.
//! - **The intention comes first.** The id of a draft is here before the store makes it, `publishing` before the store
//!   publishes it, and what has to be deleted before the store deletes it. So after a crash
//!   [`Database::publishes_to_finish`] and [`Database::site_removals`] say what to repeat, and repeating is safe.
//! - **A site is addressed by its id** ([`SiteTarget`]), which is never used again: whoever looked at a site cannot hit the
//!   next one of that name. Whose it is, is checked in the transaction of the write: a call takes the [`SiteHolder`], or
//!   says with [`Whose`] that everybody's sites are meant.
//! - **Time deletes nothing for good on one reading of the clock.** Sites end by the clock of now; how long they are kept
//!   after that is counted by [`GraceClock`] (`instance_state`). A site whose owner could not extend it is not deleted:
//!   the account is disabled, the zone switched off, or the account may not host there any more. The time starts anew when
//!   that is over. A site without an account has an end that nobody can move for long, so none of this keeps it (ADR 0083).

use std::collections::HashMap;
use std::num::NonZeroU32;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use stuffcloud_core::anonymous_sites::AnonymousSites;
use stuffcloud_core::hosting::HostingDenial;
use stuffcloud_core::lifetime::{End, Lifetime, LifetimeError};
use stuffcloud_core::scope::{Area, Level, Permission, Scopes};
use stuffcloud_core::site_state::{Event, GraceClock, Life, Moment, Refusal, SiteState, Version};

use crate::account_deletion::count_traces;
use crate::site_conversions::replace_content;
use crate::sites::{
    SITE_KIND, Site, SiteHolder, SiteOwner, SiteTarget, SiteUsage, SiteVersion, Whose,
    anonymous_sites, answers_unless_refused, audit_site, decide, delete_in, find, lifetimes,
    mark_filling, remove_files, select, select_readable, unmark_filling, zone_of,
};
use crate::store::{Change, WriteContext, audit, finish};
use crate::{Database, DbError};

/// Audit action: a version of a site went online. The row has the state before and after when it changed.
pub const SITE_PUBLISHED: &str = "site.published";
/// Audit action: a version of a site is in its place, and the site is offline because somebody took it offline while it
/// was published, or because its end has passed.
pub const SITE_VERSION_STORED: &str = "site.version_stored";
/// Audit action: a new version of a site was dropped.
pub const SITE_VERSION_DROPPED: &str = "site.version_dropped";
/// Audit action: somebody took a site offline, or a version that was being published.
pub const SITE_UNPUBLISHED: &str = "site.unpublished";
/// Audit action: the end of a site has come.
pub const SITE_EXPIRED: &str = "site.expired";
/// Audit action: a site got another end, and its state stayed.
pub const SITE_END_CHANGED: &str = "site.end_changed";

/// What [`GraceClock::shows`], in `instance_state`.
const GRACE_CLOCK_SHOWS: &str = "grace_clock_shows";
/// [`GraceClock::read_at`].
const GRACE_CLOCK_READ_AT: &str = "grace_clock_read_at";
/// The clock of the grace.
const GRACE_CLOCK: ClockNames = (GRACE_CLOCK_SHOWS, GRACE_CLOCK_READ_AT);

/// Where `instance_state` has a [`GraceClock`]: what it shows, and when it was read.
pub(crate) type ClockNames = (&'static str, &'static str);

/// Result of a change of a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiteStep {
    /// What happened, and the site after it (or as it would be, in a dry run); a deleted one as it was.
    Done(Change, Box<Site>),
    /// There is no such site, or it is none of the caller's.
    NotFound,
    /// The preconditions of the [`SiteTarget`] are not met.
    PreconditionFailed,
    /// The caller may not host such a site here.
    Denied(HostingDenial),
    /// The site cannot have this lifetime.
    Lifetime(LifetimeError),
    /// The site is not in a state for this.
    Refused(Refusal),
}

/// What one pass of [`Database::settle_sites`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settled {
    /// Sites whose end had come.
    pub ended: usize,
    /// Sites that were kept long enough after their end and are deleted now.
    pub deleted: usize,
    /// Whether there may be more to do: call it again at once.
    pub more: bool,
    /// The settings group `lifetimes` cannot be read, so nothing was deleted.
    pub settings_broken: bool,
    /// The ids of due sites that were left out because their row, or that of their zone, cannot be read. Somebody changed it
    /// outside the app, or it is one of a newer version.
    pub unreadable: Vec<i64>,
}

/// Some sites, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteBatch {
    /// The sites.
    pub sites: Vec<Site>,
    /// The ids of those among them whose row cannot be read.
    pub unreadable: Vec<i64>,
}

impl SiteBatch {
    /// The highest id in it, after which the next batch begins; `None`: there are no more. Whoever goes through all batches
    /// ends when it does not [move on](moves_on).
    #[must_use]
    pub fn last(&self) -> Option<i64> {
        let ids = self.sites.iter().map(|site| site.id);
        ids.chain(self.unreadable.iter().copied()).max()
    }
}

/// Whether the batch after the site `after`, which ends with the site `last`, brings a loop over the batches further. One that
/// does not would come again for ever, and the loop holds up everything the app does by itself; so it ends instead.
#[must_use]
pub const fn moves_on(after: i64, last: i64) -> bool {
    last > after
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
pub(crate) fn stored(number: u64) -> i64 {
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
pub(crate) fn grace_clock(conn: &Connection) -> Result<GraceClock, DbError> {
    clock(conn, GRACE_CLOCK)
}

/// A clock as it was read last.
pub(crate) fn clock(
    conn: &Connection,
    (shows, read_at): ClockNames,
) -> Result<GraceClock, DbError> {
    Ok(GraceClock {
        shows: state_number(conn, shows)?.unwrap_or_default(),
        read_at: state_number(conn, read_at)?,
    })
}

/// Reads a clock at `now`.
pub(crate) fn read_clock(
    tx: &Transaction<'_>,
    names: ClockNames,
    now: i64,
) -> Result<GraceClock, DbError> {
    let clock = clock(tx, names)?.read(now);
    for (name, value) in [(names.0, clock.shows), (names.1, now)] {
        let _rows = tx.execute(
            "INSERT INTO instance_state (name, value) VALUES (?1, CAST(?2 AS TEXT))
             ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            params![name, value],
        )?;
    }
    Ok(clock)
}

pub(crate) fn site_of(conn: &Connection, id: i64) -> Result<Option<Site>, DbError> {
    Ok(select(conn, "WHERE s.id = ?1", [id])?.pop())
}

/// Whether `owner` may have a site like this one in its zone, as of now, and one for good.
pub(crate) fn grant(
    conn: &Connection,
    site: &Site,
    owner: &SiteHolder<'_>,
) -> Result<Result<bool, HostingDenial>, DbError> {
    let zone = zone_of(conn, site)?;
    Ok(decide(conn, &zone, &owner.host(), site.visibility)?.map(|grant| grant.permanent))
}

/// The end that somebody with the key of a site gives it at `now` (ADR 0083). Without a `lifetime` it is the default of the server, cut to
/// what is left of the time of the site.
///
/// The time counts from [`Site::first_published_at`], which such a site also gets when it is taken offline while it is published for the first
/// time. Otherwise it would begin when the site is put up, up to a whole time later.
pub(crate) fn keyed_end(
    conn: &Connection,
    site: &Site,
    lifetime: Option<Lifetime>,
    now: i64,
) -> Result<Result<End, LifetimeError>, DbError> {
    Ok(anonymous_sites(conn)?.end(&lifetimes(conn)?, lifetime, site.first_published_at, now))
}

/// The audit action of a transition; `None` for a start or an attempt, which only the version on its way in takes part in. An
/// archive that is unpacked is a start until it is there as a whole.
fn action(event: Event, before: &Life, after: &Life) -> Option<&'static str> {
    match event {
        Event::StartVersion
        | Event::StartFilling
        | Event::FinishFilling
        | Event::FailFilling
        | Event::BeginPublish { .. }
        | Event::BeginReplace { .. }
        | Event::FailPublish => None,
        Event::DropVersion => Some(SITE_VERSION_DROPPED),
        Event::FinishPublish if after.is_served() => Some(SITE_PUBLISHED),
        Event::FinishPublish => Some(SITE_VERSION_STORED),
        // Also when only the version that is being published is stopped: then the state stays.
        Event::TakeDown => Some(SITE_UNPUBLISHED),
        Event::PutUp => Some(SITE_PUBLISHED),
        Event::SetEnd(_) if before.state != after.state => Some(SITE_PUBLISHED),
        Event::SetEnd(_) => Some(SITE_END_CHANGED),
        // Also for one that was offline already.
        Event::Tick => Some(SITE_EXPIRED),
    }
}

/// Lets `event` happen to a site, and writes what follows from it.
pub(crate) fn step(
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
    let begins = matches!(
        event,
        Event::BeginPublish { .. } | Event::BeginReplace { .. }
    );
    let rewrite = site.version.as_ref().is_some_and(SiteVersion::is_rewrite);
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
    // A site that is left without anything is deleted some time after that ([`Database::delete_empty_sites`]).
    let noted = matches!(
        event,
        Event::FinishPublish | Event::DropVersion | Event::FailFilling
    );
    if noted || of_site(before) != of_site(after) {
        // The first time it is online counts for its name (ADR 0055). Without an account its time begins, also when it is offline (ADR 0083).
        let begun =
            after.is_served() || (site.owner_id.is_none() && after.state != SiteState::Draft);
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
                begun
            ],
        )?;
    }
    if after.version != before.version {
        if let Some(version) = &site.version
            && version.stage == Version::Filling
        {
            unmark_filling(tx, &version.draft)?;
        }
        let _rows = match after.version {
            None => tx.execute("DELETE FROM site_drafts WHERE site_id = ?1", [site.id])?,
            Some(version) => {
                let (state, goes_online, end) = match version {
                    // What is filled is a draft with a mark, and the mark is not set here: only a start fills.
                    Version::Draft | Version::Filling => ("draft", true, None),
                    Version::Publishing { goes_online, end } => ("publishing", goes_online, end),
                };
                tx.execute(
                    // Whoever takes the site offline meanwhile has not begun the publish.
                    "UPDATE site_drafts SET state = ?2, goes_online = ?3, sets_end = ?4, ends_at = ?5, updated_at = ?6,
                            publish_actor = CASE WHEN ?2 = 'draft' THEN NULL WHEN ?8 THEN ?7 ELSE publish_actor END
                     WHERE site_id = ?1",
                    params![
                        site.id,
                        state,
                        goes_online,
                        end.is_some(),
                        end.and_then(End::millis),
                        ctx.now,
                        ctx.actor,
                        begins
                    ],
                )?
            }
        };
    }
    // A page that the app writes again is no change of anybody, unless the site is another one than before.
    let silent = rewrite
        && matches!(event, Event::FinishPublish | Event::DropVersion)
        && before.state == after.state;
    if let Some(action) = action(event, &before, &after).filter(|_action| !silent) {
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
pub(crate) fn close(
    tx: Transaction<'_>,
    step: SiteStep,
    ctx: &WriteContext,
) -> Result<SiteStep, DbError> {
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
    answers_unless_refused(&step, ctx);
    Ok(step)
}

/// Lets the grace start anew for the sites of an account that is enabled again or has another role: maybe nobody could
/// extend them so far.
pub(crate) fn restart_grace_of_account(tx: &Transaction<'_>, user_id: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "UPDATE sites SET grace_from = ?2 WHERE owner_id = ?1 AND grace_from IS NOT NULL",
        [user_id, grace_clock(tx)?.shows],
    )?;
    Ok(())
}

/// The same for the sites of a zone that is switched on again, or that lets others host.
pub(crate) fn restart_grace_of_zone(tx: &Transaction<'_>, zone_id: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "UPDATE sites SET grace_from = ?2 WHERE zone_id = ?1 AND grace_from IS NOT NULL",
        [zone_id, grace_clock(tx)?.shows],
    )?;
    Ok(())
}

/// The next `limit` sites after the id `after` for which `condition` holds, with a number of its own as `?3`.
fn batch(
    conn: &Connection,
    condition: &str,
    (after, limit, number): (i64, NonZeroU32, i64),
) -> Result<SiteBatch, DbError> {
    let (sites, unreadable) = select_readable(
        conn,
        &format!("WHERE {condition} AND s.id > ?1 ORDER BY s.id LIMIT ?2"),
        params![after, limit.get(), number],
    )?;
    Ok(SiteBatch { sites, unreadable })
}

/// Deletes the sites whose grace began at `kept_since` or before, `limit` at most, except those whose owner could not extend
/// them now. For the sites without an account the second time counts, and whether their zone is switched on does not: they end whatever happens
/// (ADR 0083).
fn delete_over(
    tx: &Transaction<'_>,
    (kept_since, nobodys): (i64, i64),
    limit: NonZeroU32,
    settled: &mut Settled,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    let full = usize::try_from(limit.get()).unwrap_or(usize::MAX);
    // An account has many sites, and the answer is the same for those in one zone.
    let mut may = HashMap::new();
    // What a service account hosts with; it has no sessions.
    let scopes = Scopes::of([Permission::new(Area::Sites, Level::Write)]);
    let mut after = 0;
    while settled.deleted < full {
        let (sites, unreadable) = select_readable(
            tx,
            "WHERE s.id > ?1 AND CASE WHEN s.owner_id IS NULL THEN s.grace_from <= ?4
                   ELSE s.grace_from <= ?3 AND z.enabled = 1
                        AND NOT EXISTS (SELECT 1 FROM users u WHERE u.id = s.owner_id AND u.disabled_at IS NOT NULL)
                   END ORDER BY s.id LIMIT ?2",
            params![after, limit.get(), kept_since, nobodys],
        )?;
        let over = SiteBatch { sites, unreadable };
        let Some(last) = over.last().filter(|last| moves_on(after, *last)) else {
            break;
        };
        after = last;
        settled.unreadable.extend(over.unreadable);
        for site in over.sites {
            if settled.deleted >= full {
                break;
            }
            if let Some(user_id) = site.owner_id {
                let key = (user_id, site.zone.clone(), site.visibility.as_str());
                let allowed = if let Some(allowed) = may.get(&key) {
                    *allowed
                } else {
                    let owner = SiteOwner::Token {
                        user_id,
                        scopes: &scopes,
                    };
                    let allowed = match grant(tx, &site, &SiteHolder::Account(owner)) {
                        Ok(decision) => Some(decision.is_ok()),
                        // Nobody knows who may host there. The sites of other zones are settled all the same.
                        Err(DbError::Corrupt(_what)) => None,
                        Err(error) => return Err(error),
                    };
                    let _new = may.insert(key, allowed);
                    allowed
                };
                match allowed {
                    Some(true) => {}
                    Some(false) => continue,
                    None => {
                        settled.unreadable.push(site.id);
                        continue;
                    }
                }
            }
            delete_in(tx, &site, ctx)?;
            settled.deleted = settled.deleted.saturating_add(1);
        }
    }
    Ok(())
}

impl Database {
    /// The site with this id, if it is one of `whose`.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn site_by_id(&self, id: i64, whose: Whose) -> Result<Option<Site>, DbError> {
        Ok(site_of(&*self.lock()?, id)?.filter(|site| whose.has(site)))
    }

    /// Notes a new version of a site, before the store makes the draft `draft` for it: an id that the caller has drawn
    /// and that was never used. The caller must be allowed to host there now. What is published stays as it is.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`]. Every refusal is an outcome.
    pub fn start_version<'t, 'o>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        draft: &str,
        owner: impl Into<SiteHolder<'o>>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        self.start(
            &target.into(),
            draft,
            Event::StartVersion,
            &owner.into(),
            ctx,
        )
    }

    /// As [`Database::start_version`], for an archive that is unpacked into the version ([`Version::Filling`]): nobody else changes or
    /// publishes it before [`Database::finish_filling`], and [`Database::fail_filling`] drops it.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`]. Every refusal is an outcome.
    pub fn start_filling<'t>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        draft: &str,
        owner: &SiteOwner<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        self.start(
            &target.into(),
            draft,
            Event::StartFilling,
            &owner.into(),
            ctx,
        )
    }

    fn start(
        &self,
        target: &SiteTarget<'_>,
        draft: &str,
        event: Event,
        owner: &SiteHolder<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let id = target.id;
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, target, owner.whose())? {
            Ok(site) => site,
            Err(refused) => return Ok(refused),
        };
        if let Err(denial) = grant(&tx, &site, owner)? {
            return Ok(SiteStep::Denied(denial));
        }
        if site.text.is_some() {
            return Ok(SiteStep::Refused(Refusal::Text));
        }
        let at = Moment {
            now: ctx.now,
            grace: 0,
        };
        let life = match site.life().after(event, at) {
            Ok(life) => life,
            Err(refusal) => return Ok(SiteStep::Refused(refusal)),
        };
        let _rows = tx.execute(
            "INSERT INTO site_drafts (site_id, draft, state, created_at, updated_at)
             VALUES (?1, ?2, 'draft', ?3, ?3)",
            params![id, draft, ctx.now],
        )?;
        if life.version == Some(Version::Filling) {
            mark_filling(&tx, draft)?;
        }
        let site = site_of(&tx, id)?.ok_or(DbError::Corrupt("a site is gone after its change"))?;
        close(tx, SiteStep::Done(Change::Updated, Box::new(site)), ctx)
    }

    /// Notes that the archive is unpacked into the draft as a whole. What its files use is noted already
    /// ([`Database::settle_upload`]). Somebody may have dropped the version or deleted the site meanwhile: then it is
    /// [`Refusal::NoVersion`] or `NotFound`, and [`Database::site_removals`] has the draft.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn finish_filling(
        &self,
        id: i64,
        draft: &str,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        self.end_filling(id, draft, Event::FinishFilling, ctx)
    }

    /// Drops a version whose archive was refused or did not come as a whole; the draft goes to
    /// [`Database::site_removals`]. The audit log says nothing: there never was a version.
    ///
    /// # Errors
    ///
    /// As [`Database::finish_filling`].
    pub fn fail_filling(
        &self,
        id: i64,
        draft: &str,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        self.end_filling(id, draft, Event::FailFilling, ctx)
    }

    fn end_filling(
        &self,
        id: i64,
        draft: &str,
        event: Event,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = site_of(&tx, id)? else {
            return Ok(SiteStep::NotFound);
        };
        if !has_draft(&site, draft) {
            return Ok(SiteStep::Refused(Refusal::NoVersion));
        }
        let before = site.clone();
        let step = step(&tx, site, event, ctx)?;
        if event == Event::FailFilling && matches!(step, SiteStep::Done(..)) {
            remove_files(&tx, &before, false, ctx.now)?;
        }
        close(tx, step, ctx)
    }

    /// The sites into whose new version an archive is unpacked, by id and after the site `after`. At the start they are
    /// those of archives that were cut off.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn sites_being_filled(&self, after: i64, limit: NonZeroU32) -> Result<SiteBatch, DbError> {
        batch(
            &*self.lock()?,
            "EXISTS (SELECT 1 FROM instance_state i WHERE i.name = 'site_archive:' || d.draft) AND ?3",
            (after, limit, 1),
        )
    }

    /// Notes what the draft of a site uses, whatever was noted before: for the start, when nobody sends files. While they
    /// do, [`Database::reserve_upload`] and [`Database::settle_upload`] keep the numbers. `now` is the time of its last use.
    /// `false`: the site has no such draft, or it is being published.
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

    /// Drops the new version `draft` of a site; the draft goes to [`Database::site_removals`]. Another version than the one
    /// the caller has seen is not touched ([`Refusal::NoVersion`]).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn drop_version<'t>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        draft: &str,
        whose: Whose,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        self.drop_where(&target.into(), draft, whose, None, ctx)
    }

    /// The same for the clean-up, for a version that nobody has used since `idle_since`. One that was used after the
    /// caller looked stays: [`Refusal::NoVersion`], there is none to clean up.
    ///
    /// # Errors
    ///
    /// As [`Database::drop_version`].
    pub fn drop_idle_version(
        &self,
        id: i64,
        draft: &str,
        idle_since: i64,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        self.drop_where(&id.into(), draft, Whose::Everybody, Some(idle_since), ctx)
    }

    fn drop_where(
        &self,
        target: &SiteTarget<'_>,
        draft: &str,
        whose: Whose,
        idle_since: Option<i64>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, target, whose)? {
            Ok(site) => site,
            Err(refused) => return Ok(refused),
        };
        let used = |version: &SiteVersion| idle_since.is_some_and(|at| version.updated_at > at);
        if !has_draft(&site, draft) || site.version.as_ref().is_some_and(used) {
            return Ok(SiteStep::Refused(Refusal::NoVersion));
        }
        let before = site.clone();
        let step = step(&tx, site, Event::DropVersion, ctx)?;
        if matches!(step, SiteStep::Done(..)) {
            remove_files(&tx, &before, false, ctx.now)?;
        }
        close(tx, step, ctx)
    }

    /// Notes that the draft of a site is about to be published. Call it right before the publish in the store, in the
    /// task that goes on to [`Database::finish_publish`] or [`Database::fail_publish`] whatever becomes of the request
    /// (ADR 0049, addenda). The caller must be allowed to host there now, as with [`Database::start_version`], and must have
    /// seen that the store has the draft: from now on a missing one means that it was published.
    ///
    /// `lifetime` gives the site a new end, counted from now; `None` keeps the one it has, which is refused for a site
    /// that was never published or is over. The site gets the new end with the version: a publish that fails leaves it
    /// the old one. Whoever sets another end meanwhile ([`Database::set_lifetime`]) is heard. With the key of a site without an account `None`
    /// is never refused for the end: such a site gets the default one, within what the settings group `anonymous-sites` allows.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`], and [`DbError::Corrupt`] when the settings group `lifetimes` cannot be read. Every
    /// refusal is an outcome.
    pub fn begin_publish<'t, 'o>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        draft: &str,
        lifetime: Option<Lifetime>,
        owner: impl Into<SiteHolder<'o>>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let owner = owner.into();
        let target = target.into();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, &target, owner.whose())? {
            Ok(site) => site,
            Err(refused) => return Ok(refused),
        };
        let permanent = match grant(&tx, &site, &owner)? {
            Ok(permanent) => permanent,
            Err(denial) => return Ok(SiteStep::Denied(denial)),
        };
        if !has_draft(&site, draft) {
            return Ok(SiteStep::Refused(Refusal::NoVersion));
        }
        if site.has_whole_version() {
            return Ok(SiteStep::Refused(Refusal::Text));
        }
        let at = Moment {
            now: ctx.now,
            grace: 0,
        };
        let needs_end =
            || site.life().after(Event::BeginPublish { end: None }, at) == Err(Refusal::NeedsEnd);
        let end = match (owner, lifetime) {
            (SiteHolder::Key(_), chosen) if chosen.is_some() || needs_end() => {
                Some(keyed_end(&tx, &site, chosen, ctx.now)?)
            }
            (SiteHolder::Account(_), Some(chosen)) => {
                Some(lifetimes(&tx)?.end(chosen, permanent, ctx.now))
            }
            (_owner, _none) => None,
        };
        let end = match end.transpose() {
            Ok(end) => end,
            Err(error) => return Ok(SiteStep::Lifetime(error)),
        };
        let step = step(&tx, site, Event::BeginPublish { end }, ctx)?;
        close(tx, step, ctx)
    }

    /// Notes that the store has published the draft, or says that it is gone, which means the same after
    /// [`Database::begin_publish`]. `usage` is what the store counts in the site now. The site is online, unless
    /// somebody took it offline meanwhile or its end has passed. The audit log names whoever began the publish, not the actor
    /// of `ctx`: the app finishes it by itself, maybe after a restart.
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
        let begun_by = WriteContext {
            actor: tx.query_row(
                "SELECT publish_actor FROM site_drafts WHERE site_id = ?1",
                [id],
                |row| row.get(0),
            )?,
            ..ctx.clone()
        };
        replace_content(&tx, &site, &begun_by)?;
        let step = step(&tx, site, Event::FinishPublish, &begun_by)?;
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
    /// Its owner may do that also when hosting is not allowed any more.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn take_site_down<'t>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        whose: Whose,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let target = target.into();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let step = match find(&tx, &target, whose)? {
            Ok(site) => step(&tx, site, Event::TakeDown, ctx)?,
            Err(refused) => refused,
        };
        close_served(tx, step, ctx)
    }

    /// Puts a site of `owner` online again that was taken offline, with the version it has. The caller must be allowed
    /// to host there now.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`]. Every refusal is an outcome.
    pub fn put_site_up<'t, 'o>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        owner: impl Into<SiteHolder<'o>>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let owner = owner.into();
        let target = target.into();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, &target, owner.whose())? {
            Ok(site) => site,
            Err(refused) => return close_served(tx, refused, ctx),
        };
        if let Err(denial) = grant(&tx, &site, &owner)? {
            return Ok(SiteStep::Denied(denial));
        }
        let step = step(&tx, site, Event::PutUp, ctx)?;
        close_served(tx, step, ctx)
    }

    /// Gives a site of `owner` another end, counted from now, earlier or later than the one it has. A site that is over
    /// is online again, unless somebody took it offline. The caller must be allowed to host there now.
    ///
    /// # Errors
    ///
    /// As [`Database::begin_publish`]. Every refusal is an outcome.
    pub fn set_lifetime<'t, 'o>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        lifetime: Lifetime,
        owner: impl Into<SiteHolder<'o>>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let owner = owner.into();
        let target = target.into();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, &target, owner.whose())? {
            Ok(site) => site,
            Err(refused) => return close_served(tx, refused, ctx),
        };
        let permanent = match grant(&tx, &site, &owner)? {
            Ok(permanent) => permanent,
            Err(denial) => return Ok(SiteStep::Denied(denial)),
        };
        let end = match owner {
            SiteHolder::Key(_) => keyed_end(&tx, &site, Some(lifetime), ctx.now)?,
            SiteHolder::Account(_) => lifetimes(&tx)?.end(lifetime, permanent, ctx.now),
        };
        let end = match end {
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
    /// A site is not deleted while its owner could not extend it: the account is disabled or may not host there any more, or
    /// the zone is switched off. A row that cannot be read, of a site or of a zone, holds up no other site.
    ///
    /// It is what reads the grace clock, so without these passes nothing is deleted.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn settle_sites(&self, now: i64, limit: NonZeroU32) -> Result<Settled, DbError> {
        let ctx = WriteContext {
            now,
            actor: None,
            dry_run: false,
        };
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let mut settled = Settled::default();
        let work: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM sites WHERE grace_from IS NOT NULL)
                 OR EXISTS (SELECT 1 FROM sites WHERE expires_at <= ?1 AND grace_from IS NULL AND state <> 'draft')",
            [now],
            |row| row.get(0),
        )?;
        if !work {
            return Ok(settled);
        }
        let clock = read_clock(&tx, GRACE_CLOCK, now)?;
        let full = usize::try_from(limit.get()).unwrap_or(usize::MAX);
        let mut after = 0;
        while settled.ended < full {
            let due = batch(
                &tx,
                "s.expires_at <= ?3 AND s.grace_from IS NULL AND s.state <> 'draft'",
                (after, limit, now),
            )?;
            let Some(last) = due.last().filter(|last| moves_on(after, *last)) else {
                break;
            };
            after = last;
            settled.unreadable.extend(due.unreadable);
            for site in due
                .sites
                .into_iter()
                .take(full.saturating_sub(settled.ended))
            {
                if let SiteStep::Done(Change::Updated, _site) = step(&tx, site, Event::Tick, &ctx)?
                {
                    settled.ended = settled.ended.saturating_add(1);
                }
            }
        }
        match lifetimes(&tx) {
            Ok(lifetimes) => {
                let kept_since = clock.shows.saturating_sub(lifetimes.grace_ms());
                let nobodys = clock
                    .shows
                    .saturating_sub(AnonymousSites::grace_ms(&lifetimes));
                delete_over(&tx, (kept_since, nobodys), limit, &mut settled, &ctx)?;
            }
            Err(DbError::Corrupt(_what)) => settled.settings_broken = true,
            Err(error) => return Err(error),
        }
        tx.commit()?;
        settled.more = settled.ended.max(settled.deleted) >= full;
        Ok(settled)
    }

    /// The sites whose publish has begun and not come to an end, by id and after the site `after`. At the start, and
    /// after an error that says nothing, the publish in the store is repeated for each of them.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn publishes_to_finish(&self, after: i64, limit: NonZeroU32) -> Result<SiteBatch, DbError> {
        batch(
            &*self.lock()?,
            "d.state = 'publishing' AND ?3",
            (after, limit, 1),
        )
    }

    /// The sites with a new version, being published or not, by id and after the site `after`.
    /// [`SiteVersion::updated_at`](crate::SiteVersion::updated_at) says since when nobody touched it.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn sites_with_drafts(&self, after: i64, limit: NonZeroU32) -> Result<SiteBatch, DbError> {
        batch(
            &*self.lock()?,
            "d.site_id IS NOT NULL AND ?3",
            (after, limit, 1),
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
        self.site_removals_up_to(after, i64::MAX, limit)
    }

    /// The id of the newest entry of [`Database::site_removals`]; 0 when there is none.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn last_site_removal(&self) -> Result<i64, DbError> {
        Ok(self.lock()?.query_row(
            "SELECT coalesce(max(id), 0) FROM site_removals",
            [],
            |row| row.get(0),
        )?)
    }

    /// As [`Database::site_removals`], without the entries after `last`: what comes in while somebody works through them is for
    /// the next time.
    ///
    /// # Errors
    ///
    /// As [`Database::site_removals`].
    pub fn site_removals_up_to(
        &self,
        after: i64,
        last: i64,
        limit: u32,
    ) -> Result<Vec<SiteRemoval>, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, site_base, name, draft, requested_at FROM site_removals
             WHERE id > ?1 AND id <= ?2 ORDER BY id LIMIT ?3",
        )?;
        let rows = statement.query_map(params![after, last, limit], |row| {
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
    /// unless it is held. `false`: there is no such entry any more. One without an owner was of an account that is deleted:
    /// what the file still has of it goes with [`Database::remove_traces`].
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn removal_done(&self, id: i64) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let nobodys: Option<bool> = tx
            .query_row(
                "DELETE FROM site_removals WHERE id = ?1 RETURNING owner_id IS NULL",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        if nobodys == Some(true) {
            count_traces(&tx)?;
        }
        tx.commit()?;
        Ok(nobodys.is_some())
    }

    /// What an account uses for hosting. Its limits are [`Database::account_limits`]; nothing is compared here.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn hosting_usage(&self, user_id: i64) -> Result<HostingUsage, DbError> {
        hosting_usage(&*self.lock()?, Some(user_id))
    }
}

/// See [`Database::hosting_usage`]. `None`: all sites without an account.
pub(crate) fn hosting_usage(
    conn: &Connection,
    user_id: Option<i64>,
) -> Result<HostingUsage, DbError> {
    // `total` instead of `sum` would never fail, but counts in floating point.
    let numbers: [i64; 5] = conn.query_row(
        "SELECT count(*), count(d.site_id), coalesce(sum(s.bytes + coalesce(d.bytes, 0)), 0),
                coalesce(sum(s.files + coalesce(d.files, 0)), 0),
                coalesce(sum(s.folders + coalesce(d.folders, 0)), 0)
         FROM sites s LEFT JOIN site_drafts d ON d.site_id = s.id WHERE s.owner_id IS ?1",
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

/// Whether the version of the site on its way in is this one.
fn has_draft(site: &Site, draft: &str) -> bool {
    site.version
        .as_ref()
        .is_some_and(|version| version.draft == draft)
}

#[cfg(test)]
#[path = "site_life_tests.rs"]
mod tests;
