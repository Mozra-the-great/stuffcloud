//! The interface every storage backend implements.

use std::fmt;
use std::future::Future;
use std::num::NonZeroUsize;
use std::pin::Pin;

use stuffcloud_core::path::SafeRelPath;
use tokio::io::AsyncRead;

use crate::error::StorageError;
use crate::key::{DraftId, SiteKey, StoreId};
use crate::usage::{Changed, Free, Limits, Usage};

/// The future of a storage operation. A type of its own keeps [`StorageBackend`] usable as `dyn`, so a
/// handler can be tested with a backend that fails on demand.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, StorageError>> + Send + 'a>>;

/// The content of a file on its way into the store.
pub type Source<'a> = &'a mut (dyn AsyncRead + Send + Unpin);

/// A tree of files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tree {
    /// Files nobody serves.
    Draft(DraftId),
    /// Files that are served.
    Site(SiteKey),
}

/// One file of a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Its path in the tree.
    pub path: SafeRelPath,
    /// Its size in bytes.
    pub size: u64,
}

/// Some files of a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePage {
    /// The files, sorted by path.
    pub files: Vec<FileEntry>,
    /// Whether the tree has files after the last one of them.
    pub more: bool,
}

/// An opened file.
pub struct Object {
    /// Its size in bytes.
    pub size: u64,
    /// Its content. It stays the content of this file until it is read to the end, whatever is published,
    /// removed or deleted in the meantime.
    pub reader: Box<dyn AsyncRead + Send + Unpin>,
}

impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Object")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// A file that was stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    /// Its size in bytes.
    pub size: u64,
    /// What it did to the draft. A file that was replaced does not count any more.
    pub change: Changed,
}

/// What a publish did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Published {
    /// What the site uses now, counted from the files that are served, not from what was announced.
    pub usage: Usage,
    /// Whether the site was published before.
    pub replaced: bool,
}

/// Where the files of hosted sites are kept.
///
/// Contract, checked by `tests/contract` for every implementation:
///
/// - An operation that returned `Ok` survives a crash of the process and of the machine.
/// - An operation that failed, was dropped halfway or was cut off by a crash changed nothing or
///   everything. For the ones that move a tree the draft tells which: **while the draft exists, the publish
///   has not happened** (and the unpublish has). It cannot be turned round: a draft that was never made is missing
///   as well, so the caller has to know that it had come to the publish (ADR 0049, second and third addendum).
/// - An operation whose future is dropped may go on. What the draft says is final only when no call is running any more: so
///   whoever publishes waits for the result in a task of its own, not in the one of a request that can be dropped.
/// - A call that is repeated after an error and answers that its work is done says so only when that lasts, like
///   `Ok`.
/// - A reader of a site sees one whole version, the old or the new one.
/// - A limit is checked before the byte that exceeds it is written.
pub trait StorageBackend: Send + Sync {
    /// Starts an empty draft.
    ///
    /// Errors: [`StorageError::DraftExists`]; [`StorageError::Foreign`] or [`StorageError::Missing`] while an earlier
    /// publish under this id cannot be settled.
    fn create<'a>(&'a self, draft: &'a DraftId) -> BoxFuture<'a, ()>;

