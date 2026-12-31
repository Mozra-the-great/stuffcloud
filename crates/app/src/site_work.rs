//! What the app does with sites by itself (H-05, ADR 0057). Two tasks, each doing one pass after the other:
//!
//! - **The time keeper** changes the database only, so it also runs where hosting is off: it takes sites offline whose end
//!   has come and deletes them after the grace, takes those offline whose owners lost the right to host them seven days ago (ADR 0078), drops versions nobody has touched for 7 days, and deletes sites that were
//!   never more than a name. A second process that does the same at the same time changes nothing twice: every pass
//!   is one transaction of the database.
//! - **The store keeper** is the only one that deletes sites in the store ([`StorageBackend::remove`] goes by the name, so two at once
//!   could delete the next site of a name): it finishes publishes that were cut off, removes the files the database has
//!   listed and those of texts that were read, sweeps, writes a few pages of texts again that an older renderer wrote, and opens the store when that failed before. Whoever deletes something wakes it. There is no time limit
//!   around its calls: one that is given up may go on.
//!
//! Every step can be repeated, so a crash at any moment is made good by the next pass or the next start.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::time::Duration;

use stuffcloud_core::api_token::DAY_MS;
use stuffcloud_core::site_state::Version;
use stuffcloud_db::{
    Database, ExpectedFiles, FactorPass, HostingPass, Settled, Site, SiteBatch, SiteRemoval,
    SiteStep, SiteVersion, Whose, WriteContext, moves_on,
};
use stuffcloud_storage::{DraftId, KeyError, SiteKey, StorageBackend, StorageError, StoreId, Tree};
use tokio::task::JoinHandle;

use crate::content_check::{blocklist, content_blocked, has_blocked, settle_content};
use crate::hosting::{Store, noted, site_limits, storage_problem};
use crate::problem::{Problem, ProblemKind};
use crate::site_texts::{drop_lost_texts, rewrite_texts};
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

/// How long the app runs before sites begin their last days without a write that says so (ADR 0078). A device without a battery clock
/// gets the time from the network a moment after its start.
pub const CLOCK_SET_MS: i64 = 3_600_000;

/// How often one pass of the time keeper goes on because there is more. The rest is for the next one, a minute later.
const MAX_PASSES: usize = 100;

/// How many rows one step of a pass takes.
pub(crate) const BATCH: NonZeroU32 = NonZeroU32::MIN.saturating_add(99);

/// The context of what the app does by itself.
pub(crate) const fn by_itself(now: i64) -> WriteContext {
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
    // Said at the end: what goes wrong here must not keep the other sites online.
    let begins = state.steady_millis() >= CLOCK_SET_MS;
    let factors = settle_factors(state, now).await;
    let hosting = state.db(move |db| db.settle_hosting(now, begins)).await;
    state.hosting().sweep_paces(now, state.steady_millis());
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
    let (dropped_versions, unreadable) = state
        .db(move |db| drop_idle(db, now.saturating_sub(IDLE_VERSION_MS), &by_itself(now)))
        .await?;
    note_unreadable("dropping unused versions", &unreadable);
    let free_names = free_names(state, now).await?;
    let drafts = drop_anonymous_drafts(state, now).await?;
    if dropped_versions > 0 || free_names > 0 || drafts > 0 {
        state.hosting().wake();
        tracing::info!(target: "stuffcloud::hosting", versions = dropped_versions, names = free_names, anonymous = drafts, "unused versions dropped, unused names freed, and sites deleted that were made without an account and never published");
    }
    let _said = report_hosting(&hosting?);
    let _said = report_factors(factors?);
    Ok(())
}

/// Whether anybody can set up a second factor here. With a key for secrets that cannot be used nobody can add an authenticator app, and
/// without a domain name of the app nobody can add a passkey (ADR 0077, decision 9).
fn can_set_up_factors(state: &AppState) -> bool {
    state.vault().problem().is_none() || state.passkeys().rp_id().is_some()
}

/// Counts the time in which accounts may lack a second factor (ADR 0080). While nobody can set one up, no time passes.
async fn settle_factors(state: &AppState, now: i64) -> Result<FactorPass, Problem> {
    if !can_set_up_factors(state) {
        return Ok(FactorPass::default());
    }
    state.db(move |db| db.settle_factor_times(now)).await
}

