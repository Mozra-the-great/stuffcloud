//! The copy of an account with the files of its sites (#49, ADR 0058): a ZIP archive that is made while it is sent.
//!
//! - **One file after the other** goes from the store to the client. Neither a second copy on the disk nor a whole file in memory;
//!   what stays is the directory of the archive, a line for each file, and the list of the files that are being sent. One archive has
//!   a limit, and all of them share one ([`CopyLimits`](crate::hosting::CopyLimits)).
//! - **The document comes last**, so it says what is really in the archive: for every site the folder of its files, or why
//!   they are left out. The same document without files is [`crate::account_data`].
//! - **One site does not stop the others.** Before the first byte of a site is sent the copy can still go on without it: when its files
//!   cannot be listed, or when it does not come to rest, it is left out and the document says so.
//! - **A copy that breaks off never ends well**: the connection ends as a broken transfer, and the document is missing. It breaks off
//!   when a file cannot be read or a site changes while its files are sent, when the database fails, when the session ends, and
//!   when the client is too slow.
//! - **It ends with the session** that asked for it ([`stuffcloud_db::Database::session_goes_on`]): a logout, "log out everywhere", a reset of the
//!   password, the end of the account and the timeouts of the session, which a copy does not extend. That is looked at before each file, every few
//!   seconds within one, and before each piece of the document. A step-up only gives the session another token.
//! - **Only files of the account.** A name can belong to somebody else a moment later. So each file is opened first, then the
//!   database is asked whether the site is still there and still the same, and only then the file is sent: it was opened while the site
//!   was the account's.
//! - The place of a copy ([`crate::hosting::Hosting::begin_copy`]) belongs to the task that sends it, and that task never gives up a call
//!   of the store.

use std::time::Duration;

use axum::body::Bytes;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::site_state::{SiteState, Version};
use stuffcloud_core::site_text::ReadOnce;
use stuffcloud_core::zip::{BLOCK_BYTES, DosTime, Entry, EntryName, ZipWriter};
use stuffcloud_db::{AccountData, Session, Site, SiteVersion, Whose};
use stuffcloud_storage::{DraftId, FileEntry, Object, SiteKey, StorageBackend, StorageError, Tree};
use time::OffsetDateTime;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::account_data::{ExportedTree, Files, FilesLeftOut, Piece, Pieces, Sent, SiteFiles};
use crate::hosting::{Memory, Patience, Place};
use crate::state::AppState;

/// The name of the document in the archive.
pub(crate) const DOCUMENT_NAME: &str = "account.json";

/// How often a site that changes at this moment is looked at before the copy goes on without it.
const ATTEMPTS: u32 = 20;

/// After how much of a file, and after what time, the session is looked at again.
const CHECK_BYTES: u64 = 4 * 1024 * 1024;
const CHECK_AFTER: Duration = Duration::from_secs(5);

/// What the log says when the store fails here.
const DOING: &str = "copying an account";

/// The most that is handed to the client at once: a block of the archive with its head.
const PIECE_BYTES: usize = 65_540;

/// A copy that is about to be sent.
pub(crate) struct Copy {
    pub(crate) state: AppState,
    /// The session that asked for it.
    pub(crate) session: Session,
    pub(crate) data: AccountData,
    pub(crate) now: i64,
    pub(crate) place: Place,
}

/// The copy breaks off. Why is in the log when the operator can do something about it.
struct Stopped;

/// The way to the client.
struct Outlet {
    client: mpsc::Sender<Sent>,
    patience: Patience,
    /// How long the copy waited for the client. What the server needs itself is not the client's fault.
    waited: Duration,
    sent: u64,
}

/// Whether the files of a version are on their way from one place to the other. Those of one that is filled, by single files or from an
/// archive, are where they belong.
const fn is_publishing(version: &SiteVersion) -> bool {
    matches!(version.stage, Version::Publishing { .. })
}

