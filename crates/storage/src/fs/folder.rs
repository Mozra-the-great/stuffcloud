//! A directory as an open handle, and what the store does with it.
//!
//! Every name is a single component, looked up in the directory the handle stands for and never
//! followed when it is a link. So it does not matter what happens to the path in the meantime: a directory
//! that is swapped for a link after it was opened is still the directory that was opened.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io;
use std::path::Path;
use std::sync::Arc;

use cap_fs_ext::{
    DirExt as _, FollowSymlinks, MetadataExt as _, OpenOptionsFollowExt as _,
    OpenOptionsSyncExt as _,
};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, Metadata, OpenOptions};

use crate::error::{During as _, StorageError};
use crate::usage::Free;

/// Mode of every directory below a site base: the owner writes, the group reads, others have nothing.
/// The web server runs with the group of the app.
pub(crate) const FOLDER_MODE: u32 = 0o750;

/// Mode of every file: nothing is executable.
pub(crate) const FILE_MODE: u32 = 0o640;

/// Mode of the store's own directory: nobody else looks at drafts.
pub(crate) const PRIVATE_MODE: u32 = 0o700;

/// The mark on a site that is about to be replaced, see [`Folder::mark`]. It is the sticky bit, which means
/// nothing on a directory that only its owner writes to; the rest is [`FOLDER_MODE`].
const MARKED_MODE: u32 = 0o1750;

/// The permission bits a mode is compared by.
#[cfg(unix)]
const ALL_BITS: u32 = 0o7777;

/// What the store is about to do to the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Make,
    Open,
    /// Reading which publishes in two steps are not settled.
    List,
    CreateFile,
    Write,
    Rename,
    Exchange,
    DeleteFile,
    DeleteFolder,
    #[cfg(unix)]
    SetMode,
    Sync,
}

/// Asked before every step with the name it is about.
pub(crate) type Hook = Arc<dyn Fn(Step, &OsStr) -> io::Result<()> + Send + Sync>;

/// Lets a test look at the disk before each step, or fail it. Nothing is asked in production.
#[derive(Clone, Default)]
pub(crate) struct Probe(pub(crate) Option<Hook>);

impl Probe {
    pub(crate) fn before(&self, step: Step, name: impl AsRef<OsStr>) -> io::Result<()> {
        self.0
            .as_ref()
            .map_or(Ok(()), |hook| hook(step, name.as_ref()))
    }
}

impl fmt::Debug for Probe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Probe")
    }
}

/// What a name stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Folder,
    File,
    /// A link, a device, a pipe or a socket.
    Other,
}

/// An open directory.
#[derive(Debug)]
pub(crate) struct Folder {
    dir: Dir,
    probe: Probe,
}

fn foreign(name: &OsStr) -> StorageError {
    StorageError::Foreign {
        path: name.to_string_lossy().into_owned(),
    }
}

