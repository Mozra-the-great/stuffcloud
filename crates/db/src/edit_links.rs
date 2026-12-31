//! The edit links of texts (#51, ADR 0069): whoever has the link may change the text of one site.
//!
//! - **A text has one or none.** With none only its owner changes it. A new link ends the one before, and withdrawing it ends it.
//! - **The database has the hash of the secret**, as of every other token, and when the link was made.
//! - **A link opens a text only while the web server serves it** ([`Database::find_edit_link`]): not one that is over or offline, whose zone is
//!   switched off, or whose account is disabled. Nothing is written for that, so the link works again when the text is back.
//! - **It is looked at again inside every write** of the request that came with it ([`crate::caller`]), so none begins once the answer to
//!   the withdrawal is out. A text whose publish had begun by then still appears: the app finishes every publish by itself (ADR 0049).

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use stuffcloud_core::site_state::Refusal;

use crate::site_life::{SiteStep, close};
use crate::sites::{SITE_KIND, Site, SiteTarget, Whose, find};
use crate::store::{Change, WriteContext, audit};
use crate::{Database, DbError, TokenHash};

/// Audit action: a text got an edit link, the first one or another.
pub const EDIT_LINK_SET: &str = "site.edit_link_set";
/// Audit action: the edit link of a text was withdrawn.
pub const EDIT_LINK_REMOVED: &str = "site.edit_link_removed";

/// The edit link that sends a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActingLink {
    /// The site it is for.
    pub site: i64,
    /// SHA-256 of the secret that the request presented ([`crate::token_hash`]).
    pub token_hash: TokenHash,
}

/// What a link opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditLink {
    /// The site.
    pub site: i64,
    /// The account it belongs to, whose limits and rights count for the text; `None`: a site of nobody.
    pub owner_id: Option<i64>,
}

/// The audit actor of what a link does. It says which text, and nothing about the secret or who has it.
#[must_use]
pub fn edit_link_actor(site: i64) -> String {
    format!("{SITE_KIND}:{site}/edit-link")
}

/// The text that the link with this hash opens at `now`. The conditions are those under which the site is served
/// ([`crate::routes`]), and its end counts from the moment on, before anybody has noted that it is over.
fn open_link(
    conn: &Connection,
    token_hash: &TokenHash,
    now: i64,
) -> Result<Option<EditLink>, DbError> {
    Ok(conn
        .query_row(
            "SELECT s.id, s.owner_id
             FROM site_edit_links l JOIN sites s ON s.id = l.site_id JOIN zones z ON z.id = s.zone_id
                  JOIN site_texts t ON t.site_id = s.id
             WHERE l.token_hash = ?1 AND s.state = 'published' AND (s.expires_at IS NULL OR s.expires_at > ?2)
               AND z.enabled = 1 AND (s.visibility = 'internal' OR z.public_sites = 1)
               AND NOT EXISTS (SELECT 1 FROM users u WHERE u.id = s.owner_id AND u.disabled_at IS NOT NULL)
               AND NOT EXISTS (SELECT 1 FROM hosting_periods h
                               WHERE h.site_id = s.id AND (h.over_after IS NOT NULL OR h.ends_at <= ?2))
               AND NOT EXISTS (SELECT 1 FROM site_blocks b WHERE b.site_id = s.id)",
            params![&token_hash[..], now],
            |row| {
                Ok(EditLink {
                    site: row.get(0)?,
                    owner_id: row.get(1)?,
                })
            },
        )
        .optional()?)
}

/// Whether the link of a request still opens its text.
pub(crate) fn still_opens(conn: &Connection, link: &ActingLink, now: i64) -> Result<bool, DbError> {
    Ok(open_link(conn, &link.token_hash, now)?.is_some_and(|open| open.site == link.site))
}

