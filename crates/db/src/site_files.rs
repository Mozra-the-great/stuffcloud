//! What the database knows of the files of sites (H-05, ADR 0057): the room an account has for them, the lists of sites and of
//! files that have to go, and which versions the store may forget.
//!
//! - **The room is reserved before a file is sent** ([`Database::reserve_upload`]), with its announced size and in the
//!   transaction that compares: two uploads at once cannot both take the last megabyte. Afterwards the reservation is
//!   replaced by what the store says the file did ([`Database::settle_upload`]). Both add to what is there, so it does not
//!   matter in which order uploads end.
//! - What an account uses is what its published versions and its new versions use together. Files that wait to be deleted
//!   count for nobody.
//! - After a crash a reservation may be left. The start counts every new version again
//!   ([`Database::note_draft_usage`]).

use std::num::NonZeroU32;

use rusqlite::{Connection, OptionalExtension, params};
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::lifetime::Lifetimes;
use stuffcloud_core::settings::Quotas;
use stuffcloud_core::site_request::SiteQuery;
use stuffcloud_core::site_state::{Refusal, Version};

use crate::sites::{
    Site, SiteHost, SiteOwner, Whose, decide, delete_in, lifetimes, quotas, select, select_readable,
};
use crate::store::WriteContext;
use crate::zones::{StoredZone, read_zones};
use crate::{Database, DbError};

/// Room for a file that is about to be sent.
#[derive(Debug, Clone, Copy)]
pub struct UploadRequest<'a> {
    /// The site.
    pub site: i64,
    /// The id of its new version.
    pub draft: &'a str,
    /// The announced size.
    pub bytes: u64,
    /// Unix milliseconds.
    pub now: i64,
}

/// Result of [`Database::reserve_upload`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadRoom {
    /// The bytes count for the account from now on, until [`Database::settle_upload`]. The limits of the instance come with
    /// it: the store checks those of one site.
    Reserved(Quotas),
    /// There is no such site, or it is none of the caller's.
    NotFound,
    /// It has no such version, or that is being published.
    Refused(Refusal),
    /// The account would use more than this many bytes.
    StorageFull(u64),
}

/// What an upload or a deletion did to a version: the difference of each number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageChange {
    /// The bytes of all files.
    pub bytes: i64,
    /// The number of files.
    pub files: i64,
    /// The number of directories.
    pub folders: i64,
}

/// A page of sites.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SitePage {
    /// The sites with the login names of their owners, by id.
    pub sites: Vec<(Site, Option<String>)>,
    /// The ids of the sites on this page whose row cannot be read.
    pub unreadable: Vec<i64>,
    /// The id after which the next page begins; `None`: this is the last one.
    pub next: Option<i64>,
}

/// The files that wait to be deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WaitingRemovals {
    /// How many entries there are.
    pub count: u64,
    /// Since when the oldest one waits (Unix milliseconds); `None`: there is none.
    pub oldest: Option<i64>,
}

/// A zone in which an account may host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostingZone {
    /// The zone.
    pub zone: StoredZone,
    /// Whether a site of this account may be public there.
    pub public: bool,
}

/// What an account may do with sites at the moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostingOptions {
    /// The zones in which it may host, by domain.
    pub zones: Vec<HostingZone>,
    /// How long sites live.
    pub lifetimes: Lifetimes,
    /// The limits.
    pub quotas: Quotas,
}

/// The bytes that the sites of an account use, with their new versions.
fn bytes_of(conn: &Connection, user_id: i64) -> Result<u64, DbError> {
    // `total` instead of `sum` would never fail, but counts in floating point.
    let bytes: i64 = conn.query_row(
        "SELECT coalesce(sum(s.bytes + coalesce(d.bytes, 0)), 0)
         FROM sites s LEFT JOIN site_drafts d ON d.site_id = s.id WHERE s.owner_id = ?1",
        [user_id],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(bytes).unwrap_or_default())
}

