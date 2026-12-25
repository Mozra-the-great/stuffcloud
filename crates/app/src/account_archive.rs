//! The copy of an account with the files of its sites (#49, ADR 0058): a ZIP archive that is made while it is sent.
//!
//! - **One file after the other** goes from the store to the client. Neither a second copy on the disk nor a whole file in memory;
//!   what stays is the directory of the archive, a line for each file, and that has a limit ([`CopyLimits`]).
//! - **The document comes last**, so it says what is really in the archive: for every site the folder of its files, or why
//!   they are left out. The same document without files is [`crate::account_data`].
//! - **A copy that breaks off never looks whole**: the connection ends as a broken transfer, and an archive without its end is
//!   none. It breaks off when the store or the database fails, when a site changes while its files are sent, when the
//!   session ends, and when the client is too slow.
//! - **Only files of the account.** A name can belong to somebody else a moment later. So each file is opened first, then the
//!   database is asked whether the site is still there and still the same, and only then the file is sent: it was opened while the site
//!   was the account's.
//! - The place of a copy ([`crate::hosting::Hosting::begin_copy`]) belongs to the task that sends it, and that task never gives up a call
//!   of the store.

use std::time::Duration;

use axum::body::Bytes;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::site_state::{SiteState, Version};
use stuffcloud_core::zip::{BLOCK_BYTES, DosTime, Entry, EntryName, ZipWriter};
use stuffcloud_db::{AccountData, Site, Whose};
use stuffcloud_storage::{DraftId, FileEntry, Object, SiteKey, StorageBackend, StorageError, Tree};
use time::OffsetDateTime;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::account_data::{ExportedTree, Files, FilesLeftOut, Piece, Pieces, Sent, SiteFiles};
use crate::auth::Authentication;
use crate::hosting::{CopyLimits, Place};
use crate::state::AppState;

/// The name of the document in the archive.
pub(crate) const DOCUMENT_NAME: &str = "account.json";

/// How often a site that changes at this moment is looked at again before the copy breaks off, and after what time.
const ATTEMPTS: u32 = 20;
const PAUSE: Duration = Duration::from_millis(250);

/// What the log says when the store fails here.
const DOING: &str = "copying an account";

/// The most that is handed to the client at once.
const PIECE_BYTES: usize = 64 * 1024;

/// A copy that is about to be sent.
pub(crate) struct Copy {
    pub(crate) state: AppState,
    /// Who asked for it.
    pub(crate) caller: Authentication,
    pub(crate) data: AccountData,
    pub(crate) now: i64,
    pub(crate) place: Place,
}

/// The copy breaks off. Why is in the log when the operator can do something about it.
struct Stopped;

/// The way to the client.
struct Outlet {
    client: mpsc::Sender<Sent>,
    limits: CopyLimits,
    began: Instant,
    sent: u64,
}

impl Outlet {
    /// Hands `bytes` over, each piece when the client took the one before.
    async fn give(&mut self, bytes: Vec<u8>) -> Result<(), Stopped> {
        let mut rest = Bytes::from(bytes);
        while !rest.is_empty() {
            let piece = rest.split_to(rest.len().min(PIECE_BYTES));
            let length = u64::try_from(piece.len()).unwrap_or(u64::MAX);
            let taken =
                tokio::time::timeout(self.limits.stalled, self.client.send(Sent::Data(piece)));
            if !matches!(taken.await, Ok(Ok(()))) {
                return Err(Stopped);
            }
            self.sent = self.sent.saturating_add(length);
            if self.limits.too_slow(self.began.elapsed(), self.sent) {
                return Err(Stopped);
            }
        }
        Ok(())
    }
}

/// The time of the entries: that of the copy, in UTC.
fn time_of(now: i64) -> DosTime {
    OffsetDateTime::from_unix_timestamp(now.div_euclid(1000)).map_or(DosTime::EARLIEST, |at| {
        DosTime::new((at.year(), at.month().into(), at.day()), at.to_hms())
    })
}

/// The folder of a site in the archive. A host name is a safe name for a folder, unless its first label is one of the
/// devices of Windows; those get an underscore, which no host name has.
fn folder_of(site: &Site, version: &str) -> Option<SafeRelPath> {
    let folder = |address: &str| SafeRelPath::parse(&format!("sites/{address}/{version}")).ok();
    folder(&site.address).or_else(|| folder(&format!("_{}", site.address)))
}

