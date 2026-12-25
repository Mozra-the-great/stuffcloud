//! What the app does with sites by itself (H-05, ADR 0057). Two tasks, each doing one pass after the other:
//!
//! - **The time keeper** changes the database only, so it also runs where hosting is off: it takes sites offline whose end
//!   has come and deletes them after the grace, drops versions nobody has touched for 7 days, and deletes sites that were
//!   never more than a name. A second process that does the same at the same time changes nothing twice: every pass
//!   is one transaction of the database.
//! - **The store keeper** is the only one that deletes sites in the store ([`StorageBackend::remove`] goes by the name, so two at once
//!   could delete the next site of a name): it finishes publishes that were cut off, removes the files the database has
//!   listed, sweeps, and opens the store when that failed before. Whoever deletes something wakes it. There is no time limit
//!   around its calls: one that is given up may go on.
//!
//! Every step can be repeated, so a crash at any moment is made good by the next pass or the next start.

use std::num::NonZeroU32;
use std::time::Duration;

use stuffcloud_core::api_token::DAY_MS;
use stuffcloud_core::site_state::Version;
use stuffcloud_db::{
    Database, Settled, Site, SiteBatch, SiteRemoval, SiteStep, Whose, WriteContext, moves_on,
};
use stuffcloud_storage::{DraftId, KeyError, SiteKey, StorageBackend, StorageError, Tree};
use tokio::task::JoinHandle;

use crate::hosting::{Store, noted, site_limits, storage_problem};
use crate::problem::{Problem, ProblemKind};
use crate::state::AppState;

/// How often each task makes a pass.
pub const INTERVAL: Duration = Duration::from_mins(1);

/// How long a version may lie there untouched before it is dropped.
pub const IDLE_VERSION_MS: i64 = 7 * DAY_MS;

/// How long a site may be nothing but a name before it is deleted.
pub const EMPTY_SITE_MS: i64 = 7 * DAY_MS;

/// The most leftovers in the store that are deleted at a start. When there are more, the database is the wrong one rather
/// than the store: an older copy of it was brought back.
pub const MAX_LEFTOVERS: usize = 10;

/// How often one pass of the time keeper goes on because there is more. The rest is for the next one, a minute later.
const MAX_PASSES: usize = 100;

/// How many rows one step of a pass takes.
const BATCH: NonZeroU32 = NonZeroU32::MIN.saturating_add(99);

/// The context of what the app does by itself.
const fn by_itself(now: i64) -> WriteContext {
    WriteContext {
        now,
        actor: None,
        dry_run: false,
    }
}

/// One pass of the time keeper.
///
/// # Errors
///
/// What the database says, or `still-served` when a site that is over may still be served. The next pass goes on.
pub async fn keep_time(state: &AppState) -> Result<(), Problem> {
    let now = state.now_millis();
    state.hosting().sweep_paces(now);
    for _pass in 0..MAX_PASSES {
        let settled = state.db(move |db| db.settle_sites(now, BATCH)).await?;
        report(&settled);
        if settled.deleted > 0 {
            state.hosting().wake();
        }
        if !settled.more {
            break;
        }
    }
    let dropped_versions = state
        .db(move |db| drop_idle(db, now.saturating_sub(IDLE_VERSION_MS), &by_itself(now)))
        .await?;
    let before = now.saturating_sub(EMPTY_SITE_MS);
    let free_names = state
        .db(move |db| db.delete_empty_sites(before, BATCH, now))
        .await?;
    if dropped_versions > 0 || free_names > 0 {
        state.hosting().wake();
        tracing::info!(target: "stuffcloud::hosting", versions = dropped_versions, names = free_names, "unused versions dropped and unused names freed");
    }
    Ok(())
}

/// Says what a pass did: numbers and the internal ids of rows, never a name.
fn report(settled: &Settled) {
    if settled.ended > 0 || settled.deleted > 0 {
        tracing::info!(target: "stuffcloud::hosting", ended = settled.ended, deleted = settled.deleted, "sites whose time was over");
    }
    if settled.settings_broken {
        tracing::error!(target: "stuffcloud::hosting", "the settings group lifetimes cannot be read, so no site is deleted after its end");
    }
    if !settled.unreadable.is_empty() {
        tracing::error!(target: "stuffcloud::hosting", ids = ?settled.unreadable, "these sites are over, and their rows or that of their zone cannot be read");
    }
}

