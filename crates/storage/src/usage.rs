//! What a tree uses, and what it may use.

use std::fmt;

/// What the files of a tree add up to.
///
/// The numbers come from the names and contents alone, so every backend reports the same for the same
/// files, whatever blocks or inodes they take.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// The bytes of all files.
    pub bytes: u64,
    /// The number of files.
    pub files: u64,
    /// The number of different directories in the paths of the files: `a/b/c.txt` alone has two.
    pub folders: u64,
}

/// What one change did to the usage of a draft. Changes that run at once come one after the other here, so whoever adds up
/// what each did has the usage of the draft in the end, in whatever order they are told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Changed {
    /// Right before the change.
    pub before: Usage,
    /// Right after it.
    pub after: Usage,
}

/// The most a tree may use. Every bound is inclusive.
///
/// `folders` is there because a directory costs space on a disk too: without it a few thousand empty
/// files in deep paths of their own take hundreds of megabytes that `bytes` does not see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// See [`Usage::bytes`].
    pub bytes: u64,
    /// See [`Usage::files`].
    pub files: u64,
    /// See [`Usage::folders`].
    pub folders: u64,
}

/// What the file system of a backend has left for the app, whoever fills it. `None`: the backend cannot tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Free {
    /// Bytes.
    pub bytes: Option<u64>,
    /// Files and directories. Many file systems have a fixed number of them (inodes), which small files use up long before
    /// the bytes.
    pub entries: Option<u64>,
}

/// Which of the [`Limits`] was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitKind {
    /// Too many bytes.
    Bytes,
    /// Too many files.
    Files,
    /// Too many directories.
    Folders,
}

impl Limits {
    /// No limit at all.
    pub const NONE: Self = Self {
        bytes: u64::MAX,
        files: u64::MAX,
        folders: u64::MAX,
    };

    /// Whether `usage` stays within the limits.
    ///
    /// # Errors
    ///
    /// The first limit it exceeds, in the order of the fields.
    pub fn check(&self, usage: Usage) -> Result<(), LimitKind> {
        if usage.bytes > self.bytes {
            return Err(LimitKind::Bytes);
        }
        if usage.files > self.files {
            return Err(LimitKind::Files);
        }
        if usage.folders > self.folders {
            return Err(LimitKind::Folders);
        }
        Ok(())
    }
}

impl fmt::Display for LimitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Bytes => "bytes",
            Self::Files => "files",
            Self::Folders => "directories",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_limit_is_inclusive_and_named() {
        let limits = Limits {
            bytes: 10,
            files: 2,
            folders: 1,
        };
        let usage = |bytes, files, folders| Usage {
            bytes,
            files,
            folders,
        };
        assert_eq!(limits.check(usage(10, 2, 1)), Ok(()));
        assert_eq!(limits.check(usage(11, 2, 1)), Err(LimitKind::Bytes));
        assert_eq!(limits.check(usage(10, 3, 1)), Err(LimitKind::Files));
        assert_eq!(limits.check(usage(10, 2, 2)), Err(LimitKind::Folders));
        assert_eq!(limits.check(usage(11, 3, 2)), Err(LimitKind::Bytes));
        assert_eq!(
            Limits::NONE.check(usage(u64::MAX, u64::MAX, u64::MAX)),
            Ok(())
        );
        assert_eq!(LimitKind::Bytes.to_string(), "bytes");
        assert_eq!(LimitKind::Files.to_string(), "files");
        assert_eq!(LimitKind::Folders.to_string(), "directories");
    }
}
