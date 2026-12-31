//! What no site may have (H-11, #55, ADR 0084): the entries of the blocklist, and the sites whose content goes on it.
//!
//! - **An entry is a resource** ([`crate::store`]) of the kind [`BLOCKLIST_KIND`]; its key is the entry itself ([`EntryKey`]).
//! - **The content of a blocked site goes on the list in two steps**, because the database has no files: `judge` notes the site in the
//!   transaction of the block, and the app reads its files later, hands their hashes to [`Database::note_digests`], and they are on the list. So
//!   it also works from the command line, and a crash in between loses nothing.
//! - **A site that is deleted while reports wait** is noted too, and its files are read before they go. Its hashes are not on the list until a
//!   moderator has decided, and are forgotten when nothing was wrong.
//! - The entries of a site say so, and go when its block ends.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use stuffcloud_core::blocklist::{
    BlocklistEntry, BlocklistQuery, Digest, EntryKey, EntryKind, MAX_REASON_CHARS,
};
use stuffcloud_core::blocklist_limits::BlocklistLimits;
use stuffcloud_core::body::canonical;

use crate::account_deletion::count_traces;
use crate::sites::{SITE_KIND, blocklist_limits};
use crate::store::{
    Document, Preconditions, PutOutcome, Stored, WriteContext, audit, etag_for, finish, put_in,
    read,
};
use crate::{Database, DbError, Site};

/// The kind of an entry, for the store and the audit log.
pub const BLOCKLIST_KIND: &str = "blocklist-entry";
/// Audit action: the content of a site is on the list; the key is the id of the site.
pub const CONTENT_BLOCKED: &str = "site.content_blocked";
/// Audit action: it is not any more.
pub const CONTENT_ALLOWED: &str = "site.content_allowed";

/// Audit action: a site was not published because something in it is on the list.
pub const CONTENT_REFUSED: &str = "site.content_refused";

/// A page of entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryPage {
    /// Their keys and documents, by id.
    pub entries: Vec<(String, Stored)>,
    /// The id after which the next page continues; `None` on the last one.
    pub next: Option<i64>,
}

/// Result of [`Database::put_blocklist_entry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryWrite {
    /// What the store said.
    Stored(Box<PutOutcome>),
    /// There are so many of this kind already.
    Full(u32),
}

/// A site whose files have to be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgedSite {
    /// The id it has or had.
    pub site_id: i64,
    /// The site base of its zone.
    pub site_base: String,
    /// Its name.
    pub name: String,
    /// Whether it is a text.
    pub is_text: bool,
}

/// What became of the hashes of a site.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Listed {
    /// Those that are new on the list.
    pub added: u32,
    /// Those for which it had no place ([`BlocklistLimits`]).
    pub left_out: u32,
}

/// How many entries there can be. Settings that cannot be read are no reason to let blocked content through.
fn limits(conn: &Connection) -> Result<BlocklistLimits, DbError> {
    match blocklist_limits(conn) {
        Err(DbError::Corrupt(_)) => Ok(BlocklistLimits::default()),
        limits => limits,
    }
}

/// How many entries of a kind there are.
fn count(conn: &Connection, kind: EntryKind) -> Result<u32, DbError> {
    Ok(conn.query_row(
        "SELECT count(*) FROM resources WHERE kind = ?1 AND substr(key, 1, length(?2) + 1) = ?2 || ':'",
        params![BLOCKLIST_KIND, kind.as_str()],
        |row| row.get(0),
    )?)
}

/// Notes that the files of a site have to be read. `case`: a moderator has not decided yet, and one that is decided stays so.
pub(crate) fn judge(
    tx: &Transaction<'_>,
    site: &Site,
    case: Option<i64>,
    reason: &str,
) -> Result<(), DbError> {
    let reason: String = format!("{}: {reason}", site.address)
        .chars()
        .take(MAX_REASON_CHARS)
        .collect();
    let _rows = tx.execute(
        "INSERT INTO judged_sites (site_id, case_id, site_base, name, is_text, reason)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (site_id) DO UPDATE SET case_id = excluded.case_id, reason = excluded.reason
         WHERE excluded.case_id IS NULL",
        params![
            site.id,
            case,
            site.site_base(),
            site.name,
            site.text.is_some(),
            reason
        ],
    )?;
    Ok(())
}