/// Goes through all sites that `read` gives in batches.
fn each_batch(
    db: &Database,
    read: impl Fn(&Database, i64) -> Result<SiteBatch, stuffcloud_db::DbError>,
    mut take: impl FnMut(Site) -> Result<(), stuffcloud_db::DbError>,
) -> Result<(), stuffcloud_db::DbError> {
    let mut after = 0;
    loop {
        let batch = read(db, after)?;
        let Some(last) = batch.last().filter(|last| moves_on(after, *last)) else {
            return Ok(());
        };
        after = last;
        batch.sites.into_iter().try_for_each(&mut take)?;
    }
}

/// Drops the versions that nobody has touched since `idle_since`. Returns how many.
fn drop_idle(
    db: &Database,
    idle_since: i64,
    ctx: &WriteContext,
) -> Result<usize, stuffcloud_db::DbError> {
    let mut dropped: usize = 0;
    each_batch(
        db,
        |db, after| db.sites_with_drafts(after, BATCH),
        |site| {
            if let Some(version) = site.version
                && let SiteStep::Done(..) =
                    db.drop_idle_version(site.id, &version.draft, idle_since, ctx)?
            {
                dropped = dropped.saturating_add(1);
            }
            Ok(())
        },
    )?;
    Ok(dropped)
}

/// Where the files of a site and of its version are.
struct Place {
    draft: DraftId,
    site: SiteKey,
}

impl Place {
    fn of(site: &Site, draft: &str) -> Result<Self, KeyError> {
        Ok(Self {
            draft: DraftId::parse(draft)?,
            site: SiteKey::new(site.site_base(), &site.name)?,
        })
    }
}

/// Carries out a publish that the database has begun: in the store, then in the database. Whoever calls this holds the place
/// of the site ([`crate::hosting::Hosting::begin_publish`]) and is not the task of a request, which can be dropped.
///
/// The answer to the caller is that of [`Database::finish_publish`]. After an error of the disk the publish stays begun and the
/// store keeper repeats it.
pub(crate) async fn carry_out(
    state: &AppState,
    files: &dyn StorageBackend,
    site: &Site,
    draft: &str,
) -> Result<SiteStep, Problem> {
    let place = Place::of(site, draft).map_err(|error| Problem::internal(&error))?;
    let limits = site_limits(&state.db(Database::quotas).await?);
    let published = match files.publish(&place.draft, &place.site, limits).await {
        Ok(published) => Ok(published.usage),
        // It is done already: the database notes a publish only while the store has the draft.
        Err(StorageError::DraftNotFound) => files.usage(&Tree::Site(place.site)).await,
        Err(error) => Err(error),
    };
    let (id, version) = (site.id, draft.to_owned());
    match published {
        Ok(usage) => {
            let now = state.now_millis();
            state
                .db(move |db| db.finish_publish(id, &version, &noted(usage), &by_itself(now)))
                .await
        }
        Err(
            error @ (StorageError::Limit(_)
            | StorageError::Collision { .. }
            | StorageError::Foreign { .. }
            | StorageError::Missing { .. }),
        ) => {
            state.hosting().note_failure("publishing a site", &error);
            let now = state.now_millis();
            let _failed = state
                .db(move |db| db.fail_publish(id, &version, &by_itself(now)))
                .await?;
            Err(storage_problem(&error, &limits))
        }
        // Neither the draft nor the site is there. Either the site was deleted meanwhile, or its files were lost.
        Err(StorageError::SiteNotFound) => {
            let now = state.now_millis();
            let lost = state
                .db(move |db| {
                    let ctx = by_itself(now);
                    let _failed = db.fail_publish(id, &version, &ctx)?;
                    db.drop_version(id, &version, Whose::Everybody, &ctx)
                })
                .await?;
            if matches!(lost, SiteStep::NotFound) {
                return Ok(lost);
            }
            tracing::error!(target: "stuffcloud::hosting", site = id, "the files of a version that was being published are gone; it is dropped");
            Err(storage_problem(&StorageError::DraftNotFound, &limits))
        }
        Err(error) => {
            state.hosting().note_failure("publishing a site", &error);
            Err(Problem::with_detail(
                ProblemKind::StorageUnavailable,
                "the storage of the sites failed; the publish has begun, and the server repeats it until it is done",
            ))
        }
    }
}

