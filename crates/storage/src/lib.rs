//! Storage of the files of hosted sites (H-04, ADR 0003 and 0048; `docs/SPEC.md`, sections 4 and 9).
//!
//! [`StorageBackend`] is the interface, [`FsStorage`] the one implementation: a directory tree that
//! the web server serves without asking stuffcloud. The suite in `tests/contract` says what every
//! implementation has to do; a later S3-compatible one runs it unchanged.
//!
//! A tree of files is either
//!
//! - a **draft** ([`DraftId`]): being uploaded, or a site that was taken offline. Nobody serves it. Files are
//!   added and deleted here, and only here.
//! - a **site** ([`SiteKey`]): what is served. It never changes file by file, only as a whole:
//!   [`publish`](StorageBackend::publish) turns a draft into the site,
//!   [`unpublish`](StorageBackend::unpublish) turns the site into a draft.
//!
//! Metadata (who owns what, when it expires, how much an account may use) stays in the database. The
//! caller picks the id of a draft and stores it **before** the call, so that a crash at any moment leaves
//! nothing that the database cannot find again.

mod backend;
mod error;
mod fs;
mod index;
mod key;
mod rehearsal;
mod usage;

pub use backend::{
    BoxFuture, FileEntry, FilePage, Object, Published, Source, StorageBackend, Stored, Tree,
};
pub use error::StorageError;
pub use fs::{DEFAULT_GRACE, FsStorage, Unsettled, free_space};
pub use key::{DraftId, KeyError, MAX_SITE_BASE_BYTES, SiteKey, StoreId};
pub use rehearsal::Rehearsal;
pub use usage::{Changed, Free, LimitKind, Limits, Usage};
