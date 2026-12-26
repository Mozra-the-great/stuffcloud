//! What is in an archive for a site, and whether a site can have it (#52, ADR 0065): the reader
//! ([`stuffcloud_core::unzip`]) together with the rules of the store ([`Rehearsal`]), without a store, a clock or a wait. The
//! route unpacks what comes out of it; a dry run and the command on the host only look at it, so all three say the same.

use std::io::Read;

use serde::Serialize;
use stuffcloud_core::archive_settings::ArchiveSettings;
use stuffcloud_core::hosting::SiteClass;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::unzip::{
    ArchiveFault, Event, FREE_BLOCKS, FREE_BYTES, MAX_NAME_BYTES, Reason, Refused, ZipLimits,
    ZipReader,
};
use stuffcloud_storage::{Limits, Rehearsal, StorageError, Usage};
use utoipa::ToSchema;

use crate::hosting::{noted, storage_problem};
use crate::problem::{Problem, ProblemKind};
use crate::sites::UsageDocument;

/// How much is read, unpacked and handed on at a time.
pub(crate) const PIECE_BYTES: usize = 65_536;

/// What the records of an archive take at most, next to what is in it.
const RECORD_BYTES: u64 = 16 * 1024 * 1024;

/// How large an archive can be for a site with these limits: twice the site, because as much can be left out, and the records.
pub(crate) const fn most_bytes(limits: &Limits) -> u64 {
    limits.bytes.saturating_mul(2).saturating_add(RECORD_BYTES)
}

/// What the store lets the files of an archive take while they are unpacked: the folder that everything lies in is not counted in the end.
pub(crate) const fn while_unpacking(limits: Limits) -> Limits {
    Limits {
        folders: limits.folders.saturating_add(1),
        ..limits
    }
}

/// What the memory of an archive is reckoned with, rather too much than too little (measured in a release build, ADR 0065). A name is
/// kept for the directory, and twice in the names of the site and in those of the store.
const NAME_COPIES: usize = 4;
/// See [`NAME_COPIES`]: what the reader keeps of an entry besides.
const ENTRY_MEMORY: usize = 128;
/// See [`NAME_COPIES`]: a place that the reader notes, eight bytes in a list that doubles when it is full.
const MARK_MEMORY: usize = 16;
/// See [`NAME_COPIES`]: what a file or a directory of the site takes besides, here and in the store. Directories with one thing in each are
/// the worst: 940 bytes, and 1250 for the moment at the end when the store counts what is there.
const NODE_MEMORY: usize = 1_300;

/// The files of an archive that are not in the version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LeftOutFiles {
    /// How many there are.
    pub count: u64,
    /// The names of the first 20.
    pub names: Vec<String>,
}

/// What an archive came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ArchiveDocument {
    /// What its files use on the site.
    pub usage: UsageDocument,
    /// The folder of the archive that everything lies in. Its content is the site, and its name is not part of any path. Absent when
    /// `index.html` is at the top.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "garden")]
    pub folder: Option<String>,
    /// What is in archives and nobody wants on a site: everything in `__MACOSX`, `.DS_Store`, names that begin with `._`,
    /// `Thumbs.db` and `desktop.ini`, and the files `.nojekyll`, `.gitkeep` and `.gitignore`.
    pub left_out: LeftOutFiles,
}

/// Why a site cannot have what is in an archive.
#[derive(Debug)]
pub(crate) enum Fault {
    /// The reader refuses it.
    Archive(Refused),
    /// Two entries have the same path.
    Twice(String),
    /// The store would refuse the file, or all of them when no name is given.
    Store(Option<String>, StorageError),
}

impl From<Refused> for Fault {
    fn from(refused: Refused) -> Self {
        Self::Archive(refused)
    }
}

