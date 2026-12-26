//! The filesystem backend.
//!
//! ```text
//! <root>/<site base>/<name>/...    the published sites, what the web server serves
//! <root>/.work/lock                held while a process uses the store
//! <root>/.work/store-id            which database the store belongs to
//! <root>/.work/hand-over           made by the operator: the next database that opens the store takes it
//! <root>/.work/drafts/<id>/...     drafts
//! <root>/.work/parts/<n>           files that are being received
//! <root>/.work/moved/<id>/<base>/<name>/   the old version during a publish in two steps
//! <root>/.work/trash/<n>           what is being deleted
//! ```
//!
//! `.work` lies inside the root because a tree is published by renaming it, which works within one file system
//! only. It is no DNS name, so no request can ask for it, and only the owner may look inside.
//!
//! Everything that touches the disk runs on the blocking threads of the runtime. A closure there runs to
//! its end even when the caller gives up, so a change is never left halfway by a dropped request.

mod folder;
mod tree;
mod upload;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::TryLockError;
use std::io;
use std::num::NonZeroUsize;
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockWriteGuard};
use std::time::{Duration, Instant};

use stuffcloud_core::path::SafeRelPath;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use crate::backend::{
    BoxFuture, FileEntry, FilePage, Object, Published, Source, StorageBackend, Stored, Tree,
};
use crate::error::{During as _, StorageError};
use crate::index::Index;
use crate::key::{DraftId, SiteKey, StoreId};
use crate::usage::{Changed, Free, Limits, Usage};
use folder::{FOLDER_MODE, Folder, Kind, PRIVATE_MODE, Probe, Step};
use upload::Upload;

/// What the file system with the directory `root` has left, for whoever does not have the store: it belongs to the one
/// process that opened it. Nothing is made or changed here.
///
/// # Errors
///
/// [`StorageError::Io`] when the directory is not there or the system does not say.
pub fn free_space(root: &Path) -> Result<Free, StorageError> {
    Folder::root(root, Probe::default())?.free()
}

/// The store's own directory. A site base cannot start with a dot.
const WORK: &str = ".work";

/// The file with the id of the store, in [`WORK`].
const ID: &str = "store-id";

/// The same while it is written.
const NEW_ID: &str = "store-id.new";

/// The file with which the operator says, on this very disk, that the store belongs to the database that opens it next.
const HANDED_OVER: &str = "hand-over";

/// How much of a file is in memory at a time.
const CHUNK_BYTES: usize = 65_536;

/// How long the files of a site stay after it was replaced or removed. A web server looks a path up and then
/// opens it; whoever has started with the old version finds its files for this long.
pub const DEFAULT_GRACE: Duration = Duration::from_secs(10);

/// Sites as directories of the local file system.
///
/// One process at a time: a second one is refused ([`StorageError::InUse`]). Cheap to clone; the clones
/// share the store.
#[derive(Debug, Clone)]
pub struct FsStorage {
    store: Arc<Store>,
}

/// A publish in two steps that was cut off and could be neither undone nor finished, see
/// [`FsStorage::unsettled`].
///
/// The names are for the operator: for a log only they read or a page only they see, never for a visitor.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Unsettled {
    /// The id of the draft that was published. The old version lies in `.work/moved/<id>`. Empty when it could not be
    /// read which publishes there are: then every change of a site is refused.
    pub draft: String,
    /// The sites whose old version lies there, as `<site base>/<name>`; normally one. Empty when nothing is left to
    /// move, or when the storage failed before it could be read.
    pub sites: Vec<String>,
    /// What stands in the place of the site, as a path below the root of the store. The site is not back until
    /// somebody takes that away; a directory there may be served in its stead.
    pub in_the_way: Option<String>,
    /// The site that should be there and is not, as a path below the root of the store: the publish has happened, and
    /// somebody took the new version away. The old one is kept until the new one is put back or the site is
    /// [removed](StorageBackend::remove).
    ///
    /// When this and `in_the_way` are `None`, the storage failed in another way, which the next
    /// [`sweep`](StorageBackend::sweep) reports.
    pub missing: Option<String>,
}

/// What a publish in two steps moved away below one site base.
#[derive(Debug)]
struct Away {
    base: OsString,
    folder: Folder,
    /// The names of the sites.
    names: Vec<OsString>,
}

/// What is known about a draft while it is used.
#[derive(Debug, Default)]
struct Draft {
    /// The names it holds; `None` until they are read from the disk, and again after a failure that may have
    /// left the disk different. Locked for as long as an operation changes or walks the draft, so only on
    /// blocking threads.
    index: Mutex<Option<Index>>,
    /// Bytes, for the check while a file is received. Locked for a moment only.
    ledger: Mutex<Ledger>,
    /// Whether somebody asked for it since the last sweep.
    used: AtomicBool,
}

/// The bytes of a draft.
#[derive(Debug, Default)]
struct Ledger {
    /// Of the files it holds.
    stored: u64,
    /// Of the files that are being received.
    arriving: u64,
}

/// The store.
///
/// **Order of the locks.** Whoever holds one takes only those that come later:
///
/// - `index` of one draft, then `switch`, then `reading`
/// - `emptying`, then `reading`; never together with `switch` or an `index`
///
/// Whoever has `reading` waits for none of these. `known`, `ledger`, `active`, `resting` and `unsettled` are held for
/// a moment each, and nobody waits for a lock of the list meanwhile.
#[derive(Debug)]
struct Store {
    /// Closing the file releases the lock.
    _lock: std::fs::File,
    probe: Probe,
    root: Folder,
    work: Folder,
    drafts: Folder,
    parts: Folder,
    moved: Folder,
    trash: Folder,
    /// Whether two directories can be swapped in one step here.
    swaps: bool,
    grace: Duration,
    /// Names for parts and trash.
    next: AtomicU64,
    known: Mutex<HashMap<DraftId, Arc<Draft>>>,
    /// Parts that are being received.
    active: Mutex<HashSet<String>>,
    /// Trash that was served a moment ago, and since when it is not.
    resting: Mutex<HashMap<OsString, Instant>>,
    /// The interrupted publishes that could not be settled when it was tried last, by the name in `moved`. By the
    /// empty name: that it could not be read which there are.
    unsettled: Mutex<BTreeMap<OsString, Unsettled>>,
    /// Held while the directory of a site is moved or a draft comes into being: one publish at a time.
    switch: Mutex<()>,
    /// Shared by everybody who reads a site, alone by whoever looks for trash to delete or makes a site a draft:
    /// a site that is replaced or taken offline while it is read is read to its end, unchanged. Held alone for a
    /// moment only, because `switch` may be held by whoever waits for it.
    reading: RwLock<()>,
    /// Held while trash is deleted, which can take long: one run at a time.
    emptying: Mutex<()>,
}

