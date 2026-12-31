//! What the database knows of the files of sites (H-05, ADR 0057): the room an account has for them, the lists of sites and of
//! files that have to go, and which versions the store may forget.
//!
//! - **The room is reserved before a file is sent** ([`Database::reserve_upload`]), with its announced size, as a file
//!   and with its directories, in the transaction that compares: two uploads at once cannot both take the last megabyte. Afterwards the reservation is
//!   replaced by what the store says the file did ([`Database::settle_upload`]). Both add to what is there, so it does not
//!   matter in which order uploads end.
//! - What an account uses is what its published versions and its new versions use together, each file and each directory with
//!   [`BYTES_PER_ENTRY`](stuffcloud_core::settings::BYTES_PER_ENTRY) on top of its content. Files that wait to be deleted count
//!   for nobody.
//! - After a crash a reservation may be left. The start counts every new version again
//!   ([`Database::note_draft_usage`]).

use std::num::NonZeroU32;

use rusqlite::{OptionalExtension, params};
use stuffcloud_core::archive_settings::ArchiveSettings;
use stuffcloud_core::hosting::HostingDenial;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::lifetime::Lifetimes;
use stuffcloud_core::settings::Quotas;
use stuffcloud_core::site_request::{HostingFilter, SiteQuery};
use stuffcloud_core::site_state::{Refusal, Version};
use stuffcloud_core::text_settings::TextSettings;

use crate::account_limits::quotas_of;
use crate::site_keys::anonymous_quotas;
use crate::site_life::{grant, hosting_usage, stored};
use crate::sites::{
    Site, SiteHolder, SiteHost, SiteOwner, SiteUsage, Whose, archive_settings, decide, delete_in,
    lifetimes, select, select_readable, text_settings,
};
use crate::store::WriteContext;
use crate::zones::{StoredZone, read_readable_zones};
use crate::{Database, DbError};

/// Room for a file that is about to be sent.
#[derive(Debug, Clone, Copy)]
pub struct UploadRequest<'a> {
    /// The site.
    pub site: i64,
    /// The id of its new version.
    pub draft: &'a str,
    /// Whether it is for files of the archive that is unpacked into the version. Nobody else sends files meanwhile.
    pub filling: bool,
    /// The most that the file can add: the announced size, itself, and the directories of its path.
    pub needs: SiteUsage,
    /// Unix milliseconds.
    pub now: i64,
}

/// Result of [`Database::reserve_upload`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadRoom {
    /// It counts for the account from now on, until [`Database::settle_upload`]. The limits of the account come with it: the store checks those of one site.
    Reserved(Quotas),
    /// There is no such site, or it is none of the caller's.
    NotFound,
    /// It has no such version, or that is being published or filled by an archive.
    Refused(Refusal),
    /// The zone of a site without an account takes no such sites any more. For the site of an account this is asked when a version begins and when
    /// it is published.
    Denied(HostingDenial),
    /// The account has no room for it.
    StorageFull {
        /// What it can use ([`Quotas::storage_bytes`]).
        most: u64,
        /// What it uses now, with the uploads that run ([`SiteUsage::storage`]).
        used: u64,
    },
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
    /// What a text can be.
    pub texts: TextSettings,
    /// What archives may take.
    pub archives: ArchiveSettings,
    /// The limits of the account, its own included.
    pub quotas: Quotas,
    /// The ids of the zones that cannot be read. Nobody can host there.
    pub unreadable_zones: Vec<i64>,
}

/// What the database expects to find in its store ([`Database::expected_files`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedFiles {
    /// The site bases and names of the published sites with files.
    pub sites: Vec<(String, String)>,
    /// The versions that are not online yet. One that is being published has its files there, or already in the place of its
    /// site, which is the second part.
    pub versions: Vec<(String, Option<(String, String)>)>,
    /// The sites whose files wait to be deleted.
    pub leaving_sites: Vec<(String, String)>,
    /// The versions that wait to be deleted.
    pub leaving_drafts: Vec<String>,
}

/// What [`Database::delete_empty_sites`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmptySites {
    /// How many went.
    pub deleted: usize,
    /// The highest id that was looked at, after which the next batch begins; `None`: there are no more.
    pub last: Option<i64>,
    /// The ids of those that cannot be read. They stay.
    pub unreadable: Vec<i64>,
}

/// In `instance_state`: which store belongs to this database.
const STORE_ID: &str = "site_store_id";

/// The id that a store is about to get. Until the store has it, [`STORE_ID`] is still right.
const NEXT_STORE_ID: &str = "site_store_id_next";