    /// Stores `source` as the file `path` of a draft and returns its size and what the draft uses. A file that is there is
    /// replaced, at the end and in one step. Memory use does not depend on the size.
    ///
    /// `limits` are those of the whole draft after the call; a file that is replaced does not count
    /// against them. Several puts into one draft may run at once and respect the limits together.
    ///
    /// Errors: [`StorageError::DraftNotFound`], [`StorageError::Collision`], [`StorageError::Limit`],
    /// [`StorageError::Source`], [`StorageError::Full`]. After each of them the draft is as it was. After
    /// [`StorageError::Io`] nobody knows whether the file is there: a storage that gets full in the moment the file is put in
    /// its place is reported as such an error.
    fn put<'a>(
        &'a self,
        draft: &'a DraftId,
        path: &'a SafeRelPath,
        limits: Limits,
        source: Source<'a>,
    ) -> BoxFuture<'a, Stored>;

    /// Deletes a file of a draft and says what the draft uses; one that is not there is no error.
    ///
    /// Errors: [`StorageError::DraftNotFound`].
    fn delete<'a>(&'a self, draft: &'a DraftId, path: &'a SafeRelPath) -> BoxFuture<'a, Changed>;

    /// Makes the directory `folder` at the top of a draft the draft itself: `folder/a` is `a` afterwards. Everything else in the
    /// draft has to be gone before, or it is [`StorageError::Collision`] with one of the others.
    ///
    /// **Only for a draft that is thrown away when this fails**: after any other error, and after a crash, it may have no files or
    /// be gone, so [`discard`](Self::discard) it. Nobody may put a file into it meanwhile.
    ///
    /// Errors: [`StorageError::DraftNotFound`], [`StorageError::FileNotFound`] when there is no such directory,
    /// [`StorageError::Collision`]; the draft is as it was after these.
    fn lift<'a>(&'a self, draft: &'a DraftId, folder: &'a SafeRelPath) -> BoxFuture<'a, Changed>;

    /// Deletes a draft with all its files; one that is not there is no error. Never touches a site, also not
    /// after a publish of the draft that failed. After an error the draft may still be there, or be back after a
    /// crash; calling it again until it returns `Ok` settles both.
    fn discard<'a>(&'a self, draft: &'a DraftId) -> BoxFuture<'a, ()>;

    /// Frees the memory in which the store remembers what the draft holds, for a caller that has put many files into it and is done.
    /// Changes nothing else: what is needed later is read from the disk again. One that is not there is no error.
    fn forget<'a>(&'a self, draft: &'a DraftId) -> BoxFuture<'a, ()>;

    /// Makes the draft the site, in one step, instead of what was served there. The draft is gone
    /// afterwards. Of two publishes of one site at once, the later one stays, whole.
    ///
    /// Errors: [`StorageError::DraftNotFound`] (a repeated call after an error that gets it has already done its
    /// work, and that lasts; after a restart it is repeated for the same reason), [`StorageError::Limit`],
    /// [`StorageError::Foreign`] and [`StorageError::Missing`]; the site and the draft stay as they are.
    fn publish<'a>(
        &'a self,
        draft: &'a DraftId,
        site: &'a SiteKey,
        limits: Limits,
    ) -> BoxFuture<'a, Published>;

    /// Takes a site offline, in one step, and keeps its files as the new draft `into`, from where it can be
    /// published again or discarded.
    ///
    /// Errors: [`StorageError::DraftExists`] (checked first: a repeated call after a crash that gets it has
    /// already done its work), [`StorageError::SiteNotFound`], [`StorageError::Missing`].
    fn unpublish<'a>(&'a self, site: &'a SiteKey, into: &'a DraftId) -> BoxFuture<'a, ()>;

    /// Takes a site offline, in one step, and deletes its files; one that is not published is no error. Also deletes a
    /// version that is kept because the one that replaced it is [missing](StorageError::Missing).
    fn remove<'a>(&'a self, site: &'a SiteKey) -> BoxFuture<'a, ()>;

    /// Opens a file.
    ///
    /// Errors: [`StorageError::FileNotFound`], and what [`usage`](Self::usage) has.
    fn get<'a>(&'a self, tree: &'a Tree, path: &'a SafeRelPath) -> BoxFuture<'a, Object>;

    /// Looks a file up without reading it.
    ///
    /// Errors: as [`get`](Self::get).
    fn stat<'a>(&'a self, tree: &'a Tree, path: &'a SafeRelPath) -> BoxFuture<'a, FileEntry>;

    /// All files of a tree, sorted by path. For a client that is [`page`](Self::page): a tree can have so many that the
    /// lists of a few requests fill the memory.
    ///
    /// Errors: as [`usage`](Self::usage).
    fn list<'a>(&'a self, tree: &'a Tree) -> BoxFuture<'a, Vec<FileEntry>>;

    /// The first `limit` files of a tree whose path is greater than `after`, by path. It looks at all files, and keeps no
    /// more in memory than it returns.
    ///
    /// Errors: as [`usage`](Self::usage).
    fn page<'a>(
        &'a self,
        tree: &'a Tree,
        after: Option<&'a str>,
        limit: NonZeroUsize,
    ) -> BoxFuture<'a, FilePage>;

    /// What a tree uses, counted from the files that are there: it is right after every failure.
    ///
    /// Errors: [`StorageError::DraftNotFound`], [`StorageError::SiteNotFound`], [`StorageError::Foreign`].
    fn usage<'a>(&'a self, tree: &'a Tree) -> BoxFuture<'a, Usage>;

    /// The ids of all drafts, sorted, to find leftovers: drafts the database does not know.
    ///
    /// **Whoever deletes by comparing two lists can delete what was made in between**, so:
    ///
    /// - List the store first, then read the database. The other way round, a draft that came into being between
    ///   the two looks like a leftover.
    /// - Write the intention into the database before the call here: the id before [`create`](Self::create) and
    ///   [`unpublish`](Self::unpublish), the site before [`publish`](Self::publish). Then nothing in use is
    ///   unknown.
    /// - Delete only what was unknown for a while, in more than one comparison.
    /// - Never delete many at once: when much is unknown, the database is the wrong one. After an older
    ///   copy of it was restored, everything newer looks like a leftover. Stop and ask the operator.
    fn drafts(&self) -> BoxFuture<'_, Vec<DraftId>>;

    /// All published sites, sorted, to find leftovers: sites the database does not know. The rules of
    /// [`drafts`](Self::drafts) hold here all the more, because a removed site does not come back.
    fn sites(&self) -> BoxFuture<'_, Vec<SiteKey>>;

    /// What there is room for at this moment. Whoever stores something asks first and leaves a reserve: the database may be on
    /// the same disk, and deleting needs room too.
    fn free(&self) -> BoxFuture<'_, Free>;

    /// The id of the store; `None` when it never got one.
    ///
    /// Errors: [`StorageError::Foreign`] when what stands there is no id.
    fn id(&self) -> BoxFuture<'_, Option<StoreId>>;

    /// Whether the operator wants the store to be taken as it is, whatever its id says. True until the next
    /// [`set_id`](Self::set_id).
    ///
    /// Errors: [`StorageError::Foreign`] when something stands in the place of this word that is none.
    fn is_handed_over(&self) -> BoxFuture<'_, bool>;

    /// Gives the store its id. The caller has made sure that it belongs to the database that has the same.
    fn set_id<'a>(&'a self, id: &'a StoreId) -> BoxFuture<'a, ()>;

    /// Deletes what replaced and removed sites and interrupted operations left behind, all that it can, and
    /// returns the first error after that. Safe at any time; has to run regularly, because the files of a replaced site stay for a
    /// moment, and because what is remembered about a draft goes here when nobody uses it any more.
    fn sweep(&self) -> BoxFuture<'_, ()>;
}