/// A moderator has decided about a site that was deleted meanwhile: its content goes on the list, or is forgotten.
pub(crate) fn decide_content(
    tx: &Transaction<'_>,
    case: i64,
    blocks: Option<&str>,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    let Some(note) = blocks else {
        let _rows = tx.execute("DELETE FROM judged_sites WHERE case_id = ?1", [case])?;
        return Ok(());
    };
    let decided: Option<i64> = tx
        .query_row(
            "UPDATE judged_sites SET case_id = NULL, reason = substr(name || '.' || site_base || ': ' || ?2, 1, ?3)
             WHERE case_id = ?1 RETURNING site_id",
            params![case, note, i64::try_from(MAX_REASON_CHARS).unwrap_or(i64::MAX)],
            |row| row.get(0),
        )
        .optional()?;
    match decided {
        Some(site_id) => list_digests(tx, site_id, ctx).map(|_listed| ()),
        None => Ok(()),
    }
}

/// Takes the entries of a site off the list, and gives up what is still to be read. How many there were.
pub(crate) fn allow_content(
    tx: &Transaction<'_>,
    site_id: i64,
    ctx: &WriteContext,
) -> Result<usize, DbError> {
    let _rows = tx.execute("DELETE FROM judged_sites WHERE site_id = ?1", [site_id])?;
    let gone = tx.execute(
        "DELETE FROM resources WHERE kind = ?1
           AND CASE WHEN json_valid(body) THEN json_extract(body, '$.site') END = ?2",
        params![BLOCKLIST_KIND, site_id],
    )?;
    if gone > 0 {
        audit(tx, ctx, CONTENT_ALLOWED, SITE_KIND, &site_id.to_string())?;
    }
    Ok(gone)
}