/// Says how many accounts have to set up a second factor since this pass, and how many are out of time: numbers only. Returns whether
/// there was something to say.
pub(crate) fn report_factors(pass: FactorPass) -> bool {
    if pass == FactorPass::default() {
        return false;
    }
    tracing::info!(
        target: "stuffcloud::security",
        begun = pass.begun,
        over = pass.over,
        "accounts that have to set up a second factor in time, or did not"
    );
    true
}

/// Says what became of the sites whose owners may not host them (ADR 0078): numbers only. Returns whether there was something to say.
pub(crate) fn report_hosting(pass: &HostingPass) -> bool {
    let nothing = *pass == HostingPass::default();
    if !nothing {
        tracing::info!(
            target: "stuffcloud::hosting",
            lost = pass.found.lost_sites,
            returned = pass.found.returned_sites,
            ended = pass.ended,
            resumed = pass.resumed,
            "sites whose owners may not host them any more, or may again"
        );
    }
    !nothing
}

/// Deletes the sites that were never more than a name for long. Returns how many.
async fn free_names(state: &AppState, now: i64) -> Result<usize, Problem> {
    let before = now.saturating_sub(EMPTY_SITE_MS);
    let (mut after, mut freed) = (0, 0_usize);
    loop {
        let empty = state
            .db(move |db| db.delete_empty_sites(before, after, BATCH, now))
            .await?;
        let Some(last) = empty.last.filter(|last| moves_on(after, *last)) else {
            return Ok(freed);
        };
        after = last;
        note_unreadable("deleting unused names", &empty.unreadable);
        freed = freed.saturating_add(empty.deleted);
    }
}