/// A panic while a lock was held is a bug; what the locks guard is read from the disk again when in doubt.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether trash that nobody serves since `age` may be deleted.
fn is_due(age: Duration, grace: Duration) -> bool {
    age >= grace
}

/// Whether an error of [`Folder::exchange`] says that it does not exist here.
fn cannot_exchange(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
    )
}

/// The place of a site below the root, for the operator.
fn place(base: impl AsRef<OsStr>, name: impl AsRef<OsStr>) -> String {
    let (base, name) = (base.as_ref(), name.as_ref());
    format!("{}/{}", base.to_string_lossy(), name.to_string_lossy())
}

/// The directory of a site in that of its base.
fn live(base: &Folder, site: &SiteKey) -> Result<Option<Folder>, StorageError> {
    tree::named(&place(site.base(), site.name()), base.folder(site.name()))
}

impl FsStorage {
    /// Opens the store in an existing directory and clears away what an interrupted process left behind. A
    /// publish that was cut off is undone or done, never half.
    ///
    /// The store also opens when that is not possible, because something stands in the place of a site: only that
    /// site is offline, and only its changes are refused. Look at [`unsettled`](Self::unsettled) after this call.
    /// Everything else that could not be cleared away is reported by the next [`sweep`](StorageBackend::sweep).
    ///
    /// `grace` is how long a replaced site stays readable for whoever has started to read it, normally
    /// [`DEFAULT_GRACE`]; [`sweep`](StorageBackend::sweep) deletes it after that.
    ///
    /// # Errors
    ///
    /// [`StorageError::InUse`] when another process has it open; [`StorageError::Foreign`] when something
    /// stands where the store keeps its own directories; [`StorageError::Io`] when the directory does not
    /// exist or cannot be written.
    pub async fn open(root: impl Into<PathBuf>, grace: Duration) -> Result<Self, StorageError> {
        Self::open_probed(root.into(), grace, Probe::default()).await
    }

    async fn open_probed(
        root: PathBuf,
        grace: Duration,
        probe: Probe,
    ) -> Result<Self, StorageError> {
        let store = run(move || Store::open(&root, grace, probe)).await?;
        Ok(Self {
            store: Arc::new(store),
        })
    }

    /// Whether a site is replaced in one step here.
    ///
    /// Linux swaps two directories on ext4, XFS, Btrfs, tmpfs and ZFS (from 2.2). Where that is missing (other
    /// systems, some network file systems) the old version is moved away and the new one moved in: for a moment
    /// between the two the site does not exist. A crash in that moment brings the old version back at the next
    /// [`open`](Self::open). Worth a warning at the start.
    #[must_use]
    pub fn replaces_in_one_step(&self) -> bool {
        self.store.swaps
    }

    /// The interrupted publishes that could be neither undone nor finished when it was tried last: at
    /// [`open`](Self::open), at a [`sweep`](StorageBackend::sweep) or before a change of a site. Normally none.
    ///
    /// Reads no disk and waits for nobody, so a health check or a metric may ask at any time.
    #[must_use]
    pub fn unsettled(&self) -> Vec<Unsettled> {
        lock(&self.store.unsettled).values().cloned().collect()
    }

    fn blocking<'a, T: Send + 'static>(
        &self,
        work: impl FnOnce(&Arc<Store>) -> Result<T, StorageError> + Send + 'static,
    ) -> BoxFuture<'a, T> {
        let store = Arc::clone(&self.store);
        Box::pin(run(move || work(&store)))
    }

    async fn receive(
        &self,
        draft: &DraftId,
        path: &SafeRelPath,
        limits: Limits,
        source: Source<'_>,
    ) -> Result<Stored, StorageError> {
        let (draft, path) = (draft.clone(), path.clone());
        let mut upload = self
            .blocking(move |store| Upload::begin(store, draft, path, limits))
            .await?;
        let mut file = tokio::fs::File::from_std(upload.file()?);
        file.set_max_buf_size(CHUNK_BYTES);
        let mut buffer = vec![0; CHUNK_BYTES];
        loop {
            let read = source
                .read(&mut buffer)
                .await
                .map_err(StorageError::Source)?;
            // Nothing read is the end; every other round has a chunk that is not empty.
            let chunk = NonZeroUsize::new(read).and_then(|read| buffer.get(..read.get()));
            let Some(chunk) = chunk else {
                break;
            };
            upload.reserve(chunk.len())?;
            self.store
                .probe
                .before(Step::Write, "")
                .during("writing a file")?;
            file.write_all(chunk).await.during("writing a file")?;
        }
        file.flush().await.during("writing a file")?;
        file.sync_all().await.during("writing a file")?;
        // Closed before it is renamed: Windows renames no open file.
        drop(file.into_std().await);
        run(move || upload.finish()).await
    }
}

/// Runs `work` on a blocking thread, to its end.
async fn run<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, StorageError> + Send + 'static,
) -> Result<T, StorageError> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => resume_unwind(panic),
            Err(error) => Err(io::Error::other(error)).during("shutting down"),
        },
    }
}

impl StorageBackend for FsStorage {
    fn create<'a>(&'a self, draft: &'a DraftId) -> BoxFuture<'a, ()> {
        let draft = draft.clone();
        self.blocking(move |store| store.create(&draft))
    }

