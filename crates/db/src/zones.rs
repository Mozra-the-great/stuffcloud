//! Zones (H-02, ADR 0047, SPEC 5.2 and 10.3): the storage side of the resource keyed by its domain.
//!
//! - Each setting has its column; the document is made from them on every read, in the sorted form of
//!   [`Zone::canonical`], and the entity tag from the document. So a row changed outside the app shows
//!   what it holds, and a write of the right document repairs it.
//! - The writes follow the conventions of ADR 0010 like those of [`crate::store`]: preconditions, dry
//!   runs that run the same statements, one audit row for a change and none for no change, the mark
//!   "managed as code".
//! - No two zones have the same site base, the allow-list names accounts that exist, and a write that
//!   would strand a site is refused with the list of the sites ([`crate::sites::StrandedSites`]). All of it
//!   is checked in the transaction of the write.
//! - Switching a zone off, and taking somebody out of those who may host, strands nothing: the sites stay.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use stuffcloud_core::body::canonical;
use stuffcloud_core::hosting_period::LossCause;
use stuffcloud_core::session::Role;
use stuffcloud_core::settings::ReservedNames;
use stuffcloud_core::zone::{Domain, Zone, site_base};

use crate::hosting_periods::{HostingMoves, Scope, sync};
use crate::routes::answers_for_routes;
use crate::site_life::restart_grace_of_zone;
use crate::sites::{StrandedSites, Stranding, add_named, add_towards};
use crate::store::{
    Change, Preconditions, Stored, WriteContext, Written, audit, audit_managed, etag_for, finish,
};
use crate::{Database, DbError};

/// Audit kind of zones, and the kind of their entity tags; the key is the domain.
pub const ZONE_KIND: &str = "zone";

/// A stored zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredZone {
    /// The key.
    pub domain: Domain,
    /// The settings.
    pub zone: Zone,
    /// The same as a resource: its document, entity tag, times and mark.
    pub stored: Stored,
}

impl StoredZone {
    /// What the names of its sites are directly below.
    #[must_use]
    pub fn site_base(&self) -> String {
        site_base(&self.domain, self.zone.sub_level.as_deref())
    }
}

/// Result of [`Database::put_zone`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZoneWrite {
    /// The write went ahead (or would have, in a dry run).
    Written(Box<Written>),
    /// A precondition failed; nothing was written.
    PreconditionFailed,
    /// The zone with this domain has the same site base; nothing was written.
    BaseTaken(String),
    /// These login names of the allow-list belong to no account; nothing was written.
    UnknownAccounts(Vec<String>),
    /// Sites would be stranded; nothing was written.
    Stranded(StrandedSites),
}

/// Result of [`Database::delete_zone`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZoneDelete {
    /// The zone is deleted (or would be, in a dry run).
    Deleted(Box<Stored>),
    /// There is no such zone.
    NotFound,
    /// A precondition failed; nothing was deleted.
    PreconditionFailed,
    /// The zone has sites; nothing was deleted.
    Stranded(StrandedSites),
}

/// A row of `zones`, before its lists are read and its names are checked.
struct RawZone {
    id: i64,
    domain: String,
    hosting_roles: String,
    accounts_only: bool,
    managed: bool,
    created_at: i64,
    updated_at: i64,
    /// The settings that are columns, with empty lists.
    zone: Zone,
}

const SELECT_ZONE: &str = "SELECT id, dns_name, sub_level, enabled, hosting_roles, accounts_only,
            anonymous_hosting, public_sites, interstitial, dns_provider, managed, created_at, updated_at
     FROM zones";

fn raw(row: &Row<'_>) -> rusqlite::Result<RawZone> {
    Ok(RawZone {
        id: row.get(0)?,
        domain: row.get(1)?,
        hosting_roles: row.get(4)?,
        accounts_only: row.get(5)?,
        managed: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
        zone: Zone {
            sub_level: row.get(2)?,
            enabled: row.get(3)?,
            hosting_roles: Vec::new(),
            hosting_accounts: None,
            anonymous_hosting: row.get(6)?,
            public_sites: row.get(7)?,
            reserved_names: Vec::new(),
            interstitial: row.get(8)?,
            dns_provider: row.get(9)?,
        },
    })
}

