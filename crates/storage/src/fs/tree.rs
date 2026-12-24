//! Walking the directory of a tree.

use stuffcloud_core::path::SafeRelPath;

use super::folder::{FILE_MODE, FOLDER_MODE, Folder, Kind};
use crate::backend::FileEntry;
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
    let _any = walk(root, "", false, &mut files)?;
    Ok(files)
}

/// Like [`files`], for a draft: deletes the empty directories a failed operation left behind and gives
/// everything the mode it has to have, whoever changed it.
pub(super) fn repair(root: &Folder) -> Result<Vec<FileEntry>, StorageError> {
    root.set_mode(FOLDER_MODE)?;
    let mut files = Vec::new();
    let _any = walk(root, "", true, &mut files)?;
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

/// Collects the files below `folder` and says whether there is any. A path that no upload can have is foreign,
/// and that bounds the depth: [`SafeRelPath`] has at most 32 levels.
fn walk(
    folder: &Folder,
    above: &str,
    repair: bool,
    files: &mut Vec<FileEntry>,
) -> Result<bool, StorageError> {
    let mut any = false;
    for (name, kind) in folder.names()? {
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
            let filled = walk(&inner, &format!("{text}/"), repair, files)?;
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
            files.push(FileEntry { path, size });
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
    folder.sync()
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