    fn put<'a>(
        &'a self,
        draft: &'a DraftId,
        path: &'a SafeRelPath,
        limits: Limits,
        source: Source<'a>,
    ) -> BoxFuture<'a, Stored> {
        Box::pin(self.receive(draft, path, limits, source))
    }

    fn delete<'a>(&'a self, draft: &'a DraftId, path: &'a SafeRelPath) -> BoxFuture<'a, Changed> {
        let (draft, path) = (draft.clone(), path.clone());
        self.blocking(move |store| store.delete(&draft, &path))
    }

    fn lift<'a>(&'a self, draft: &'a DraftId, folder: &'a SafeRelPath) -> BoxFuture<'a, Changed> {
        let (draft, folder) = (draft.clone(), folder.clone());
        self.blocking(move |store| store.lift(&draft, &folder))
    }

    fn discard<'a>(&'a self, draft: &'a DraftId) -> BoxFuture<'a, ()> {
        let draft = draft.clone();
        self.blocking(move |store| store.discard(&draft))
    }

    fn forget<'a>(&'a self, draft: &'a DraftId) -> BoxFuture<'a, ()> {
        let draft = draft.clone();
        self.blocking(move |store| {
            store.forget(&draft);
            Ok(())
        })
    }

    fn publish<'a>(
        &'a self,
        draft: &'a DraftId,
        site: &'a SiteKey,
        limits: Limits,
    ) -> BoxFuture<'a, Published> {
        let (draft, site) = (draft.clone(), site.clone());
        self.blocking(move |store| store.publish(&draft, &site, limits))
    }

    fn unpublish<'a>(&'a self, site: &'a SiteKey, into: &'a DraftId) -> BoxFuture<'a, ()> {
        let (site, into) = (site.clone(), into.clone());
        self.blocking(move |store| store.unpublish(&site, &into))
    }

    fn remove<'a>(&'a self, site: &'a SiteKey) -> BoxFuture<'a, ()> {
        let site = site.clone();
        self.blocking(move |store| store.remove(&site))
    }

    fn get<'a>(&'a self, tree: &'a Tree, path: &'a SafeRelPath) -> BoxFuture<'a, Object> {
        let (tree, path) = (tree.clone(), path.clone());
        self.blocking(move |store| {
            let (file, size) = store.read(&tree, |folder| tree::find(folder, &path))?;
            let mut file = tokio::fs::File::from_std(file);
            file.set_max_buf_size(CHUNK_BYTES);
            Ok(Object {
                size,
                reader: Box::new(file),
            })
        })
    }

    fn stat<'a>(&'a self, tree: &'a Tree, path: &'a SafeRelPath) -> BoxFuture<'a, FileEntry> {
        let (tree, path) = (tree.clone(), path.clone());
        self.blocking(move |store| {
            let (_file, size) = store.read(&tree, |folder| tree::find(folder, &path))?;
            Ok(FileEntry { path, size })
        })
    }

    fn list<'a>(&'a self, tree: &'a Tree) -> BoxFuture<'a, Vec<FileEntry>> {
        let tree = tree.clone();
        self.blocking(move |store| {
            let mut files = store.read(&tree, tree::files)?;
            files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
            Ok(files)
        })
    }

    fn page<'a>(
        &'a self,
        tree: &'a Tree,
        after: Option<&'a str>,
        limit: NonZeroUsize,
    ) -> BoxFuture<'a, FilePage> {
        let (tree, after) = (tree.clone(), after.map(str::to_owned));
        self.blocking(move |store| {
            store.read(&tree, |folder| tree::page(folder, after.as_deref(), limit))
        })
    }

    fn usage<'a>(&'a self, tree: &'a Tree) -> BoxFuture<'a, Usage> {
        let tree = tree.clone();
        self.blocking(move |store| {
            let files = store.read(&tree, tree::files)?;
            Ok(tree::index(files)?.usage())
        })
    }

    fn drafts(&self) -> BoxFuture<'_, Vec<DraftId>> {
        self.blocking(|store| store.draft_ids())
    }

    fn sites(&self) -> BoxFuture<'_, Vec<SiteKey>> {
        self.blocking(|store| store.site_keys())
    }

    fn free(&self) -> BoxFuture<'_, Free> {
        self.blocking(|store| store.root.free())
    }

    fn id(&self) -> BoxFuture<'_, Option<StoreId>> {
        self.blocking(|store| store.id())
    }

    fn is_handed_over(&self) -> BoxFuture<'_, bool> {
        self.blocking(|store| match store.work.kind(HANDED_OVER)? {
            None => Ok(false),
            Some(Kind::File) => Ok(true),
            Some(_) => Err(StorageError::Foreign {
                path: place(WORK, HANDED_OVER),
            }),
        })
    }

    fn set_id<'a>(&'a self, id: &'a StoreId) -> BoxFuture<'a, ()> {
        let id = id.clone();
        self.blocking(move |store| store.set_id(&id))
    }

    fn sweep(&self) -> BoxFuture<'_, ()> {
        self.blocking(|store| store.sweep())
    }
}