/// Whether the site has a published version. What the store has under the name of one that was never published is not of
/// this site.
pub(crate) fn is_published(site: &Site) -> bool {
    site.state != SiteState::Draft
}

/// One version of a site that goes into the archive.
struct Part {
    tree: Tree,
    folder: SafeRelPath,
    files: Result<Vec<FileEntry>, FilesLeftOut>,
}

struct Sender<'a> {
    state: &'a AppState,
    caller: &'a Authentication,
    user_id: i64,
    files: &'a dyn StorageBackend,
    archive: &'a mut ZipWriter,
    outlet: &'a mut Outlet,
}

impl Sender<'_> {
    fn failed(&self, error: &StorageError) -> Stopped {
        self.state.hosting().note_failure(DOING, error);
        Stopped
    }

    /// The site as it is now, if it is still the account's and whoever asked for the copy may still have it.
    async fn read(&self, id: i64) -> Result<Option<Site>, Stopped> {
        let whose = Whose::Account(self.user_id);
        self.state
            .db_as(self.caller, move |db| {
                db.check_caller()?;
                db.site_by_id(id, whose)
            })
            .await
            .map_err(|_said_already| Stopped)
    }

    /// Whether the site and its versions are the same as before. New files in a draft do not count.
    async fn is_unchanged(&self, site: &Site) -> Result<bool, Stopped> {
        let now = self.read(site.id).await?;
        Ok(now.is_some_and(|now| now.etag() == site.etag()))
    }

    /// The files of a version.
    async fn part(&self, tree: Tree, folder: Option<SafeRelPath>) -> Result<Part, Stopped> {
        let files = match self.files.list(&tree).await {
            Ok(files) => Ok(files),
            // The database is asked next: maybe the version is gone. If not, its files are.
            Err(StorageError::SiteNotFound | StorageError::DraftNotFound) => {
                Err(FilesLeftOut::Lost)
            }
            Err(error) => return Err(self.failed(&error)),
        };
        let folder = folder.ok_or(Stopped)?;
        Ok(Part {
            tree,
            folder,
            files,
        })
    }

    /// Sends the files of the site `id`, and says which site that was. `None`: it was deleted meanwhile.
    async fn site(&mut self, id: i64) -> Result<Option<(Site, SiteFiles)>, Stopped> {
        for _attempt in 0..ATTEMPTS {
            let Some(site) = self.read(id).await? else {
                return Ok(None);
            };
            let version = site.version.as_ref();
            // While a version goes online its files are in one place or in the other.
            if version.is_none_or(|version| version.stage == Version::Draft) {
                let mut published = None;
                if is_published(&site) {
                    let key = SiteKey::new(site.site_base(), &site.name).map_err(|_| Stopped)?;
                    let folder = folder_of(&site, "published");
                    published = Some(self.part(Tree::Site(key), folder).await?);
                }
                let mut draft = None;
                if let Some(version) = version {
                    let id = DraftId::parse(&version.draft).map_err(|_| Stopped)?;
                    let folder = folder_of(&site, "draft");
                    draft = Some(self.part(Tree::Draft(id), folder).await?);
                }
                if self.is_unchanged(&site).await? {
                    let files = SiteFiles {
                        published: self.tree(&site, published).await?,
                        draft: self.tree(&site, draft).await?,
                    };
                    return Ok(Some((site, files)));
                }
            }
            tokio::time::sleep(PAUSE).await;
        }
        Err(Stopped)
    }

    /// Sends the files of one version.
    async fn tree(
        &mut self,
        site: &Site,
        part: Option<Part>,
    ) -> Result<Option<ExportedTree>, Stopped> {
        let Some(part) = part else {
            return Ok(None);
        };
        let files = match part.files {
            Ok(files) => files,
            Err(reason) => return Ok(Some(ExportedTree::left_out(reason))),
        };
        let folder = part.folder.as_str().len().saturating_add(1);
        let lines = files
            .iter()
            .map(|file| ZipWriter::line_bytes(folder.saturating_add(file.path.as_str().len())))
            .fold(self.archive.directory_bytes(), usize::saturating_add);
        if lines > self.outlet.limits.directory_bytes {
            return Ok(Some(ExportedTree::left_out(FilesLeftOut::TooMany)));
        }
        for file in files {
            let object = self.files.get(&part.tree, &file.path).await;
            if !self.is_unchanged(site).await? {
                return Err(Stopped);
            }
            let object = object.map_err(|error| self.failed(&error))?;
            let name = EntryName::in_folder(&part.folder, &file.path);
            self.file(name, object).await?;
        }
        Ok(Some(ExportedTree::in_folder(part.folder.as_str())))
    }

    /// Sends one file.
    async fn file(&mut self, name: EntryName, object: Object) -> Result<(), Stopped> {
        let Object { size, mut reader } = object;
        let (mut entry, header) = self.archive.begin(name, size);
        self.outlet.give(header).await?;
        let mut buffer = vec![0; BLOCK_BYTES];
        let mut left = size;
        loop {
            let read = match reader.read(&mut buffer).await {
                Ok(read) => read,
                Err(source) => {
                    let error = StorageError::Io {
                        action: "reading a file",
                        source,
                    };
                    self.state.hosting().note_failure(DOING, &error);
                    return Err(Stopped);
                }
            };
            if read == 0 {
                break;
            }
            left = u64::try_from(read)
                .ok()
                .and_then(|read| left.checked_sub(read))
                .ok_or(Stopped)?;
            let content = buffer.get(..read).unwrap_or_default();
            self.outlet.give(entry.content(content)).await?;
        }
        if left > 0 {
            return Err(Stopped);
        }
        finish(entry, self.outlet).await
    }
}

