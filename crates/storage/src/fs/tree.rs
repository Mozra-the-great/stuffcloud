//! Walking the directory of a tree.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use stuffcloud_core::path::SafeRelPath;

use super::folder::{FILE_MODE, FOLDER_MODE, Folder, Kind};
use crate::backend::{FileEntry, FilePage};
use crate::error::StorageError;
use crate::index::Index;
use crate::usage::Limits;

/// Opens the file at `path` and says how large it is.
pub(super) fn find(
    root: &Folder,
    path: &SafeRelPath,
) -> Result<(std::fs::File, u64), StorageError> {
    let (parents, name) = split(path);
    let mut inner: Option<Folder> = None;
    for part in parents {
        let next = named(path.as_str(), inner.as_ref().unwrap_or(root).folder(part))?;
        inner = Some(next.ok_or(StorageError::FileNotFound)?);
    }
    named(path.as_str(), inner.as_ref().unwrap_or(root).file(name))?
        .ok_or(StorageError::FileNotFound)
}

/// All files below `root`, in no order.
pub(super) fn files(root: &Folder) -> Result<Vec<FileEntry>, StorageError> {
    let mut files = Vec::new();
    let _any = walk(root, "", false, &mut |file| files.push(file))?;
    Ok(files)
}

/// The first `limit` files below `root` after `after`, by path.
pub(super) fn page(
    root: &Folder,
    after: Option<&str>,
    limit: NonZeroUsize,
) -> Result<FilePage, StorageError> {
    let mut cut = Cut::new(after, limit);
    let _any = walk(root, "", false, &mut |file| cut.take(file))?;
    Ok(cut.page())
}

/// Files that come in no order, of which only a page is kept.
struct Cut<'a> {
    after: Option<&'a str>,
    limit: NonZeroUsize,
    /// The first ones so far, one more than the page has: it says that there are more.
    first: BTreeMap<SafeRelPath, u64>,
}

impl<'a> Cut<'a> {
    fn new(after: Option<&'a str>, limit: NonZeroUsize) -> Self {
        Self {
            after,
            limit,
            first: BTreeMap::new(),
        }
    }

    fn is_full(&self) -> bool {
        self.first.len() == self.limit.saturating_add(1).get()
    }

    fn take(&mut self, file: FileEntry) {
        if self.after.is_some_and(|after| file.path.as_str() <= after) {
            return;
        }
        let full = self.is_full();
        let _none = self.first.insert(file.path, file.size);
        if full {
            let _last = self.first.pop_last();
        }
    }

    fn page(self) -> FilePage {
        let more = self.is_full();
        let files = self.first.into_iter().take(self.limit.get());
        FilePage {
            files: files.map(|(path, size)| FileEntry { path, size }).collect(),
            more,
        }
    }
}

/// Like [`files`], for a draft: deletes the empty directories a failed operation left behind and gives
/// everything the mode it has to have, whoever changed it.
pub(super) fn repair(root: &Folder) -> Result<Vec<FileEntry>, StorageError> {
    root.set_mode(FOLDER_MODE)?;
    let mut files = Vec::new();
    let _any = walk(root, "", true, &mut |file| files.push(file))?;
    Ok(files)
}

/// The index of these files.
///
/// Errors: [`StorageError::Foreign`] when two names collide, which no upload can bring about.
pub(super) fn index(files: Vec<FileEntry>) -> Result<Index, StorageError> {
    let mut index = Index::default();
    for file in files {
        index
            .insert(&file.path, file.size, Limits::NONE)
            .map_err(|_| foreign(file.path.as_str()))?;
    }
    Ok(index)
}

fn foreign(path: &str) -> StorageError {
    StorageError::Foreign {
        path: path.to_owned(),
    }
}

/// Puts the whole path into an error that knows only the last name of it.
pub(super) fn named<T>(path: &str, result: Result<T, StorageError>) -> Result<T, StorageError> {
    result.map_err(|error| match error {
        StorageError::Foreign { .. } => foreign(path),
        other => other,
    })
}

/// Gives the files below `folder` to `take` and says whether there is any. A path that no upload can have is foreign,
/// and that bounds the depth: [`SafeRelPath`] has at most 32 levels.
fn walk(
    folder: &Folder,
    above: &str,
    repair: bool,
    take: &mut dyn FnMut(FileEntry),
) -> Result<bool, StorageError> {
    let mut any = false;
    // A repair deletes some of the names.
    let names: Box<dyn Iterator<Item = _>> = if repair {
        Box::new(folder.names()?.into_iter().map(Ok))
    } else {
        Box::new(folder.entries()?)
    };
    for entry in names {
        let (name, kind) = entry?;
        let text = format!("{above}{}", name.to_string_lossy());
        let path = SafeRelPath::parse(&text)
            .ok()
            .filter(|path| name.to_str().is_some() && path.as_str() == text)
            .ok_or_else(|| foreign(&text))?;
        if kind == Kind::Folder {
            let inner = named(&text, folder.folder(&name))?.ok_or_else(|| foreign(&text))?;
            if repair {
                inner.set_mode(FOLDER_MODE)?;
            }
            let filled = walk(&inner, &format!("{text}/"), repair, take)?;
            drop(inner);
            if repair && !filled {
                folder.delete_folder(&name)?;
            }
            any |= filled;
        } else {
            let (file, size) = named(&text, folder.file(&name))?.ok_or_else(|| foreign(&text))?;
            if repair {
                folder.set_file_mode(&file, &name, FILE_MODE)?;
            }
            take(FileEntry { path, size });
            any = true;
        }
    }
    Ok(any)
}

