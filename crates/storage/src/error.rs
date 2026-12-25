//! What can go wrong in a storage backend.

use std::io;

use crate::usage::LimitKind;

/// Why a storage operation failed.
///
/// The texts name no file and no site: a name is the user's business and does not belong into a log. The
/// fields have the names, for the answer to the user who sent them.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StorageError {
    /// There is no draft with this id: never created, discarded, or published.
    #[error("there is no such draft")]
    DraftNotFound,
    /// There is a draft with this id already.
    #[error("there is a draft with this id already")]
    DraftExists,
    /// The site is not published.
    #[error("the site is not published")]
    SiteNotFound,
    /// The tree has no file at this path.
    #[error("there is no such file")]
    FileNotFound,
    /// The name cannot be stored next to one that is there: both are the same on a file system that ignores
    /// case, or one is a file and the other a directory.
    #[error("the name collides with one that is there already")]
    Collision {
        /// The path (of a file or a directory) that is there.
        existing: String,
    },
    /// The tree would exceed a limit.
    #[error("the limit is reached: {0}")]
    Limit(LimitKind),
    /// The stream with the content failed.
    #[error("the content could not be read to its end")]
    Source(#[source] io::Error),
    /// The storage has no space left. A [`put`](crate::StorageBackend::put) that answers this has changed nothing.
    #[error("the storage is full")]
    Full,
    /// The store holds something it never writes: a link, a device, a pipe, or a name no upload can have.
    /// Somebody else put it there.
    #[error("the store holds something that stuffcloud did not put there")]
    Foreign {
        /// Its path inside the tree. When it stands in the place of a site, `<site base>/<name>`, or `<site base>`
        /// when it stands in the place of all sites of that base. Otherwise its name.
        path: String,
    },
    /// A site was replaced and is not there any more, and nobody took it offline through the store. The version
    /// before it is kept until the site is back in its place, or removed.
    #[error("a site that was replaced is not in its place any more")]
    Missing {
        /// Where it was, as `<site base>/<name>`.
        path: String,
    },
    /// Another process uses this store.
    #[error("another process uses this store")]
    InUse,
    /// The storage failed in another way.
    #[error("the storage failed while {action}")]
    Io {
        /// What was being done.
        action: &'static str,
        /// The error of the operating system.
        #[source]
        source: io::Error,
    },
}

/// Says what was being done when an [`io::Error`] came up.
pub(crate) trait During<T> {
    fn during(self, action: &'static str) -> Result<T, StorageError>;
}

impl<T> During<T> for io::Result<T> {
    fn during(self, action: &'static str) -> Result<T, StorageError> {
        self.map_err(|source| match source.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => StorageError::Full,
            _ => StorageError::Io { action, source },
        })
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;

    #[test]
    fn a_full_disk_has_an_error_of_its_own() {
        for kind in [io::ErrorKind::StorageFull, io::ErrorKind::QuotaExceeded] {
            let error = Err::<(), _>(io::Error::from(kind)).during("x").unwrap_err();
            assert!(matches!(error, StorageError::Full), "{kind:?}");
        }
        let error = Err::<(), _>(io::Error::other("why"))
            .during("writing")
            .unwrap_err();
        assert_eq!(error.to_string(), "the storage failed while writing");
        assert_eq!(error.source().unwrap().to_string(), "why");
        assert_eq!(Ok::<_, io::Error>(7).during("x").unwrap(), 7);
    }

    #[test]
    #[cfg(unix)]
    fn the_numbers_of_a_full_disk_are_known() {
        for number in [
            rustix::io::Errno::NOSPC.raw_os_error(),
            rustix::io::Errno::DQUOT.raw_os_error(),
        ] {
            let error = Err::<(), _>(io::Error::from_raw_os_error(number)).during("x");
            assert!(matches!(error, Err(StorageError::Full)), "{number}");
        }
    }

    #[test]
    fn texts_are_specific_and_name_no_file() {
        let name = || "secret-name".to_owned();
        let cases = [
            (StorageError::DraftNotFound, "there is no such draft"),
            (
                StorageError::DraftExists,
                "there is a draft with this id already",
            ),
            (StorageError::SiteNotFound, "the site is not published"),
            (StorageError::FileNotFound, "there is no such file"),
            (
                StorageError::Collision { existing: name() },
                "the name collides with one that is there already",
            ),
            (
                StorageError::Limit(LimitKind::Files),
                "the limit is reached: files",
            ),
            (
                StorageError::Source(io::Error::other(name())),
                "the content could not be read to its end",
            ),
            (StorageError::Full, "the storage is full"),
            (
                StorageError::Foreign { path: name() },
                "the store holds something that stuffcloud did not put there",
            ),
            (
                StorageError::Missing { path: name() },
                "a site that was replaced is not in its place any more",
            ),
            (StorageError::InUse, "another process uses this store"),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }
}