async fn finish(entry: Entry<'_>, outlet: &mut Outlet) -> Result<(), Stopped> {
    let end = entry.end().map_err(|_too_large| Stopped)?;
    outlet.give(end).await
}

/// Sends the whole archive.
async fn write(
    state: &AppState,
    caller: &Authentication,
    (mut data, now): (AccountData, i64),
    outlet: &mut Outlet,
) -> Result<(), Stopped> {
    let mut archive = ZipWriter::new(time_of(now));
    let files = match state.hosting().opened() {
        None if state.hosting().is_configured() => Files::LeftOut(FilesLeftOut::StorageUnavailable),
        None => Files::LeftOut(FilesLeftOut::HostingOff),
        Some(store) => {
            let mut sender = Sender {
                state,
                caller,
                user_id: data.account.user.id,
                files: store.files(),
                archive: &mut archive,
                outlet: &mut *outlet,
            };
            let mut sent = Vec::new();
            for site in std::mem::take(&mut data.sites) {
                sent.extend(sender.site(site.id).await?);
            }
            Files::Sent(sent)
        }
    };
    let missing = files.missing(&data);
    let mut pieces = Pieces::new(data, files, now).map_err(|_said_already| Stopped)?;
    let name = SafeRelPath::parse(DOCUMENT_NAME).map_err(|_| Stopped)?;
    let (mut entry, header) = archive.begin(EntryName::from(name), 0);
    outlet.give(header).await?;
    loop {
        let (rest, piece) = pieces.read(state).await.ok_or(Stopped)?;
        pieces = rest;
        match piece {
            Piece::Text(text) => outlet.give(entry.content(text.as_bytes())).await?,
            Piece::End => break,
        }
    }
    finish(entry, outlet).await?;
    outlet
        .give(archive.finish(missing.unwrap_or_default()))
        .await
}

/// Sends `copy` to `client`. Its last word is [`Sent::End`], and only when everything was sent.
pub(crate) async fn send(copy: Copy, client: mpsc::Sender<Sent>) {
    let Copy {
        state,
        caller,
        data,
        now,
        place,
    } = copy;
    let limits = state.hosting().copy_limits();
    let mut outlet = Outlet {
        client,
        limits,
        began: Instant::now(),
        sent: 0,
    };
    if write(&state, &caller, (data, now), &mut outlet)
        .await
        .is_ok()
    {
        // Whether a client is still there to read it makes no difference any more.
        let _taken = tokio::time::timeout(limits.stalled, outlet.client.send(Sent::End)).await;
    }
    drop(place);
}

#[cfg(test)]
#[path = "account_archive_tests.rs"]
mod tests;
