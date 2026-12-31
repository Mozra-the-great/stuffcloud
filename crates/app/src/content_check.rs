//! Whether something that goes online has what the blocklist forbids (H-11, #55, ADR 0084), and the hashes of blocked sites for that list.
//!
//! - **Every way to publish goes through [`crate::site_work::carry_out`]**, which asks [`has_blocked`] about the version while nobody can
//!   change it any more. A site that was offline and comes back without a new version is asked about by [`admit_stored`].
//! - **The answer does not say which file it was**, or somebody would try until it goes through. The audit log does not either.
//! - **When the list or a file cannot be read, nothing is published**: the store keeper tries again.
//! - Every file is read once, in pieces, and compared with all entries at a time ([`Scan`]), so the cost grows with the size of the site and nothing
//!   else.

use stuffcloud_core::blocklist::{Blocklist, Digest, Scan, files_to_block};
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::site_state::SiteState;
use stuffcloud_db::{Database, Site, moves_on};
use stuffcloud_storage::{SiteKey, StorageBackend, StorageError, Tree};
use tokio::io::AsyncReadExt as _;

use crate::problem::{Problem, ProblemKind};
use crate::site_work::{BATCH, by_itself};
use crate::state::AppState;

/// How much of a file is read at once.
const PIECE: usize = 64 * 1024;

/// The entries of the blocklist, ready to compare with.
pub(crate) async fn blocklist(state: &AppState) -> Result<Blocklist, Problem> {
    let (keys, unreadable) = state.db(Database::blocklist).await?;
    if unreadable > 0 {
        tracing::error!(target: "stuffcloud::hosting", unreadable, "entries of the blocklist cannot be read and block nothing");
    }
    Ok(Blocklist::new(keys))
}

/// Reads a file to its end, or until a text is found that is blocked: then `None`.
async fn digest(
    files: &dyn StorageBackend,
    tree: &Tree,
    path: &SafeRelPath,
    list: &Blocklist,
) -> Result<Option<Digest>, StorageError> {
    let mut object = files.get(tree, path).await?;
    let mut scan = Scan::new(list);
    let mut buffer = vec![0; PIECE];
    loop {
        let read = object.reader.read(&mut buffer).await;
        let read = read.map_err(|source| StorageError::Io {
            action: "reading a file",
            source,
        })?;
        let Some(piece) = buffer.get(..read).filter(|piece| !piece.is_empty()) else {
            return Ok(Some(scan.finish()));
        };
        scan.read(piece);
        if scan.found_text() {
            return Ok(None);
        }
    }
}

/// Whether one of the files is blocked.
pub(crate) async fn has_blocked(
    files: &dyn StorageBackend,
    tree: &Tree,
    list: &Blocklist,
) -> Result<bool, StorageError> {
    if list.is_empty() {
        return Ok(false);
    }
    let entries = files.list(tree).await?;
    // The names first, which cost nothing.
    for entry in &entries {
        if list.blocks_path(&entry.path) {
            return Ok(true);
        }
        // Many files and many patterns take a while, and others wait for this thread.
        tokio::task::yield_now().await;
    }
    if !list.reads_files() {
        return Ok(false);
    }
    for entry in entries {
        match digest(files, tree, &entry.path, list).await? {
            Some(digest) if !list.blocks_digest(&digest) => {}
            _ => return Ok(true),
        }
    }
    Ok(false)
}

/// The answer to somebody who publishes what is blocked.
pub(crate) fn content_blocked() -> Problem {
    Problem::with_detail(
        ProblemKind::ContentBlocked,
        "the moderators of this server do not allow content of this site, so it does not go online; if that is a mistake, write to the operator (legal notice)",
    )
}

/// Refuses to bring a site back online that has what is blocked by now. One that is online stays, one without files has nothing, and one that a
/// moderator blocks does not come online anyway: its content is free again when the block ends.
///
/// # Errors
///
/// 409 `content-blocked`, 503 when the files cannot be read.
pub(crate) async fn admit_stored(state: &AppState, site: &Site) -> Result<(), Problem> {
    if site.blocked.is_some() || matches!(site.state, SiteState::Published | SiteState::Draft) {
        return Ok(());
    }
    settle_content(state).await?;
    let list = blocklist(state).await?;
    if list.is_empty() {
        return Ok(());
    }
    let files = state.hosting().files()?;
    let key = SiteKey::new(site.site_base(), &site.name).map_err(|e| Problem::internal(&e))?;
    match has_blocked(files, &Tree::Site(key), &list).await {
        Ok(true) => {
            let (id, now) = (site.id, state.now_millis());
            state
                .db(move |db| db.note_refused_content(id, &by_itself(now)))
                .await?;
            Err(content_blocked())
        }
        // There is nothing to put online either; the step that follows says so.
        Ok(false) | Err(StorageError::SiteNotFound) => Ok(()),
        Err(error) => {
            state.hosting().note_failure("checking a site", &error);
            Err(Problem::with_detail(
                ProblemKind::StorageUnavailable,
                "the files of the site could not be read, so it stays offline; try again",
            ))
        }
    }
}

/// The hashes of a site that a moderator judged.
async fn digests(
    files: &dyn StorageBackend,
    key: SiteKey,
    is_text: bool,
) -> Result<Vec<Digest>, StorageError> {
    let tree = Tree::Site(key);
    let entries = files.list(&tree).await?;
    let entries = entries.into_iter().map(|entry| (entry.path, entry.size));
    let nothing = Blocklist::default();
    let mut digests = Vec::new();
    for path in files_to_block(entries.collect(), is_text) {
        digests.extend(digest(files, &tree, &path, &nothing).await?);
    }
    Ok(digests)
}

/// Reads the files of the sites that moderators judged and hands their hashes to the database. Two at the same time do the same twice, and that
/// changes nothing. Whoever publishes does this first, so nobody is faster than the store keeper.
///
/// # Errors
///
/// What the database says. A site whose files cannot be read waits for the next time.
pub(crate) async fn settle_content(state: &AppState) -> Result<(), Problem> {
    let Some(store) = state.hosting().opened() else {
        return Ok(());
    };
    let mut after = 0;
    loop {
        let sites = state
            .db(move |db| db.judged_sites(after, BATCH.get()))
            .await?;
        let Some(last) = sites
            .last()
            .map(|site| site.site_id)
            .filter(|last| moves_on(after, *last))
        else {
            return Ok(());
        };
        after = last;
        for site in sites {
            let id = site.site_id;
            let found = match SiteKey::new(&site.site_base, &site.name) {
                Ok(key) => digests(store.files(), key, site.is_text).await,
                Err(_no_key) => Ok(Vec::new()),
            };
            let found = match found {
                Ok(found) => found,
                // Its files are gone, so there is nothing that could come back from here.
                Err(StorageError::SiteNotFound) => Vec::new(),
                Err(error) => {
                    state
                        .hosting()
                        .note_failure("reading a blocked site", &error);
                    continue;
                }
            };
            let now = state.now_millis();
            let listed = state
                .db(move |db| db.note_digests(id, &found, &by_itself(now)))
                .await?;
            if listed.left_out > 0 {
                tracing::warn!(target: "stuffcloud::hosting", site = id, files = listed.left_out, "the blocklist is full; not every file of a blocked site is on it");
            }
        }
    }
}