/// Deletes the sites without an account that were not published in time (ADR 0083), with what was uploaded for them. Returns how many.
async fn drop_anonymous_drafts(state: &AppState, now: i64) -> Result<usize, Problem> {
    let (mut after, mut dropped) = (0, 0_usize);
    loop {
        let pass = state
            .db(move |db| db.delete_anonymous_drafts(after, BATCH, now))
            .await?;
        let Some(last) = pass.last.filter(|last| moves_on(after, *last)) else {
            return Ok(dropped);
        };
        after = last;
        note_unreadable("deleting unpublished sites", &pass.unreadable);
        dropped = dropped.saturating_add(pass.deleted);
    }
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

/// Logs the internal ids of the sites that a pass had to leave alone, because their rows or those of their zones cannot be
/// read.
pub(crate) fn note_unreadable(doing: &'static str, ids: &[i64]) {
    if !ids.is_empty() {
        tracing::error!(target: "stuffcloud::hosting", doing, ?ids, "these sites cannot be read and are left alone; an admin can delete them");
    }
}

/// Goes through all sites that `read` gives in batches. Returns the ids of those that cannot be read.
fn each_batch(
    db: &Database,
    read: impl Fn(&Database, i64) -> Result<SiteBatch, stuffcloud_db::DbError>,
    mut take: impl FnMut(Site) -> Result<(), stuffcloud_db::DbError>,
) -> Result<Vec<i64>, stuffcloud_db::DbError> {
    let (mut after, mut unreadable) = (0, Vec::new());
    loop {
        let batch = read(db, after)?;
        let Some(last) = batch.last().filter(|last| moves_on(after, *last)) else {
            return Ok(unreadable);
        };
        after = last;
        unreadable.extend(batch.unreadable);
        batch.sites.into_iter().try_for_each(&mut take)?;
    }
}

/// Drops the versions that nobody has touched since `idle_since`. Returns how many, and the ids of the sites that cannot be
/// read.
fn drop_idle(
    db: &Database,
    idle_since: i64,
    ctx: &WriteContext,
) -> Result<(usize, Vec<i64>), stuffcloud_db::DbError> {
    let mut dropped: usize = 0;
    let unreadable = each_batch(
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
    Ok((dropped, unreadable))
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

/// Ends a publish that cannot be done. `is_blocked`: because of its content.
async fn give_up(
    state: &AppState,
    site: &Site,
    draft: &str,
    is_blocked: bool,
) -> Result<(), Problem> {
    let (id, version, whole) = (site.id, draft.to_owned(), site.has_whole_version());
    let ctx = by_itself(state.now_millis());
    state
        .db(move |db| {
            if is_blocked {
                db.note_refused_content(id, &ctx)?;
            }
            let _failed = db.fail_publish(id, &version, &ctx)?;
            // Nobody can publish the version of a text or of a conversion once more: the next request makes a new one.
            if whole {
                let _dropped = db.drop_version(id, &version, Whose::Everybody, &ctx)?;
            }
            Ok(())
        })
        .await
}

/// Carries out a publish that the database has begun: in the store, then in the database. Whoever calls this holds the place
/// of the site ([`crate::hosting::Hosting::begin_publish`]) and is not the task of a request, which can be dropped.
///
/// Every new content of a site comes through here, so this is where the blocklist is asked ([`crate::content_check`]).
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
    let owner = site.owner_id;
    let limits = if site.version.as_ref().is_some_and(SiteVersion::is_rewrite) {
        // The account did not ask for the page that is written again, so what it can have now does not matter.
        stuffcloud_storage::Limits::NONE
    } else {
        site_limits(&state.db(move |db| db.quotas_for(owner)).await?)
    };
    let (id, version) = (site.id, draft.to_owned());
    // Nobody changes the version any more. What the app writes again itself was asked about when it was new.
    let checked = if site.version.as_ref().is_some_and(SiteVersion::is_rewrite) {
        Ok(false)
    } else {
        settle_content(state).await?;
        let list = blocklist(state).await?;
        has_blocked(files, &Tree::Draft(place.draft.clone()), &list).await
    };
    let published = match checked {
        Ok(true) => {
            give_up(state, site, draft, true).await?;
            return Err(content_blocked());
        }
        Ok(false) | Err(StorageError::DraftNotFound) => {
            match files.publish(&place.draft, &place.site, limits).await {
                Ok(published) => Ok(published.usage),
                // It is done already: the database notes a publish only while the store has the draft.
                Err(StorageError::DraftNotFound) => files.usage(&Tree::Site(place.site)).await,
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    };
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
            give_up(state, site, draft, false).await?;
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
        note_unreadable("finishing publishes", &batch.unreadable);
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
                && matches!(version.stage, Version::Publishing { .. })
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
    // Some of them have to be read before they go. Those of a later deletion stay for the next pass.
    settle_content(state).await?;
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

/// Deletes the files of the texts that were read and could be read once (#53, ADR 0074). Each goes with the whole of its site: there is nothing else in it. The
/// store keeps what it deletes for a moment ([`StorageBackend::sweep`]), so the content is off the disk about a minute later.
async fn wipe_texts(state: &AppState, files: &dyn StorageBackend) -> Result<(), Problem> {
    let mut after = 0;
    loop {
        let now = state.now_millis();
        let batch = state
            .db(move |db| db.texts_to_wipe(now, after, BATCH.get()))
            .await?;
        let Some(last) = batch.last().filter(|last| moves_on(after, *last)) else {
            return Ok(());
        };
        after = last;
        note_unreadable("deleting texts that were read", &batch.unreadable);
        for site in batch.sites {
            let Some(_place) = state.hosting().begin_publish(site.id) else {
                continue;
            };
            // Read again: until this moment its owner could publish another text, in the same place.
            let id = site.id;
            let still = state
                .db(move |db| db.texts_to_wipe(now, id.saturating_sub(1), 1))
                .await?;
            let Some(site) = still.sites.into_iter().find(|site| site.id == id) else {
                continue;
            };
            let once = site.text.as_ref().and_then(|text| text.record.once);
            let (Some(read), Ok(place)) = (once, SiteKey::new(site.site_base(), &site.name)) else {
                continue;
            };
            match files.remove(&place).await {
                Ok(()) => {
                    let _was_there = state.db(move |db| db.note_wiped(id, read)).await?;
                }
                Err(error) => state
                    .hosting()
                    .note_failure("deleting a text that was read", &error),
            }
        }
    }
}

/// What the database expects in the store, and what of it is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Found {
    /// The published sites with files and the versions that are not online yet, as the database knows them.
    known: usize,
    /// How many of them the store has.
    there: usize,
    /// Whether the store has no site and no version at all.
    empty: bool,
    /// Whether the database has files that wait to be deleted.
    removals: bool,
    /// Whether the store has a site or a version that does not wait to be deleted.
    others: bool,
}

/// Whether the store belongs to the database (ADR 0057, addendum). Once the database has an id, only the same one will do: a
/// directory without one is the place of a disk that is not mounted. Until then what lies in the store has to speak for it.
fn belong_together(directory: Option<&str>, database: Option<&str>, found: Found) -> bool {
    if database.is_some() {
        return directory == database;
    }
    if found.known > 0 {
        return found.there.saturating_mul(2) >= found.known;
    }
    if found.empty {
        // Nothing to delete and nothing to delete it from. With deletions that wait the files are somewhere else.
        return !found.removals;
    }
    // Only what waits to be deleted may lie there. Anything else is the store of a database that was lost, or no store at all,
    // and a publish would replace it.
    directory.is_none() && !found.others
}

/// Compares what the store has with what the database expects.
fn look_for(expected: &ExpectedFiles, sites: &[SiteKey], drafts: &[DraftId]) -> Found {
    let sites_there: BTreeSet<(&str, &str)> = sites
        .iter()
        .map(|site| (site.base(), site.name()))
        .collect();
    let drafts_there: BTreeSet<&str> = drafts.iter().map(DraftId::as_str).collect();
    let is_there =
        |(base, name): &(String, String)| sites_there.contains(&(base.as_str(), name.as_str()));
    let published = expected.sites.iter().filter(|site| is_there(site)).count();
    let versions = expected
        .versions
        .iter()
        .filter(|(draft, place)| {
            drafts_there.contains(draft.as_str()) || place.as_ref().is_some_and(is_there)
        })
        .count();
    let leaving_sites: BTreeSet<(&str, &str)> = expected
        .leaving_sites
        .iter()
        .map(|(base, name)| (base.as_str(), name.as_str()))
        .collect();
    let leaving_drafts: BTreeSet<&str> =
        expected.leaving_drafts.iter().map(String::as_str).collect();
    Found {
        known: expected.sites.len().saturating_add(expected.versions.len()),
        there: published.saturating_add(versions),
        empty: sites.is_empty() && drafts.is_empty(),
        removals: !(leaving_sites.is_empty() && leaving_drafts.is_empty()),
        others: !(sites_there.is_subset(&leaving_sites) && drafts_there.is_subset(&leaving_drafts)),
    }
}

/// Makes sure that the store is the one of this database, and gives both an id when they have none. Returns whether they had
/// the same before.
///
/// # Errors
///
/// 503 when the store belongs to another database, or nobody can say; the log has the reason.
async fn recognise(
    state: &AppState,
    files: &dyn StorageBackend,
    sites: &[SiteKey],
) -> Result<bool, Problem> {
    let failed = |error: StorageError| {
        state
            .hosting()
            .note_failure("reading or writing the id of the storage", &error);
        storage_problem(&error, &stuffcloud_storage::Limits::NONE)
    };
    let write_database = async |id: &StoreId| {
        let id = id.as_str().to_owned();
        state.db(move |db| db.set_store_id(&id)).await
    };
    // The database knows the new id before the store has it, and takes it for its own only afterwards. Wherever this ends,
    // either the old id still fits or the one on its way does.
    let give_both = async |id: StoreId| {
        let next = id.as_str().to_owned();
        state.db(move |db| db.begin_store_id(&next)).await?;
        files.set_id(&id).await.map_err(failed)?;
        write_database(&id).await
    };
    let directory = files.id().await;
    let database = state.db(Database::store_id).await?;
    let next = state.db(Database::next_store_id).await?;
    if let Ok(Some(id)) = &directory {
        let has = |known: &Option<String>| known.as_deref() == Some(id.as_str());
        let same = has(&database);
        if same || has(&next) {
            // It also forgets an id that never got to its store.
            if next.is_some() {
                write_database(id).await?;
            }
            forget_hand_over(state, files, id).await;
            return Ok(same);
        }
    }
    if is_handed_over(state, files).await {
        tracing::warn!(target: "stuffcloud::hosting", "the operator handed the directory of STUFFCLOUD_SITES_DIR over to this database: it is used as it is and gets a new id");
        // A new one: neither the database it had before nor another directory of this one fits any more.
        give_both(new_store_id()?).await?;
        return Ok(false);
    }
    let directory = directory.map_err(failed)?;
    let known = directory.as_ref().map(StoreId::as_str);
    let drafts = files.drafts().await.map_err(failed)?;
    let expected = state.db(Database::expected_files).await?;
    let found = look_for(&expected, sites, &drafts);
    if !belong_together(known, database.as_deref(), found) {
        if let Some(suppressed) = state.hosting().may_say("not the one") {
            tracing::error!(
            target: "stuffcloud::hosting",
            suppressed,
            directory_has_id = known.is_some(),
            database_has_id = database.is_some(),
            expected = found.known,
            found = found.there,
            "the directory of STUFFCLOUD_SITES_DIR is not the one of this database: maybe a disk is not mounted. Nothing in it is used, and nothing is dropped. If it is to be used all the same, make the empty file .work/hand-over in it (docs/SPEC.md, section 11)"
            );
        }
        return Err(Problem::new(ProblemKind::StorageUnavailable));
    }
    if let Some(id) = directory {
        write_database(&id).await?;
    } else {
        give_both(new_store_id()?).await?;
    }
    Ok(false)
}

/// Whether the operator hands the directory over. What is no regular file does not count, and the log says so.
async fn is_handed_over(state: &AppState, files: &dyn StorageBackend) -> bool {
    match files.is_handed_over().await {
        Ok(handed_over) => handed_over,
        Err(error) => {
            state.hosting().note_failure(
                "looking for .work/hand-over, which must be an empty file",
                &error,
            );
            false
        }
    }
}

/// Removes the word of the operator from a directory that has the id of this database. Left there, it would open the
/// directory to any other database that finds it.
async fn forget_hand_over(state: &AppState, files: &dyn StorageBackend, id: &StoreId) {
    if !is_handed_over(state, files).await {
        return;
    }
    tracing::warn!(target: "stuffcloud::hosting", "the directory of STUFFCLOUD_SITES_DIR is the one of this database, so .work/hand-over in it is not needed and goes");
    if let Err(error) = files.set_id(id).await {
        state
            .hosting()
            .note_failure("removing .work/hand-over", &error);
    }
}

fn new_store_id() -> Result<StoreId, Problem> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|error| Problem::internal(&error))?;
    Ok(StoreId::from_bytes(bytes))
}

/// Brings the database and the store together before anybody can send files: after a crash one of them may know of a version
/// that the other does not.
async fn compare(state: &AppState, files: &dyn StorageBackend) -> Result<(), Problem> {
    let limits = stuffcloud_storage::Limits::NONE;
    let failed = |error: StorageError| storage_problem(&error, &limits);
    let sites = files.sites().await.map_err(failed)?;
    if sites.is_empty() && state.db(Database::has_site_files).await? {
        if let Some(suppressed) = state.hosting().may_say("no site") {
            tracing::error!(
            target: "stuffcloud::hosting",
            suppressed,
            "the directory of STUFFCLOUD_SITES_DIR has no site, but the database knows sites with files: maybe a disk is not mounted. Nothing in it is used until the files are back or these sites are deleted"
            );
        }
        if is_handed_over(state, files).await
            && let Some(suppressed) = state.hosting().may_say("hand-over does not count")
        {
            tracing::warn!(target: "stuffcloud::hosting", suppressed, "the file .work/hand-over does not count while the database knows sites with files. It stays and counts as soon as they are deleted; remove it if this is the wrong directory");
        }
        return Err(Problem::new(ProblemKind::StorageUnavailable));
    }
    let recognised = recognise(state, files, &sites).await?;
    drop_cut_off(state).await?;
    count_versions(state, files).await?;
    drop_leftovers(state, files, recognised).await
}

/// Drops the versions whose archive was being unpacked when the server ended (#52). They are whole or not at all, and nobody unpacks yet. What
/// a write that fails leaves is still marked: nobody can publish it, and its owner can drop it.
async fn drop_cut_off(state: &AppState) -> Result<(), Problem> {
    let mut after = 0;
    loop {
        let batch = state
            .db(move |db| db.sites_being_filled(after, BATCH))
            .await?;
        let Some(last) = batch.last().filter(|last| moves_on(after, *last)) else {
            return Ok(());
        };
        after = last;
        note_unreadable("dropping cut off archives", &batch.unreadable);
        for site in batch.sites {
            let Some(version) = site.version else {
                continue;
            };
            let ctx = by_itself(state.now_millis());
            let _said = state
                .db(move |db| db.fail_filling(site.id, &version.draft, &ctx))
                .await;
        }
    }
}

/// Counts the files of the versions that are not online yet, and drops the versions whose files are gone. It writes only what is
/// not so in the database already, and a write that fails ends nothing: on a full disk the store has to open, because only
/// deletions give room again. A count that stays as it was is too high rather than too low, as the room of an upload is noted
/// before its file comes.
async fn count_versions(state: &AppState, files: &dyn StorageBackend) -> Result<(), Problem> {
    let mut after = 0;
    loop {
        let batch = state
            .db(move |db| db.sites_with_drafts(after, BATCH))
            .await?;
        let Some(last) = batch.last().filter(|last| moves_on(after, *last)) else {
            return Ok(());
        };
        after = last;
        note_unreadable("counting versions", &batch.unreadable);
        for site in batch.sites {
            let whole = site.has_whole_version();
            let Some(version) = site
                .version
                .filter(|version| version.stage == Version::Draft)
            else {
                continue;
            };
            let now = state.now_millis();
            if whole {
                // The request or the pass that was at it ended with the server.
                let _said = state
                    .db(move |db| {
                        db.drop_version(site.id, &version.draft, Whose::Everybody, &by_itself(now))
                    })
                    .await;
                continue;
            }
            let draft =
                DraftId::parse(&version.draft).map_err(|error| Problem::internal(&error))?;
            match files.usage(&Tree::Draft(draft)).await {
                Ok(usage) if noted(usage) == version.usage => {}
                Ok(usage) => {
                    let _said = state
                        .db(move |db| {
                            let used_at = version.updated_at;
                            db.note_draft_usage(site.id, &version.draft, &noted(usage), used_at)
                        })
                        .await;
                }
                Err(StorageError::DraftNotFound) => {
                    let _said = state
                        .db(move |db| {
                            db.drop_version(
                                site.id,
                                &version.draft,
                                Whose::Everybody,
                                &by_itself(now),
                            )
                        })
                        .await;
                }
                // The rest of the versions are counted all the same.
                Err(error) => state.hosting().note_failure("counting files", &error),
            }
        }
    }
}

/// Deletes the versions in the store that the database does not know, when they are few and the two have met before.
async fn drop_leftovers(
    state: &AppState,
    files: &dyn StorageBackend,
    recognised: bool,
) -> Result<(), Problem> {
    let failed = |error: StorageError| storage_problem(&error, &stuffcloud_storage::Limits::NONE);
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
    // Whoever has just met deletes nothing of the other.
    if !recognised {
        return Ok(());
    }
    for draft in leftovers {
        // One that stays is in nobody's way, and the next start tries again.
        if let Err(error) = files.discard(&draft).await {
            state
                .hosting()
                .note_failure("deleting an unknown version", &error);
        }
    }
    Ok(())
}

/// Logs the publishes that need the operator.
fn note_unsettled(entries: &[String]) {
    for entry in entries {
        tracing::error!(target: "stuffcloud::hosting", entry, "an interrupted publish needs the operator (docs/SPEC.md, section 11)");
    }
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
        if let Some(suppressed) = state.hosting().may_say("not compared") {
            // One of them can be the reason: a site whose place is blocked is not in the list of sites.
            note_unsettled(&store.unsettled());
            tracing::error!(target: "stuffcloud::hosting", suppressed, "the storage of the sites could not be compared with the database; the server tries again");
        }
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
    let lost = if sweep {
        drop_lost_texts(state).await
    } else {
        Ok(())
    };
    let removed = remove_files(state, files).await;
    let wiped = wipe_texts(state, files).await;
    if sweep {
        if let Err(error) = files.sweep().await {
            state.hosting().note_failure("cleaning up", &error);
        }
        let unsettled = store.unsettled();
        if unsettled != *said {
            note_unsettled(&unsettled);
            *said = unsettled;
        }
        rewrite_texts(state, files).await?;
    }
    finished.and(lost).and(removed).and(wiped)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// #503: a directory of another instance, or none at all, must not make the database drop its versions and deletions.
    #[test]
    fn a_store_belongs_to_the_database_with_its_id_or_its_files() {
        let found = |known, there, empty| Found {
            known,
            there,
            empty,
            removals: false,
            others: !empty,
        };
        let (all, none) = (found(4, 4, false), found(4, 0, true));
        // Once the database has an id, nothing else counts.
        assert!(belong_together(Some("a"), Some("a"), none));
        for found in [all, none, found(0, 0, true), found(0, 0, false)] {
            assert!(!belong_together(Some("a"), Some("b"), found));
            assert!(!belong_together(None, Some("b"), found));
        }
        for directory in [None, Some("a")] {
            let belong = |found| belong_together(directory, None, found);
            assert!(belong(all) && belong(found(4, 2, false)));
            assert!(belong(found(3, 2, false)) && belong(found(1, 1, false)));
            assert!(!belong(found(4, 1, false)) && !belong(found(3, 1, false)));
            assert!(!belong(none) && !belong(found(1, 0, false)));
            // Nothing is expected and nothing is there, unless something waits to be deleted.
            let empty = found(0, 0, true);
            assert!(belong(empty));
            assert!(!belong(Found {
                removals: true,
                ..empty
            }));
        }
        // The database expects nothing: only what waits to be deleted may be there, and no id of somebody else.
        for (removals, others) in [(true, true), (true, false), (false, true)] {
            let left = Found {
                removals,
                others,
                ..found(0, 0, false)
            };
            assert_eq!(belong_together(None, None, left), !others);
            assert!(!belong_together(Some("a"), None, left));
        }
    }

    #[test]
    fn a_pass_without_anything_to_say_says_nothing() {
        assert!(!report_factors(FactorPass::default()));
        for (begun, over) in [(1, 0), (0, 1)] {
            assert!(report_factors(FactorPass { begun, over }));
        }
        assert!(!report_hosting(&HostingPass::default()));
        let ended = HostingPass {
            ended: 1,
            ..HostingPass::default()
        };
        assert!(report_hosting(&ended));
    }

    #[test]
    fn a_version_that_goes_online_is_in_one_of_two_places() {
        let place = |name: &str| ("example.org".to_owned(), name.to_owned());
        let site = |name: &str| SiteKey::new("example.org", name).unwrap();
        let draft = |byte| DraftId::from_bytes([byte; 16]);
        let text = |byte| draft(byte).as_str().to_owned();
        let expected = ExpectedFiles {
            sites: vec![place("one"), place("lost")],
            versions: vec![
                (text(1), None),
                (text(2), Some(place("two"))),
                (text(3), Some(place("three"))),
                (text(4), Some(place("four"))),
            ],
            leaving_sites: vec![place("gone")],
            leaving_drafts: vec![text(7)],
        };
        let there = look_for(
            &expected,
            &[site("one"), site("two")],
            &[draft(1), draft(3)],
        );
        assert_eq!(
            there,
            Found {
                known: 6,
                there: 4,
                empty: false,
                removals: true,
                others: true,
            }
        );
        assert!(look_for(&expected, &[], &[]).empty);
        assert!(!look_for(&expected, &[], &[draft(9)]).empty);
        assert!(!look_for(&expected, &[site("x")], &[]).empty);
        let others =
            |sites: &[SiteKey], drafts: &[DraftId]| look_for(&expected, sites, drafts).others;
        assert!(!others(&[site("gone")], &[draft(7)]) && !others(&[], &[]));
        assert!(others(&[site("gone"), site("x")], &[draft(7)]));
        assert!(others(&[site("gone")], &[draft(7), draft(9)]));
        // One of the two is enough to know that something is to be deleted.
        let mut expected = expected.clone();
        expected.leaving_sites.clear();
        assert!(look_for(&expected, &[], &[]).removals);
        expected.leaving_drafts.clear();
        assert!(!look_for(&expected, &[], &[]).removals);
        expected.leaving_sites.push(place("gone"));
        assert!(look_for(&expected, &[], &[]).removals);
    }
}
