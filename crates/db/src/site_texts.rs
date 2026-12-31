//! Sites that are a text (H-07, #51, ADR 0067).
//!
//! - **What a site is, its published version says.** A site without one becomes a text with the first text, and a site like any other with
//!   the first version that somebody fills; it stays what it is until somebody asks for the other ([`crate::site_conversions`]).
//! - **A text is replaced as a whole.** Its version is made, filled and published by one request, and nobody sends files into it. The record
//!   comes and goes with its version, and becomes that of the site in the transaction that finishes the publish.
//! - **A page can be written again** by a newer renderer, from the raw files. Nobody has changed the text then: neither its entity tag
//!   nor the audit log says anything, and a site that is offline stays offline.
//! - **A site without an account can be a text too** (ADR 0085): whoever has its key replaces it. Its end and its room are those of such a site.

use std::num::NonZeroU32;

use rusqlite::{Connection, Transaction, params};
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::lifetime::{End, Lifetime};
use stuffcloud_core::read_once::ReadId;
use stuffcloud_core::site_state::{Event, Moment, Refusal, SiteState};
use stuffcloud_core::site_text::{NextRead, NextText, PageForm, ReadOnce, TextRecord};
use stuffcloud_core::text_settings::TextSettings;

use crate::account_limits::quotas_of_owner;
use crate::edit_links::end_link;
use crate::site_conversions::replace_content;
use crate::site_life::{
    SiteBatch, SiteStep, close, grace_clock, grant, hosting_usage, keyed_end, site_of, step, stored,
};
use crate::site_reads::WIPE_AFTER_MS;
use crate::sites::{Site, SiteHolder, SiteUsage, lifetimes, select_readable, text_settings};
use crate::store::{Change, Preconditions, WriteContext, finish};
use crate::{Database, DbError};