impl Store {
    fn open(root: &Path, grace: Duration, probe: Probe) -> Result<Self, StorageError> {
        let root = Folder::root(root, probe.clone())?;
        let work = root.ensure(WORK, PRIVATE_MODE)?;
        let held = work.lock_file("lock")?;
        match held.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StorageError::InUse),
            Err(TryLockError::Error(error)) => return Err(error).during("locking the store"),
        }
        let trash = work.ensure("trash", PRIVATE_MODE)?;
        // Above every name that is there, so that nothing is ever renamed onto something else.
        let highest = trash
            .names()?
            .iter()
            .filter_map(|(name, _)| name.to_str()?.parse::<u64>().ok())
            .max();
        let next = AtomicU64::new(highest.map_or(0, |number| number.saturating_add(1)));
        // First of all: on a full disk nothing can be made, and this is what gives room. What cannot be deleted is tried again
        // below and by every sweep.
        clear(&trash, &next);
        // Nobody receives a file now, so every part is a leftover.
        if holds_something(&work, "parts")? {
            work.rename("parts", &trash, take_number(&next))?;
            clear(&trash, &next);
        }
        let mut store = Self {
            _lock: held,
            probe,
            drafts: work.ensure("drafts", PRIVATE_MODE)?,
            parts: work.ensure("parts", PRIVATE_MODE)?,
            moved: work.ensure("moved", PRIVATE_MODE)?,
            root,
            work,
            trash,
            swaps: false,
            grace,
            next,
            known: Mutex::default(),
            active: Mutex::default(),
            resting: Mutex::default(),
            unsettled: Mutex::default(),
            switch: Mutex::default(),
            reading: RwLock::default(),
            emptying: Mutex::default(),
        };
        store.swaps = store.can_swap()?;
        // What cannot be settled or deleted now is no reason not to start: one site must not take all others
        // offline. The next sweep tries again and reports it.
        let _unsettled = store.recover(&lock(&store.switch));
        let _leftover = store.empty_trash();
        Ok(store)
    }

    fn number(&self) -> String {
        take_number(&self.next)
    }

    /// Tries a swap on two empty directories: whether it works depends on the file system, not only on the
    /// system. A file system without modes cannot keep the mark, and without the mark a swap that was cut
    /// off could not be told from one that never happened. On a full disk nobody can try, and the way with two steps does.
    fn can_swap(&self) -> Result<bool, StorageError> {
        match self.try_swap() {
            Err(StorageError::Full) => Ok(false),
            tried => tried,
        }
    }

    fn try_swap(&self) -> Result<bool, StorageError> {
        let (a, b) = (self.number(), self.number());
        let marked = self.trash.make(&a, FOLDER_MODE)?;
        drop(self.trash.make(&b, FOLDER_MODE)?);
        marked.mark()?;
        if !marked.is_marked()? {
            return Ok(false);
        }
        match self.trash.exchange(&a, &self.trash, &b) {
            Ok(()) => Ok(true),
            Err(error) if cannot_exchange(&error) => Ok(false),
            Err(error) => Err(error).during("trying to swap two directories"),
        }
    }

    fn id(&self) -> Result<Option<StoreId>, StorageError> {
        use std::io::Read as _;

        let Some((file, _metadata)) = self.work.shared_file(ID)? else {
            return Ok(None);
        };
        let mut text = Vec::new();
        // A byte more than an id has shows that it is none, however long the file is.
        let _read = file
            .take(33)
            .read_to_end(&mut text)
            .during("reading the id of the store")?;
        let id = str::from_utf8(&text)
            .ok()
            .and_then(|text| StoreId::parse(text).ok());
        id.map(Some).ok_or_else(|| StorageError::Foreign {
            path: place(WORK, ID),
        })
    }

    /// Writes the id next to its place and moves it there, so that a crash leaves a whole one or none. Always in a new file: the
    /// old one may have a second name in a backup.
    fn set_id(&self, id: &StoreId) -> Result<(), StorageError> {
        use std::io::Write as _;

        let _switch = lock(&self.switch);
        if self.work.kind(NEW_ID)?.is_some() {
            self.work.delete_file(NEW_ID)?;
        }
        let mut file = self.work.create_file(NEW_ID, folder::FILE_MODE)?;
        self.probe
            .before(Step::Write, NEW_ID)
            .and_then(|()| file.write_all(id.as_str().as_bytes()))
            .and_then(|()| file.sync_all())
            .during("writing the id of the store")?;
        // Windows renames no open file.
        drop(file);
        self.work.rename(NEW_ID, &self.work, ID)?;
        self.work.sync()?;
        // Last: when it ends before this, the word of the operator still holds.
        if self.work.kind(HANDED_OVER)? == Some(Kind::File) {
            self.work.delete_file(HANDED_OVER)?;
            self.work.sync()?;
        }
        Ok(())
    }

    // ---- drafts ----

    fn known(&self, id: &DraftId) -> Arc<Draft> {
        let mut known = lock(&self.known);
        let draft = known.entry(id.clone()).or_default();
        draft.used.store(true, Ordering::Relaxed);
        Arc::clone(draft)
    }

    /// Forgets the drafts nobody uses and nobody has used since the last time. What they hold is read from the
    /// disk again when it is needed.
    fn forget_unused(&self) {
        // While the map is locked nobody gets a draft from it, so one that only the map has is in no use.
        lock(&self.known).retain(|_, draft| {
            draft.used.swap(false, Ordering::Relaxed) || Arc::strong_count(draft) > 1
        });
    }

    /// Forgets a draft that has no index (it is gone, or nothing was changed) and that nobody else uses.
    fn release(&self, id: &DraftId, draft: &Arc<Draft>) {
        let mut known = lock(&self.known);
        // Two: the map and the caller.
        if Arc::strong_count(draft) == 2 && lock(&draft.index).is_none() {
            let _draft = known.remove(id);
        }
    }

    /// Forgets what a draft holds. Whoever has a part for it on its way reads it from the disk again.
    fn forget(&self, id: &DraftId) {
        let draft = self.known(id);
        *lock(&draft.index) = None;
        self.release(id, &draft);
    }

    /// The directory of a draft.
    fn draft_folder(&self, id: &DraftId) -> Result<Folder, StorageError> {
        match self.drafts.folder(id.as_str())? {
            Some(folder) if !folder.is_marked()? => Ok(folder),
            _ => Err(StorageError::DraftNotFound),
        }
    }

    /// Changes a draft: nobody else changes it or walks through it meanwhile. After an error the disk is asked
    /// again what the draft holds.
    fn change<T>(
        &self,
        id: &DraftId,
        work: impl FnOnce(&mut Index, &Arc<Draft>) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        let draft = self.known(id);
        let mut slot = lock(&draft.index);
        let result = self
            .loaded(&mut slot, id, &draft)
            .and_then(|index| work(index, &draft));
        // These two are found out before anything is touched.
        let untouched = matches!(
            result,
            Ok(_) | Err(StorageError::Collision { .. } | StorageError::Limit(_))
        );
        if !untouched {
            *slot = None;
        }
        drop(slot);
        self.release(id, &draft);
        result
    }

    /// The names a draft holds, read from the disk when they are not known.
    fn loaded<'a>(
        &self,
        slot: &'a mut Option<Index>,
        id: &DraftId,
        draft: &Draft,
    ) -> Result<&'a mut Index, StorageError> {
        let index = if let Some(index) = slot.take() {
            index
        } else {
            let index = tree::index(tree::repair(&self.draft_folder(id)?)?)?;
            lock(&draft.ledger).stored = index.usage().bytes;
            index
        };
        Ok(slot.insert(index))
    }

    fn create(&self, id: &DraftId) -> Result<(), StorageError> {
        let guard = lock(&self.switch);
        if self.drafts.kind(id.as_str())?.is_some() {
            // The attempt before may have made it and failed right here.
            self.drafts.sync()?;
            return Err(StorageError::DraftExists);
        }
        // A draft says that the publish under its id has not happened. When that one has, and its old version is
        // still there, a new draft would bring it back.
        self.settle_one(&guard, OsStr::new(id.as_str()))?;
        let _folder = self.drafts.make(id.as_str(), FOLDER_MODE)?;
        Ok(())
    }

    fn delete(&self, id: &DraftId, path: &SafeRelPath) -> Result<Changed, StorageError> {
        self.change(id, |index, draft| {
            let folder = self.draft_folder(id)?;
            let before = index.usage();
            if let Some(emptied) = index.remove(path) {
                tree::delete(folder, path, emptied)?;
                lock(&draft.ledger).stored = index.usage().bytes;
            } else {
                // The attempt before may have deleted it and failed at noting that on the disk.
                tree::note_deleted(folder, path)?;
            }
            Ok(Changed {
                before,
                after: index.usage(),
            })
        })
    }

    /// Two renames, because a directory cannot be swapped with one inside it: the draft goes to the parts, where nobody looks for
    /// drafts, and the directory in it becomes the draft. In between there is none, never one that is empty or half full.
    fn lift(&self, id: &DraftId, folder: &SafeRelPath) -> Result<Changed, StorageError> {
        self.change(id, |index, _draft| {
            let before = index.usage();
            let _after = index.only_folder(folder)?;
            // After the index: no draft of this id comes into being in between.
            let _guard = lock(&self.switch);
            let part = self.number();
            // A sweep leaves it alone meanwhile.
            let _new = lock(&self.active).insert(part.clone());
            let result = self.lift_through(&part, id, folder);
            let _active = lock(&self.active).remove(&part);
            result?;
            index.lift(folder);
            Ok(Changed {
                before,
                after: index.usage(),
            })
        })
    }

    fn lift_through(
        &self,
        part: &str,
        id: &DraftId,
        folder: &SafeRelPath,
    ) -> Result<(), StorageError> {
        self.drafts.rename(id.as_str(), &self.parts, part)?;
        let outer = self
            .parts
            .folder(part)?
            .ok_or(StorageError::DraftNotFound)?;
        outer.rename(folder.as_str(), &self.drafts, id.as_str())?;
        // Closed before it is deleted: Windows deletes no open directory.
        drop(outer);
        self.drafts.sync()?;
        // When this fails, the next sweep does it: a part whose name is not active is a leftover.
        let _later = self.parts.delete_folder(part);
        Ok(())
    }

    fn discard(&self, id: &DraftId) -> Result<(), StorageError> {
        let draft = self.known(id);
        let mut slot = lock(&draft.index);
        *slot = None;
        let result = self.throw_away(id);
        drop(slot);
        self.release(id, &draft);
        result?;
        // The draft is gone. What cannot be deleted, of this one or of others, is reported by the next sweep.
        let _leftover = self.empty_trash();
        Ok(())
    }

    /// Moves a draft to the trash, if there is one. The caller has locked its index.
    fn throw_away(&self, id: &DraftId) -> Result<(), StorageError> {
        // After the index. Until the draft is moved: nobody else settles or clears away in between.
        let guard = lock(&self.switch);
        // The draft is what says that a publish has not happened: without it the version that was moved away
        // for the publish would be taken for replaced. So that one goes back first, or the draft stays. Without a
        // draft the publish has happened, and what it replaced goes once the disk knows that.
        self.settle_one(&guard, OsStr::new(id.as_str()))?;
        if self.drafts.kind(id.as_str())?.is_some() {
            // What stands here may be the version the publish replaced: it was served a moment ago, and the disk
            // may not know yet that it is replaced.
            let replaced = self.is_replaced(id.as_str())?;
            if replaced {
                self.sync_sites()?;
            }
            self.discard_folder(&self.drafts, id.as_str(), replaced)?;
        }
        drop(guard);
        // Also when it is not there: the attempt before may have failed right here.
        self.drafts.sync()
    }

    // ---- sites ----

    fn publish(
        &self,
        id: &DraftId,
        site: &SiteKey,
        limits: Limits,
    ) -> Result<Published, StorageError> {
        let draft = self.known(id);
        let mut slot = lock(&draft.index);
        // Not what is remembered: what is served has to be looked at, file by file.
        *slot = None;
        let result = self.loaded(&mut slot, id, &draft).and_then(|index| {
            let usage = index.usage();
            limits.check(usage).map_err(StorageError::Limit)?;
            let replaced = self.switch(id, site)?;
            Ok(Published { usage, replaced })
        });
        // Gone, or to be looked at again.
        *slot = None;
        drop(slot);
        self.release(id, &draft);
        if matches!(result, Err(StorageError::DraftNotFound)) {
            // That is how a caller learns that it has happened.
            self.note(site)?;
        }
        result
    }

    /// Notes on the disk what the calls before did to `site` and to the drafts: the last one may have done its work
    /// and failed right there.
    fn note(&self, site: &SiteKey) -> Result<(), StorageError> {
        if let Some(base) = self.root.directory(site.base())? {
            base.sync()?;
        }
        self.drafts.sync()
    }

    /// Puts the directory of a draft where the site is; says whether there was one. The caller has locked the
    /// index of the draft.
    fn switch(&self, id: &DraftId, site: &SiteKey) -> Result<bool, StorageError> {
        // After the index.
        let guard = lock(&self.switch);
        self.settle_for(&guard, site, Some(id))?;
        let base = self.root.ensure(site.base(), FOLDER_MODE)?;
        let live = live(&base, site)?;
        let replaced = match live {
            None if base.kind(site.name())?.is_some() => {
                return Err(StorageError::Foreign {
                    path: place(site.base(), site.name()),
                });
            }
            None => {
                // The directory of the base may be new, and noting it may have failed in the attempt before. First,
                // so that a site that is there is always in a directory the disk knows.
                self.root.sync()?;
                self.drafts.rename(id.as_str(), &base, site.name())?;
                false
            }
            Some(live) if self.swaps => {
                live.mark()?;
                live.sync()?;
                drop(live);
                self.drafts
                    .exchange(id.as_str(), &base, site.name())
                    .during("swapping two directories")?;
                true
            }
            Some(live) => {
                drop(live);
                if let Err(error) = self.switch_in_two_steps(id, site, &base) {
                    // Moves the old version back. When this fails too, it is done before the next change of a
                    // site and before the draft is discarded.
                    let _later = self.settle_one(&guard, OsStr::new(id.as_str()));
                    return Err(error);
                }
                true
            }
        };
        // Before the old version goes: a crash must not bring back the state in which it is needed.
        base.sync()?;
        self.drafts.sync()?;
        if replaced {
            // When this fails, the next sweep does it: the old version is marked, or stands in `moved` without a
            // draft.
            let _later = if self.swaps {
                self.discard_folder(&self.drafts, id.as_str(), true)
            } else {
                self.settle_one(&guard, OsStr::new(id.as_str()))
            };
        }
        Ok(replaced)
    }

    /// Moves the old version away and the new one in. In between there is no site;
    /// [`settle_one`](Self::settle_one) repairs a crash or an error there.
    fn switch_in_two_steps(
        &self,
        id: &DraftId,
        site: &SiteKey,
        base: &Folder,
    ) -> Result<(), StorageError> {
        let outer = self.moved.ensure(id.as_str(), PRIVATE_MODE)?;
        let away = outer.ensure(site.base(), PRIVATE_MODE)?;
        base.rename(site.name(), &away, site.name())?;
        away.sync()?;
        self.drafts.rename(id.as_str(), base, site.name())
    }

    /// Finishes every publish in two steps that was left halfway. Goes on after an error and returns the first one.
    fn settle(&self, switch: &MutexGuard<'_, ()>) -> Result<(), StorageError> {
        let mut result = Ok(());
        for id in self.waiting()? {
            result = result.and(self.settle_one(switch, &id));
        }
        result
    }

    /// The publishes in two steps that are to be settled, by the name in `moved`, with those that are not there any more:
    /// somebody took them away by hand, or the disk may not know yet that they are gone.
    fn waiting(&self) -> Result<Vec<OsString>, StorageError> {
        let listed = self
            .probe
            .before(Step::List, "")
            .during("reading a directory")
            .and_then(|()| self.moved.names());
        let mut unsettled = lock(&self.unsettled);
        match listed {
            Ok(names) => {
                let _unread = unsettled.remove(OsStr::new(""));
                let mut waiting: BTreeSet<OsString> = unsettled.keys().cloned().collect();
                waiting.extend(names.into_iter().map(|(name, _)| name));
                Ok(waiting.into_iter().collect())
            }
            Err(error) => {
                let unread = Unsettled {
                    draft: String::new(),
                    sites: Vec::new(),
                    in_the_way: None,
                    missing: None,
                };
                let _before = unsettled.insert(OsString::new(), unread);
                Err(error)
            }
        }
    }

    /// Like [`settle`](Self::settle), before `site` or the draft `id` changes. Reports only what concerns them:
    ///
    /// - The version of this site that was moved away. A change now, and a newer version or none would stand
    ///   where the old one comes back later.
    /// - The publish of this draft. With another site published from it the draft would be gone, and with it what says
    ///   that the old version has to come back.
    ///
    /// When it cannot be read what was moved away, it may be this site.
    fn settle_for(
        &self,
        switch: &MutexGuard<'_, ()>,
        site: &SiteKey,
        id: Option<&DraftId>,
    ) -> Result<(), StorageError> {
        let mut result = Ok(());
        for name in self.waiting()? {
            let away = self.away(&name)?;
            let concerned = id.is_some_and(|id| name == id.as_str())
                || away.iter().any(|away| {
                    away.base == site.base() && away.names.iter().any(|name| name == site.name())
                })
                || (away.is_empty() && self.was_away(&name, site));
            drop(away);
            let settled = self.settle_one(switch, &name);
            if concerned {
                result = result.and(settled);
            }
        }
        result
    }

    /// Whether the last attempt to settle the publish `id` found a version of `site` there.
    fn was_away(&self, id: &OsStr, site: &SiteKey) -> bool {
        let place = place(site.base(), site.name());
        lock(&self.unsettled)
            .get(id)
            .is_some_and(|publish| publish.sites.contains(&place))
    }

    /// What the publish of the draft `id` moved away. What is no directory is no version of a site.
    fn away(&self, id: &OsStr) -> Result<Vec<Away>, StorageError> {
        let mut found = Vec::new();
        let Some(outer) = self.moved.directory(id)? else {
            return Ok(found);
        };
        for (base, _) in outer.names()? {
            let Some(folder) = outer.directory(&base)? else {
                continue;
            };
            let names = folder.names()?.into_iter();
            let names = names.filter(|(_, kind)| *kind == Kind::Folder);
            found.push(Away {
                base,
                names: names.map(|(name, _)| name).collect(),
                folder,
            });
        }
        Ok(found)
    }

    /// Finishes the publish in two steps of one draft: while the draft exists, it has not happened, and the old
    /// version comes back; otherwise it goes to the trash, unless the new one is gone. Nothing to do is no error. After
    /// an error the next call goes on; until then it is in `unsettled`.
    fn settle_one(&self, _switch: &MutexGuard<'_, ()>, id: &OsStr) -> Result<(), StorageError> {
        let mut sites = Vec::new();
        let result = self.away(id).and_then(|away| {
            for Away { base, names, .. } in &away {
                sites.extend(names.iter().map(|name| place(base, name)));
            }
            self.finish(id, away)
        });
        let mut unsettled = lock(&self.unsettled);
        let _before = match &result {
            Ok(()) => unsettled.remove(id),
            Err(error) => {
                let (in_the_way, missing) = match error {
                    StorageError::Foreign { path } => (Some(path.clone()), None),
                    StorageError::Missing { path } => (None, Some(path.clone())),
                    _ => (None, None),
                };
                let entry = Unsettled {
                    draft: id.to_string_lossy().into_owned(),
                    sites,
                    in_the_way,
                    missing,
                };
                unsettled.insert(id.to_owned(), entry)
            }
        };
        drop(unsettled);
        result
    }

    /// The work of [`settle_one`](Self::settle_one).
    fn finish(&self, id: &OsStr, away: Vec<Away>) -> Result<(), StorageError> {
        if self.moved.kind(id)?.is_none() {
            // The attempt before may have moved it to the trash and failed at noting that.
            let noted = !lock(&self.unsettled).contains_key(id);
            return if noted { Ok(()) } else { self.moved.sync() };
        }
        if self.drafts.kind(id)?.is_some() {
            for away in &away {
                self.bring_back(away)?;
            }
        } else {
            for Away { base, names, .. } in &away {
                let folder = self.root.directory(base)?;
                for name in names {
                    let kind = match &folder {
                        Some(folder) => folder.kind(name)?,
                        None => None,
                    };
                    // The store takes no site away before this is settled, so somebody else did. The old version may
                    // be the only one that is left.
                    if kind != Some(Kind::Folder) {
                        return Err(StorageError::Missing {
                            path: place(base, name),
                        });
                    }
                }
                // The publish may have failed at noting on the disk that it has happened.
                if let Some(folder) = folder {
                    folder.sync()?;
                }
            }
            self.drafts.sync()?;
        }
        // Closed before it is moved: Windows moves no directory in which one is open.
        drop(away);
        self.discard_folder(&self.moved, id, true)?;
        // Before the site can be taken away: with it gone and this one back after a crash, the new version would
        // seem to be missing.
        self.moved.sync()
    }

    /// Throws away what is kept of `site` because the version that replaced it is missing.
    fn give_up(&self, site: &SiteKey) -> Result<(), StorageError> {
        let ids: Vec<OsString> = lock(&self.unsettled)
            .iter()
            .filter(|(_, publish)| publish.missing.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            for Away { base, folder, .. } in self.away(&id)? {
                if base == site.base() && folder.kind(site.name())?.is_some() {
                    self.discard_folder(&folder, site.name(), true)?;
                }
            }
        }
        Ok(())
    }

    /// Moves the sites of one base back to their places. `Ok` says that all of them are there, also on the disk.
    fn bring_back(&self, away: &Away) -> Result<(), StorageError> {
        // Without its only site the directory looks empty, and somebody may have deleted it.
        let to = self.root.ensure(&away.base, FOLDER_MODE)?;
        // First, as in a publish: a site that is there is always in a directory the disk knows. Noting it may have
        // failed in the attempt before.
        self.root.sync()?;
        for name in &away.names {
            // A directory is no newer version either: nobody publishes this site until the old one is back, and
            // no draft comes into being under an id that has something here.
            if to.kind(name)?.is_some() {
                return Err(StorageError::Foreign {
                    path: place(&away.base, name),
                });
            }
            away.folder.rename(name, &to, name)?;
        }
        // Also when it is back already: the attempt before may have failed right here.
        to.sync()
    }

    fn unpublish(&self, site: &SiteKey, into: &DraftId) -> Result<(), StorageError> {
        let guard = lock(&self.switch);
        if self.drafts.kind(into.as_str())?.is_some() {
            // This says that it is done, so the disk has to know it.
            self.note(site)?;
            return Err(StorageError::DraftExists);
        }
        self.settle_for(&guard, site, Some(into))?;
        let base = self
            .root
            .folder(site.base())?
            .ok_or(StorageError::SiteNotFound)?;
        let live = live(&base, site)?.ok_or(StorageError::SiteNotFound)?;
        // A publish that failed may have marked it. A draft with the mark is thrown away, so the disk has to
        // know that it is gone before the site becomes a draft.
        live.set_mode(FOLDER_MODE)?;
        live.sync()?;
        drop(live);
        // A draft can be changed, so whoever walks through the site finishes first. After `switch`: whoever has
        // `reading` never waits for `switch`, and nobody keeps it while deleting trash.
        let alone = self.reading.write().unwrap_or_else(PoisonError::into_inner);
        base.rename(site.name(), &self.drafts, into.as_str())?;
        drop(alone);
        self.drafts.sync()?;
        base.sync()
    }

    fn remove(&self, site: &SiteKey) -> Result<(), StorageError> {
        let guard = lock(&self.switch);
        match self.settle_for(&guard, site, None) {
            // It is gone already, and what is kept of it goes with it.
            Err(StorageError::Missing { .. }) => {
                self.give_up(site)?;
                self.settle_for(&guard, site, None)?;
            }
            settled => settled?,
        }
        let Some(base) = self.root.folder(site.base())? else {
            return Ok(());
        };
        if base.kind(site.name())?.is_some() {
            self.discard_folder(&base, site.name(), true)?;
        }
        // Also when it is not there: the attempt before may have failed right here.
        base.sync()
    }

    /// Reads a tree that does not change until `work` is done.
    fn read<T>(
        &self,
        tree: &Tree,
        work: impl FnOnce(&Folder) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        match tree {
            Tree::Draft(id) => {
                let draft = self.known(id);
                let slot = lock(&draft.index);
                let result = self.draft_folder(id).and_then(|folder| work(&folder));
                drop(slot);
                self.release(id, &draft);
                result
            }
            Tree::Site(site) => {
                // The last lock: `work` takes none.
                let _reading = self.reading.read().unwrap_or_else(PoisonError::into_inner);
                let live = match self.root.folder(site.base())? {
                    Some(base) => live(&base, site)?,
                    None => None,
                };
                work(&live.ok_or(StorageError::SiteNotFound)?)
            }
        }
    }

    fn draft_ids(&self) -> Result<Vec<DraftId>, StorageError> {
        let _switch = lock(&self.switch);
        let mut ids = Vec::new();
        for (name, _) in self.drafts.names()? {
            let Some(id) = name.to_str().and_then(|name| DraftId::parse(name).ok()) else {
                continue;
            };
            match self.draft_folder(&id) {
                Ok(_) => ids.push(id),
                Err(StorageError::DraftNotFound) => {}
                Err(error) => return Err(error),
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    /// Names that are no site are skipped: a volume has a `lost+found`.
    fn site_keys(&self) -> Result<Vec<SiteKey>, StorageError> {
        let _switch = lock(&self.switch);
        let mut keys = Vec::new();
        for base in self.bases()? {
            let Some(folder) = self.root.directory(&base)? else {
                continue;
            };
            for (name, kind) in folder.names()? {
                let key = name.to_str().map(|name| SiteKey::new(&base, name));
                if let (Some(Ok(key)), Kind::Folder) = (key, kind) {
                    keys.push(key);
                }
            }
        }
        keys.sort_unstable();
        Ok(keys)
    }

    /// The names in the root that are a site base. The rest is not ours: a volume has a `lost+found`.
    fn bases(&self) -> Result<Vec<String>, StorageError> {
        let names = self.root.names()?.into_iter();
        let bases = names.filter_map(|(name, _)| name.into_string().ok());
        Ok(bases
            .filter(|base| SiteKey::new(base, "x").is_ok())
            .collect())
    }

    /// Notes on the disk what happened to any site and to the drafts.
    fn sync_sites(&self) -> Result<(), StorageError> {
        for base in self.bases()? {
            if let Some(folder) = self.root.directory(&base)? {
                folder.sync()?;
            }
        }
        self.drafts.sync()
    }

    // ---- cleaning up ----

    /// Moves a directory, or whatever stands there, to the trash. `served` says that somebody may be reading
    /// it: it rests before it is deleted.
    fn discard_folder(
        &self,
        from: &Folder,
        name: impl AsRef<OsStr>,
        served: bool,
    ) -> Result<(), StorageError> {
        let number = self.number();
        if served {
            // Before the move: nobody may find it in the trash and take it for something nobody reads.
            let _new = lock(&self.resting).insert(number.clone().into(), Instant::now());
        }
        let result = from.rename(name, &self.trash, &number);
        if result.is_err() {
            let _since = lock(&self.resting).remove(OsStr::new(&number));
        }
        result
    }

    /// Settles interrupted publishes and throws replaced versions away. Goes on after an error and returns the first
    /// one.
    fn recover(&self, switch: &MutexGuard<'_, ()>) -> Result<(), StorageError> {
        let settled = self.settle(switch);
        settled.and(self.clear_replaced())
    }

    /// Whether the version that a publish replaced stands in the place of the draft `id`.
    fn is_replaced(&self, id: impl AsRef<OsStr>) -> Result<bool, StorageError> {
        let folder = self.drafts.directory(id)?;
        folder.map_or(Ok(false), |folder| folder.is_marked())
    }

    /// Throws away the versions that stand in the place of the draft that replaced them. The caller holds `switch`.
    fn clear_replaced(&self) -> Result<(), StorageError> {
        let mut result = Ok(());
        let mut replaced = Vec::new();
        for (name, _) in self.drafts.names()? {
            match self.is_replaced(&name) {
                Ok(true) => replaced.push(name),
                Ok(false) => {}
                Err(error) => result = result.and(Err(error)),
            }
        }
        if replaced.is_empty() {
            return result;
        }
        // The publish did not get to it, or it failed there. Which site it was nobody knows any more.
        self.sync_sites()?;
        for name in replaced {
            result = result.and(self.discard_folder(&self.drafts, &name, true));
        }
        result
    }

    /// Clears everything away that it can, and returns the first error after that.
    fn sweep(&self) -> Result<(), StorageError> {
        self.forget_unused();
        let recovered = self.recover(&lock(&self.switch));
        let parts = self.clear_parts();
        let emptied = self.empty_trash();
        recovered.and(parts).and(emptied)
    }

    /// Throws away the parts of uploads that have ended.
    fn clear_parts(&self) -> Result<(), StorageError> {
        let mut result = Ok(());
        for (name, _) in self.parts.names()? {
            let active = name
                .to_str()
                .is_some_and(|name| lock(&self.active).contains(name));
            // One that is not active any more was stored or deleted already, or its deletion failed.
            if !active && self.parts.kind(&name)?.is_some() {
                result = result.and(self.discard_folder(&self.parts, &name, false));
            }
        }
        result
    }

    /// Deletes the trash, except what still rests. Goes on after an error and returns the first one. The caller
    /// holds no lock.
    fn empty_trash(&self) -> Result<(), StorageError> {
        // Two runs would delete the same names.
        let _emptying = lock(&self.emptying);
        // `reading` is free again after this line: an `unpublish` waits for it and keeps every other change of a
        // site waiting.
        let mut names =
            self.due_trash(&self.reading.write().unwrap_or_else(PoisonError::into_inner))?;
        let mut result = Ok(());
        while let Some(name) = names.pop() {
            result = result.and(destroy(&self.trash, &self.next, &name, &mut names));
        }
        result
    }

    /// The names of the trash that may be deleted. While `reading` is held alone nobody reads any of them, and
    /// nobody finds them afterwards: a reader looks only where sites are served.
    fn due_trash(&self, _alone: &RwLockWriteGuard<'_, ()>) -> Result<Vec<OsString>, StorageError> {
        let mut names = Vec::new();
        for (name, _) in self.trash.names()? {
            let mut resting = lock(&self.resting);
            if let Some(since) = resting.get(&name) {
                if !is_due(since.elapsed(), self.grace) {
                    continue;
                }
                let _since = resting.remove(&name);
            }
            names.push(name);
        }
        Ok(names)
    }
}

/// A name for the trash that nothing has.
fn take_number(next: &AtomicU64) -> String {
    next.fetch_add(1, Ordering::Relaxed).to_string()
}

/// Whether there is anything at `name` but an empty directory.
fn holds_something(folder: &Folder, name: &str) -> Result<bool, StorageError> {
    match folder.kind(name)? {
        None => Ok(false),
        Some(Kind::Folder) => {
            let inside = folder.folder(name)?;
            inside.map_or(Ok(false), |inside| Ok(!inside.names()?.is_empty()))
        }
        Some(_) => Ok(true),
    }
}

/// Deletes what it can of the trash before anybody uses the store.
fn clear(trash: &Folder, next: &AtomicU64) {
    let Ok(found) = trash.names() else {
        return;
    };
    let mut names: Vec<OsString> = found.into_iter().map(|(name, _)| name).collect();
    while let Some(name) = names.pop() {
        let _later = destroy(trash, next, &name, &mut names);
    }
}

/// Deletes one name of the trash. The directories in it become names of the trash themselves, so
/// neither the stack nor the number of open directories grows with the depth.
fn destroy(
    trash: &Folder,
    next: &AtomicU64,
    name: &OsStr,
    more: &mut Vec<OsString>,
) -> Result<(), StorageError> {
    match trash.kind(name)? {
        None => return Ok(()),
        Some(Kind::Folder) => {}
        Some(_) => return trash.delete_file(name),
    }
    let Some(folder) = trash.folder(name)? else {
        return Ok(());
    };
    for (child, kind) in folder.names()? {
        if kind == Kind::Folder {
            let number = take_number(next);
            folder.rename(&child, trash, &number)?;
            more.push(number.into());
        } else {
            folder.delete_file(&child)?;
        }
    }
    drop(folder);
    trash.delete_folder(name)
}

#[cfg(test)]
#[path = "../fs_tests.rs"]
mod tests;
