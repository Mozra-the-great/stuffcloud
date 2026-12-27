//! Texts that can be read once (#53, ADR 0074). That somebody has read one is known, and never who.
//!
//! - **`edge` decides who is the first**, with a mark on the disk, also while the app is stopped. This database follows:
//!   [`Database::unread_texts`] says which marks to look for, and [`Database::note_reads`] takes the title, the names of the files and the entity
//!   tag of the text out of the database in the transaction that notes it.
//! - **The files go a moment later** ([`WIPE_AFTER_MS`]): Caddy may be about to open the page for the one who reads it.
//! - **When nobody can know, nobody gets a text** ([`Database::doubt_unread`]): an older copy of the database that was put back does not
//!   know what was read since. [`EdgeOrigin`] says when that is so. Nothing is deleted for it: the operator says what these texts are, read
//!   ([`Database::presume_read`]) or not ([`Database::confirm_unread`]).
//! - **A version that is on its way in is one of them** in all three: its publish can end after the older copy was put back.

use rusqlite::{Connection, Transaction, params};
use stuffcloud_core::read_once::ReadId;
use stuffcloud_core::site_text::{NextRead, NextText, TextRecord};

use crate::account_deletion::count_traces;
use crate::site_life::SiteBatch;
use crate::site_passwords::EDGE_MARK_BYTES;
use crate::sites::{SITE_KIND, select_readable};
use crate::store::{WriteContext, audit, etag_for, finish};
use crate::{Database, DbError};

/// Audit action: somebody read a text that could be read once. Without an actor, whoever it was.
pub const SITE_TEXT_READ: &str = "site.text_read";
/// Audit action: nobody knows whether somebody has read a text that can be read once, so nobody gets it for now.
pub const SITE_TEXT_READ_UNKNOWN: &str = "site.text_read_unknown";
/// Audit action: the operator says that nobody has read such a text.
pub const SITE_TEXT_CONFIRMED_UNREAD: &str = "site.text_confirmed_unread";
/// Audit action: a text that could be read once counts as read, because nobody knows whether somebody has.
pub const SITE_TEXT_PRESUMED_READ: &str = "site.text_presumed_read";

/// How long the files of a text stay after it was read (milliseconds). Longer than `edge` gives any request, so the web server has opened the page by
/// then for the one who reads it. Once it is open, it is sent to the end, whatever becomes of the file.
pub const WIPE_AFTER_MS: i64 = 30_000;

/// Which files of `edge` were made from this database. As [`crate::EdgeMarks`], but new keys do not make it forget one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EdgeOrigin {
    /// The mark of the last file that was there.
    pub written: Option<[u8; EDGE_MARK_BYTES]>,
    /// The mark of a file that was on its way after that one.
    pub writing: Option<[u8; EDGE_MARK_BYTES]>,
    /// The app itself has deleted the file since, or was about to.
    pub deleted: bool,
}

impl EdgeOrigin {
    /// Whether the file with the mark `found` is the one that this database left there; `None`: there is no file. `false`: this may be an older
    /// copy of the database.
    #[must_use]
    pub fn left(&self, found: Option<&[u8; EDGE_MARK_BYTES]>) -> bool {
        match found {
            Some(mark) => {
                self.written.as_ref() == Some(mark) || self.writing.as_ref() == Some(mark)
            }
            None => self.deleted || self.written.is_none(),
        }
    }
}

/// The texts that nobody has read as far as the database knows, those that nobody gets for now included: the id of the site and that of the text.
fn unread(conn: &Connection, id: Option<ReadId>) -> Result<Vec<(i64, ReadId)>, DbError> {
    let mut statement = conn.prepare(
        "SELECT site_id, read_id FROM site_texts
         WHERE read_id IS NOT NULL AND read_at IS NULL AND (?1 IS NULL OR read_id = ?1) ORDER BY site_id",
    )?;
    let rows = statement.query_map([id.map(ReadId::name)], |row| {
        Ok((row.get(0)?, row.get::<_, String>(1)?))
    })?;
    let rows: Vec<(i64, String)> = rows.collect::<Result<_, _>>()?;
    // One that cannot be read is not served either, and must not hold up the others.
    Ok(rows
        .into_iter()
        .filter_map(|(site, id)| Some((site, ReadId::parse(&id).ok()?)))
        .collect())
}

