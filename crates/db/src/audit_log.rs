//! Reading the audit log and removing its old rows (A-09, ADR 0035). The rows are written where the
//! change they tell of is ([`crate::store`], [`crate::auth`]).
//!
//! - **The order is that of the ids**, newest first, not that of the times: ids say what was written
//!   after what, also when the clock was set back in between. A page continues after an id, so rows
//!   that are added or purged between two pages move nothing.
//! - **Only age removes a row** ([`Database::purge_audit_log`]), and nothing but the app's own
//!   clock and configuration says what is old. No request deletes or changes one.
//! - **The newest row always stays**, however old it is: ids are never given out twice, and a database
//!   that was used is never taken for a new one (the bootstrap asks for an empty log).

use rusqlite::{Row, ToSql, params};
use stuffcloud_core::audit::{AuditActor, AuditQuery};

use crate::{AuditEntry, Database, DbError};

/// Most rows one call of [`Database::purge_audit_log`] removes.
pub const AUDIT_PURGE_BATCH: usize = 500;

/// A page of the audit log, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditPage {
    /// The rows.
    pub entries: Vec<AuditEntry>,
    /// The id to continue after, when there are more.
    pub next: Option<i64>,
}

/// The columns [`entry`] reads.
pub(crate) const COLUMNS: &str = "id, at, actor, action, kind, key, category, before, after";

pub(crate) fn entry(row: &Row<'_>) -> rusqlite::Result<AuditEntry> {
    Ok(AuditEntry {
        id: row.get(0)?,
        at: row.get(1)?,
        actor: row.get(2)?,
        action: row.get(3)?,
        kind: row.get(4)?,
        key: row.get(5)?,
        category: row.get(6)?,
        before: row.get(7)?,
        after: row.get(8)?,
    })
}

/// The statement of a page and its values. Only the conditions that are asked for are in it, so
/// SQLite can use the index of each; every value is bound.
fn statement(query: &AuditQuery) -> (String, Vec<Box<dyn ToSql>>) {
    let mut conditions: Vec<&str> = Vec::new();
    let mut values: Vec<Box<dyn ToSql>> = Vec::new();
    match &query.actor {
        None => {}
        Some(AuditActor::Nobody) => conditions.push("actor IS NULL"),
        // `0` is the character after `/`: everything that starts with the name and a slash.
        Some(AuditActor::Named(name)) => {
            conditions.push("(actor = ? OR (actor > ? AND actor < ?))");
            values.push(Box::new(name.clone()));
            values.push(Box::new(format!("{name}/")));
            values.push(Box::new(format!("{name}0")));
        }
    }
    for (condition, value) in [
        ("action = ?", &query.action),
        ("kind = ?", &query.kind),
        ("key = ?", &query.key),
        (
            "category = ?",
            &query.category.map(|category| category.as_str().to_owned()),
        ),
    ] {
        if let Some(value) = value {
            conditions.push(condition);
            values.push(Box::new(value.clone()));
        }
    }
    for (condition, value) in [
        ("at >= ?", query.from),
        ("at < ?", query.until),
        ("id < ?", query.after),
    ] {
        if let Some(value) = value {
            conditions.push(condition);
            values.push(Box::new(value));
        }
    }
    let filter = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {} ", conditions.join(" AND "))
    };
    // One more than the page holds: whether there is another one.
    values.push(Box::new(i64::from(query.limit).saturating_add(1)));
    (
        format!("SELECT {COLUMNS} FROM audit_log {filter}ORDER BY id DESC LIMIT ?"),
        values,
    )
}

impl Database {
    /// A page of the rows that match `query`, newest first.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn audit_page(&self, query: &AuditQuery) -> Result<AuditPage, DbError> {
        let (sql, values) = statement(query);
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut entries = statement
            .query_map(rusqlite::params_from_iter(values), entry)?
            .collect::<Result<Vec<_>, _>>()?;
        let limit = usize::from(query.limit);
        let more = entries.len() > limit;
        entries.truncate(limit);
        let next = entries.last().filter(|_last| more).map(|last| last.id);
        Ok(AuditPage { entries, next })
    }

    /// Removes the oldest rows from before `cutoff` (Unix milliseconds), at most
    /// [`AUDIT_PURGE_BATCH`], and returns how many. The newest row stays, see the module
    /// documentation. The purge itself writes no row: it would be the only thing to remember of an
    /// instance nobody uses.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn purge_audit_log(&self, cutoff: i64) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let batch = i64::try_from(AUDIT_PURGE_BATCH).unwrap_or(i64::MAX);
        let removed = tx.execute(
            "DELETE FROM audit_log WHERE id IN (
                 SELECT id FROM audit_log
                 WHERE at < ?1 AND id < (SELECT MAX(id) FROM audit_log)
                 ORDER BY at, id LIMIT ?2)",
            params![cutoff, batch],
        )?;
        tx.commit()?;
        Ok(removed)
    }
}

#[cfg(test)]
#[path = "audit_log_tests.rs"]
mod tests;