/// Puts the hashes of a site on the list whose files are read and about which a moderator has decided.
fn list_digests(tx: &Transaction<'_>, site_id: i64, ctx: &WriteContext) -> Result<Listed, DbError> {
    let ready: Option<(String, String, bool)> = tx
        .query_row(
            "DELETE FROM judged_sites WHERE site_id = ?1 AND case_id IS NULL AND digests IS NOT NULL
             RETURNING reason, digests, NOT EXISTS (SELECT 1 FROM sites WHERE id = ?1)",
            [site_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((reason, digests, is_gone)) = ready else {
        return Ok(Listed::default());
    };
    if is_gone {
        // Its account may be gone too, and the row had the name of the site.
        count_traces(tx)?;
    }
    let entry = BlocklistEntry {
        reason,
        site: Some(site_id),
    };
    let body = canonical(&entry);
    let room = limits(tx)?
        .of(EntryKind::Sha256)
        .saturating_sub(count(tx, EntryKind::Sha256)?);
    let (mut added, mut left_out) = (0_u32, 0_u32);
    for key in digests.split_ascii_whitespace() {
        if added >= room {
            left_out = left_out.saturating_add(1);
            continue;
        }
        let rows = tx.execute(
            "INSERT INTO resources (kind, key, body, etag, created_at, updated_at, managed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, 0) ON CONFLICT (kind, key) DO NOTHING",
            params![
                BLOCKLIST_KIND,
                key,
                body,
                etag_for(BLOCKLIST_KIND, key, &body),
                ctx.now
            ],
        )?;
        added = added.saturating_add(u32::try_from(rows).unwrap_or_default());
    }
    if added > 0 {
        audit(tx, ctx, CONTENT_BLOCKED, SITE_KIND, &site_id.to_string())?;
    }
    Ok(Listed { added, left_out })
}

fn judged(row: &Row<'_>) -> rusqlite::Result<JudgedSite> {
    Ok(JudgedSite {
        site_id: row.get(0)?,
        site_base: row.get(1)?,
        name: row.get(2)?,
        is_text: row.get(3)?,
    })
}

impl Database {
    /// The keys of all entries. One that this build cannot read blocks nothing, and is counted.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn blocklist(&self) -> Result<(Vec<EntryKey>, usize), DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare("SELECT key FROM resources WHERE kind = ?1")?;
        let mut rows = statement.query([BLOCKLIST_KIND])?;
        let (mut keys, mut unreadable) = (Vec::new(), 0_usize);
        while let Some(row) = rows.next()? {
            match EntryKey::parse(&row.get::<_, String>(0)?) {
                Ok(key) => keys.push(key),
                Err(_wrong) => unreadable = unreadable.saturating_add(1),
            }
        }
        Ok((keys, unreadable))
    }

    /// A page of the entries.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn blocklist_page(&self, query: &BlocklistQuery) -> Result<EntryPage, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT key, id, body, etag, created_at, updated_at, managed FROM resources
             WHERE kind = ?1 AND id > ?2 AND (?3 IS NULL OR substr(key, 1, length(?3) + 1) = ?3 || ':')
             ORDER BY id LIMIT ?4",
        )?;
        // One more than asked for tells whether there is another page.
        let most = i64::from(query.limit).saturating_add(1);
        let kind = query.kind.map(EntryKind::as_str);
        let mut entries: Vec<(String, Stored)> = statement
            .query_map(params![BLOCKLIST_KIND, query.after, kind, most], |row| {
                Ok((
                    row.get(0)?,
                    Stored {
                        id: row.get(1)?,
                        body: row.get(2)?,
                        etag: row.get(3)?,
                        created_at: row.get(4)?,
                        updated_at: row.get(5)?,
                        managed: row.get(6)?,
                    },
                ))
            })?
            .collect::<Result<_, _>>()?;
        let limit = usize::from(query.limit);
        let more = entries.len() > limit;
        entries.truncate(limit);
        Ok(EntryPage {
            next: entries
                .last()
                .filter(|_last| more)
                .map(|(_key, stored)| stored.id),
            entries,
        })
    }

    /// How many entries of each kind there are, in the order of [`EntryKind::ALL`].
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn blocklist_counts(&self) -> Result<[(EntryKind, u32, u32); 3], DbError> {
        let conn = self.lock()?;
        let limits = limits(&conn)?;
        let mut counts = EntryKind::ALL.map(|kind| (kind, 0, limits.of(kind)));
        for (kind, number, _most) in &mut counts {
            *number = count(&conn, *kind)?;
        }
        Ok(counts)
    }

    /// Creates or replaces an entry.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]. A failed precondition and a full list are outcomes.
    pub fn put_blocklist_entry(
        &self,
        key: &EntryKey,
        entry: &BlocklistEntry,
        managed: Option<bool>,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<EntryWrite, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let (name, kind) = (key.to_string(), key.kind());
        let most = limits(&tx)?.of(kind);
        if read(&tx, BLOCKLIST_KIND, &name)?.is_none() && count(&tx, kind)? >= most {
            return Ok(EntryWrite::Full(most));
        }
        let document = Document {
            body: &canonical(entry),
            secrets: &[],
            managed,
        };
        let outcome = put_in(&tx, BLOCKLIST_KIND, &name, &document, preconditions, ctx)?;
        if matches!(outcome, PutOutcome::Written(_)) {
            finish(tx, ctx.dry_run)?;
        }
        Ok(EntryWrite::Stored(Box::new(outcome)))
    }

    /// Takes the content of one site off the list: how many entries that were. For a site that is deleted, whose block nobody can end.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn allow_site_content(&self, site_id: i64, ctx: &WriteContext) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let gone = allow_content(&tx, site_id, ctx)?;
        let _rows = tx.execute(
            "UPDATE site_blocks SET block_content = 0 WHERE site_id = ?1",
            [site_id],
        )?;
        finish(tx, ctx.dry_run)?;
        Ok(gone)
    }

    /// Notes that content of a site was refused because it is on the list.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn note_refused_content(&self, site_id: i64, ctx: &WriteContext) -> Result<(), DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        audit(&tx, ctx, CONTENT_REFUSED, SITE_KIND, &site_id.to_string())?;
        finish(tx, ctx.dry_run)
    }

    /// The sites whose files nobody has read yet, at most `limit` after `after`, by id.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn judged_sites(&self, after: i64, limit: u32) -> Result<Vec<JudgedSite>, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT site_id, site_base, name, is_text FROM judged_sites
             WHERE digests IS NULL AND site_id > ?1 ORDER BY site_id LIMIT ?2",
        )?;
        let rows = statement.query_map([after, i64::from(limit)], judged)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Notes the hashes of the files of a site. They are on the list from now on when a moderator has decided so.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn note_digests(
        &self,
        site_id: i64,
        digests: &[Digest],
        ctx: &WriteContext,
    ) -> Result<Listed, DbError> {
        // No key of this kind has a space.
        let keys: Vec<String> = digests
            .iter()
            .map(|digest| EntryKey::Sha256(*digest).to_string())
            .collect();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute(
            "UPDATE judged_sites SET digests = ?2 WHERE site_id = ?1 AND digests IS NULL",
            params![site_id, keys.join(" ")],
        )?;
        let listed = list_digests(&tx, site_id, ctx)?;
        tx.commit()?;
        Ok(listed)
    }
}

#[cfg(test)]
#[path = "blocklist_tests.rs"]
mod tests;