impl Fault {
    /// The answer to a client. `limits` are those of the site.
    pub(crate) fn problem(self, limits: &Limits) -> Problem {
        let refused = |reason: ArchiveFault, entry: Option<String>, detail: String| {
            Problem::with_detail(ProblemKind::ArchiveRefused, detail).with_fault(reason, entry)
        };
        match self {
            Self::Archive(refusal) => {
                let detail = refusal.to_string();
                refused(refusal.reason.fault(), refusal.entry, detail)
            }
            Self::Twice(name) => {
                let detail = format!("{name:?}: the archive has two files with this path");
                refused(ArchiveFault::Duplicate, Some(name), detail)
            }
            Self::Store(Some(name), StorageError::Collision { existing }) => {
                let detail = format!(
                    "{name:?}: the name collides with {existing:?}, which the archive has too: both are the same where upper and lower case are, or one is a file and the other a directory"
                );
                refused(ArchiveFault::Duplicate, Some(name), detail)
            }
            Self::Store(entry, error) => storage_problem(&error, limits).with_entry(entry),
        }
    }
}

/// A piece of what is in an archive.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Piece {
    /// A file begins.
    File(SafeRelPath),
    /// The next bytes of it.
    Data(Vec<u8>),
    /// It is over.
    FileEnd,
}

/// What came out of a piece of the archive.
#[derive(Debug)]
pub(crate) struct Batch {
    pub(crate) pieces: Vec<Piece>,
    /// Whether more comes without another piece of the archive.
    pub(crate) more: bool,
}

/// What is in an archive that a site can have.
#[derive(Debug)]
pub(crate) struct Outcome {
    /// The folder that is the site; `None`: the top.
    pub(crate) folder: Option<SafeRelPath>,
    pub(crate) document: ArchiveDocument,
}

/// An archive on its way in.
#[derive(Debug)]
pub(crate) struct Trial {
    reader: ZipReader,
    draft: Rehearsal,
    limits: Limits,
    /// The file that is read, and how much of it has come.
    open: Option<(SafeRelPath, u64)>,
    usage: Usage,
    out: Vec<u8>,
}

impl Trial {
    /// For a site of an account with these limits, on an instance with these settings.
    pub(crate) fn new(limits: Limits, settings: &ArchiveSettings) -> Self {
        // Every file and every directory, once more what is left out, and a few for the smallest limits.
        let entries = limits.files.saturating_add(limits.folders);
        let entries = entries.saturating_mul(2).saturating_add(16);
        Self {
            reader: ZipReader::new(ZipLimits {
                entries: usize::try_from(entries).unwrap_or(usize::MAX),
                left_out_bytes: limits.bytes,
                free_bytes: FREE_BYTES,
                ratio: u64::from(settings.ratio),
                free_blocks: FREE_BLOCKS,
                name_bytes: MAX_NAME_BYTES,
                class: SiteClass::Account,
            }),
            draft: Rehearsal::default(),
            limits,
            open: None,
            usage: Usage::default(),
            out: vec![0; PIECE_BYTES],
        }
    }

    /// See [`while_unpacking`].
    const fn limits_while_unpacking(&self) -> Limits {
        while_unpacking(self.limits)
    }

    /// What the files that came so far use, with the one that is still coming.
    pub(crate) const fn usage(&self) -> Usage {
        self.usage
    }

    /// The memory that belongs to it, at most: the names of its files. The pieces of their contents are few and small.
    pub(crate) fn memory(&self) -> usize {
        let kept = self.reader.kept();
        let nodes = self.usage.files.saturating_add(self.usage.folders);
        let nodes = usize::try_from(nodes).unwrap_or(usize::MAX);
        kept.name_bytes
            .saturating_mul(NAME_COPIES)
            .saturating_add(kept.entries.saturating_mul(ENTRY_MEMORY))
            .saturating_add(kept.marks.saturating_mul(MARK_MEMORY))
            .saturating_add(nodes.saturating_mul(NODE_MEMORY))
    }