/// Finishes the publishes that were cut off. One that a task is at is left to it.
async fn finish_publishes(state: &AppState, files: &dyn StorageBackend) -> Result<(), Problem> {
    let mut after = 0;
    loop {
        let batch = state
            .db(move |db| db.publishes_to_finish(after, BATCH))
            .await?;
        let Some(last) = batch.last().filter(|last| moves_on(after, *last)) else {
            return Ok(());
        };
        after = last;
        for site in batch.sites {
            let Some(_place) = state.hosting().begin_publish(site.id) else {
                continue;
            };
            // Read again: the task that was at it may have finished since.
            let id = site.id;
            let site = state
                .db(move |db| db.site_by_id(id, Whose::Everybody))
                .await?;
            if let Some(site) = site
                && let Some(version) = &site.version
                && version.stage != Version::Draft
            {
                // What went wrong is in the log; the others are finished all the same.
                let _said = carry_out(state, files, &site, &version.draft).await;
            }
        }
    }
}

/// Deletes the files of one entry: the draft, then the site, each until the store says that it is done.
async fn remove(files: &dyn StorageBackend, removal: &SiteRemoval) -> Result<(), StorageError> {
    // Whatever is no key was never one of the store.
    if let Some(Ok(draft)) = removal.draft.as_deref().map(DraftId::parse) {
        files.discard(&draft).await?;
    }
    if let Some((base, name)) = &removal.site
        && let Ok(site) = SiteKey::new(base, name)
    {
        files.remove(&site).await?;
    }
    Ok(())
}

/// Deletes the files of every entry that was there when it began. The next pass has the others: whoever keeps deleting sites
/// must not hold up what the store keeper does besides.
async fn remove_files(state: &AppState, files: &dyn StorageBackend) -> Result<(), Problem> {
    let newest = state.db(Database::last_site_removal).await?;
    let mut after = 0;
    loop {
        let removals = state
            .db(move |db| db.site_removals_up_to(after, newest, BATCH.get()))
            .await?;
        let Some(last) = removals.last().filter(|last| moves_on(after, last.id)) else {
            return Ok(());
        };
        after = last.id;
        for removal in removals {
            match remove(files, &removal).await {
                Ok(()) => {
                    let _was_there = state.db(move |db| db.removal_done(removal.id)).await?;
                }
                Err(error) => state.hosting().note_failure("deleting files", &error),
            }
        }
    }
}

/// Brings the database and the store together before anybody can send files: after a crash one of them may know of a version
/// that the other does not.
async fn compare(state: &AppState, files: &dyn StorageBackend) -> Result<(), Problem> {
    let limits = stuffcloud_storage::Limits::NONE;
    let failed = |error: StorageError| storage_problem(&error, &limits);
    if files.sites().await.map_err(failed)?.is_empty() && state.db(Database::has_site_files).await?
    {
        tracing::error!(
            target: "stuffcloud::hosting",
            "the directory of STUFFCLOUD_SITES_DIR has no site, but the database knows sites with files: maybe a disk is not mounted. Nothing in it is used until the files are back or these sites are deleted"
        );
        return Err(Problem::new(ProblemKind::StorageUnavailable));
    }
    let mut after = 0;
    loop {
        let batch = state
            .db(move |db| db.sites_with_drafts(after, BATCH))
            .await?;
        let Some(last) = batch.last().filter(|last| moves_on(after, *last)) else {
            break;
        };
        after = last;
        for site in batch.sites {
            let Some(version) = site
                .version
                .filter(|version| version.stage == Version::Draft)
            else {
                continue;
            };
            let draft =
                DraftId::parse(&version.draft).map_err(|error| Problem::internal(&error))?;
            let now = state.now_millis();
            match files.usage(&Tree::Draft(draft)).await {
                Ok(usage) => {
                    let _noted = state
                        .db(move |db| {
                            let used_at = version.updated_at;
                            db.note_draft_usage(site.id, &version.draft, &noted(usage), used_at)
                        })
                        .await?;
                }
                Err(StorageError::DraftNotFound) => {
                    let _dropped = state
                        .db(move |db| {
                            db.drop_version(
                                site.id,
                                &version.draft,
                                Whose::Everybody,
                                &by_itself(now),
                            )
                        })
                        .await?;
                }
                // The rest of the versions are counted all the same.
                Err(error) => state.hosting().note_failure("counting files", &error),
            }
        }
    }
    let mut leftovers = Vec::new();
    for draft in files.drafts().await.map_err(failed)? {
        let id = draft.as_str().to_owned();
        if !state.db(move |db| db.knows_draft(&id)).await? {
            leftovers.push(draft);
        }
    }
    if leftovers.len() > MAX_LEFTOVERS {
        tracing::error!(
            target: "stuffcloud::hosting",
            unknown = leftovers.len(),
            "the storage has many versions that the database does not know: maybe an older copy of the database was brought back; nothing of it is deleted"
        );
        return Ok(());
    }
    for draft in leftovers {
        files.discard(&draft).await.map_err(failed)?;
    }
    Ok(())
}

