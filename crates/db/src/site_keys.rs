//! Sites without an account, and their keys (#54, ADR 0083): whoever has the key may change that one site.
//!
//! - **The key is made with the site** ([`Database::create_anonymous_site`]) and goes with it. There is no other one later: whoever loses it can change
//!   nothing any more, and the site ends by itself.
//! - **The database has the hash of the key**, as of every other token.
//! - **It holds as long as the site is there**, also when nobody is served it: its holder can still see, take down and delete it. Whether
//!   the site may be changed or shown is asked every time ([`crate::sites`]), as with an account.
//! - **It is looked at again inside every write** of the request that came with it ([`crate::caller`]).
//! - **All of these sites share one limit** (the settings group `anonymous-sites`), compared in the transaction of the write.

use std::num::NonZeroU32;

use rusqlite::{Connection, OptionalExtension, params};
use stuffcloud_core::anonymous_sites::{AnonymousSites, DRAFT_MS};
use stuffcloud_core::client_ip::LocalAddresses;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::lifetime::Lifetimes;
use stuffcloud_core::settings::Quotas;
use stuffcloud_core::subdomain::RANDOM_LEN;
use stuffcloud_core::text_settings::TextSettings;
use stuffcloud_core::zone::Domain;

use crate::sites::{
    NewSite, SITE_KIND, SiteCreation, SiteHost, SiteName, anonymous_sites, create_in, decide,
    delete_in, lifetimes, select_readable, text_settings,
};
use crate::store::{WriteContext, finish};
use crate::zones::read_readable_zones;
use crate::{Database, DbError, EmptySites, StoredZone, TokenHash};

/// The key that sends a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActingKey {
    /// The site it is for.
    pub site: i64,
    /// SHA-256 of the key that the request presented ([`crate::token_hash`]).
    pub token_hash: TokenHash,
}

/// The audit actor of whoever makes a site without an account. Nothing is known about them.
pub const ANONYMOUS_ACTOR: &str = "anonymous";

/// The audit actor of what a key does. It says which site, and nothing about the key or who has it.
#[must_use]
pub fn site_key_actor(site: i64) -> String {
    format!("{SITE_KIND}:{site}/key")
}

/// A site to create without an account. It is internal, and nobody chooses its name.
#[derive(Debug, Clone, Copy)]
pub struct NewAnonymousSite<'a> {
    /// The zone.
    pub zone: &'a Domain,
    /// The draws for its name ([`SiteName::Random`]).
    pub draws: &'a [[u8; RANDOM_LEN]],
    /// The host of the app address, whose way through the zone is reserved.
    pub app_host: &'a str,
    /// SHA-256 of its key ([`crate::token_hash`]).
    pub token_hash: &'a TokenHash,
}

/// What somebody may do without an account at the moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnonymousOptions {
    /// The zones that allow it, by domain.
    pub zones: Vec<StoredZone>,
    /// The limits of these sites.
    pub settings: AnonymousSites,
    /// How long sites live.
    pub lifetimes: Lifetimes,
    /// What a new text can be.
    pub texts: TextSettings,
    /// The ids of the zones that cannot be read. Nobody can host there.
    pub unreadable_zones: Vec<i64>,
}

fn site_of_key(conn: &Connection, token_hash: &TokenHash) -> Result<Option<i64>, DbError> {
    Ok(conn
        .query_row(
            "SELECT s.id FROM site_keys k JOIN sites s ON s.id = k.site_id
             WHERE k.token_hash = ?1 AND s.owner_id IS NULL",
            [&token_hash[..]],
            |row| row.get(0),
        )
        .optional()?)
}

/// Whether the key of a request still opens its site.
pub(crate) fn key_holds(conn: &Connection, key: &ActingKey) -> Result<bool, DbError> {
    Ok(site_of_key(conn, &key.token_hash)? == Some(key.site))
}

/// How much sites without an account may have.
pub(crate) fn anonymous_quotas(conn: &Connection) -> Result<Quotas, DbError> {
    Ok(anonymous_sites(conn)?.quotas())
}

impl Database {
    /// The site that the key with this hash is for; `None`: there is no such key.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn find_site_key(&self, token_hash: &TokenHash) -> Result<Option<i64>, DbError> {
        site_of_key(&*self.lock()?, token_hash)
    }

    /// Creates a site without an account, with its key: a name without content, which nobody is served.
    ///
    /// # Errors
    ///
    /// As [`Database::create_site`]. Every refusal is an outcome.
    pub fn create_anonymous_site(
        &self,
        new: &NewAnonymousSite<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteCreation, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = NewSite {
            zone: new.zone,
            name: SiteName::Random(new.draws),
            visibility: Visibility::Internal,
            app_host: new.app_host,
        };
        let creation = create_in(&tx, &site, &SiteHost::Anonymous, ctx)?;
        if let SiteCreation::Created { site, .. } = &creation {
            let _rows = tx.execute(
                "INSERT INTO site_keys (site_id, token_hash, created_at) VALUES (?1, ?2, ?3)",
                params![site.id, &new.token_hash[..], ctx.now],
            )?;
            finish(tx, ctx.dry_run)?;
        }
        Ok(creation)
    }

    /// Where and how somebody may host without an account at the moment.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] when a settings group cannot be read, or [`DbError::Poisoned`].
    pub fn anonymous_options(&self) -> Result<AnonymousOptions, DbError> {
        let conn = self.lock()?;
        let (all, unreadable_zones) = read_readable_zones(&conn)?;
        let mut zones = Vec::new();
        for zone in all {
            let host = SiteHost::Anonymous;
            if decide(&conn, &zone, &host, Visibility::Internal)?.is_ok() {
                zones.push(zone);
            }
        }
        Ok(AnonymousOptions {
            zones,
            settings: anonymous_sites(&conn)?,
            lifetimes: lifetimes(&conn)?,
            texts: text_settings(&conn)?,
            unreadable_zones,
        })
    }

    /// Which addresses are in the local network for hosting without an account. While the settings group `anonymous-sites` cannot be read, no network
    /// is named: whoever has a private address can still take a site down and delete it.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn local_addresses(&self) -> Result<LocalAddresses, DbError> {
        match self.anonymous_sites() {
            Ok(settings) => Ok(settings.local_addresses()),
            Err(DbError::Corrupt(_)) => Ok(LocalAddresses::default()),
            Err(error) => Err(error),
        }
    }

    /// The settings group `anonymous-sites`.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] when it cannot be read, or [`DbError::Poisoned`].
    pub fn anonymous_sites(&self) -> Result<AnonymousSites, DbError> {
        anonymous_sites(&*self.lock()?)
    }

    /// Deletes the sites without an account that were made [`DRAFT_MS`] ago or before and never published, with their versions, at most
    /// `limit` of those with an id above `after`. One that is being published right now stays. It counts from when the site was made, so an
    /// upload now and then keeps nothing.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn delete_anonymous_drafts(
        &self,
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
            "WHERE s.owner_id IS NULL AND s.state = 'draft' AND s.created_at <= ?1 AND s.id > ?2
                   AND (d.state IS NULL OR d.state <> 'publishing')
             ORDER BY s.id LIMIT ?3",
            params![now.saturating_sub(DRAFT_MS), after, limit.get()],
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
#[path = "site_keys_tests.rs"]
mod tests;