    /// Reads on in `input`, until there is nothing left of it or enough has come out.
    pub(crate) fn read(&mut self, input: &mut &[u8]) -> Result<Batch, Fault> {
        let mut pieces = Vec::new();
        let mut given: usize = 0;
        loop {
            let step = self.reader.step(input, &mut self.out)?;
            *input = input.get(step.taken..).unwrap_or_default();
            match step.event {
                Event::Hungry | Event::End => {
                    return Ok(Batch {
                        pieces,
                        more: false,
                    });
                }
                Event::File(path) => {
                    if self.draft.contains(&path) {
                        return Err(Fault::Twice(path.as_str().to_owned()));
                    }
                    self.grow(path.clone(), 0)?;
                    pieces.push(Piece::File(path));
                }
                Event::Data(size) => {
                    let data = self.out.get(..size).unwrap_or_default().to_vec();
                    given = given.saturating_add(size);
                    if let Some((path, before)) = self.open.take() {
                        let more = u64::try_from(size).unwrap_or(u64::MAX);
                        self.grow(path, before.saturating_add(more))?;
                    }
                    pieces.push(Piece::Data(data));
                    if given >= PIECE_BYTES {
                        return Ok(Batch { pieces, more: true });
                    }
                }
                Event::FileEnd => {
                    if let Some((path, size)) = self.open.take() {
                        let limits = self.limits_while_unpacking();
                        let _changed = self
                            .draft
                            .put(&path, size, limits)
                            .map_err(|error| of(&path, error))?;
                    }
                    pieces.push(Piece::FileEnd);
                }
                Event::Between => {}
            }
        }
    }

    /// Notes that the open file has `size` bytes now, if a site can have it.
    fn grow(&mut self, path: SafeRelPath, size: u64) -> Result<(), Fault> {
        self.usage = self
            .draft
            .check(&path, size, self.limits_while_unpacking())
            .map_err(|error| of(&path, error))?;
        self.open = Some((path, size));
        Ok(())
    }

    /// What the archive came to, when all of it was read.
    pub(crate) fn finish(&self) -> Result<Outcome, Fault> {
        self.reader.finish()?;
        let whole = |error| Fault::Store(None, error);
        let folder = self
            .reader
            .site_folder()?
            .map(SafeRelPath::parse)
            .transpose()
            // It is the first part of paths that were parsed.
            .map_err(|error| Refused::from(Reason::Path(error)))?;
        let usage = self.draft.usage(folder.as_ref()).map_err(whole)?;
        self.limits
            .check(usage)
            .map_err(|kind| whole(StorageError::Limit(kind)))?;
        let left_out = self.reader.left_out();
        Ok(Outcome {
            document: ArchiveDocument {
                usage: noted(usage).into(),
                folder: folder.as_ref().map(|folder| folder.as_str().to_owned()),
                left_out: LeftOutFiles {
                    count: left_out.files,
                    names: left_out.names.clone(),
                },
            },
            folder,
        })
    }
}

/// Reads a whole archive and stores nothing: for the command on the host.
pub(crate) fn check(
    archive: &mut impl Read,
    limits: Limits,
    settings: &ArchiveSettings,
) -> Result<ArchiveDocument, Problem> {
    let mut trial = Trial::new(limits, settings);
    let mut input = vec![0; PIECE_BYTES];
    loop {
        let read = archive.read(&mut input).map_err(|error| {
            Problem::with_detail(
                ProblemKind::BadRequest,
                format!("the archive cannot be read: {error}"),
            )
        })?;
        let mut rest = input.get(..read).unwrap_or_default();
        if rest.is_empty() {
            break;
        }
        while trial
            .read(&mut rest)
            .map_err(|fault| fault.problem(&limits))?
            .more
        {}
    }
    trial
        .finish()
        .map(|outcome| outcome.document)
        .map_err(|fault| fault.problem(&limits))
}

fn of(path: &SafeRelPath, error: StorageError) -> Fault {
    Fault::Store(Some(path.as_str().to_owned()), error)
}

#[cfg(test)]
#[path = "archive_trial_tests.rs"]
mod tests;