impl Database {
    /// Reserves room for a file in the new version of a site of `owner`: its bytes count for the account at once.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] (also when the settings group `quotas` cannot be read) or
    /// [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn reserve_upload(
        &self,
        request: &UploadRequest<'_>,
        owner: &SiteOwner<'_>,
    ) -> Result<UploadRoom, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let user_id = owner.user_id();
        let site = select(&tx, "WHERE s.id = ?1", [request.site])?
            .pop()
            .filter(|site| Whose::Account(user_id).has(site));
        let Some(site) = site else {
            return Ok(UploadRoom::NotFound);
        };
        match site.version {
            Some(version) if version.draft == request.draft => {
                if version.stage != Version::Draft {
                    return Ok(UploadRoom::Refused(Refusal::Publishing));
                }
            }
            _ => return Ok(UploadRoom::Refused(Refusal::NoVersion)),
        }
        let quotas = quotas(&tx)?;
        let most = quotas.storage_bytes();
        if bytes_of(&tx, user_id)?.saturating_add(request.bytes) > most {
            return Ok(UploadRoom::StorageFull(most));
        }
        // Within the limit, so far below what SQLite counts to.
        let bytes = i64::try_from(request.bytes).unwrap_or(i64::MAX);
        let _rows = tx.execute(
            "UPDATE site_drafts SET bytes = bytes + ?2, updated_at = ?3 WHERE site_id = ?1",
            params![site.id, bytes, request.now],
        )?;
        tx.commit()?;
        Ok(UploadRoom::Reserved(quotas))
    }

    /// Replaces a reservation of `reserved` bytes by what the file did. Whoever sent it may be gone by now, and so may the
    /// version: then there is nothing to note.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn settle_upload(
        &self,
        draft: &str,
        reserved: u64,
        change: &UsageChange,
        now: i64,
    ) -> Result<(), DbError> {
        let reserved = i64::try_from(reserved).unwrap_or(i64::MAX);
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute(
            "UPDATE site_drafts SET bytes = max(0, bytes + ?2), files = max(0, files + ?3),
                    folders = max(0, folders + ?4), updated_at = ?5
             WHERE draft = ?1",
            params![
                draft,
                change.bytes.saturating_sub(reserved),
                change.files,
                change.folders,
                now
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// A page of the sites of `whose`, by id. A row that cannot be read is named and hides no other.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn sites_page(&self, whose: Whose, query: &SiteQuery) -> Result<SitePage, DbError> {
        let owner = match whose {
            Whose::Account(user_id) => Some(user_id),
            Whose::Everybody => None,
        };
        let conn = self.lock()?;
        let limit = usize::from(query.limit);
        // One more says whether there is another page.
        let (sites, unreadable) = select_readable(
            &conn,
            "WHERE s.id > ?1 AND (?2 IS NULL OR s.owner_id = ?2) ORDER BY s.id LIMIT ?3",
            params![query.after, owner, u32::from(query.limit).saturating_add(1)],
        )?;
        let mut ids: Vec<i64> = sites.iter().map(|site| site.id).collect();
        ids.extend(&unreadable);
        ids.sort_unstable();
        let last = limit
            .checked_sub(1)
            .and_then(|index| ids.get(index))
            .copied();
        let next = last.filter(|_id| ids.len() > limit);
        let here = |id: i64| next.is_none_or(|last| id <= last);
        let mut login = conn.prepare("SELECT login FROM users WHERE id = ?1")?;
        let mut page = SitePage {
            unreadable: unreadable.into_iter().filter(|id| here(*id)).collect(),
            next,
            ..SitePage::default()
        };
        for site in sites.into_iter().filter(|site| here(site.id)) {
            let owner = login
                .query_row([site.owner_id], |row| row.get(0))
                .optional()?;
            page.sites.push((site, owner));
        }
        Ok(page)
    }

    /// Where and how `owner` may host at the moment.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`], and [`DbError::Corrupt`] when a settings group cannot be read.
    pub fn hosting_options(&self, owner: &SiteOwner<'_>) -> Result<HostingOptions, DbError> {
        let conn = self.lock()?;
        let host = SiteHost::from(*owner);
        let mut zones = Vec::new();
        for zone in read_zones(&conn)? {
            if let Ok(grant) = decide(&conn, &zone, &host, Visibility::Internal)? {
                zones.push(HostingZone {
                    zone,
                    public: grant.public,
                });
            }
        }
        Ok(HostingOptions {
            zones,
            lifetimes: lifetimes(&conn)?,
            quotas: quotas(&conn)?,
        })
    }

    /// The settings group `quotas`.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] when it cannot be read, or [`DbError::Poisoned`].
    pub fn quotas(&self) -> Result<Quotas, DbError> {
        quotas(&*self.lock()?)
    }

    /// The settings group `lifetimes`.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] when it cannot be read, or [`DbError::Poisoned`].
    pub fn lifetimes(&self) -> Result<Lifetimes, DbError> {
        lifetimes(&*self.lock()?)
    }

    /// How many files wait to be deleted, and since when.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn waiting_removals(&self) -> Result<WaitingRemovals, DbError> {
        Ok(self.lock()?.query_row(
            "SELECT count(*), min(requested_at) FROM site_removals",
            [],
            |row| {
                let count: i64 = row.get(0)?;
                Ok(WaitingRemovals {
                    count: u64::try_from(count).unwrap_or_default(),
                    oldest: row.get(1)?,
                })
            },
        )?)
    }

    /// Whether any site was published and has files, so that a store without any is not the right one.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn has_site_files(&self) -> Result<bool, DbError> {
        Ok(self.lock()?.query_row(
            "SELECT EXISTS (SELECT 1 FROM sites WHERE files > 0)",
            [],
            |row| row.get(0),
        )?)
    }

    /// Whether a site has this version, or it waits to be deleted. A draft in the store that is neither is a leftover. Ask
    /// after the store was listed: the id is written here before the store makes the draft.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn knows_draft(&self, draft: &str) -> Result<bool, DbError> {
        Ok(self.lock()?.query_row(
            "SELECT EXISTS (SELECT 1 FROM site_drafts WHERE draft = ?1)
                 OR EXISTS (SELECT 1 FROM site_removals WHERE draft = ?1)",
            [draft],
            |row| row.get(0),
        )?)
    }

    /// Deletes sites that were never published, have no version and were not touched since `untouched_since`, at most
    /// `limit`. They are only names, take the place of others and are free at once. Returns how many went.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn delete_empty_sites(
        &self,
        untouched_since: i64,
        limit: NonZeroU32,
        now: i64,
    ) -> Result<usize, DbError> {
        let ctx = WriteContext {
            now,
            actor: None,
            dry_run: false,
        };
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let (sites, _unreadable) = select_readable(
            &tx,
            "WHERE s.state = 'draft' AND d.site_id IS NULL AND s.updated_at <= ?1 ORDER BY s.id LIMIT ?2",
            params![untouched_since, limit.get()],
        )?;
        for site in &sites {
            delete_in(&tx, site, &ctx)?;
        }
        tx.commit()?;
        Ok(sites.len())
    }
}

#[cfg(test)]
#[path = "site_files_tests.rs"]
mod tests;
