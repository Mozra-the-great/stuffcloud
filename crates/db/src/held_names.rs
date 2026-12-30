//! The names that are held for the last owner of a deleted site, for an admin (#457, ADR 0047
//! addendum): the list of a zone, the end of a hold before its time, and the held name that the site
//! base of a zone would be.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use stuffcloud_core::held_name::HeldNameQuery;
use stuffcloud_core::zone::{Domain, site_address};

use crate::account_deletion::count_traces;
use crate::app_addresses::AppHosts;
use crate::store::{WriteContext, audit, finish};
use crate::zones::read_zone;
use crate::{Database, DbError};

/// Audit kind of the names of sites; the key is the address.
pub const HELD_NAME_KIND: &str = "site-name";

/// Audit kind of the former addresses of the app; the key is the host.
pub const APP_ADDRESS_KIND: &str = "app-address";

/// Audit action: an admin ended the hold of a name.
pub const RELEASED: &str = "released";

/// A held name, with whom it is held for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedHold {
    /// The name.
    pub name: String,
    /// `<name>.<site base>`.
    pub address: String,
    /// The login name of the only account that can take it; `None`: nobody can. The account is gone, or the site was blocked or reported
    /// (ADR 0082).
    pub owner: Option<String>,
    /// When everybody can have it (Unix milliseconds).
    pub held_until: i64,
    /// The former addresses of the app that hold the name, too or alone: it is the label on the way to
    /// them. Without a deleted site there is no `owner`.
    pub former_app: Vec<String>,
}

/// A page of held names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldNamePage {
    /// The names, in order.
    pub names: Vec<OwnedHold>,
    /// The name the next page continues after; `None` on the last one.
    pub next: Option<String>,
}

const SELECT_HOLD: &str = "SELECT h.name, h.site_base, u.login, h.held_until
     FROM site_name_holds h LEFT JOIN users u ON u.id = h.owner_id";

fn hold(row: &Row<'_>) -> rusqlite::Result<OwnedHold> {
    let (name, base): (String, String) = (row.get(0)?, row.get(1)?);
    Ok(OwnedHold {
        address: site_address(&name, &base),
        name,
        owner: row.get(2)?,
        held_until: row.get(3)?,
        former_app: Vec::new(),
    })
}

fn read_hold(
    conn: &Connection,
    base: &str,
    name: &str,
    now: i64,
) -> Result<Option<OwnedHold>, DbError> {
    Ok(conn
        .query_row(
            &format!("{SELECT_HOLD} WHERE h.site_base = ?1 AND h.name = ?2 AND h.held_until > ?3"),
            params![base, name, now],
            hold,
        )
        .optional()?)
}

/// A name that former addresses of the app hold, and maybe a deleted site as well.
fn joined(
    base: &str,
    name: String,
    site: Option<OwnedHold>,
    (former_app, until): (Vec<String>, i64),
) -> OwnedHold {
    OwnedHold {
        address: site_address(&name, base),
        name,
        held_until: site
            .as_ref()
            .map_or(until, |site| site.held_until.max(until)),
        owner: site.and_then(|site| site.owner),
        former_app,
    }
}

fn end_site_hold(
    tx: &Transaction<'_>,
    base: &str,
    name: &str,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    let ownerless: Option<bool> = tx
        .query_row(
            "DELETE FROM site_name_holds WHERE site_base = ?1 AND name = ?2 RETURNING owner_id IS NULL",
            params![base, name],
            |row| row.get(0),
        )
        .optional()?;
    if ownerless == Some(true) {
        count_traces(tx)?;
    }
    audit(tx, ctx, RELEASED, HELD_NAME_KIND, &site_address(name, base))
}

/// The release of a held name.
#[derive(Debug, Clone, Copy)]
pub struct NameRelease<'a> {
    /// The zone.
    pub zone: &'a Domain,
    /// The name: a text and no checked site name, because it may be older than today's rules.
    pub name: &'a str,
    /// The host of the app address.
    pub app_host: &'a str,
    /// Whether the caller confirms that a former address of the app goes: whoever gets the name inherits
    /// the bookmarks and the saved passwords of the old app.
    pub former_app: bool,
}

