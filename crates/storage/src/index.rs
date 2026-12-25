//! Which names a draft holds: finds collisions and counts, without touching the disk.
//!
//! Two names collide when a file system could take them for one. A path is in NFC already
//! ([`SafeRelPath`]), so what is left is case: `A.txt` and `a.txt` are two files on Linux and one on
//! Windows and macOS, where somebody may unpack an export. The comparison is on purpose wider than
//! that of any single file system (`ß` equals `SS`, `ı` equals `i`).

use std::collections::HashMap;

use stuffcloud_core::path::SafeRelPath;
use unicode_normalization::UnicodeNormalization;

use crate::error::StorageError;
use crate::usage::{Limits, Usage};

/// The form in which two colliding names are equal.
fn folded(name: &str) -> String {
    // Lower case first: the capital sharp s has no other upper case, its small form has `SS`.
    name.nfd()
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .nfc()
        .collect()
}

#[derive(Debug)]
enum Node {
    File(u64),
    Folder(Branch),
}

#[derive(Debug)]
struct Named {
    /// The name as it was given.
    name: String,
    node: Node,
}

#[derive(Debug, Default)]
struct Branch(HashMap<String, Named>);

/// The names and sizes of all files of a tree.
#[derive(Debug, Default)]
pub(crate) struct Index {
    root: Branch,
    usage: Usage,
}

/// What a file at some path would be.
struct Place {
    /// How many directories come into being with it.
    new_folders: u64,
    /// The size of the file it replaces.
    old: Option<u64>,
}

impl Index {
    pub(crate) fn usage(&self) -> Usage {
        self.usage
    }

    fn place(&self, path: &SafeRelPath) -> Result<Place, StorageError> {
        let mut branch = &self.root;
        let mut walked = String::new();
        let mut parts = path.components().peekable();
        while let Some(part) = parts.next() {
            let last = parts.peek().is_none();
            let Some(there) = branch.0.get(&folded(part)) else {
                let new_folders = u64::try_from(parts.count()).unwrap_or(u64::MAX);
                return Ok(Place {
                    new_folders,
                    old: None,
                });
            };
            walked.push_str(&there.name);
            match &there.node {
                Node::File(size) if last && there.name == part => {
                    return Ok(Place {
                        new_folders: 0,
                        old: Some(*size),
                    });
                }
                Node::Folder(next) if !last && there.name == part => branch = next,
                _ => return Err(StorageError::Collision { existing: walked }),
            }
            walked.push('/');
        }
        // A path has at least one part, and its last part returns above.
        Err(StorageError::FileNotFound)
    }

    /// What the tree would use if the directory `folder` at its top were the whole tree.
    ///
    /// Errors: [`StorageError::FileNotFound`] when there is no such directory, [`StorageError::Collision`] with the first other name when
    /// it is not everything there is.
    pub(crate) fn only_folder(&self, folder: &SafeRelPath) -> Result<Usage, StorageError> {
        let inside = self.root.0.get(&folded(folder.as_str()));
        if !inside.is_some_and(|named| {
            named.name == folder.as_str() && matches!(named.node, Node::Folder(_))
        }) {
            return Err(StorageError::FileNotFound);
        }
        let others = self.root.0.values().map(|named| &named.name);
        if let Some(existing) = others.filter(|name| *name != folder.as_str()).min() {
            return Err(StorageError::Collision {
                existing: existing.clone(),
            });
        }
        Ok(Usage {
            folders: self.usage.folders.saturating_sub(1),
            ..self.usage
        })
    }

    /// Makes the directory `folder` the whole tree. The caller has asked [`only_folder`](Self::only_folder).
    pub(crate) fn lift(&mut self, folder: &SafeRelPath) {
        if let Some(Named {
            node: Node::Folder(inside),
            ..
        }) = self.root.0.remove(&folded(folder.as_str()))
        {
            self.root = inside;
            self.usage.folders = self.usage.folders.saturating_sub(1);
        }
    }

    /// The size of the file at `path`; `None` when there is none.
    pub(crate) fn size(&self, path: &SafeRelPath) -> Option<u64> {
        self.place(path).ok().and_then(|place| place.old)
    }

    /// What the tree would use with a file of `size` bytes at `path`.
    ///
    /// Errors: [`StorageError::Collision`], [`StorageError::Limit`].
    pub(crate) fn with(
        &self,
        path: &SafeRelPath,
        size: u64,
        limits: Limits,
    ) -> Result<Usage, StorageError> {
        let place = self.place(path)?;
        let mut usage = self.usage;
        match place.old {
            Some(old) => usage.bytes = usage.bytes.saturating_sub(old),
            None => usage.files = usage.files.saturating_add(1),
        }
        usage.bytes = usage.bytes.saturating_add(size);
        usage.folders = usage.folders.saturating_add(place.new_folders);
        limits.check(usage).map_err(StorageError::Limit)?;
        Ok(usage)
    }

    /// Notes the file; refuses what [`with`](Self::with) refuses.
    pub(crate) fn insert(
        &mut self,
        path: &SafeRelPath,
        size: u64,
        limits: Limits,
    ) -> Result<(), StorageError> {
        let usage = self.with(path, size, limits)?;
        let mut branch = &mut self.root;
        let mut parts = path.components().peekable();
        while let Some(part) = parts.next() {
            let leaf = parts.peek().is_none();
            let named = branch.0.entry(folded(part)).or_insert_with(|| Named {
                name: part.to_owned(),
                node: if leaf {
                    Node::File(size)
                } else {
                    Node::Folder(Branch::default())
                },
            });
            match &mut named.node {
                Node::File(there) => {
                    *there = size;
                    break;
                }
                Node::Folder(next) => branch = next,
            }
        }
        self.usage = usage;
        Ok(())
    }

    /// Forgets the file and says how many directories became empty with it; `None` when there is no such
    /// file.
    pub(crate) fn remove(&mut self, path: &SafeRelPath) -> Option<usize> {
        let size = self.size(path)?;
        let parts: Vec<&str> = path.components().collect();
        let emptied = self.root.remove(&parts);
        self.usage.bytes = self.usage.bytes.saturating_sub(size);
        self.usage.files = self.usage.files.saturating_sub(1);
        self.usage.folders = self
            .usage
            .folders
            .saturating_sub(u64::try_from(emptied).unwrap_or(u64::MAX));
        Some(emptied)
    }
}

impl Branch {
    /// Removes the file at `parts` and every directory that is empty then; says how many.
    fn remove(&mut self, parts: &[&str]) -> usize {
        let Some((first, rest)) = parts.split_first() else {
            return 0;
        };
        let key = folded(first);
        let Some(named) = self.0.get_mut(&key) else {
            return 0;
        };
        let Node::Folder(next) = &mut named.node else {
            let _file = self.0.remove(&key);
            return 0;
        };
        let emptied = next.remove(rest);
        if !next.0.is_empty() {
            return emptied;
        }
        let _folder = self.0.remove(&key);
        emptied.saturating_add(1)
    }
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
