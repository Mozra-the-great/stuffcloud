//! A text that becomes a site with files, and the other way round (#534, ADR 0071).
//!
//! - **What a site is changes in the transaction that finishes the publish** (`replace_content`), together with everything that only a text
//!   has: its record and its edit link. Until then the old content is served, and is what the site says it is.
//! - **The version of a conversion belongs to its request**, as that of a text does: nobody sends files into it and nobody else publishes it
//!   ([`Site::has_whole_version`]). Until all files are in it, it has the mark of an archive that is being unpacked, so one that was cut
//!   off is dropped at the next start.
//! - **An edit link ends with its text** and does not come back when the site becomes a text again.

use rusqlite::Transaction;
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::site_state::{Event, Moment, Refusal, SiteState};

use crate::account_limits::quotas_of;
use crate::edit_links::EDIT_LINK_REMOVED;
use crate::site_life::{SiteStep, close, grace_clock, grant, hosting_usage, site_of, step};
use crate::site_texts::{TextStart, insert_version, publish_text};
use crate::sites::{SITE_KIND, Site, SiteOwner, SiteUsage, Whose, mark_filling};
use crate::store::{Change, Preconditions, WriteContext, audit, finish};
use crate::{Database, DbError};

/// Audit action: a text became a site with files.
pub const SITE_TEXT_TO_FILES: &str = "site.text_to_files";
/// Audit action: a site with files became a text.
pub const SITE_FILES_TO_TEXT: &str = "site.files_to_text";

/// A text whose raw files are to become the files of its site.
#[derive(Debug, Clone, Copy)]
pub struct ToFiles<'a> {
    /// The id of the site.
    pub site: i64,
    /// What the entity tag of its text has to be. Not that of the site.
    pub preconditions: &'a Preconditions,
    /// The entity tag of the text that the caller has read, without quotation marks.
    pub etag: &'a str,
    /// The id of the new version, which the caller has drawn and which was never used.
    pub draft: &'a str,
    /// What the files use.
    pub usage: SiteUsage,
}

/// Lets the site have the content of its version, which is published now: it is a text when that is one, and has files otherwise.
pub(crate) fn replace_content(
    tx: &Transaction<'_>,
    site: &Site,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    let id = site.id.to_string();
    let Some(version) = &site.version else {
        return Ok(());
    };
    if version.text.is_some() {
        publish_text(tx, site)?;
        if site.text.is_none() && site.state != SiteState::Draft {
            audit(tx, ctx, SITE_FILES_TO_TEXT, SITE_KIND, &id)?;
        }
    } else if site.text.is_some() {
        let _text = tx.execute("DELETE FROM site_texts WHERE site_id = ?1", [site.id])?;
        let links = tx.execute("DELETE FROM site_edit_links WHERE site_id = ?1", [site.id])?;
        if links > 0 {
            audit(tx, ctx, EDIT_LINK_REMOVED, SITE_KIND, &id)?;
        }
        audit(tx, ctx, SITE_TEXT_TO_FILES, SITE_KIND, &id)?;
    }
    Ok(())
}

impl Database {
    /// Notes the raw files of a text as the new version of its site, before the store makes the draft, with all that they will use. Whatever could
    /// refuse it later is looked at now. A dry run returns the site as it would be.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn start_to_files(
        &self,
        new: &ToFiles<'_>,
        owner: &SiteOwner<'_>,
        ctx: &WriteContext,
    ) -> Result<TextStart, DbError> {
        let stopped = |step| Ok(TextStart::Stopped(step));
        let user_id = owner.user_id();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = site_of(&tx, new.site)?.filter(|site| Whose::Account(user_id).has(site));
        let Some(site) = site else {
            return stopped(SiteStep::NotFound);
        };
        let Some(text) = &site.text else {
            return stopped(SiteStep::Refused(Refusal::NoText));
        };
        let tag = EntityTag::strong(&text.record.etag).ok();
        if text.record.etag != new.etag || !new.preconditions.allow(tag.as_ref()) {
            return stopped(SiteStep::PreconditionFailed);
        }
        if let Err(denial) = grant(&tx, &site, owner)? {
            return stopped(SiteStep::Denied(denial));
        }
        let at = Moment {
            now: ctx.now,
            grace: grace_clock(&tx)?.shows,
        };
        let begun = site.life().after(Event::StartVersion, at);
        if let Err(refusal) =
            begun.and_then(|life| life.after(Event::BeginReplace { end: None }, at))
        {
            return stopped(SiteStep::Refused(refusal));
        }
        let most = quotas_of(&tx, user_id)?.storage_bytes();
        let used = hosting_usage(&tx, user_id)?.usage.storage();
        if used.saturating_add(new.usage.storage()) > most {
            return Ok(TextStart::StorageFull { most, used });
        }
        insert_version(&tx, (site.id, new.draft), None, &new.usage, ctx.now)?;
        mark_filling(&tx, new.draft)?;
        let gone = || DbError::Corrupt("a site is gone after its change");
        let mut site = site_of(&tx, new.site)?.ok_or_else(gone)?;
        if ctx.dry_run {
            // All of it, to show the site as it would be. Nothing of this stays.
            let _begun = begin_filled(&tx, site, ctx)?;
            let begun = site_of(&tx, new.site)?.ok_or_else(gone)?;
            replace_content(&tx, &begun, ctx)?;
            let _finished = step(&tx, begun, Event::FinishPublish, ctx)?;
            site = site_of(&tx, new.site)?.ok_or_else(gone)?;
            site.usage = new.usage;
        }
        finish(tx, ctx.dry_run)?;
        Ok(TextStart::Started(Change::Updated, Box::new(site)))
    }

    /// Notes that all files of a conversion are in the draft and that it is about to be published. A site that somebody took offline stays
    /// offline, and one whose end came meanwhile stays the text that it was.
    ///
    /// # Errors
    ///
    /// As [`Database::begin_publish`]. Every refusal is an outcome.
    pub fn begin_to_files(
        &self,
        id: i64,
        draft: &str,
        owner: &SiteOwner<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = site_of(&tx, id)?.filter(|site| Whose::Account(owner.user_id()).has(site));
        let Some(site) = site else {
            return Ok(SiteStep::NotFound);
        };
        if let Err(denial) = grant(&tx, &site, owner)? {
            return Ok(SiteStep::Denied(denial));
        }
        let has_draft = |site: &Site| {
            let version = site.version.as_ref();
            version.is_some_and(|version| version.draft == draft && version.text.is_none())
        };
        if site.text.is_none() || !has_draft(&site) {
            return Ok(SiteStep::Refused(Refusal::NoVersion));
        }
        let step = begin_filled(&tx, site, ctx)?;
        close(tx, step, ctx)
    }
}

/// The version has all its files, and its publish begins.
fn begin_filled(tx: &Transaction<'_>, site: Site, ctx: &WriteContext) -> Result<SiteStep, DbError> {
    match step(tx, site, Event::FinishFilling, ctx)? {
        SiteStep::Done(_change, site) => step(tx, *site, Event::BeginReplace { end: None }, ctx),
        refused => Ok(refused),
    }
}

#[cfg(test)]
#[path = "site_conversions_tests.rs"]
mod tests;