/// `None` for something that is not there.
fn missing<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl Folder {
    /// Opens the directory at a path of the operating system: the root of the store, which the operator
    /// names. Everything else is opened below it.
    pub(crate) fn root(path: &Path, probe: Probe) -> Result<Self, StorageError> {
        let dir = Dir::open_ambient_dir(path, ambient_authority())
            .during("opening the directory of the store")?;
        Ok(Self { dir, probe })
    }

    /// What `name` is; `None` when there is nothing. A link is not followed.
    pub(crate) fn kind(&self, name: impl AsRef<OsStr>) -> Result<Option<Kind>, StorageError> {
        let name = name.as_ref();
        let found = missing(self.dir.symlink_metadata(name)).during("looking a name up")?;
        Ok(found.map(|metadata| {
            if metadata.is_dir() {
                Kind::Folder
            } else if metadata.is_file() {
                Kind::File
            } else {
                Kind::Other
            }
        }))
    }

    /// Opens a directory in this one; `None` when there is nothing or a file.
    pub(crate) fn folder(&self, name: impl AsRef<OsStr>) -> Result<Option<Self>, StorageError> {
        let name = name.as_ref();
        match self.kind(name)? {
            None | Some(Kind::File) => return Ok(None),
            Some(Kind::Other) => return Err(foreign(name)),
            Some(Kind::Folder) => {}
        }
        // It may be something else by now: the call itself refuses everything but a directory.
        let opened = self
            .probe
            .before(Step::Open, name)
            .and_then(|()| self.dir.open_dir_nofollow(name));
        match missing(opened) {
            Ok(found) => Ok(found.map(|dir| Self {
                dir,
                probe: self.probe.clone(),
            })),
            Err(_) if self.kind(name)? != Some(Kind::Folder) => Err(foreign(name)),
            Err(error) => Err(error).during("opening a directory"),
        }
    }

    /// Like [`folder`](Self::folder), but everything that is no directory counts as not there, a link too.
    pub(crate) fn directory(&self, name: impl AsRef<OsStr>) -> Result<Option<Self>, StorageError> {
        match self.folder(name) {
            Err(StorageError::Foreign { .. }) => Ok(None),
            other => other,
        }
    }

    /// Opens the directory `name`, creates it when there is nothing, and gives it `mode`.
    pub(crate) fn ensure(&self, name: impl AsRef<OsStr>, mode: u32) -> Result<Self, StorageError> {
        let name = name.as_ref();
        if self.kind(name)?.is_none() {
            return self.make(name, mode);
        }
        let folder = self.folder(name)?.ok_or_else(|| foreign(name))?;
        folder.set_mode(mode)?;
        Ok(folder)
    }

    /// Creates the directory `name` and notes it on the disk.
    pub(crate) fn make(&self, name: impl AsRef<OsStr>, mode: u32) -> Result<Self, StorageError> {
        let name = name.as_ref();
        self.probe
            .before(Step::Make, name)
            .and_then(|()| self.dir.create_dir(name))
            .during("creating a directory")?;
        let folder = self.folder(name)?.ok_or_else(|| foreign(name))?;
        folder.set_mode(mode)?;
        self.sync()?;
        Ok(folder)
    }

    /// Opens a file for reading and says how large it is; `None` when there is nothing or a directory. A
    /// file with a second name (a hard link) is refused: the other name may be outside the store.
    pub(crate) fn file(
        &self,
        name: impl AsRef<OsStr>,
    ) -> Result<Option<(std::fs::File, u64)>, StorageError> {
        let name = name.as_ref();
        match self.shared_file(name)? {
            Some((_file, metadata)) if metadata.nlink() != 1 => Err(foreign(name)),
            found => Ok(found.map(|(file, metadata)| (file, metadata.len()))),
        }
    }

    /// The same for a file that may have a second name, as after a backup made of hard links: only for what the store itself
    /// replaces as a whole and never changes in place.
    pub(crate) fn shared_file(
        &self,
        name: impl AsRef<OsStr>,
    ) -> Result<Option<(std::fs::File, Metadata)>, StorageError> {
        let name = name.as_ref();
        match self.kind(name)? {
            None | Some(Kind::Folder) => return Ok(None),
            Some(Kind::Other) => return Err(foreign(name)),
            Some(Kind::File) => {}
        }
        // Without waiting: when it has become a pipe, opening it would otherwise never return.
        let mut options = OpenOptions::new();
        let _set = options.read(true).follow(FollowSymlinks::No).nonblock(true);
        let opened = self
            .probe
            .before(Step::Open, name)
            .and_then(|()| self.dir.open_with(name, &options));
        let file = match missing(opened) {
            Ok(None) => return Ok(None),
            Ok(Some(file)) => file,
            Err(_) if self.kind(name)? != Some(Kind::File) => return Err(foreign(name)),
            Err(error) => return Err(error).during("opening a file"),
        };
        let metadata = file.metadata().during("looking at a file")?;
        if !metadata.is_file() {
            return Err(foreign(name));
        }
        Ok(Some((file.into_std(), metadata)))
    }

    /// Creates the file `name`, which must not exist, and opens it for writing.
    pub(crate) fn create_file(
        &self,
        name: impl AsRef<OsStr>,
        mode: u32,
    ) -> Result<std::fs::File, StorageError> {
        let name = name.as_ref();
        let mut options = OpenOptions::new();
        let _set = options.write(true).create_new(true);
        let file = self
            .probe
            .before(Step::CreateFile, name)
            .and_then(|()| self.dir.open_with(name, &options))
            .during("creating a file")?
            .into_std();
        self.set_file_mode(&file, name, mode)?;
        Ok(file)
    }

    /// Opens the file `name` for writing, or creates it: the lock of the store.
    pub(crate) fn lock_file(&self, name: impl AsRef<OsStr>) -> Result<std::fs::File, StorageError> {
        let name = name.as_ref();
        match self.kind(name)? {
            None => return self.create_file(name, FILE_MODE),
            Some(Kind::File) => {}
            Some(_) => return Err(foreign(name)),
        }
        let mut options = OpenOptions::new();
        let _set = options
            .write(true)
            .follow(FollowSymlinks::No)
            .nonblock(true);
        let file = self
            .dir
            .open_with(name, &options)
            .during("opening a file")?;
        Ok(file.into_std())
    }

    /// Moves `name` of this directory to `to_name` of `to`; a file that is there is replaced.
    pub(crate) fn rename(
        &self,
        name: impl AsRef<OsStr>,
        to: &Self,
        to_name: impl AsRef<OsStr>,
    ) -> Result<(), StorageError> {
        let name = name.as_ref();
        let to_name = to_name.as_ref();
        self.probe
            .before(Step::Rename, name)
            .and_then(|()| self.dir.rename(name, &to.dir, to_name))
            .during("renaming")
    }

    /// Swaps two directories in one step. [`io::ErrorKind::Unsupported`] or
    /// [`io::ErrorKind::InvalidInput`] where the system or the file system cannot.
    pub(crate) fn exchange(
        &self,
        name: impl AsRef<OsStr>,
        with: &Self,
        with_name: impl AsRef<OsStr>,
    ) -> io::Result<()> {
        let name = name.as_ref();
        let with_name = with_name.as_ref();
        self.probe.before(Step::Exchange, name)?;
        #[cfg(target_os = "linux")]
        {
            rustix::fs::renameat_with(
                &self.dir,
                name,
                &with.dir,
                with_name,
                rustix::fs::RenameFlags::EXCHANGE,
            )?;
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (with, with_name);
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    /// Deletes a file, a link or anything else that is not a directory.
    pub(crate) fn delete_file(&self, name: impl AsRef<OsStr>) -> Result<(), StorageError> {
        let name = name.as_ref();
        self.probe
            .before(Step::DeleteFile, name)
            .and_then(|()| self.dir.remove_file(name))
            .during("deleting a file")
    }

    /// Deletes an empty directory.
    pub(crate) fn delete_folder(&self, name: impl AsRef<OsStr>) -> Result<(), StorageError> {
        let name = name.as_ref();
        self.probe
            .before(Step::DeleteFolder, name)
            .and_then(|()| self.dir.remove_dir(name))
            .during("deleting a directory")
    }

    /// The names in this directory with what they are, in no order, read while the caller goes through them: a directory can
    /// have very many.
    pub(crate) fn entries(
        &self,
    ) -> Result<impl Iterator<Item = Result<(OsString, Kind), StorageError>> + '_, StorageError>
    {
        let entries = self.dir.entries().during("reading a directory")?;
        Ok(entries.filter_map(|entry| {
            let name = match entry.during("reading a directory") {
                Ok(entry) => entry.file_name(),
                Err(error) => return Some(Err(error)),
            };
            // Gone in the meantime: not there.
            let kind = self.kind(&name).transpose()?;
            Some(kind.map(|kind| (name, kind)))
        }))
    }

    /// The same as a list, for whoever changes the directory meanwhile.
    pub(crate) fn names(&self) -> Result<Vec<(OsString, Kind)>, StorageError> {
        self.entries()?.collect()
    }

    /// What the file system of this directory has left for a process without privileges.
    pub(crate) fn free(&self) -> Result<Free, StorageError> {
        #[cfg(unix)]
        {
            let found = rustix::fs::fstatvfs(&self.dir).map_err(io::Error::from);
            Ok(free(&found.during("asking for the free space")?))
        }
        // `std` cannot ask, and Windows is for development only.
        #[cfg(not(unix))]
        Ok(Free {
            bytes: None,
            entries: None,
        })
    }

    /// A handle that can be synced and changed; the one of [`Dir`] only looks names up.
    #[cfg(unix)]
    fn handle(&self) -> io::Result<rustix::fd::OwnedFd> {
        use rustix::fs::{Mode, OFlags, openat};
        // Read-only is the default (`RDONLY` is 0).
        let flags = OFlags::DIRECTORY.union(OFlags::CLOEXEC);
        Ok(openat(&self.dir, ".", flags, Mode::empty())?)
    }

    /// Writes the names in this directory to the disk. Windows has no call for it.
    pub(crate) fn sync(&self) -> Result<(), StorageError> {
        self.probe
            .before(Step::Sync, "")
            .and_then(|()| {
                #[cfg(unix)]
                rustix::fs::fsync(self.handle()?)?;
                Ok(())
            })
            .during("writing a directory to the disk")
    }

    /// Gives this directory exactly `mode`, whatever the umask is. Only on Unix; on Windows the operator sets
    /// the access rights of the root, and everything below inherits them.
    pub(crate) fn set_mode(&self, mode: u32) -> Result<(), StorageError> {
        #[cfg(unix)]
        if self.mode()? != mode {
            self.probe
                .before(Step::SetMode, "")
                .and_then(|()| Ok(rustix::fs::fchmod(self.handle()?, bits(mode))?))
                .during("setting the mode of a directory")?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        Ok(())
    }

    #[cfg(unix)]
    fn mode(&self) -> Result<u32, StorageError> {
        use cap_std::fs::PermissionsExt as _;
        let metadata = self.dir.dir_metadata().during("looking at a directory")?;
        Ok(metadata.permissions().mode() & ALL_BITS)
    }

    /// Marks this directory as a version that is about to be replaced.
    ///
    /// A publish swaps the draft and the site in one step. When the process ends right after it, the old
    /// version stands where the draft was, and nothing else would tell the two cases apart. The mark goes
    /// with the directory: a draft that has it is an old version.
    pub(crate) fn mark(&self) -> Result<(), StorageError> {
        self.set_mode(MARKED_MODE)
    }

    /// Whether this directory is marked. Never on a file system that keeps no modes.
    pub(crate) fn is_marked(&self) -> Result<bool, StorageError> {
        #[cfg(unix)]
        return Ok(self.mode()? == MARKED_MODE);
        #[cfg(not(unix))]
        return Ok(false);
    }

    /// Gives an open file of this directory exactly `mode`. Only on Unix, like [`set_mode`](Self::set_mode).
    pub(crate) fn set_file_mode(
        &self,
        file: &std::fs::File,
        name: &OsStr,
        mode: u32,
    ) -> Result<(), StorageError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let metadata = file.metadata().during("looking at a file")?;
            if metadata.permissions().mode() & ALL_BITS != mode {
                self.probe
                    .before(Step::SetMode, name)
                    .and_then(|()| Ok(rustix::fs::fchmod(file, bits(mode))?))
                    .during("setting the mode of a file")?;
            }
        }
        #[cfg(not(unix))]
        let _ = (file, name, mode);
        Ok(())
    }
}

/// A file system without a fixed number of inodes (Btrfs) says that it has none at all, and one that knows no numbers (some
/// with FUSE) says the same of its blocks. That is unknown and not full.
#[cfg(unix)]
pub(crate) fn free(found: &rustix::fs::StatVfs) -> Free {
    Free {
        bytes: (found.f_blocks != 0).then(|| found.f_bavail.saturating_mul(found.f_frsize)),
        entries: (found.f_files != 0).then_some(found.f_favail),
    }
}

#[cfg(unix)]
fn bits(mode: u32) -> rustix::fs::Mode {
    rustix::fs::Mode::from_bits_truncate(mode)
}
