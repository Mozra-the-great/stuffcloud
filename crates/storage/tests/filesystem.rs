//! The filesystem backend from the outside: the contract, and a store in which somebody else has put
//! things.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test, and the helpers outside #[test] functions are test code too"
)]

mod contract;

use std::time::Duration;

use stuffcloud_storage::FsStorage;
use tempfile::TempDir;

async fn open() -> (FsStorage, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let storage = FsStorage::open(dir.path(), Duration::ZERO).await.unwrap();
    (storage, dir)
}

contract!(open);

// Windows renames no directory with an open file in it and ignores the case of names; it is for
// development only (ADR 0048).
#[cfg(unix)]
contract!(open: a_reader_keeps_the_version_it_has_opened a_lookup_is_exact);

#[cfg(unix)]
#[path = "hostile/mod.rs"]
mod hostile;