impl Database {
    /// What the link with this hash opens at `now`; `None`: there is no such link, or its text is not served. Nobody is told which.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn find_edit_link(
        &self,
        token_hash: &TokenHash,
        now: i64,
    ) -> Result<Option<EditLink>, DbError> {
        open_link(&*self.lock()?, token_hash, now)
    }

    /// Gives a text of `whose` an edit link with this hash, instead of the one it may have. A site without an account has none: one secret is enough
    /// (ADR 0085), and whoever is on the host cannot make a second one either.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn set_edit_link<'t>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        token_hash: &TokenHash,
        whose: Whose,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, &target.into(), whose)? {
            Ok(site) if site.owner_id.is_none() => {
                return Ok(SiteStep::Refused(Refusal::HasKey));
            }
            Ok(site) => match &site.text {
                None => return Ok(SiteStep::Refused(Refusal::NoText)),
                Some(text) if text.once.is_some() => {
                    return Ok(SiteStep::Refused(Refusal::ReadOnce));
                }
                Some(_text) => site,
            },
            Err(refused) => return Ok(refused),
        };
        let _rows = tx.execute(
            "INSERT INTO site_edit_links (site_id, token_hash, created_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (site_id) DO UPDATE SET token_hash = excluded.token_hash, created_at = excluded.created_at",
            params![site.id, &token_hash[..], ctx.now],
        )?;
        let site = moved(&tx, site, Some(ctx.now), ctx.now)?;
        audit(&tx, ctx, EDIT_LINK_SET, SITE_KIND, &site.id.to_string())?;
        close(tx, SiteStep::Done(Change::Updated, Box::new(site)), ctx)
    }

    /// Withdraws the edit link of a site of `whose`: from the answer on it takes no change any more. A version that is being published at
    /// that moment goes on, and the site that is returned has it.
    ///
    /// # Errors
    ///
    /// As [`Database::set_edit_link`].
    pub fn remove_edit_link<'t>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        whose: Whose,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, &target.into(), whose)? {
            Ok(site) => site,
            Err(refused) => return Ok(refused),
        };
        let rows = tx.execute("DELETE FROM site_edit_links WHERE site_id = ?1", [site.id])?;
        if rows == 0 {
            return Ok(SiteStep::Done(Change::Unchanged, Box::new(site)));
        }
        let site = moved(&tx, site, None, ctx.now)?;
        audit(&tx, ctx, EDIT_LINK_REMOVED, SITE_KIND, &site.id.to_string())?;
        close(tx, SiteStep::Done(Change::Updated, Box::new(site)), ctx)
    }
}

/// Ends the edit links of all texts of an account; returns how many. Each is written down like one that is withdrawn. The links to texts of the service
/// accounts are not among them: those belong to accounts of their own.
pub(crate) fn end_account_links(
    tx: &Transaction<'_>,
    user_id: i64,
    actor: Option<&str>,
    now: i64,
) -> Result<usize, DbError> {
    let sites: Vec<i64> = {
        let mut statement = tx.prepare(
            "SELECT s.id FROM site_edit_links l JOIN sites s ON s.id = l.site_id WHERE s.owner_id = ?1 ORDER BY s.id",
        )?;
        let rows = statement.query_map([user_id], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    let ctx = WriteContext {
        now,
        actor: actor.map(str::to_owned),
        dry_run: false,
    };
    for site in &sites {
        let _link = tx.execute("DELETE FROM site_edit_links WHERE site_id = ?1", [site])?;
        touch(tx, *site, now)?;
        audit(tx, &ctx, EDIT_LINK_REMOVED, SITE_KIND, &site.to_string())?;
    }
    Ok(sites.len())
}

/// Ends the edit link of a site whose content becomes another one, if it has one.
pub(crate) fn end_link(tx: &Transaction<'_>, site: i64, ctx: &WriteContext) -> Result<(), DbError> {
    let links = tx.execute("DELETE FROM site_edit_links WHERE site_id = ?1", [site])?;
    if links > 0 {
        audit(tx, ctx, EDIT_LINK_REMOVED, SITE_KIND, &site.to_string())?;
    }
    Ok(())
}

/// The site has changed, so its entity tag is another one.
fn touch(conn: &Transaction<'_>, site: i64, now: i64) -> Result<(), DbError> {
    let _rows = conn.execute(
        "UPDATE sites SET updated_at = ?2 WHERE id = ?1",
        params![site, now],
    )?;
    Ok(())
}

/// Notes the change at the site, so its entity tag is another one.
fn moved(
    conn: &Transaction<'_>,
    site: Site,
    edit_link_at: Option<i64>,
    now: i64,
) -> Result<Site, DbError> {
    touch(conn, site.id, now)?;
    Ok(Site {
        edit_link_at,
        updated_at: now,
        ..site
    })
}

#[cfg(test)]
#[path = "edit_links_tests.rs"]
mod tests;