impl Outlet {
    /// Hands `bytes` over, each piece when the client took the one before.
    async fn give(&mut self, bytes: Vec<u8>) -> Result<(), Stopped> {
        if bytes.len() <= PIECE_BYTES {
            return self.piece(Bytes::from(bytes)).await;
        }
        // Copied, because a part of a large text would keep all of it in memory until the client took that part.
        for piece in bytes.chunks(PIECE_BYTES) {
            self.piece(Bytes::copy_from_slice(piece)).await?;
        }
        Ok(())
    }

    async fn piece(&mut self, piece: Bytes) -> Result<(), Stopped> {
        if piece.is_empty() {
            return Ok(());
        }
        let length = u64::try_from(piece.len()).unwrap_or(u64::MAX);
        let began = Instant::now();
        let taken =
            tokio::time::timeout(self.patience.stalled, self.client.send(Sent::Data(piece)));
        if !matches!(taken.await, Ok(Ok(()))) {
            return Err(Stopped);
        }
        self.waited = self.waited.saturating_add(began.elapsed());
        self.sent = self.sent.saturating_add(length);
        if self.patience.too_slow(self.waited, self.sent) {
            return Err(Stopped);
        }
        Ok(())
    }
}

/// Whether the session has to be looked at again after this much of a file or this time.
fn check_due(bytes: u64, elapsed: Duration) -> bool {
    bytes >= CHECK_BYTES || elapsed >= CHECK_AFTER
}

/// Whether the session that asked for the copy is still there.
async fn check(state: &AppState, session: &Session) -> Result<(), Stopped> {
    let (session, timeouts, now) = (session.clone(), state.auth().timeouts, state.now_millis());
    match state
        .db(move |db| db.session_goes_on(&session, &timeouts, now))
        .await
    {
        Ok(true) => Ok(()),
        Ok(false) | Err(_) => Err(Stopped),
    }
}

/// The memory that the list of these files takes.
fn list_bytes(files: &Vec<FileEntry>) -> usize {
    let names = files.iter().map(|file| file.path.as_str().len());
    names.fold(
        files.capacity().saturating_mul(size_of::<FileEntry>()),
        usize::saturating_add,
    )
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

/// Whether the site has a published version with files. What the store has under the name of one that was never published is not of
/// this site, and a text that could be read once has none after somebody read it.
pub(crate) fn is_published(site: &Site) -> bool {
    let once = site.text.as_ref().and_then(|text| text.once);
    site.state != SiteState::Draft && !matches!(once, Some(ReadOnce::Read { .. }))
}

/// One version of a site that goes into the archive.
struct Part {
    tree: Tree,
    folder: SafeRelPath,
    /// The files, with the memory of the list.
    files: Result<(Vec<FileEntry>, Memory), FilesLeftOut>,
}

struct Sender<'a> {
    state: &'a AppState,
    session: &'a Session,
    files: &'a dyn StorageBackend,
    archive: &'a mut ZipWriter,
    outlet: &'a mut Outlet,
    /// The memory of the directory.
    memory: &'a mut Vec<Memory>,
}