/// The directories on the way to a file, outermost first and without `root`, and the name of the file.
fn split(path: &SafeRelPath) -> (Vec<&str>, &str) {
    let mut parts: Vec<&str> = path.components().collect();
    let name = parts.pop().unwrap_or_default();
    (parts, name)
}

/// Moves the received file `part` of `parts` to `path` below `root`, with the directories it needs.
pub(super) fn place(
    root: Folder,
    path: &SafeRelPath,
    parts: &Folder,
    part: &str,
) -> Result<(), StorageError> {
    let (parents, name) = split(path);
    let mut folder = root;
    for parent in parents {
        folder = named(path.as_str(), folder.ensure(parent, FOLDER_MODE))?;
    }
    parts.rename(part, &folder, name)?;
    // The file is there. "Full" would say that it is not, and it would count for nobody.
    folder.sync().map_err(|error| match error {
        StorageError::Full => StorageError::Io {
            action: "writing a directory to the disk",
            source: std::io::ErrorKind::StorageFull.into(),
        },
        other => other,
    })
}

/// Notes on the disk that there is no file at `path` below `root`: writes the innermost directory on the way to it
/// that is there. Whoever deleted the file or an empty directory changed that one last.
pub(super) fn note_deleted(root: Folder, path: &SafeRelPath) -> Result<(), StorageError> {
    let (parents, _) = split(path);
    let mut folder = root;
    for parent in parents {
        let Some(inner) = named(path.as_str(), folder.folder(parent))? else {
            break;
        };
        folder = inner;
    }
    folder.sync()
}

/// Deletes the file at `path` below `root` and the innermost `emptied` directories on the way to it.
pub(super) fn delete(root: Folder, path: &SafeRelPath, emptied: usize) -> Result<(), StorageError> {
    let (parents, name) = split(path);
    let mut folders = vec![root];
    for parent in &parents {
        let next = match folders.last() {
            Some(folder) => named(path.as_str(), folder.folder(parent))?,
            None => None,
        };
        folders.push(next.ok_or_else(|| foreign(path.as_str()))?);
    }
    let mut names = parents.iter().rev();
    let mut folder = folders.pop();
    if let Some(folder) = &folder {
        folder.delete_file(name)?;
    }
    for _ in 0..emptied {
        // Closed before it is deleted: Windows deletes no open directory.
        folder = folders.pop();
        if let (Some(folder), Some(name)) = (&folder, names.next()) {
            folder.delete_folder(name)?;
        }
    }
    folder.map_or(Ok(()), |folder| folder.sync())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn file(name: &str, size: u64) -> FileEntry {
        FileEntry {
            path: SafeRelPath::parse(name).unwrap(),
            size,
        }
    }

    proptest! {
        /// #503: a page is cut while the files come, so a request for 2 of 100 000 files does not hold all of them.
        #[test]
        fn a_page_is_cut_from_files_in_any_order(
            names in proptest::collection::hash_set("[a-c]{1,3}(/[a-c]{1,2})?", 0..24),
            after in proptest::option::of("[a-c/]{0,4}"),
            limit in 1_usize..12,
        ) {
            let limit = NonZeroUsize::new(limit).unwrap();
            let mut cut = Cut::new(after.as_deref(), limit);
            let mut expected = Vec::new();
            for (size, name) in (0..).zip(&names) {
                cut.take(file(name, size));
                prop_assert!(cut.first.len() <= limit.saturating_add(1).get());
                if after.as_ref().is_none_or(|after| name > after) {
                    expected.push(file(name, size));
                }
            }
            expected.sort_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
            let more = expected.len() > limit.get();
            expected.truncate(limit.get());
            prop_assert_eq!(cut.page(), FilePage { files: expected, more });
        }
    }

    #[test]
    fn the_file_a_page_continues_after_is_not_on_it() {
        let limit = NonZeroUsize::new(2).unwrap();
        let page = |after| {
            let mut cut = Cut::new(after, limit);
            for name in ["d", "b", "a", "c"] {
                cut.take(file(name, 1));
            }
            let page = cut.page();
            let names: Vec<String> = page
                .files
                .iter()
                .map(|file| file.path.as_str().to_owned())
                .collect();
            (names.concat(), page.more)
        };
        assert_eq!(page(None), ("ab".to_owned(), true));
        assert_eq!(page(Some("a")), ("bc".to_owned(), true));
        assert_eq!(page(Some("b")), ("cd".to_owned(), false));
        assert_eq!(page(Some("c")), ("d".to_owned(), false));
        assert_eq!(page(Some("d")), (String::new(), false));
    }
}
