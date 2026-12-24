//! What the web server has to serve (ADR 0049, ADR 0050): the route files that should be there, made from the zones
//! and sites, and whether a write may have changed them.
//!
//! The hooks of the connection notice the writes, so no write that is added later can forget to say so.

use std::cell::Cell;
use std::collections::BTreeSet;

use rusqlite::Connection;
use rusqlite::hooks::Action;
use stuffcloud_core::Subdomain;
use stuffcloud_core::hosting::{SiteClass, Visibility};
use stuffcloud_core::site_route::{NO_INTERSTITIAL, Routes, SiteKind, is_site_base};

use crate::{Database, DbError, WriteContext};

thread_local! {
    /// The open transaction of this thread wrote to `zones` or `sites`.
    static WRITTEN: Cell<bool> = const { Cell::new(false) };
    /// How many such transactions of this thread were committed.
    static COMMITTED: Cell<u64> = const { Cell::new(0) };
    /// How many answers of this thread said how a zone or a site is now.
    static ANSWERED: Cell<u64> = const { Cell::new(0) };
}

/// What this thread did to the zones and the sites so far. Whoever compares it before and after a piece of work knows
/// whether the routes have to follow, and whether the answer promises something about them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Served {
    /// Committed transactions that wrote to the zones or the sites, or changed an account that has sites.
    pub writes: u64,
    /// Answers that a zone or a site is now as it was asked for, or gone, also when it was so before and nothing was
    /// written. A client takes such an answer as "done", so none of them may be given while a site stays (ADR 0050).
    /// A new site is none: it takes nothing away.
    pub answers: u64,
}

/// See [`Served`].
#[must_use]
pub fn served() -> Served {
    Served {
        writes: COMMITTED.get(),
        answers: ANSWERED.get(),
    }
}

/// Notes an answer that counts as one of [`Served::answers`]; a dry run promises nothing. The hooks cannot see it: a
/// write that is sent again changes nothing.
pub(crate) fn answers_for_routes(ctx: &WriteContext) {
    if !ctx.dry_run {
        ANSWERED.set(ANSWERED.get().wrapping_add(1));
    }
}

/// Notes a committed change of an account that decides about its sites, and the answer to it. The hooks do not count
/// it: they watch the zones and the sites, and accounts are written at every turn for other reasons.
pub(crate) fn account_moved_sites(ctx: &WriteContext) {
    if !ctx.dry_run {
        COMMITTED.set(COMMITTED.get().wrapping_add(1));
    }
    answers_for_routes(ctx);
}

/// Counts the writes of `conn`. SQLite calls the hooks on the thread that runs the statement.
pub(crate) fn watch(conn: &mut Connection) -> Result<(), DbError> {
    conn.update_hook(Some(
        |_action: Action, _database: &str, table: &str, _row| {
            if matches!(table, "zones" | "sites") {
                WRITTEN.set(true);
            }
        },
    ))?;
    conn.commit_hook(Some(|| {
        if WRITTEN.take() {
            COMMITTED.set(COMMITTED.get().wrapping_add(1));
        }
        // `true` would turn the commit into a rollback.
        false
    }))?;
    conn.rollback_hook(Some(|| WRITTEN.set(false)))?;
    Ok(())
}

/// A site of a zone that is switched on, or a zone without one.
struct Row {
    site_base: String,
    interstitial: bool,
    public_sites: bool,
    /// Name, visibility and whether an account owns it.
    site: Option<(String, String, bool)>,
}

/// The route file of a site. A row that this build cannot read has none: what it means is not known, so it is not
/// served.
fn file_of(name: &str, visibility: &str, owned: bool, public_sites: bool) -> Option<String> {
    let name = Subdomain::parse(name).ok()?;
    let visibility = Visibility::parse(visibility).ok()?;
    if visibility == Visibility::Public && !public_sites {
        return None;
    }
    let class = if owned {
        SiteClass::Account
    } else {
        SiteClass::Anonymous
    };
    // No site has a password yet (#50).
    Some(SiteKind::new(visibility, class, false)?.file_name(&name))
}

/// The one statement that says which sites are served: `?1` limits it to the sites of an account. A zone that is
/// switched off has none, and a disabled account neither ([ADR 0050], decision 11). Nothing is written to a site for
/// that, so it is as before once the account is enabled. **Only a published site has a file** ([ADR 0056]): the files of
/// one in any other state may lie in their place. What else keeps a site offline (a block, #55) is one more condition here.
///
/// [ADR 0056]: https://github.com/Mozra-the-great/stuffcloud/blob/main/docs/adr/0056-the-life-of-a-site.md
/// [ADR 0050]: https://github.com/Mozra-the-great/stuffcloud/blob/main/docs/adr/0050-routes-follow-the-database.md
const SERVED: &str = "SELECT zones.site_base, zones.interstitial, zones.public_sites,
            sites.name, sites.visibility, sites.owner_id IS NOT NULL
     FROM zones LEFT JOIN sites ON sites.zone_id = zones.id AND sites.state = 'published'
          AND NOT EXISTS (
              SELECT 1 FROM users WHERE users.id = sites.owner_id AND users.disabled_at IS NOT NULL)
     WHERE zones.enabled = 1 AND (?1 IS NULL OR sites.owner_id = ?1)";

fn row_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let name: Option<String> = row.get(3)?;
    Ok(Row {
        site_base: row.get(0)?,
        interstitial: row.get(1)?,
        public_sites: row.get(2)?,
        site: match name {
            Some(name) => Some((name, row.get(4)?, row.get(5)?)),
            None => None,
        },
    })
}

/// How many sites of an account are served.
pub(crate) fn served_sites(conn: &Connection, owner_id: i64) -> Result<u64, DbError> {
    let mut statement = conn.prepare(SERVED)?;
    let mut count: u64 = 0;
    for row in statement.query_map([owner_id], row_of)? {
        let row = row?;
        let file = row.site.and_then(|(name, visibility, owned)| {
            file_of(&name, &visibility, owned, row.public_sites)
        });
        count = count.saturating_add(u64::from(file.is_some()));
    }
    Ok(count)
}

/// Whether an account has sites, served or not.
pub(crate) fn owns_sites(conn: &Connection, owner_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sites WHERE owner_id = ?1)",
        [owner_id],
        |row| row.get(0),
    )?)
}

impl Database {
    /// The route files that should be there, as of now.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn routes(&self) -> Result<Routes, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(SERVED)?;
        let rows = statement.query_map([None::<i64>], row_of)?;
        let mut routes = Routes::new();
        for row in rows {
            let row = row?;
            let marker = (!row.interstitial).then(|| NO_INTERSTITIAL.to_owned());
            let mut files: BTreeSet<String> = marker.into_iter().collect();
            if let Some((name, visibility, owned)) = row.site {
                files.extend(file_of(&name, &visibility, owned, row.public_sites));
            }
            // The name becomes a part of a path.
            if !files.is_empty() && is_site_base(&row.site_base) {
                routes.entry(row.site_base).or_default().extend(files);
            }
        }
        Ok(routes)
    }
}

#[cfg(test)]
#[path = "routes_tests.rs"]
mod tests;