/// Result of [`Database::release_name`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameReleased {
    /// Everybody can have the name from now on (or could, after a dry run).
    Released(OwnedHold),
    /// There is no such zone, or the name is not held there.
    NotHeld,
    /// The app was at these addresses a short time ago, and the caller did not confirm that they go.
    FormerApp(Vec<String>),
    /// The app is at this address. It is never released.
    AppAddress(String),
}

impl Database {
    /// The names held at `now` in a zone, a page of them by name; `None` when there is no such zone:
    /// those of deleted sites, and those of former addresses of the app, which is at `app_host` now.
    /// Holds below a site base that no zone has any more are kept, but nobody could take those names
    /// anyway, and they do not count for the limit of their account (#477).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn held_names(
        &self,
        zone: &Domain,
        query: &HeldNameQuery,
        app_host: &str,
        now: i64,
    ) -> Result<Option<HeldNamePage>, DbError> {
        let conn = self.lock()?;
        let Some(zone) = read_zone(&conn, zone)? else {
            return Ok(None);
        };
        let base = zone.site_base();
        let limit = usize::from(query.limit);
        let mut statement = conn.prepare(&format!(
            "{SELECT_HOLD} WHERE h.site_base = ?1 AND h.held_until > ?2 AND h.name > ?3
             ORDER BY h.name LIMIT ?4"
        ))?;
        let after = query.after.as_deref().unwrap_or_default();
        // One more than asked for tells whether there is another page.
        let most = i64::from(query.limit).saturating_add(1);
        let mut names = statement
            .query_map(params![base, now, after, most], hold)?
            .map(|found| found.map(|found| (found.name.clone(), found)))
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let former: Vec<_> = AppHosts::read(&conn, app_host, now)?
            .former_below(&base)
            .into_iter()
            .filter(|(name, _former)| name.as_str() > after)
            .map(|(name, former)| {
                let site = names.remove(&name);
                (name.clone(), joined(&base, name, site, former))
            })
            .collect();
        names.extend(former);
        let more = names.len() > limit;
        let names: Vec<OwnedHold> = names.into_values().take(limit).collect();
        Ok(Some(HeldNamePage {
            next: names
                .last()
                .filter(|_last| more)
                .map(|last| last.name.clone()),
            names,
        }))
    }

    /// Ends the hold of a name in a zone, so that everybody can have it from now on. The hold of a former
    /// address of the app needs a confirmation, and goes in every zone around that address.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn release_name(
        &self,
        release: &NameRelease<'_>,
        ctx: &WriteContext,
    ) -> Result<NameReleased, DbError> {
        let name = release.name;
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(zone) = read_zone(&tx, release.zone)? else {
            return Ok(NameReleased::NotHeld);
        };
        let base = zone.site_base();
        let app = AppHosts::read(&tx, release.app_host, ctx.now)?;
        if let Some(host) = app.using(&base, name) {
            return Ok(NameReleased::AppAddress(host.to_owned()));
        }
        let site = read_hold(&tx, &base, name, ctx.now)?;
        let released = match (site, app.former_below(&base).remove(name)) {
            (None, None) => return Ok(NameReleased::NotHeld),
            (_, Some((hosts, _until))) if !release.former_app => {
                return Ok(NameReleased::FormerApp(hosts));
            }
            (site, Some(former)) => {
                if site.is_some() {
                    end_site_hold(&tx, &base, name, ctx)?;
                }
                for host in &former.0 {
                    let _rows = tx.execute("DELETE FROM app_addresses WHERE host = ?1", [host])?;
                    audit(&tx, ctx, RELEASED, APP_ADDRESS_KIND, host)?;
                }
                joined(&base, name.to_owned(), site, former)
            }
            (Some(site), None) => {
                end_site_hold(&tx, &base, name, ctx)?;
                site
            }
        };
        finish(tx, ctx.dry_run)?;
        Ok(NameReleased::Released(released))
    }

    /// The held name that `site_base` is, or lies below. A zone may take it all the same: its base is
    /// never a site.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn held_name_at(&self, site_base: &str, now: i64) -> Result<Option<OwnedHold>, DbError> {
        let conn = self.lock()?;
        let mut rest = site_base;
        while let Some((name, base)) = rest.split_once('.') {
            if let Some(found) = read_hold(&conn, base, name, now)? {
                return Ok(Some(found));
            }
            rest = base;
        }
        Ok(None)
    }
}

#[cfg(test)]
#[path = "held_names_tests.rs"]
mod tests;
