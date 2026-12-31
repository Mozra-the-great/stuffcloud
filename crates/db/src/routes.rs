//! What the web server has to serve (ADR 0049, ADR 0050): the route files that should be there, made from the zones
//! and sites, and whether a write may have changed them.
//!
//! The hooks of the connection notice the writes, so no write that is added later can forget to say so.
//!
//! A site without an account is served only while its zone allows such sites (ADR 0083): the switch is what an admin has against all of them at
//! once. Nothing is written for that, so they are back when it is switched on again.
//!
//! The same read says which of them have a password, or are a text that can be read once ([`Serving`], ADR 0063): what `edge` is told and what the web server is
//! told can never come from two states of the database.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use rusqlite::hooks::Action;
use rusqlite::{Connection, params};
use stuffcloud_core::Subdomain;
use stuffcloud_core::hosting::{SiteClass, Visibility};
use stuffcloud_core::read_once::ReadId;
use stuffcloud_core::site_route::{Guard, NO_INTERSTITIAL, Routes, SiteKind, is_site_base};
use stuffcloud_core::text_settings::TextSettings;
use stuffcloud_core::zone::site_address;

use crate::site_passwords::{GuardedSite, GuardedText, SitePassword, password_of};
use crate::site_texts::pictures_allowed;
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

/// Notes a committed change that decides about sites without a write to them, and the answer to it: one of an account that has
/// some, of the keys of `edge`, or of the settings group `texts`. The hooks do not count it: they watch the zones, the sites, the days that sites stay online without a right and the blocks, and accounts are written at
/// every turn for other reasons.
pub(crate) fn moved_sites(ctx: &WriteContext) {
    if !ctx.dry_run {
        COMMITTED.set(COMMITTED.get().wrapping_add(1));
    }
    answers_for_routes(ctx);
}

/// Notes that a resource is now as it was asked for, `written` just now or before, if it decides about sites: with the settings group
/// `texts` an admin forbids pictures, and the web server has to stop loading them.
pub(crate) fn moves_routes(resource: (&str, &str), written: bool, ctx: &WriteContext) {
    if resource != ("settings", TextSettings::GROUP) {
        return;
    }
    if written {
        moved_sites(ctx);
    } else {
        answers_for_routes(ctx);
    }
}