/// Whether the admin allows pictures in texts (the settings group `texts`): what the web server does and what the documents say come from here.
/// A group that was never written allows them. One that cannot be read does not, whatever is in it: this build does not know what it means.
pub(crate) fn pictures_allowed(conn: &Connection) -> Result<bool, DbError> {
    match text_settings(conn) {
        Ok(settings) => Ok(settings.pictures),
        Err(DbError::Corrupt(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

/// A text that somebody wants to have as a site.
#[derive(Debug, Clone, Copy)]
pub struct NewText<'a> {
    /// The id of the site.
    pub site: i64,
    /// What the entity tag of its text has to be, and not that of the site. Only for a site with files it is the tag of the site: there is
    /// no text yet.
    pub preconditions: &'a Preconditions,
    /// The id of the new version, which the caller has drawn and which was never used.
    pub draft: &'a str,
    /// The text.
    pub record: &'a TextRecord,
    /// How its page is written.
    pub page: PageForm,
    /// What its files use, the page included.
    pub usage: SiteUsage,
    /// The end of the site from now on. `None`: it keeps the one it has, and gets the default one when it has none or is over.
    pub lifetime: Option<Lifetime>,
    /// Whether the text may take the place of the files of a site that has some (ADR 0071). They are gone then.
    pub replaces_files: bool,
}

/// What became of a [`NewText`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextStart {
    /// The version is noted and its files count for the account; or, in a dry run, the site as it would be with the text.
    /// [`Change::Created`]: the site had none.
    Started(Change, Box<Site>),
    /// The site has this very text. Nothing is to be done.
    Unchanged(Box<Site>),
    /// There is no new version, for this reason; never [`SiteStep::Done`].
    Stopped(SiteStep),
    /// The account has no room for it, or all sites without one together.
    StorageFull {
        /// The bytes these sites can take together.
        most: u64,
        /// What they take now.
        used: u64,
    },
}

/// Whether somebody has read the text of the site, which could be read once.
fn is_read(site: &Site) -> bool {
    let once = site.text.as_ref().and_then(|text| text.once);
    matches!(once, Some(ReadOnce::Read { .. }))
}

/// The store does not have to have the files of the site any more.
fn drop_usage(tx: &Transaction<'_>, site: i64) -> Result<(), DbError> {
    let _rows = tx.execute(
        "UPDATE sites SET bytes = 0, files = 0, folders = 0 WHERE id = ?1",
        [site],
    )?;
    Ok(())
}

/// Makes the text of the version that of the site. Called in the transaction that finishes its publish. A text that can be read once ends the edit
/// link of the site: whoever has the link could read it as often as they want.
pub(crate) fn publish_text(
    tx: &Transaction<'_>,
    site: &Site,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    let Some(text) = site
        .version
        .as_ref()
        .and_then(|version| version.text.as_ref())
    else {
        return Ok(());
    };
    if text.rewrite && is_read(site) {
        // Somebody read it while the app wrote its page again. It stays read, and what the store has now goes too.
        return drop_usage(tx, site.id);
    }
    if text.record.once.is_some() {
        end_link(tx, site.id, ctx)?;
    }
    // The same text stays what it is. Of another one the version itself says what was settled while it was on its way.
    let (unknown, read) = if text.rewrite {
        let once = site.text.as_ref().and_then(|text| text.once);
        (matches!(once, Some(ReadOnce::Unknown(_))), false)
    } else {
        (text.read == NextRead::Unknown, text.read == NextRead::Read)
    };
    let _rows = tx.execute(
        "INSERT INTO site_texts (site_id, record, renderer, pictures, read_id, read_unknown, read_at, read_presumed, wipe_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (site_id) DO UPDATE
         SET record = excluded.record, renderer = excluded.renderer, pictures = excluded.pictures,
             rewrite_failed_at = NULL, read_id = excluded.read_id, read_unknown = excluded.read_unknown,
             read_at = excluded.read_at, read_presumed = excluded.read_presumed, wipe_at = excluded.wipe_at",
        params![
            site.id,
            text.record.to_json(),
            text.page.renderer,
            text.page.pictures,
            text.record.once.map(ReadId::name),
            unknown,
            read.then_some(ctx.now),
            read,
            read.then_some(ctx.now.saturating_add(WIPE_AFTER_MS))
        ],
    )?;
    if read {
        drop_usage(tx, site.id)?;
    }
    Ok(())
}

/// Notes a version that its request brings as a whole; `text`: it is one.
pub(crate) fn insert_version(
    tx: &Transaction<'_>,
    (site, draft): (i64, &str),
    text: Option<&NextText>,
    usage: &SiteUsage,
    now: i64,
) -> Result<(), DbError> {
    let _rows = tx.execute(
        "INSERT INTO site_drafts (site_id, draft, state, bytes, files, folders, created_at, updated_at, text)
         VALUES (?1, ?2, 'draft', ?3, ?4, ?5, ?6, ?6, ?7)",
        params![
            site,
            draft,
            stored(usage.bytes),
            stored(usage.files),
            stored(usage.folders),
            now,
            text.map(NextText::to_json)
        ],
    )?;
    Ok(())
}

/// What the end of a site becomes with a new text, and whether the site is in a state for one at all. `begun`: its version is there
/// already.
fn end_of(
    conn: &Connection,
    site: &Site,
    owner: &SiteHolder<'_>,
    (lifetime, begun): (Option<Lifetime>, bool),
    now: i64,
) -> Result<Result<Option<End>, SiteStep>, DbError> {
    let permanent = match grant(conn, site, owner)? {
        Ok(permanent) => permanent,
        Err(denial) => return Ok(Err(SiteStep::Denied(denial))),
    };
    let at = Moment {
        now,
        grace: grace_clock(conn)?.shows,
    };
    let life = if begun {
        Ok(site.life())
    } else {
        site.life().after(Event::StartVersion, at)
    };
    let life = match life {
        Ok(life) => life,
        Err(refusal) => return Ok(Err(SiteStep::Refused(refusal))),
    };
    let needs_end = lifetime.is_none()
        && life.after(Event::BeginReplace { end: None }, at) == Err(Refusal::NeedsEnd);
    let end = if lifetime.is_none() && !needs_end {
        None
    } else {
        let end = match owner {
            SiteHolder::Key(_) => keyed_end(conn, site, lifetime, now)?,
            SiteHolder::Account(_) => {
                let settings = lifetimes(conn)?;
                let usual = Lifetime::Preset(settings.default_lifetime);
                settings.end(lifetime.unwrap_or(usual), permanent, now)
            }
        };
        match end {
            Ok(end) => Some(end),
            Err(error) => return Ok(Err(SiteStep::Lifetime(error))),
        }
    };
    Ok(match life.after(Event::BeginReplace { end }, at) {
        Ok(_begun) => Ok(end),
        Err(refusal) => Err(SiteStep::Refused(refusal)),
    })
}

fn has_draft(site: &Site, draft: &str) -> bool {
    site.version
        .as_ref()
        .is_some_and(|version| version.draft == draft && version.text.is_some())
}

impl Database {
    /// Notes a text as the new version of a site of `owner`, or of whoever has its key, before the store makes the draft, with all that its files will use. Whatever
    /// could refuse it later is looked at now: whether the caller may host there, the end of the site, the room of the account or of all sites
    /// without one.
    ///
    /// # Errors
    ///
    /// As [`Database::begin_publish`]. Every refusal is an outcome.
    pub fn start_text<'o>(
        &self,
        new: &NewText<'_>,
        owner: impl Into<SiteHolder<'o>>,
        ctx: &WriteContext,
    ) -> Result<TextStart, DbError> {
        let stopped = |step| Ok(TextStart::Stopped(step));
        let owner = owner.into();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = site_of(&tx, new.site)?.filter(|site| owner.whose().has(site));
        let Some(site) = site else {
            return stopped(SiteStep::NotFound);
        };
        let old = site.text.as_ref().map(|text| text.record.etag.as_str());
        let has_files = site.text.is_none() && site.state != SiteState::Draft;
        let strong = |etag: &str| EntityTag::strong(etag).ok();
        let tag = old.and_then(strong);
        // The files that go are those of the site that the caller has seen. `If-None-Match` stays about the text, and there is none.
        let replaced = if has_files && new.replaces_files {
            strong(&site.etag())
        } else {
            tag.clone()
        };
        let when = new.preconditions;
        let matches = when
            .if_match
            .as_ref()
            .is_none_or(|condition| condition.if_match(replaced.as_ref()));
        let differs = when
            .if_none_match
            .as_ref()
            .is_none_or(|condition| condition.if_none_match(tag.as_ref()));
        if !matches || !differs {
            return stopped(SiteStep::PreconditionFailed);
        }
        if has_files && !new.replaces_files {
            return stopped(SiteStep::Refused(Refusal::Files));
        }
        // A site that is over is not as somebody wants it who sends its text.
        if old == Some(new.record.etag.as_str())
            && new.lifetime.is_none()
            && site.grace_from.is_none()
        {
            return Ok(TextStart::Unchanged(Box::new(site)));
        }
        let end = match end_of(&tx, &site, &owner, (new.lifetime, false), ctx.now)? {
            Ok(end) => end,
            Err(refused) => return stopped(refused),
        };
        let most = quotas_of_owner(&tx, owner.user_id())?.storage_bytes();
        let used = hosting_usage(&tx, owner.user_id())?.usage.storage();
        if used.saturating_add(new.usage.storage()) > most {
            return Ok(TextStart::StorageFull { most, used });
        }
        let next = NextText {
            record: new.record.clone(),
            page: new.page,
            rewrite: false,
            read: NextRead::New,
        };
        insert_version(&tx, (site.id, new.draft), Some(&next), &new.usage, ctx.now)?;
        let change = if old.is_none() {
            Change::Created
        } else {
            Change::Updated
        };
        let gone = || DbError::Corrupt("a site is gone after its change");
        let mut site = site_of(&tx, new.site)?.ok_or_else(gone)?;
        if ctx.dry_run {
            // All of it, to show the site as it would be. Nothing of this stays.
            let _begun = step(&tx, site, Event::BeginReplace { end }, ctx)?;
            let begun = site_of(&tx, new.site)?.ok_or_else(gone)?;
            replace_content(&tx, &begun, ctx)?;
            let _finished = step(&tx, begun, Event::FinishPublish, ctx)?;
            site = site_of(&tx, new.site)?.ok_or_else(gone)?;
            site.usage = new.usage;
        }
        finish(tx, ctx.dry_run)?;
        Ok(TextStart::Started(change, Box::new(site)))
    }

    /// As [`Database::begin_publish`], for a text whose files are all in the store: a site that somebody took offline stays offline, and
    /// one that needs an end gets the default one without a `lifetime`.
    ///
    /// # Errors
    ///
    /// As [`Database::begin_publish`]. Every refusal is an outcome.
    pub fn begin_text<'o>(
        &self,
        id: i64,
        draft: &str,
        lifetime: Option<Lifetime>,
        owner: impl Into<SiteHolder<'o>>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let owner = owner.into();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = site_of(&tx, id)?.filter(|site| owner.whose().has(site));
        let Some(site) = site else {
            return Ok(SiteStep::NotFound);
        };
        if !has_draft(&site, draft) {
            return Ok(SiteStep::Refused(Refusal::NoVersion));
        }
        let end = match end_of(&tx, &site, &owner, (lifetime, true), ctx.now)? {
            Ok(end) => end,
            Err(refused) => return Ok(refused),
        };
        let step = step(&tx, site, Event::BeginReplace { end }, ctx)?;
        close(tx, step, ctx)
    }

    /// The settings group `texts`.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] when it cannot be read, or [`DbError::Poisoned`].
    pub fn text_settings(&self) -> Result<TextSettings, DbError> {
        text_settings(&*self.lock()?)
    }

    /// Whether the admin allows pictures in texts; not while the group cannot be read.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn pictures_allowed(&self) -> Result<bool, DbError> {
        pictures_allowed(&*self.lock()?)
    }

    /// The texts whose page `renderer` would write in another way, because another one wrote it, or because it shows pictures and
    /// should not, or the other way round. By the ids of their sites and after the site `after`. Left out are
    /// those that have a new version, those that are over (a new end brings them back here), those that somebody read who could do so once, and
    /// those for which it failed after `tried_since`.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn texts_to_rewrite(
        &self,
        renderer: u32,
        tried_since: i64,
        after: i64,
        limit: NonZeroU32,
    ) -> Result<SiteBatch, DbError> {
        let conn = self.lock()?;
        let (sites, unreadable) = select_readable(
            &conn,
            "WHERE t.site_id IS NOT NULL
               AND (t.renderer <> ?1
                    OR t.pictures <> (coalesce(json_extract(t.record, '$.pictures'), 0) AND ?5))
               AND s.state IN ('published', 'unpublished') AND s.grace_from IS NULL AND d.site_id IS NULL
               AND t.read_at IS NULL
               AND (t.rewrite_failed_at IS NULL OR t.rewrite_failed_at <= ?2) AND s.id > ?3
             ORDER BY s.id LIMIT ?4",
            params![
                renderer,
                tried_since,
                after,
                limit.get(),
                pictures_allowed(&conn)?
            ],
        )?;
        Ok(SiteBatch { sites, unreadable })
    }

    /// Notes that the app writes the page of the text `record` of a site again, as a new version. The room of the account does not matter,
    /// as it did not ask for this. [`Refusal::NoVersion`]: the site has another text by now.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn start_rewrite(
        &self,
        id: i64,
        draft: &str,
        (record, page): (&TextRecord, PageForm),
        usage: &SiteUsage,
        now: i64,
    ) -> Result<SiteStep, DbError> {
        let ctx = by_itself(now);
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = site_of(&tx, id)? else {
            return Ok(SiteStep::NotFound);
        };
        if site.version.is_some() {
            return Ok(SiteStep::Refused(Refusal::VersionExists));
        }
        if site.text.is_none_or(|text| text.record.etag != record.etag) {
            return Ok(SiteStep::Refused(Refusal::NoVersion));
        }
        let next = NextText {
            record: record.clone(),
            page,
            rewrite: true,
            read: NextRead::New,
        };
        insert_version(&tx, (id, draft), Some(&next), usage, now)?;
        let site = site_of(&tx, id)?.ok_or(DbError::Corrupt("a site is gone after its change"))?;
        close(tx, SiteStep::Done(Change::Updated, Box::new(site)), &ctx)
    }

    /// Notes that the page is in the store and is about to be published ([`Database::begin_publish`]).
    ///
    /// # Errors
    ///
    /// As [`Database::start_rewrite`].
    pub fn begin_rewrite(&self, id: i64, draft: &str, now: i64) -> Result<SiteStep, DbError> {
        let ctx = by_itself(now);
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = site_of(&tx, id)? else {
            return Ok(SiteStep::NotFound);
        };
        // Once a text was read, nothing of it comes into the store again.
        if !has_draft(&site, draft) || is_read(&site) {
            return Ok(SiteStep::Refused(Refusal::NoVersion));
        }
        let step = step(&tx, site, Event::BeginReplace { end: None }, &ctx)?;
        close(tx, step, &ctx)
    }

    /// Notes when the app tried in vain to write the page of the text `record` of a site again; `None`: it never did. `false`: there is nothing to
    /// note, because the site is gone, has another text by now, or a page of this form.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn note_rewrite(
        &self,
        id: i64,
        (record, page): (&TextRecord, PageForm),
        failed_at: Option<i64>,
    ) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let rows = tx.execute(
            // The tag and not the whole record: another version of the app wrote it in another form, and it is the same text.
            "UPDATE site_texts SET rewrite_failed_at = ?4
             WHERE site_id = ?1 AND json_extract(record, '$.etag') = ?2 AND (renderer <> ?3 OR pictures <> ?5)",
            params![id, record.etag, page.renderer, failed_at, page.pictures],
        )?;
        tx.commit()?;
        Ok(rows > 0)
    }
}

/// The context of what the app does without anybody.
const fn by_itself(now: i64) -> WriteContext {
    WriteContext {
        now,
        actor: None,
        dry_run: false,
    }
}

#[cfg(test)]
#[path = "site_texts_tests.rs"]
pub(crate) mod tests;
