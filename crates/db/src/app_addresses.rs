//! The addresses the app had (#457, ADR 0047 addendum). Whoever gets a name the app had until a short
//! time ago inherits its bookmarks, the exact matches of password managers and the browser storage of
//! that origin, so a former address is held like the name of a deleted site: for
//! [`stuffcloud_core::zone::NAME_HOLD_DAYS`] days.
//!
//! - The running app calls [`Database::hold_app_address`] as soon as it listens and again with every purge, which
//!   moves the end of the hold of its own address on. When the app stops using an address, nobody does
//!   that any more, and the hold ends by itself.
//! - Each address has its own row, so several moves in a row hold every one of them, and an app that
//!   moves back just goes on with the row it has. Two instances with different addresses on one
//!   database hold both.
//! - A wrong clock at the start after a move must neither end the hold of the former address nor make it last
//!   for years (#477, ADR 0055): a move never brings its end forward, and an end that is too far ahead is cut as soon as
//!   the clock is right again.
//! - An address outside every zone is stored too: a zone around it may come later.
//! - An admin can release a former address like the name of a deleted site ([`crate::held_names`]), after
//!   a confirmation of its own (SF53, ADR 0052). The address the app has now is never released.

use std::collections::BTreeMap;

use rusqlite::{Connection, params};
use stuffcloud_core::zone::{held_until, label_towards};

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

/// The addresses of the app that count for the names below one site base.
pub(crate) struct AppHosts {
    /// Where the app is: the address of the caller, and the one that was in use last. They differ when
    /// a host command runs with a configuration that the app was not started with yet.
    used: Vec<String>,
    /// Where it was, with the end of the hold.
    former: Vec<(String, i64)>,
}

impl AppHosts {
    /// Reads them as they are at `now`; the caller takes the app to be at `current`.
    pub(crate) fn read(conn: &Connection, current: &str, now: i64) -> Result<Self, DbError> {
        let mut found = Self {
            used: vec![current.to_owned()],
            former: Vec::new(),
        };
        let mut statement = conn.prepare(
            "SELECT host, held_until, last_used FROM app_addresses
             WHERE host <> ?1 AND (held_until > ?2 OR last_used = 1) ORDER BY host",
        )?;
        let rows = statement.query_map(params![current, now], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        for row in rows {
            let (host, until, last_used): (String, i64, bool) = row?;
            if last_used {
                found.used.push(host);
            } else {
                found.former.push((host, until));
            }
        }
        Ok(found)
    }

    /// The address of the app that needs `name` below `base` now.
    pub(crate) fn using(&self, base: &str, name: &str) -> Option<&str> {
        self.used
            .iter()
            .map(String::as_str)
            .find(|host| label_towards(base, host) == Some(name))
    }

    /// The names below `base` that former addresses hold, each with its addresses and the end of the
    /// last hold. A name that the app needs now is not one of them.
    pub(crate) fn former_below(&self, base: &str) -> BTreeMap<String, (Vec<String>, i64)> {
        let mut names: BTreeMap<String, (Vec<String>, i64)> = BTreeMap::new();
        for (host, until) in &self.former {
            if let Some(label) = label_towards(base, host)
                && self.using(base, label).is_none()
            {
                let (hosts, end) = names.entry(label.to_owned()).or_default();
                hosts.push(host.clone());
                *end = (*end).max(*until);
            }
        }
        names
    }
}

impl Database {
    /// Notes that the app runs at `host`, whose hold starts anew.
    ///
    /// The address that was in use last before this one gets the full time as well, once: an app that
    /// was off for months, or comes from an old backup, and starts at a new address has moved now
    /// and not when it was last seen. A clock that is behind does not shorten what it has.
    ///
    /// No hold of a former address can end later than one that starts now. One that does was given by a clock
    /// that was ahead, and is cut, unless `now` is before the app was last seen there: then it is this clock
    /// that is wrong.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn hold_app_address(&self, host: &str, now: i64) -> Result<(), DbError> {
        let until = held_until(now);
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute(
            "UPDATE app_addresses SET held_until = max(held_until, ?1), last_used = 0
             WHERE last_used = 1",
            [until],
        )?;
        let _rows = tx.execute(
            "INSERT INTO app_addresses (host, held_until, last_used, last_seen) VALUES (?1, ?2, 1, ?3)
             ON CONFLICT (host) DO UPDATE
             SET held_until = excluded.held_until, last_used = 1, last_seen = excluded.last_seen",
            params![host, until, now],
        )?;
        let _rows = tx.execute(
            "UPDATE app_addresses SET held_until = ?1
             WHERE last_used = 0 AND held_until > ?1 AND last_seen <= ?2",
            params![until, now],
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

    /// #477: the clock is behind at the first start after the move, as on a computer without a battery.
    #[test]
    fn a_clock_that_is_behind_does_not_end_the_hold() {
        for behind in [0, NOW - HOLD, NOW - 1] {
            let (_dir, db) = db();
            db.hold_app_address(OLD, NOW).unwrap();
            db.hold_app_address(NEW, behind).unwrap();
            // The next purge comes before the clock is set.
            db.hold_app_address(NEW, behind).unwrap();
            assert_eq!(former(&db, NEW, NOW + HOLD - 1), [OLD], "{behind}");
            // Then it is right, and the hold is as long as it was.
            db.hold_app_address(NEW, NOW + DAY).unwrap();
            assert_eq!(former(&db, NEW, NOW + HOLD - 1), [OLD], "{behind}");
            assert_eq!(former(&db, NEW, NOW + HOLD), Vec::<String>::new());
        }
    }

    /// #477: the clock is years ahead at the first start after the move.
    #[test]
    fn a_clock_that_is_ahead_does_not_hold_for_years() {
        let (_dir, db) = db();
        db.hold_app_address(OLD, NOW).unwrap();
        let wrong = NOW + 3000 * DAY;
        db.hold_app_address(NEW, wrong).unwrap();
        db.hold_app_address(NEW, wrong + DAY).unwrap();
        assert_eq!(former(&db, NEW, wrong + HOLD - 1), [OLD]);
        // Set right again, also to the very moment the app was last seen at the old address.
        db.hold_app_address(NEW, NOW).unwrap();
        assert_eq!(former(&db, NEW, NOW + HOLD - 1), [OLD]);
        assert_eq!(former(&db, NEW, NOW + HOLD), Vec::<String>::new());
        // It is cut once and does not move on with the app.
        db.hold_app_address(NEW, NOW + 10 * DAY).unwrap();
        assert_eq!(former(&db, NEW, NOW + HOLD), Vec::<String>::new());
    }

    /// The address in use follows the clock in both directions: each run writes it anew.
    #[test]
    fn the_address_in_use_follows_the_clock() {
        let (_dir, db) = db();
        let held = |now| !former(&db, "", now).is_empty();
        for now in [NOW + 3000 * DAY, NOW] {
            db.hold_app_address(OLD, now).unwrap();
            assert!(held(now + HOLD - 1));
            assert!(!held(now + HOLD));
        }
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
