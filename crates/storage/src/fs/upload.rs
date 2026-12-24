//! One file on its way into a draft.

use std::sync::Arc;

use stuffcloud_core::path::SafeRelPath;

use super::folder::FILE_MODE;
use super::{Draft, Store, lock, tree};
use crate::backend::Stored;
use crate::error::StorageError;
use crate::key::DraftId;
use crate::usage::{Changed, LimitKind, Limits};

/// A file that is being received, in a part of its own outside the draft. Dropping it, for whatever reason,
/// deletes the part and gives back what it had reserved.
#[derive(Debug)]
pub(super) struct Upload {
    store: Arc<Store>,
    id: DraftId,
    draft: Arc<Draft>,
    path: SafeRelPath,
    limits: Limits,
    /// The size of the file it replaces, which it may use.
    replaces: u64,
    /// The bytes received so far, all of them reserved in the ledger of the draft.
    received: u64,
    /// The name of the part.
    part: String,
    /// The part, until the caller takes it.
    file: Option<std::fs::File>,
}

impl Upload {
    /// Checks the name and what is known of the limits before the first byte, and creates the part.
    pub(super) fn begin(
        store: &Arc<Store>,
        id: DraftId,
        path: SafeRelPath,
        limits: Limits,
    ) -> Result<Self, StorageError> {
        // Taken while the draft is locked: no sweep forgets it, and what it holds, before this upload is noted.
        let (draft, replaces) = store.change(&id, |index, draft| {
            let _usage = index.with(&path, 0, limits)?;
            Ok((Arc::clone(draft), index.size(&path).unwrap_or(0)))
        })?;
        let part = store.number();
        let _new = lock(&store.active).insert(part.clone());
        let mut upload = Self {
            store: Arc::clone(store),
            draft,
            id,
            path,
            limits,
            replaces,
            received: 0,
            part,
            file: None,
        };
        upload.file = Some(store.parts.create_file(&upload.part, FILE_MODE)?);
        Ok(upload)
    }

    /// The part to write to; once.
    pub(super) fn file(&mut self) -> Result<std::fs::File, StorageError> {
        self.file.take().ok_or(StorageError::FileNotFound)
    }

    /// Asks for room for the next `bytes`, before they are written. Counts what all uploads into the draft
    /// have received, so several at once do not write more than one could.
    pub(super) fn reserve(&mut self, bytes: usize) -> Result<(), StorageError> {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        let mut ledger = lock(&self.draft.ledger);
        let arriving = ledger.arriving.saturating_add(bytes);
        let total = ledger
            .stored
            .saturating_sub(self.replaces)
            .saturating_add(arriving);
        if total > self.limits.bytes {
            return Err(StorageError::Limit(LimitKind::Bytes));
        }
        ledger.arriving = arriving;
        self.received = self.received.saturating_add(bytes);
        Ok(())
    }

    /// Makes the part a file of the draft. The draft may have changed since the upload began, so name and
    /// limits are checked again, exactly this time.
    pub(super) fn finish(mut self) -> Result<Stored, StorageError> {
        let store = Arc::clone(&self.store);
        let size = self.received;
        store.change(&self.id, |index, draft| {
            let before = index.usage();
            index.insert(&self.path, size, self.limits)?;
            let folder = store.draft_folder(&self.id)?;
            tree::place(folder, &self.path, &store.parts, &self.part)?;
            // In one step, so that nobody counts the file twice: what has arrived is stored now, and dropping
            // the upload has nothing to give back.
            let mut ledger = lock(&draft.ledger);
            let after = index.usage();
            ledger.stored = after.bytes;
            ledger.arriving = ledger.arriving.saturating_sub(size);
            self.received = 0;
            Ok(Stored {
                size,
                change: Changed { before, after },
            })
        })
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        // Windows deletes no open file.
        drop(self.file.take());
        // Not there after `finish`. When it cannot be deleted, the next sweep does it: a part whose name is
        // not active is a leftover.
        let _gone = self.store.parts.delete_file(&self.part);
        let _active = lock(&self.store.active).remove(&self.part);
        let mut ledger = lock(&self.draft.ledger);
        ledger.arriving = ledger.arriving.saturating_sub(self.received);
        drop(ledger);
        self.store.release(&self.id, &self.draft);
    }
}