/// Opens the store if that is still to be done. Returns whether it is open.
pub async fn open_store(state: &AppState) -> bool {
    let hosting = state.hosting();
    let Some(directory) = hosting.to_open() else {
        return hosting.opened().is_some();
    };
    let store = match Store::open(directory).await {
        Ok(store) => store,
        Err(error) => {
            hosting.note_failure("opening the directory", &error);
            return false;
        }
    };
    take_into_use(state, store).await
}

/// Compares the opened store with the database and takes it into use. `false`: they could not be compared, or there is a
/// store already.
pub async fn take_into_use(state: &AppState, store: Store) -> bool {
    // Files can be sent as soon as the store is there, so this comes first.
    if compare(state, store.files()).await.is_err() {
        tracing::error!(target: "stuffcloud::hosting", "the storage of the sites could not be compared with the database; the server tries again");
        return false;
    }
    state.hosting().put_store(store)
}

/// One pass of the store keeper; `sweep` also cleans up in the store. `said` is what the log has about publishes that need
/// the operator.
///
/// # Errors
///
/// What the database says. The next pass goes on.
pub async fn keep_store(
    state: &AppState,
    sweep: bool,
    said: &mut Vec<String>,
) -> Result<(), Problem> {
    if !open_store(state).await {
        return Ok(());
    }
    let Some(store) = state.hosting().opened() else {
        return Ok(());
    };
    let files = store.files();
    let finished = finish_publishes(state, files).await;
    let removed = remove_files(state, files).await;
    if sweep {
        if let Err(error) = files.sweep().await {
            state.hosting().note_failure("cleaning up", &error);
        }
        let unsettled = store.unsettled();
        if unsettled != *said {
            for entry in &unsettled {
                tracing::error!(target: "stuffcloud::hosting", entry, "an interrupted publish needs the operator (docs/SPEC.md, section 11)");
            }
            *said = unsettled;
        }
    }
    finished.and(removed)
}

/// Starts the time keeper. It runs until it is aborted or the runtime stops.
#[must_use]
pub fn spawn_time_keeper(state: AppState, interval: Duration) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(interval);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let _tick = ticks.tick().await;
            // What went wrong is in the log already.
            let _said = keep_time(&state).await;
        }
    })
}

/// Starts the store keeper; `None` where hosting is off. It runs until it is aborted or the runtime stops.
#[must_use]
pub fn spawn_store_keeper(state: AppState, interval: Duration) -> Option<JoinHandle<()>> {
    if !state.hosting().is_configured() {
        return None;
    }
    Some(tokio::spawn(async move {
        let mut ticks = tokio::time::interval(interval);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut said = Vec::new();
        loop {
            let sweep = tokio::select! {
                _tick = ticks.tick() => true,
                () = state.hosting().woken() => false,
            };
            // What went wrong is in the log already.
            let _said = keep_store(&state, sweep, &mut said).await;
        }
    }))
}