impl Database {
    /// Reserves room for a file in the new version of a site of `owner`: it counts for the account at once, and for all sites without an
    /// account together when it is one of them.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] (also when the settings group `quotas` cannot be read) or
    /// [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn reserve_upload<'o>(
        &self,
        request: &UploadRequest<'_>,
        owner: impl Into<SiteHolder<'o>>,
    ) -> Result<UploadRoom, DbError> {
        let owner = owner.into();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = select(&tx, "WHERE s.id = ?1", [request.site])?
            .pop()
            .filter(|site| owner.whose().has(site));
        let Some(site) = site else {
            return Ok(UploadRoom::NotFound);
        };
        if let SiteHolder::Key(_) = owner
            && let Err(denial) = grant(&tx, &site, &owner)?
        {
            return Ok(UploadRoom::Denied(denial));
        }
        match site.version {
            Some(version) if version.draft == request.draft => {
                if version.text.is_some() || site.text.is_some() {
                    return Ok(UploadRoom::Refused(Refusal::Text));
                }
                match (version.stage, request.filling) {
                    (Version::Draft, false) | (Version::Filling, true) => {}
                    (Version::Filling, false) => {
                        return Ok(UploadRoom::Refused(Refusal::Filling));
                    }
                    (Version::Draft, true) => return Ok(UploadRoom::Refused(Refusal::NoVersion)),
                    (Version::Publishing { .. }, _) => {
                        return Ok(UploadRoom::Refused(Refusal::Publishing));
                    }
                }
            }
            _ => return Ok(UploadRoom::Refused(Refusal::NoVersion)),
        }
        let user_id = owner.user_id();
        let quotas = match user_id {
            Some(user_id) => quotas_of(&tx, user_id)?,
            None => anonymous_quotas(&tx)?,
        };
        let most = quotas.storage_bytes();
        let used = hosting_usage(&tx, user_id)?.usage.storage();
        if used.saturating_add(request.needs.storage()) > most {
            return Ok(UploadRoom::StorageFull { most, used });
        }
        let needs = request.needs;
        let _rows = tx.execute(
            "UPDATE site_drafts SET bytes = bytes + ?2, files = files + ?3, folders = folders + ?4, updated_at = ?5
             WHERE site_id = ?1",
            params![
                site.id,
                stored(needs.bytes),
                stored(needs.files),
                stored(needs.folders),
                request.now
            ],
        )?;
        tx.commit()?;
        Ok(UploadRoom::Reserved(quotas))
    }

    /// Replaces the reservation `reserved` ([`UploadRequest::needs`]) by what the file did. Whoever sent it may be gone by
    /// now, and so may the version: then there is nothing to note.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn settle_upload(
        &self,
        draft: &str,
        reserved: &SiteUsage,
        change: &UsageChange,
        now: i64,
    ) -> Result<(), DbError> {
        let left = |change: i64, reserved: u64| change.saturating_sub(stored(reserved));
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute(
            "UPDATE site_drafts SET bytes = max(0, bytes + ?2), files = max(0, files + ?3),
                    folders = max(0, folders + ?4), updated_at = ?5
             WHERE draft = ?1",
            params![
                draft,
                left(change.bytes, reserved.bytes),
                left(change.files, reserved.files),
                left(change.folders, reserved.folders),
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
        self.sites_where("1", whose, query)
    }

    /// The same, of those for which `condition` holds on `b` (the block of the site) too.
    pub(crate) fn sites_where(
        &self,
        condition: &str,
        whose: Whose,
        query: &SiteQuery,
    ) -> Result<SitePage, DbError> {
        let (owner, keyed) = match whose {
            Whose::Account(user_id) => (Some(user_id), None),
            Whose::Keyed(site) => (None, Some(site)),
            Whose::Everybody => (None, None),
        };
        let conn = self.lock()?;
        let limit = usize::from(query.limit);
        // One more says whether there is another page.
        let (sites, unreadable) = select_readable(
            &conn,
            &format!(
                "WHERE {condition} AND s.id > ?1 AND (?2 IS NULL OR s.owner_id = ?2)
                 AND (?4 IS NULL OR (h.lost_at IS NOT NULL) = ?4)
                 AND (?5 IS NULL OR (s.id = ?5 AND s.owner_id IS NULL)) ORDER BY s.id LIMIT ?3"
            ),
            params![
                query.after,
                owner,
                u32::from(query.limit).saturating_add(1),
                query.hosting.map(|hosting| hosting == HostingFilter::Lost),
                keyed
            ],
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
        let (all, unreadable_zones) = read_readable_zones(&conn)?;
        for zone in all {
            if let Ok(grant) = decide(&conn, &zone, &host, Visibility::Internal)? {
                zones.push(HostingZone {
                    zone,
                    public: grant.public,
                });
            }
        }
        Ok(HostingOptions {
            zones,
            unreadable_zones,
            lifetimes: lifetimes(&conn)?,
            texts: text_settings(&conn)?,
            archives: archive_settings(&conn)?,
            quotas: quotas_of(&conn, owner.user_id())?,
        })
    }

    /// The settings group `archives`.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] when it cannot be read, or [`DbError::Poisoned`].
    pub fn archive_settings(&self) -> Result<ArchiveSettings, DbError> {
        archive_settings(&*self.lock()?)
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

    /// What the store of this database has, whatever else the rows say.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn expected_files(&self) -> Result<ExpectedFiles, DbError> {
        let conn = self.lock()?;
        let mut published = conn.prepare(
            "SELECT z.site_base, s.name FROM sites s JOIN zones z ON z.id = s.zone_id WHERE s.files > 0",
        )?;
        let mut versions = conn.prepare(
            "SELECT d.draft, d.state = 'draft', z.site_base, s.name
             FROM site_drafts d JOIN sites s ON s.id = d.site_id JOIN zones z ON z.id = s.zone_id",
        )?;
        let sites = published.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let versions = versions.query_map([], |row| {
            let filling: bool = row.get(1)?;
            let place = (row.get(2)?, row.get(3)?);
            Ok((row.get(0)?, (!filling).then_some(place)))
        })?;
        let mut leaving_sites = conn.prepare(
            // And the files of a text that was read.
            "SELECT site_base, name FROM site_removals WHERE name IS NOT NULL
             UNION ALL
             SELECT z.site_base, s.name FROM site_texts t JOIN sites s ON s.id = t.site_id JOIN zones z ON z.id = s.zone_id
             WHERE t.wipe_at IS NOT NULL",
        )?;
        let mut leaving_drafts =
            conn.prepare("SELECT draft FROM site_removals WHERE draft IS NOT NULL ORDER BY id")?;
        let gone = leaving_sites.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let dropped = leaving_drafts.query_map([], |row| row.get(0))?;
        Ok(ExpectedFiles {
            leaving_sites: gone.collect::<Result<_, _>>()?,
            leaving_drafts: dropped.collect::<Result<_, _>>()?,
            sites: sites.collect::<Result<_, _>>()?,
            versions: versions.collect::<Result<_, _>>()?,
        })
    }

    /// The id of the store that belongs to this database; `None`: it has none yet.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn store_id(&self) -> Result<Option<String>, DbError> {
        self.instance_text(STORE_ID)
    }

    /// The id that the store was about to get when the server ended ([`Self::begin_store_id`]).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn next_store_id(&self) -> Result<Option<String>, DbError> {
        self.instance_text(NEXT_STORE_ID)
    }

    fn instance_text(&self, name: &str) -> Result<Option<String>, DbError> {
        Ok(self
            .lock()?
            .query_row(
                "SELECT value FROM instance_state WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Notes the id that the store gets now, before the store has it: when it ends in between, the store with this id is
    /// still the right one.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn begin_store_id(&self, id: &str) -> Result<(), DbError> {
        self.write_store_id(NEXT_STORE_ID, id)
    }

    /// Notes the id of the store that belongs to this database. No other is on its way after that.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn set_store_id(&self, id: &str) -> Result<(), DbError> {
        self.write_store_id(STORE_ID, id)
    }

    /// Notes an id under this name. An older one that was on its way is gone then.
    fn write_store_id(&self, name: &str, id: &str) -> Result<(), DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute(
            "DELETE FROM instance_state WHERE name = ?1",
            [NEXT_STORE_ID],
        )?;
        let _rows = tx.execute(
            "INSERT INTO instance_state (name, value) VALUES (?1, ?2)
             ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            [name, id],
        )?;
        tx.commit()?;
        Ok(())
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
    /// `limit` of those with an id above `after`. They are only names, take the place of others and are free at once.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn delete_empty_sites(
        &self,
        untouched_since: i64,
        after: i64,
        limit: NonZeroU32,
        now: i64,
    ) -> Result<EmptySites, DbError> {
        let ctx = WriteContext {
            now,
            actor: None,
            dry_run: false,
        };
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let (sites, unreadable) = select_readable(
            &tx,
            "WHERE s.state = 'draft' AND d.site_id IS NULL AND s.updated_at <= ?1 AND s.id > ?2 ORDER BY s.id LIMIT ?3",
            params![untouched_since, after, limit.get()],
        )?;
        for site in &sites {
            delete_in(&tx, site, &ctx)?;
        }
        tx.commit()?;
        let ids = sites.iter().map(|site| site.id);
        Ok(EmptySites {
            deleted: sites.len(),
            last: ids.chain(unreadable.iter().copied()).max(),
            unreadable,
        })
    }
}

#[cfg(test)]
#[path = "site_files_tests.rs"]
mod tests;