/// Takes the text out of the database, and notes that it was read. What the app was writing of the same text again goes with it.
fn note(
    tx: &Transaction<'_>,
    (site, id): (i64, ReadId),
    (read_at, presumed): (i64, bool),
    ctx: &WriteContext,
) -> Result<(), DbError> {
    let etag = etag_for("text that was read", &id.name(), &read_at.to_string());
    let record = TextRecord::read(id, etag);
    let _text = tx.execute(
        "UPDATE site_texts SET record = ?2, read_at = ?3, read_presumed = ?4, read_unknown = 0, wipe_at = ?5, rewrite_failed_at = NULL WHERE site_id = ?1",
        params![
            site,
            record.to_json(),
            read_at,
            presumed,
            ctx.now.saturating_add(WIPE_AFTER_MS)
        ],
    )?;
    let draft: Option<String> = tx.query_row(
        "SELECT max(text) FROM site_drafts WHERE site_id = ?1",
        [site],
        |row| row.get(0),
    )?;
    if let Some(next) = draft.and_then(|text| NextText::parse(&text))
        && next.record.once == Some(id)
    {
        let next = NextText { record, ..next };
        let _draft = tx.execute(
            "UPDATE site_drafts SET text = ?2 WHERE site_id = ?1",
            params![site, next.to_json()],
        )?;
    }
    // From here on the store does not have to have its files.
    let _site = tx.execute(
        "UPDATE sites SET bytes = 0, files = 0, folders = 0, updated_at = ?2 WHERE id = ?1",
        params![site, ctx.now],
    )?;
    let action = if presumed {
        SITE_TEXT_PRESUMED_READ
    } else {
        SITE_TEXT_READ
    };
    audit(tx, ctx, action, SITE_KIND, &site.to_string())
}

/// The versions on their way in that can be read once and are not settled as read: the site and the text. Not those that bring the page of the same
/// text again: what holds for that, the text of the site says.
fn on_their_way(conn: &Connection) -> Result<Vec<(i64, NextText)>, DbError> {
    let mut statement = conn
        .prepare("SELECT site_id, text FROM site_drafts WHERE text IS NOT NULL ORDER BY site_id")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
    let rows: Vec<(i64, String)> = rows.collect::<Result<_, _>>()?;
    // One that cannot be read is never published.
    Ok(rows
        .into_iter()
        .filter_map(|(site, text)| Some((site, NextText::parse(&text)?)))
        .filter(|(_site, next)| {
            next.record.once.is_some() && !next.rewrite && next.read != NextRead::Read
        })
        .collect())
}

fn settle_next(
    tx: &Transaction<'_>,
    site: i64,
    next: &NextText,
    action: &str,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    let _draft = tx.execute(
        "UPDATE site_drafts SET text = ?2 WHERE site_id = ?1",
        params![site, next.to_json()],
    )?;
    audit(tx, ctx, action, SITE_KIND, &site.to_string())
}

