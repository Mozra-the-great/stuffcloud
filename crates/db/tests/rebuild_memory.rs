//! The rebuild after a deletion must not need the memory of a copy of the database (#438): with a tight limit the
//! kernel ends the process, and everybody who deletes an account could cause it. This is a test program of its
//! own, because it reads the peak of the whole process.
#![cfg(target_os = "linux")]

use rusqlite::Connection;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_db::store::{Preconditions, WriteContext};
use stuffcloud_db::{Database, PersonDeletion, SiteFiles, Traces};

/// How big the database gets, and what the rebuild may take of it.
const DATABASE_KIB: u64 = 64 * 1024;
const ALLOWED_KIB: u64 = 16 * 1024;

const NOW: i64 = 1_800_000_000_000;

#[test]
fn a_rebuild_does_not_copy_the_database_into_memory() {
    // The most memory this process ever had, in KiB.
    let peak = || -> u64 {
        std::fs::read_to_string("/proc/self/status")
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("VmHWM:"))
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap()
            .parse()
            .unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("big.sqlite3");
    let db = Database::open(&file).unwrap();
    let _report = db.migrate().unwrap();
    let person = db
        .create_user("wanda", UserKind::Person, Role::User, None, 1)
        .unwrap();
    Connection::open(&file)
        .unwrap()
        .execute_batch(&format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {DATABASE_KIB})
             INSERT INTO audit_log (at, action, kind, key, category)
             SELECT i, 'filler', 'session', hex(randomblob(512)), 'security' FROM n;"
        ))
        .unwrap();
    let context = WriteContext {
        now: NOW,
        actor: None,
        dry_run: false,
    };
    let deleted = db
        .delete_own_account(
            person.id,
            &Preconditions::default(),
            SiteFiles::Go,
            &context,
        )
        .unwrap();
    assert!(matches!(deleted, PersonDeletion::Deleted(_)));
    let before = peak();
    assert_eq!(db.remove_traces(NOW).unwrap(), Traces::Gone);
    let grown = peak().saturating_sub(before);
    assert!(std::fs::metadata(&file).unwrap().len() / 1024 > DATABASE_KIB);
    assert!(grown < ALLOWED_KIB, "{grown} KiB more");
    // The temporary file is gone, and the log is empty.
    let mut names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["big.sqlite3", "big.sqlite3-shm", "big.sqlite3-wal"]);
}