/// The texts that `sql` gives for the id of a zone or an account.
fn texts(conn: &Connection, sql: &str, id: i64) -> Result<Vec<String>, DbError> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map([id], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl RawZone {
    fn into_zone(self, conn: &Connection) -> Result<StoredZone, DbError> {
        let domain = Domain::parse(&self.domain)
            .map_err(|_wrong| DbError::Corrupt("the key of a zone is no domain"))?;
        let hosting_roles = self
            .hosting_roles
            .split_whitespace()
            .map(Role::parse)
            .collect::<Result<_, _>>()
            .map_err(|_unknown| DbError::Corrupt("a zone names an unknown role"))?;
        let hosting_accounts = if self.accounts_only {
            Some(texts(
                conn,
                "SELECT u.login FROM zone_hosters h JOIN users u ON u.id = h.user_id
                 WHERE h.zone_id = ?1",
                self.id,
            )?)
        } else {
            None
        };
        let zone = Zone {
            hosting_roles,
            hosting_accounts,
            reserved_names: texts(
                conn,
                "SELECT name FROM zone_reserved_names WHERE zone_id = ?1",
                self.id,
            )?,
            ..self.zone
        }
        .canonical();
        let body = canonical(&zone);
        Ok(StoredZone {
            stored: Stored {
                id: self.id,
                etag: etag_for(ZONE_KIND, domain.as_str(), &body),
                body,
                created_at: self.created_at,
                updated_at: self.updated_at,
                managed: self.managed,
            },
            domain,
            zone,
        })
    }
}

pub(crate) fn read_zone(conn: &Connection, domain: &Domain) -> Result<Option<StoredZone>, DbError> {
    conn.query_row(
        &format!("{SELECT_ZONE} WHERE dns_name = ?1"),
        [domain.as_str()],
        raw,
    )
    .optional()?
    .map(|zone| zone.into_zone(conn))
    .transpose()
}

/// Every zone, by domain.
pub(crate) fn read_zones(conn: &Connection) -> Result<Vec<StoredZone>, DbError> {
    let mut statement = conn.prepare(&format!("{SELECT_ZONE} ORDER BY dns_name"))?;
    let rows: Vec<RawZone> = statement.query_map([], raw)?.collect::<Result<_, _>>()?;
    rows.into_iter().map(|zone| zone.into_zone(conn)).collect()
}

/// The same without the zones that this build cannot read, whose ids are the second part: one of them must not stop the others.
pub(crate) fn read_readable_zones(
    conn: &Connection,
) -> Result<(Vec<StoredZone>, Vec<i64>), DbError> {
    let mut statement = conn.prepare(&format!("{SELECT_ZONE} ORDER BY dns_name"))?;
    let rows: Vec<RawZone> = statement.query_map([], raw)?.collect::<Result<_, _>>()?;
    let (mut zones, mut unreadable) = (Vec::new(), Vec::new());
    for row in rows {
        let id = row.id;
        match row.into_zone(conn) {
            Ok(zone) => zones.push(zone),
            Err(DbError::Corrupt(_what)) => unreadable.push(id),
            Err(error) => return Err(error),
        }
    }
    Ok((zones, unreadable))
}

/// The site bases of all zones.
pub(crate) fn site_bases(conn: &Connection) -> Result<Vec<String>, DbError> {
    let mut statement = conn.prepare("SELECT site_base FROM zones ORDER BY site_base")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The domains of the zones whose allow-list has the account.
pub(crate) fn zones_naming(conn: &Connection, user_id: i64) -> Result<Vec<String>, DbError> {
    texts(
        conn,
        "SELECT z.dns_name FROM zones z JOIN zone_hosters h ON h.zone_id = z.id
         WHERE h.user_id = ?1 ORDER BY z.dns_name",
        user_id,
    )
}

/// The ids of the accounts with these login names, or the names nobody has.
fn accounts(
    conn: &Connection,
    logins: &[String],
) -> Result<Result<Vec<i64>, Vec<String>>, DbError> {
    let mut statement = conn.prepare("SELECT id FROM users WHERE login = ?1")?;
    let (mut ids, mut unknown) = (Vec::new(), Vec::new());
    for login in logins {
        match statement.query_row([login], |row| row.get(0)).optional()? {
            Some(id) => ids.push(id),
            None => unknown.push(login.clone()),
        }
    }
    Ok(if unknown.is_empty() {
        Ok(ids)
    } else {
        Err(unknown)
    })
}

/// The sites that the new settings of a zone would strand.
fn stranded(
    conn: &Connection,
    old: Option<&StoredZone>,
    zone: &Zone,
    base: &str,
) -> Result<Option<StrandedSites>, DbError> {
    let mut found = StrandedSites::default();
    let moved = old.is_none_or(|old| old.site_base() != base);
    if let Some(old) = old {
        if moved {
            found.add(conn, Stranding::SubLevel, "z.id = ?1", [old.stored.id])?;
        }
        if !zone.public_sites {
            found.add(
                conn,
                Stranding::PublicSites,
                "z.id = ?1 AND s.visibility = 'public'",
                [old.stored.id],
            )?;
        }
        let names = ReservedNames {
            names: zone.reserved_names.clone(),
        };
        add_named(conn, &mut found, &names, Some(old.stored.id))?;
    }
    if moved {
        add_towards(conn, &mut found, Stranding::NestedZone, base)?;
    }
    Ok(found.found())
}

/// Writes the row and the lists of a zone.
fn write(
    tx: &Transaction<'_>,
    domain: &Domain,
    zone: &Zone,
    hosters: &[i64],
    managed: bool,
    now: i64,
) -> Result<(), DbError> {
    let roles: Vec<&str> = zone
        .hosting_roles
        .iter()
        .map(|role| role.as_str())
        .collect();
    let id: i64 = tx.query_row(
        "INSERT INTO zones (dns_name, sub_level, enabled, hosting_roles, accounts_only,
                            anonymous_hosting, public_sites, interstitial, dns_provider, managed,
                            created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)
         ON CONFLICT (dns_name) DO UPDATE SET
             sub_level = excluded.sub_level, enabled = excluded.enabled,
             hosting_roles = excluded.hosting_roles, accounts_only = excluded.accounts_only,
             anonymous_hosting = excluded.anonymous_hosting, public_sites = excluded.public_sites,
             interstitial = excluded.interstitial, dns_provider = excluded.dns_provider,
             managed = excluded.managed, updated_at = excluded.updated_at
         RETURNING id",
        params![
            domain.as_str(),
            zone.sub_level,
            zone.enabled,
            roles.join(" "),
            zone.hosting_accounts.is_some(),
            zone.anonymous_hosting,
            zone.public_sites,
            zone.interstitial,
            zone.dns_provider,
            managed,
            now
        ],
        |row| row.get(0),
    )?;
    let _rows = tx.execute("DELETE FROM zone_hosters WHERE zone_id = ?1", [id])?;
    let _rows = tx.execute("DELETE FROM zone_reserved_names WHERE zone_id = ?1", [id])?;
    for user_id in hosters {
        let _rows = tx.execute(
            "INSERT INTO zone_hosters (zone_id, user_id) VALUES (?1, ?2)",
            [id, *user_id],
        )?;
    }
    for name in &zone.reserved_names {
        let _rows = tx.execute(
            "INSERT INTO zone_reserved_names (zone_id, name) VALUES (?1, ?2)",
            params![id, name],
        )?;
    }
    Ok(())
}

impl Database {
    /// One zone.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn zone(&self, domain: &Domain) -> Result<Option<StoredZone>, DbError> {
        read_zone(&*self.lock()?, domain)
    }

    /// Every zone, by domain.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn zones(&self) -> Result<Vec<StoredZone>, DbError> {
        read_zones(&*self.lock()?)
    }

    /// Creates a zone or replaces its settings, idempotently. `managed` sets or clears the mark "managed
    /// as code"; `None` leaves it. The settings have passed the rules of [`Zone`].
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn put_zone(
        &self,
        domain: &Domain,
        zone: &Zone,
        managed: Option<bool>,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<ZoneWrite, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let old = read_zone(&tx, domain)?;
        let previous = old.as_ref().map(|old| old.stored.clone());
        if !preconditions.allow(previous.as_ref().and_then(Stored::entity_tag).as_ref()) {
            return Ok(ZoneWrite::PreconditionFailed);
        }
        let zone = zone.clone().canonical();
        let base = site_base(domain, zone.sub_level.as_deref());
        let taken: Option<String> = tx
            .query_row(
                "SELECT dns_name FROM zones WHERE site_base = ?1 AND dns_name <> ?2",
                params![base, domain.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(other) = taken {
            return Ok(ZoneWrite::BaseTaken(other));
        }
        let hosters = match accounts(&tx, zone.hosting_accounts.as_deref().unwrap_or_default())? {
            Ok(ids) => ids,
            Err(unknown) => return Ok(ZoneWrite::UnknownAccounts(unknown)),
        };
        if let Some(stranded) = stranded(&tx, old.as_ref(), &zone, &base)? {
            return Ok(ZoneWrite::Stranded(stranded));
        }
        let was_managed = previous.as_ref().is_some_and(|old| old.managed);
        let managed = managed.unwrap_or(was_managed);
        let same_document = previous
            .as_ref()
            .is_some_and(|old| old.body == canonical(&zone));
        let change = match &previous {
            None => Change::Created,
            Some(_) if same_document && managed == was_managed => Change::Unchanged,
            Some(_) => Change::Updated,
        };
        let mut hosting = HostingMoves::default();
        if change != Change::Unchanged {
            write(&tx, domain, &zone, &hosters, managed, ctx.now)?;
            // Whoever may host now may have been unable to extend a site before.
            let who = |zone: &Zone| {
                (
                    zone.enabled,
                    zone.hosting_roles.clone(),
                    zone.hosting_accounts.clone(),
                )
            };
            if let Some(old) = &old
                && zone.enabled
                && who(&zone) != who(&old.zone)
            {
                restart_grace_of_zone(&tx, old.stored.id)?;
            }
            if let Some(old) = &old {
                hosting = sync(&tx, Scope::Zone(old.stored.id), Some(LossCause::Zone), ctx)?;
            }
        }
        // Only the mark changed: its own row says so.
        if !same_document {
            audit(&tx, ctx, change.as_str(), ZONE_KIND, domain.as_str())?;
        }
        audit_managed(&tx, ctx, was_managed, managed, (ZONE_KIND, domain.as_str()))?;
        let current = read_zone(&tx, domain)?
            .ok_or(DbError::Corrupt("a zone is gone right after its write"))?
            .stored;
        finish(tx, ctx.dry_run)?;
        answers_for_routes(ctx);
        Ok(ZoneWrite::Written(Box::new(Written {
            change,
            previous,
            current,
            effects: Vec::new(),
            secrets: Vec::new(),
            repaired: false,
            lost_logins: None,
            factor_demand: None,
            hosting: Some(Box::new(hosting)),
        })))
    }

    /// Deletes a zone without sites. Names that are held for their last owner stay held.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn delete_zone(
        &self,
        domain: &Domain,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<ZoneDelete, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(StoredZone { stored, .. }) = read_zone(&tx, domain)? else {
            answers_for_routes(ctx);
            return Ok(ZoneDelete::NotFound);
        };
        if !preconditions.allow(stored.entity_tag().as_ref()) {
            return Ok(ZoneDelete::PreconditionFailed);
        }
        let mut found = StrandedSites::default();
        found.add(&tx, Stranding::ZoneDeleted, "z.id = ?1", [stored.id])?;
        if let Some(stranded) = found.found() {
            return Ok(ZoneDelete::Stranded(stranded));
        }
        let _rows = tx.execute("DELETE FROM zones WHERE id = ?1", [stored.id])?;
        let key = domain.as_str();
        audit(&tx, ctx, Change::Deleted.as_str(), ZONE_KIND, key)?;
        audit_managed(&tx, ctx, stored.managed, false, (ZONE_KIND, key))?;
        finish(tx, ctx.dry_run)?;
        answers_for_routes(ctx);
        Ok(ZoneDelete::Deleted(Box::new(stored)))
    }
}

#[cfg(test)]
#[path = "zones_tests.rs"]
mod tests;
