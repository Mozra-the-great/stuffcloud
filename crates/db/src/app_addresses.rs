//! The addresses the app had (#457, ADR 0047 addendum). Whoever gets a name the app had until a short
//! time ago inherits its bookmarks, the exact matches of password managers and the browser storage of
//! that origin, so a former address is held like the name of a deleted site: for
//! [`stuffcloud_core::zone::NAME_HOLD_DAYS`] days.
//!
//! - The running app calls [`Database::hold_app_address`] at its start and again with every purge, which
//!   moves the end of the hold of its own address on. When the app stops using an address, nobody does
//!   that any more, and the hold ends by itself.
//! - Each address has its own row, so several moves in a row hold every one of them, and an app that
//!   moves back just goes on with the row it has. Two instances with different addresses on one
//!   database hold both.
//! - An address outside every zone is stored too: a zone around it may come later.

use rusqlite::{Connection, params};
use stuffcloud_core::zone::held_until;

use crate::{Database, DbError};

/// The hosts besides `current` that the app had, or has too, and that are held at `now`.
pub(crate) fn former_hosts(
    conn: &Connection,
    current: &str,
    now: i64,
) -> Result<Vec<String>, DbError> {
    let mut statement = conn.prepare(
        "SELECT host FROM app_addresses WHERE host <> ?1 AND held_until > ?2 ORDER BY host",
    )?;
    let rows = statement.query_map(params![current, now], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Database {
    /// Notes that the app runs at `host`, whose hold starts anew.
    ///
    /// The address that was in use last before this one gets the full time as well, once: an app that
    /// was off for months, or comes from an old backup, and starts at a new address has moved now
    /// and not when it was last seen.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn hold_app_address(&self, host: &str, now: i64) -> Result<(), DbError> {
        let until = held_until(now);
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute(
            "UPDATE app_addresses SET held_until = ?1, last_used = 0 WHERE last_used = 1",
            [until],
        )?;
        let _rows = tx.execute(
            "INSERT INTO app_addresses (host, held_until, last_used) VALUES (?1, ?2, 1)
             ON CONFLICT (host) DO UPDATE SET held_until = excluded.held_until, last_used = 1",
            params![host, until],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The hosts besides `current` that the app had, or has too, and that are held at `now`.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn former_app_hosts(&self, current: &str, now: i64) -> Result<Vec<String>, DbError> {
        former_hosts(&*self.lock()?, current, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;
    const DAY: i64 = 86_400_000;
    /// 90 days, written out a second time.
    const HOLD: i64 = 7_776_000_000;
    const OLD: &str = "old.example.org";
    const NEW: &str = "new.example.org";

    fn db() -> (tempfile::TempDir, Database) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("app.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        (dir, db)
    }

    fn former(db: &Database, current: &str, now: i64) -> Vec<String> {
        db.former_app_hosts(current, now).unwrap()
    }

    #[test]
    fn a_former_address_is_held_for_ninety_days_after_its_last_use() {
        let (_dir, db) = db();
        assert_eq!(former(&db, OLD, NOW), Vec::<String>::new());
        db.hold_app_address(OLD, NOW).unwrap();
        db.hold_app_address(OLD, NOW + DAY).unwrap();
        // The address the app has is no former one.
        assert_eq!(former(&db, OLD, NOW + DAY), Vec::<String>::new());
        db.hold_app_address(NEW, NOW + 2 * DAY).unwrap();
        db.hold_app_address(NEW, NOW + 50 * DAY).unwrap();
        let end = NOW + 2 * DAY + HOLD;
        assert_eq!(former(&db, NEW, end - 1), [OLD]);
        assert_eq!(former(&db, NEW, end), Vec::<String>::new());
    }

    /// The app was off for longer than a hold and starts elsewhere: it moves now.
    #[test]
    fn the_hold_starts_with_the_move_and_not_with_the_last_use() {
        let (_dir, db) = db();
        db.hold_app_address(OLD, NOW).unwrap();
        let moved = NOW + 200 * DAY;
        db.hold_app_address(NEW, moved).unwrap();
        // Later starts at the new address do not move the end of the old one.
        db.hold_app_address(NEW, moved).unwrap();
        db.hold_app_address(NEW, moved + DAY).unwrap();
        db.hold_app_address(NEW, moved + 2 * DAY).unwrap();
        assert_eq!(former(&db, NEW, moved + HOLD - 1), [OLD]);
        assert_eq!(former(&db, NEW, moved + HOLD), Vec::<String>::new());
    }

    #[test]
    fn every_move_holds_its_own_address() {
        let (_dir, db) = db();
        let third = "third.example.net";
        db.hold_app_address(OLD, NOW).unwrap();
        db.hold_app_address(NEW, NOW + 10 * DAY).unwrap();
        db.hold_app_address(third, NOW + 20 * DAY).unwrap();
        assert_eq!(former(&db, third, NOW + 20 * DAY), [NEW, OLD]);
        assert_eq!(former(&db, third, NOW + 10 * DAY + HOLD - 1), [NEW, OLD]);
        assert_eq!(former(&db, third, NOW + 10 * DAY + HOLD), [NEW]);
        assert_eq!(
            former(&db, third, NOW + 20 * DAY + HOLD),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_move_back_leaves_only_the_other_address() {
        let (_dir, db) = db();
        db.hold_app_address(OLD, NOW).unwrap();
        db.hold_app_address(NEW, NOW + DAY).unwrap();
        db.hold_app_address(OLD, NOW + 2 * DAY).unwrap();
        assert_eq!(former(&db, OLD, NOW + 2 * DAY + HOLD - 1), [NEW]);
        assert_eq!(former(&db, OLD, NOW + 2 * DAY + HOLD), Vec::<String>::new());
    }

    /// Two instances with one database: each address is one of the app for the other, for as long as
    /// both run.
    #[test]
    fn two_instances_hold_both_addresses() {
        let (_dir, db) = db();
        for day in 0..200 {
            db.hold_app_address(OLD, NOW + day * DAY).unwrap();
            db.hold_app_address(NEW, NOW + day * DAY + 1).unwrap();
        }
        let now = NOW + 200 * DAY;
        assert_eq!(former(&db, NEW, now), [OLD]);
        assert_eq!(former(&db, OLD, now), [NEW]);
    }

    #[test]
    fn the_purge_forgets_what_is_over() {
        let (_dir, db) = db();
        db.hold_app_address(OLD, NOW).unwrap();
        db.hold_app_address(NEW, NOW + DAY).unwrap();
        assert_eq!(db.purge_ended_name_holds(NOW + DAY + HOLD - 1).unwrap(), 0);
        assert_eq!(db.purge_ended_name_holds(NOW + DAY + HOLD).unwrap(), 2);
        assert_eq!(former(&db, "", 0), Vec::<String>::new());
    }
}
