//! A draft that is only tried.

use stuffcloud_core::path::SafeRelPath;

use crate::error::StorageError;
use crate::index::Index;
use crate::usage::{Changed, Limits, Usage};

/// The names and the sizes of a draft without a store: it refuses what [`put`](crate::StorageBackend::put) refuses, and keeps no
/// content. For a dry run, and for whoever has no store at hand.
#[derive(Debug, Default)]
pub struct Rehearsal(Index);

impl Rehearsal {
    /// Whether there is a file at `path`.
    #[must_use]
    pub fn contains(&self, path: &SafeRelPath) -> bool {
        self.0.size(path).is_some()
    }

    /// What the draft would use with a file of `size` bytes at `path`, which may still be growing.
    ///
    /// # Errors
    ///
    /// [`StorageError::Collision`] and [`StorageError::Limit`].
    pub fn check(
        &self,
        path: &SafeRelPath,
        size: u64,
        limits: Limits,
    ) -> Result<Usage, StorageError> {
        self.0.with(path, size, limits)
    }

    /// Notes a file of `size` bytes at `path`.
    ///
    /// # Errors
    ///
    /// As [`Rehearsal::check`].
    pub fn put(
        &mut self,
        path: &SafeRelPath,
        size: u64,
        limits: Limits,
    ) -> Result<Changed, StorageError> {
        let before = self.0.usage();
        self.0.insert(path, size, limits)?;
        Ok(Changed {
            before,
            after: self.0.usage(),
        })
    }

    /// What the files use, or would use if the directory `folder` at the top were everything
    /// ([`lift`](crate::StorageBackend::lift)).
    ///
    /// # Errors
    ///
    /// [`StorageError::FileNotFound`] and [`StorageError::Collision`].
    pub fn usage(&self, folder: Option<&SafeRelPath>) -> Result<Usage, StorageError> {
        folder.map_or_else(|| Ok(self.0.usage()), |folder| self.0.only_folder(folder))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::LimitKind;

    fn path(text: &str) -> SafeRelPath {
        SafeRelPath::parse(text).unwrap()
    }

    #[test]
    fn it_refuses_what_a_store_refuses() {
        let limits = Limits {
            bytes: 10,
            files: 3,
            folders: 1,
        };
        let mut draft = Rehearsal::default();
        let would = draft.check(&path("site/a"), 10, limits).unwrap();
        assert_eq!((would.bytes, would.files, would.folders), (10, 1, 1));
        let nothing = draft.usage(None).unwrap();
        assert_eq!(nothing, Usage::default());
        assert!(!draft.contains(&path("site/a")));
        let changed = draft.put(&path("site/a"), 4, limits).unwrap();
        assert_eq!(changed.before, nothing);
        assert!(draft.contains(&path("site/a")));
        assert!(!draft.contains(&path("site")) && !draft.contains(&path("site/A")));
        let usage = |bytes, files, folders| Usage {
            bytes,
            files,
            folders,
        };
        assert_eq!(changed.after, usage(4, 1, 1));
        assert_eq!(draft.usage(None).unwrap(), usage(4, 1, 1));
        assert_eq!(draft.usage(Some(&path("site"))).unwrap(), usage(4, 1, 0));
        let limit = |kind| StorageError::Limit(kind).to_string();
        for (name, size, error) in [
            ("site/b", 7, limit(LimitKind::Bytes)),
            ("b/c", 0, limit(LimitKind::Folders)),
            (
                "site/A",
                0,
                "the name collides with one that is there already".to_owned(),
            ),
        ] {
            let checked = draft.check(&path(name), size, limits).unwrap_err();
            assert_eq!(checked.to_string(), error);
            let put = draft.put(&path(name), size, limits).unwrap_err();
            assert_eq!(put.to_string(), error);
        }
        let _changed = draft.put(&path("b"), 6, limits).unwrap();
        let other = draft.usage(Some(&path("site"))).unwrap_err();
        assert!(matches!(other, StorageError::Collision { existing } if existing == "b"));
    }
}