/// Counts the writes of `conn`. SQLite calls the hooks on the thread that runs the statement.
pub(crate) fn watch(conn: &mut Connection) -> Result<(), DbError> {
    conn.update_hook(Some(
        |_action: Action, _database: &str, table: &str, _row| {
            if matches!(table, "zones" | "sites" | "hosting_periods" | "site_blocks") {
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

/// What is served, and what `edge` has to know for it, from one read of the database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Serving {
    /// The route files that should be there.
    pub routes: Routes,
    /// The sites among them that ask for a password, and the texts that can be read once, by host.
    pub guarded: Vec<GuardedSite>,
}

/// A site of a zone that is switched on, or a zone without one.
struct Row {
    site_base: String,
    interstitial: bool,
    public_sites: bool,
    site: Option<SiteRow>,
}

struct SiteRow {
    name: String,
    visibility: String,
    /// Whether an account owns it.
    owned: bool,
    /// Whether it is a text, and then whether its page may load pictures.
    text: Option<bool>,
    password: Option<SitePassword>,
    /// Set for a text that can be read once.
    once: Option<OnceRow>,
}

struct OnceRow {
    id: String,
    /// Whether somebody has read it.
    read: bool,
    /// Whether nobody knows that.
    unknown: bool,
}

/// The name of a site and the kind of its route. A row that this build cannot read has none: what it means is not
/// known, so it is not served.
fn route_of(site: &SiteRow, public_sites: bool) -> Option<Route> {
    let name = Subdomain::parse(&site.name).ok()?;
    let visibility = Visibility::parse(&site.visibility).ok()?;
    if visibility == Visibility::Public && !public_sites {
        return None;
    }
    let class = match (site.owned, site.text) {
        (false, _) => SiteClass::Anonymous,
        (true, None) => SiteClass::Account,
        (true, Some(false)) => SiteClass::Text,
        (true, Some(true)) => SiteClass::PicturedText,
    };
    let once = match &site.once {
        None => None,
        Some(text) if text.read => Some(GuardedText::Read),
        Some(text) if text.unknown => Some(GuardedText::Unknown),
        Some(text) => Some(GuardedText::Unread(ReadId::parse(&text.id).ok()?)),
    };
    let guard = match (once, &site.password) {
        (Some(_), _) => Guard::Once,
        (None, Some(_)) => Guard::Edge,
        (None, None) => Guard::None,
    };
    let kind = SiteKind::new(visibility, class, guard)?;
    Some(Route { name, kind, once })
}

#[derive(Debug, PartialEq, Eq)]
struct Route {
    name: Subdomain,
    kind: SiteKind,
    once: Option<GuardedText>,
}

/// The one statement that says which sites are served: `?1` limits it to the sites of an account, and `?2` is
/// whether the admin allows pictures. A zone that is
/// switched off has none, and a disabled account neither ([ADR 0050], decision 11). Nothing is written to a site for
/// that, so it is as before once the account is enabled. The same holds for a site whose owner lost the right to host it more
/// than seven days ago ([ADR 0078]). `?3` is for the pass that could not write that: at this time a site is over by its end alone; `i64::MIN`
/// while the last pass succeeded. **Only a published site has a file** ([ADR 0056]): the files of
/// one in any other state may lie in their place. **A site that a moderator blocked is not served** ([ADR 0082]). What else keeps a site offline is one
/// more condition here.
///
/// **A text loads pictures only while the admin allows them** ([ADR 0068]), whatever is in its page. When the setting cannot be read, none does.
///
/// [ADR 0082]: https://github.com/Mozra-the-great/stuffcloud/blob/main/docs/adr/0082-reports-about-sites.md
/// [ADR 0078]: https://github.com/Mozra-the-great/stuffcloud/blob/main/docs/adr/0078-sites-without-the-right-to-host.md
/// [ADR 0068]: https://github.com/Mozra-the-great/stuffcloud/blob/main/docs/adr/0068-pictures-in-texts.md
/// [ADR 0056]: https://github.com/Mozra-the-great/stuffcloud/blob/main/docs/adr/0056-the-life-of-a-site.md
/// [ADR 0050]: https://github.com/Mozra-the-great/stuffcloud/blob/main/docs/adr/0050-routes-follow-the-database.md
const SERVED: &str = "SELECT zones.site_base, zones.interstitial, zones.public_sites,
            sites.name, sites.visibility, sites.owner_id IS NOT NULL, sites.password_hash, sites.password_version,
            CASE WHEN site_texts.site_id IS NOT NULL THEN site_texts.pictures AND ?2 END,
            site_texts.read_id, site_texts.read_at IS NOT NULL, site_texts.read_unknown
     FROM zones LEFT JOIN sites ON sites.zone_id = zones.id AND sites.state = 'published'
          AND NOT EXISTS (
              SELECT 1 FROM users WHERE users.id = sites.owner_id AND users.disabled_at IS NOT NULL)
          AND NOT EXISTS (
              SELECT 1 FROM hosting_periods h WHERE h.site_id = sites.id AND (h.over_after IS NOT NULL OR h.ends_at <= ?3))
          AND NOT EXISTS (SELECT 1 FROM site_blocks b WHERE b.site_id = sites.id)
          AND (sites.owner_id IS NOT NULL OR zones.anonymous_hosting = 1)
          LEFT JOIN site_texts ON site_texts.site_id = sites.id
     WHERE zones.enabled = 1 AND (?1 IS NULL OR sites.owner_id = ?1)";

fn row_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let name: Option<String> = row.get(3)?;
    Ok(Row {
        site_base: row.get(0)?,
        interstitial: row.get(1)?,
        public_sites: row.get(2)?,
        site: match name {
            Some(name) => Some(SiteRow {
                name,
                visibility: row.get(4)?,
                owned: row.get(5)?,
                password: password_of(row.get(6)?, row.get(7)?),
                text: row.get(8)?,
                once: match row.get(9)? {
                    Some(id) => Some(OnceRow {
                        id,
                        read: row.get(10)?,
                        unknown: row.get(11)?,
                    }),
                    None => None,
                },
            }),
            None => None,
        },
    })
}

/// How many sites of an account are served.
pub(crate) fn served_sites(conn: &Connection, owner_id: i64) -> Result<u64, DbError> {
    let mut statement = conn.prepare(SERVED)?;
    let mut count: u64 = 0;
    for row in statement.query_map(params![owner_id, pictures_allowed(conn)?, i64::MIN], row_of)? {
        let row = row?;
        let route = row.site.and_then(|site| route_of(&site, row.public_sites));
        count = count.saturating_add(u64::from(route.is_some()));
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
    /// What should be served, as of now. The only read that hands out the hash of the password of a site.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn serving(&self) -> Result<Serving, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(SERVED)?;
        let unsettled = self.unsettled_at.load(Ordering::SeqCst);
        let rows = statement.query_map(
            params![None::<i64>, pictures_allowed(&conn)?, unsettled],
            row_of,
        )?;
        let mut serving = Serving::default();
        for row in rows {
            let row = row?;
            let marker = (!row.interstitial).then(|| NO_INTERSTITIAL.to_owned());
            let mut files: BTreeSet<String> = marker.into_iter().collect();
            // The name becomes a part of a path.
            if !is_site_base(&row.site_base) {
                continue;
            }
            if let Some(site) = row.site
                && let Some(Route { name, kind, once }) = route_of(&site, row.public_sites)
            {
                files.extend([kind.file_name(&name)]);
                if kind.guard() != Guard::None {
                    serving.guarded.push(GuardedSite {
                        host: site_address(name.as_str(), &row.site_base),
                        public: kind.visibility() == Visibility::Public,
                        password: site.password,
                        once,
                    });
                }
            }
            if !files.is_empty() {
                serving
                    .routes
                    .entry(row.site_base)
                    .or_default()
                    .extend(files);
            }
        }
        serving
            .guarded
            .sort_by(|one, other| one.host.cmp(&other.host));
        Ok(serving)
    }
}

#[cfg(test)]
#[path = "routes_tests.rs"]
mod tests;