/// Whether a text that nobody has read is one of those that nobody gets for now.
fn set_unknown(tx: &Transaction<'_>, unknown: bool, ctx: &WriteContext) -> Result<usize, DbError> {
    let (action, from, to) = if unknown {
        (SITE_TEXT_READ_UNKNOWN, NextRead::New, NextRead::Unknown)
    } else {
        (SITE_TEXT_CONFIRMED_UNREAD, NextRead::Unknown, NextRead::New)
    };
    let mut statement = tx.prepare(
        "UPDATE site_texts SET read_unknown = ?1 WHERE read_id IS NOT NULL AND read_at IS NULL AND read_unknown <> ?1 RETURNING site_id",
    )?;
    let sites: Vec<i64> = statement
        .query_map([unknown], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for site in &sites {
        // What the web server and `edge` are told follows a change of the site.
        let _site = tx.execute(
            "UPDATE sites SET updated_at = ?2 WHERE id = ?1",
            params![site, ctx.now],
        )?;
        audit(tx, ctx, action, SITE_KIND, &site.to_string())?;
    }
    let mut count = sites.len();
    for (site, next) in on_their_way(tx)? {
        if next.read == from {
            settle_next(tx, site, &NextText { read: to, ..next }, action, ctx)?;
            count = count.saturating_add(1);
        }
    }
    Ok(count)
}

fn write_origin(tx: &Transaction<'_>, origin: &EdgeOrigin) -> Result<(), DbError> {
    let _row = tx.execute(
        "UPDATE edge_file SET written = ?1, writing = ?2, deleted = ?3",
        params![origin.written, origin.writing, origin.deleted],
    )?;
    Ok(())
}

impl Database {
    /// The ids of all texts that nobody has read yet, as far as the database knows; also of those that are offline now.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn unread_texts(&self) -> Result<Vec<ReadId>, DbError> {
        let unread = unread(&*self.lock()?, None)?;
        Ok(unread.into_iter().map(|(_site, id)| id).collect())
    }

    /// Notes that these texts were read, and when (Unix milliseconds). Those that no site has any more, and those that were read before, are left
    /// out. Returns how many it noted.
    ///
    /// # Errors
    ///
    /// As [`Database::unread_texts`].
    pub fn note_reads(
        &self,
        reads: &[(ReadId, i64)],
        ctx: &WriteContext,
    ) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let mut count: usize = 0;
        for (id, at) in reads {
            // The clock of the disk can be another one.
            let at = (*at).clamp(0, ctx.now.max(0));
            for text in unread(&tx, Some(*id))? {
                note(&tx, text, (at, false), ctx)?;
                count = count.saturating_add(1);
            }
        }
        if count > 0 {
            count_traces(&tx)?;
        }
        finish(tx, ctx.dry_run)?;
        Ok(count)
    }

    /// Lets all texts that nobody has read yet count as read, those of versions on their way in and those that nobody gets for now included. Returns
    /// how many there were. A dry run only counts them.
    ///
    /// # Errors
    ///
    /// As [`Database::unread_texts`].
    pub fn presume_read(&self, ctx: &WriteContext) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let texts = unread(&tx, None)?;
        let next = on_their_way(&tx)?;
        let count = texts.len().saturating_add(next.len());
        for text in texts {
            note(&tx, text, (ctx.now, true), ctx)?;
        }
        for (site, next) in next {
            let Some(id) = next.record.once else { continue };
            let etag = etag_for("text that was read", &id.name(), &ctx.now.to_string());
            let next = NextText {
                record: TextRecord::read(id, etag),
                read: NextRead::Read,
                ..next
            };
            settle_next(&tx, site, &next, SITE_TEXT_PRESUMED_READ, ctx)?;
        }
        if count > 0 {
            count_traces(&tx)?;
        }
        finish(tx, ctx.dry_run)?;
        Ok(count)
    }

    /// This database may be an older copy: nobody gets a text that can be read once and that is unread here, until the operator says what it is.
    /// Returns how many there were that somebody could get so far. `origin`: what [`Database::set_edge_origin`] writes, in the same transaction.
    ///
    /// # Errors
    ///
    /// As [`Database::unread_texts`].
    pub fn doubt_unread(&self, origin: &EdgeOrigin, ctx: &WriteContext) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        write_origin(&tx, origin)?;
        let count = set_unknown(&tx, true, ctx)?;
        finish(tx, ctx.dry_run)?;
        Ok(count)
    }

    /// The operator says that nobody has read the texts that nobody gets for now. Returns how many there were. A dry run only counts them.
    ///
    /// # Errors
    ///
    /// As [`Database::unread_texts`].
    pub fn confirm_unread(&self, ctx: &WriteContext) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let count = set_unknown(&tx, false, ctx)?;
        finish(tx, ctx.dry_run)?;
        Ok(count)
    }

    /// How many texts nobody gets because nobody knows whether they were read.
    ///
    /// # Errors
    ///
    /// As [`Database::unread_texts`].
    pub fn unknown_texts(&self) -> Result<usize, DbError> {
        let conn = self.lock()?;
        let texts: i64 = conn.query_row(
            "SELECT count(*) FROM site_texts WHERE read_unknown = 1",
            [],
            |row| row.get(0),
        )?;
        let next = on_their_way(&conn)?;
        let next = next
            .iter()
            .filter(|(_site, next)| next.read == NextRead::Unknown);
        let texts = usize::try_from(texts).unwrap_or(usize::MAX);
        Ok(texts.saturating_add(next.count()))
    }

    /// Whether there is a text that nobody has read, or a version on its way in that will be one.
    ///
    /// # Errors
    ///
    /// As [`Database::unread_texts`].
    pub fn has_unread_texts(&self) -> Result<bool, DbError> {
        let conn = self.lock()?;
        Ok(!unread(&conn, None)?.is_empty() || !on_their_way(&conn)?.is_empty())
    }

    /// The sites whose files have to go at `now`, because their text was read, by id and after the site `after`. Not those with a version that is being
    /// published: its files come into the same place.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn texts_to_wipe(&self, now: i64, after: i64, limit: u32) -> Result<SiteBatch, DbError> {
        // One that is due far ahead was noted by a clock that was wrong.
        let (sites, unreadable) = select_readable(
            &*self.lock()?,
            "WHERE (t.wipe_at <= ?1 OR t.wipe_at > ?2) AND d.state IS NOT 'publishing' AND s.id > ?3 ORDER BY s.id LIMIT ?4",
            params![now, now.saturating_add(WIPE_AFTER_MS), after, limit],
        )?;
        Ok(SiteBatch { sites, unreadable })
    }

    /// When the next files of a text that was read have to go (Unix milliseconds).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn next_wipe(&self) -> Result<Option<i64>, DbError> {
        Ok(self
            .lock()?
            .query_row("SELECT min(wipe_at) FROM site_texts", [], |row| row.get(0))?)
    }

    /// Notes that the files of the text `id` are out of the store. `false`: the site has another content by now.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn note_wiped(&self, site: i64, id: ReadId) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let rows = tx.execute(
            "UPDATE site_texts SET wipe_at = NULL WHERE site_id = ?1 AND read_id = ?2 AND wipe_at IS NOT NULL",
            params![site, id.name()],
        )?;
        tx.commit()?;
        Ok(rows > 0)
    }

    /// Which files of `edge` were made from this database.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn edge_origin(&self) -> Result<EdgeOrigin, DbError> {
        Ok(self.lock()?.query_row(
            "SELECT written, writing, deleted FROM edge_file",
            [],
            |row| {
                Ok(EdgeOrigin {
                    written: row.get(0)?,
                    writing: row.get(1)?,
                    deleted: row.get(2)?,
                })
            },
        )?)
    }

    /// Writes down which file of `edge` there is, as the caller has seen it. [`Database::move_edge_marks`] does it for a file that the app writes.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn set_edge_origin(&self, origin: &EdgeOrigin) -> Result<(), DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        write_origin(&tx, origin)?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "site_reads_tests.rs"]
mod tests;