impl Sender<'_> {
    fn failed(&self, error: &StorageError) -> Stopped {
        self.state.hosting().note_failure(DOING, error);
        Stopped
    }

    /// The site as it is now, if it is still the account's. The copy stops when the session has ended.
    async fn read(&self, id: i64) -> Result<Option<Site>, Stopped> {
        let (session, now) = (self.session.clone(), self.state.now_millis());
        let timeouts = self.state.auth().timeouts;
        self.state
            .db(move |db| {
                if db.session_goes_on(&session, &timeouts, now)? {
                    db.site_by_id(id, Whose::Account(session.user.id)).map(Some)
                } else {
                    Ok(None)
                }
            })
            .await
            .ok()
            .flatten()
            .ok_or(Stopped)
    }

    /// Whether the site and its versions are the same as before. New files in a draft do not count.
    async fn is_unchanged(&self, site: &Site) -> Result<bool, Stopped> {
        let now = self.read(site.id).await?;
        Ok(now.is_some_and(|now| now.etag() == site.etag()))
    }

    /// The files of a version.
    async fn part(&self, tree: Tree, folder: Option<SafeRelPath>) -> Result<Part, Stopped> {
        let files = match self.files.list(&tree).await {
            Ok(files) => match self.state.hosting().copy_memory(list_bytes(&files)) {
                Some(memory) => Ok((files, memory)),
                None => Err(FilesLeftOut::Busy),
            },
            // The database is asked next: maybe the version is gone. If not, its files are.
            Err(StorageError::SiteNotFound | StorageError::DraftNotFound) => {
                Err(FilesLeftOut::Lost)
            }
            // Nothing of this site was sent yet, so the others can still come.
            Err(error) => {
                let _stopped = self.failed(&error);
                Err(FilesLeftOut::Unreadable)
            }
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
        let mut attempt = 1;
        loop {
            let Some(site) = self.read(id).await? else {
                return Ok(None);
            };
            let version = site.version.as_ref();
            // While a version goes online its files are in one place or in the other.
            if version.is_none_or(|version| !is_publishing(version)) {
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
            if attempt >= ATTEMPTS {
                let publishing = site.version.as_ref().is_some_and(is_publishing);
                self.state.hosting().note_left_out(publishing);
                let files = SiteFiles::left_out(&site, FilesLeftOut::Unreadable);
                return Ok(Some((site, files)));
            }
            attempt = attempt.saturating_add(1);
            tokio::time::sleep(self.state.hosting().copy_limits().pause).await;
        }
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
        // The memory of the list is given back when the files are sent.
        let (files, _memory) = match part.files {
            Ok(files) => files,
            Err(reason) => return Ok(Some(ExportedTree::left_out(reason))),
        };
        let folder = part.folder.as_str().len().saturating_add(1);
        let lines = files
            .iter()
            .map(|file| ZipWriter::line_bytes(folder.saturating_add(file.path.as_str().len())))
            .fold(0, usize::saturating_add);
        let needed = self.archive.directory_bytes_with(lines);
        if needed > self.state.hosting().copy_limits().directory_bytes {
            return Ok(Some(ExportedTree::left_out(FilesLeftOut::TooMany)));
        }
        let more = needed.saturating_sub(self.archive.directory_bytes());
        let Some(memory) = self.state.hosting().copy_memory(more) else {
            return Ok(Some(ExportedTree::left_out(FilesLeftOut::Busy)));
        };
        self.memory.push(memory);
        self.archive.reserve(lines);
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

    /// Sends one file. One that is shorter or longer than it was when it was opened breaks the copy off.
    async fn file(&mut self, name: EntryName, object: Object) -> Result<(), Stopped> {
        let Object { size, mut reader } = object;
        let (mut entry, header) = self.archive.begin(name, size);
        self.outlet.give(header).await?;
        let mut buffer = vec![0; BLOCK_BYTES];
        let mut left = size;
        let (mut unchecked, mut checked) = (0_u64, Instant::now());
        while left > 0 {
            let read = next(self.state, &mut reader, &mut buffer).await?;
            if read == 0 {
                return Err(Stopped);
            }
            let length = u64::try_from(read).unwrap_or(u64::MAX);
            left = left.checked_sub(length).ok_or(Stopped)?;
            unchecked = unchecked.saturating_add(length);
            if check_due(unchecked, checked.elapsed()) {
                check(self.state, self.session).await?;
                (unchecked, checked) = (0, Instant::now());
            }
            let content = buffer.get(..read).unwrap_or_default();
            self.outlet.give(entry.content(content)).await?;
        }
        if next(self.state, &mut reader, &mut buffer).await? != 0 {
            return Err(Stopped);
        }
        finish(entry, self.outlet).await
    }
}

/// The next bytes of a file, none at its end.
async fn next(
    state: &AppState,
    reader: &mut (dyn AsyncRead + Send + Unpin),
    buffer: &mut [u8],
) -> Result<usize, Stopped> {
    reader.read(buffer).await.map_err(|source| {
        let error = StorageError::Io {
            action: "reading a file",
            source,
        };
        state.hosting().note_failure(DOING, &error);
        Stopped
    })
}

async fn finish(entry: Entry<'_>, outlet: &mut Outlet) -> Result<(), Stopped> {
    let end = entry.end().map_err(|_too_large| Stopped)?;
    outlet.give(end).await
}

/// Sends the whole archive.
async fn write(
    state: &AppState,
    session: &Session,
    (mut data, now): (AccountData, i64),
    outlet: &mut Outlet,
) -> Result<(), Stopped> {
    let mut archive = ZipWriter::new(time_of(now));
    let mut memory = Vec::new();
    let files = match state.hosting().opened() {
        None if state.hosting().is_configured() => Files::LeftOut(FilesLeftOut::StorageUnavailable),
        None => Files::LeftOut(FilesLeftOut::HostingOff),
        Some(store) => {
            let mut sender = Sender {
                state,
                session,
                files: store.files(),
                archive: &mut archive,
                outlet: &mut *outlet,
                memory: &mut memory,
            };
            let mut sent = Vec::new();
            for site in std::mem::take(&mut data.sites) {
                sent.extend(sender.site(site.id).await?);
            }
            Files::Sent(sent)
        }
    };
    let comment = files.comment(&data);
    let mut pieces = Pieces::new(data, files, now).map_err(|_said_already| Stopped)?;
    let name = SafeRelPath::parse(DOCUMENT_NAME).map_err(|_| Stopped)?;
    archive.reserve(ZipWriter::line_bytes(DOCUMENT_NAME.len()));
    let (mut entry, header) = archive.begin(EntryName::from(name), 0);
    outlet.give(header).await?;
    loop {
        let (rest, piece) = pieces.read(state).await.ok_or(Stopped)?;
        check(state, session).await?;
        pieces = rest;
        match piece {
            Piece::Text(text) => outlet.give(entry.content(text.as_bytes())).await?,
            Piece::End => break,
        }
    }
    finish(entry, outlet).await?;
    outlet.give(archive.finish(&comment)).await?;
    // Until now the directory was in memory.
    drop(memory);
    Ok(())
}

/// Sends `copy` to `client`. Its last word is [`Sent::End`], and only when everything was sent.
pub(crate) async fn send(copy: Copy, client: mpsc::Sender<Sent>) {
    let Copy {
        state,
        session,
        data,
        now,
        place,
    } = copy;
    let patience = state.hosting().copy_limits().patience();
    let mut outlet = Outlet {
        client,
        patience,
        waited: Duration::ZERO,
        sent: 0,
    };
    if write(&state, &session, (data, now), &mut outlet)
        .await
        .is_ok()
    {
        // Whether a client is still there to read it makes no difference any more.
        let _taken = tokio::time::timeout(patience.stalled, outlet.client.send(Sent::End)).await;
    }
    drop(place);
}

/// Sends `bytes` to `client`. `place` is taken until the client has all of it, or is slower than `patience` allows.
pub(crate) async fn send_bytes<P: Send>(
    bytes: Vec<u8>,
    place: P,
    patience: Patience,
    client: mpsc::Sender<Sent>,
) {
    let mut outlet = Outlet {
        client,
        patience,
        waited: Duration::ZERO,
        sent: 0,
    };
    if outlet.give(bytes).await.is_ok() {
        let _taken = tokio::time::timeout(patience.stalled, outlet.client.send(Sent::End)).await;
    }
    drop(place);
}

#[cfg(test)]
#[path = "account_archive_tests.rs"]
mod tests;
