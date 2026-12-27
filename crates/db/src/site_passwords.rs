//! The password of a site (H-04, ADR 0063), and what this database knows about the file that tells `edge` which sites
//! have one (ADR 0060).
//!
//! - **The hash leaves this crate in one place**, [`Database::serving`], for that file. A [`Site`] has only the version of its
//!   password: whoever reads sites cannot show the hash by accident.
//! - **Every new password has a new version**, also when it is the same one again, and what a visitor got in with counts for one
//!   version. So "set it again" sends everybody out.
//! - **A password makes a site harder to get at, removing one makes it easier.** Owning the site is enough for the first; for the
//!   second the owner must be allowed to host such a site there now, as for everything that opens one.
//! - **The marks** say whether the file was made from this database. They are changed only as long as they are what the writer
//!   has read, so nobody undoes a request for new keys ([`Database::replace_pass_keys`]) that came in between.

use std::fmt;

use rusqlite::{Transaction, params};
use stuffcloud_core::read_once::ReadId;
use stuffcloud_core::site_pass::{PasswordVersion, VERSION_BYTES};

use crate::routes::{answers_for_routes, moved_sites};
use crate::sites::{
    SITE_KIND, Site, SiteHost, SiteOwner, SiteTarget, Whose, answers_unless_refused, decide, find,
    zone_of,
};
use crate::store::{Change, WriteContext, audit, finish};
use crate::{Database, DbError, SiteStep};

/// Audit action: a site got a password, the first one or another.
pub const SITE_PASSWORD_SET: &str = "site.password_set";
/// Audit action: a site has no password any more.
pub const SITE_PASSWORD_REMOVED: &str = "site.password_removed";
/// Audit action: the keys that let visitors of sites with a password in are replaced.
pub const PASS_KEYS_REPLACED: &str = "pass_keys.replaced";
/// Audit kind of these keys. There is one set of them, so the key is the kind again.
pub const PASS_KEYS_KIND: &str = "pass-keys";

/// A password as it is stored.
#[derive(Clone, PartialEq, Eq)]
pub struct SitePassword {
    /// Argon2id, as a PHC string.
    pub hash: String,
    /// Random, and never used before.
    pub version: PasswordVersion,
}

/// Leaves the hash out.
impl fmt::Debug for SitePassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SitePassword").finish_non_exhaustive()
    }
}

/// A served site that is not open to everybody at once: it asks for a password, or it is a text that can be read once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardedSite {
    /// `<name>.<site base>`.
    pub host: String,
    /// Whether the internet gets it.
    pub public: bool,
    /// Its password.
    pub password: Option<SitePassword>,
    /// Which text it is that can be read once, and whether it was.
    pub once: Option<GuardedText>,
}

/// A text that can be read once, as `edge` has to know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardedText {
    /// Nobody has read it, as far as the database knows.
    Unread(ReadId),
    /// Somebody has.
    Read,
    /// Nobody knows whether somebody has, so nobody gets it until the operator says what it is.
    Unknown,
}

/// Bytes of a mark.
pub const EDGE_MARK_BYTES: usize = 16;

/// What this database knows about the file of `edge`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EdgeMarks {
    /// The mark of the last file that was written.
    pub last: Option<[u8; EDGE_MARK_BYTES]>,
    /// The mark of a file that is on its way: it may be there or not.
    pub next: Option<[u8; EDGE_MARK_BYTES]>,
}

impl EdgeMarks {
    /// Whether a file with this mark was made from this database.
    #[must_use]
    pub fn know(&self, mark: &[u8; EDGE_MARK_BYTES]) -> bool {
        self.last.as_ref() == Some(mark) || self.next.as_ref() == Some(mark)
    }
}

/// The password of a row of `sites`, from its two columns: both are there or none ([`Site::password`]).
pub(crate) fn password_of(
    hash: Option<String>,
    version: Option<[u8; VERSION_BYTES]>,
) -> Option<SitePassword> {
    hash.zip(version).map(|(hash, version)| SitePassword {
        hash,
        version: PasswordVersion(version),
    })
}

fn write_password(
    tx: &Transaction<'_>,
    site: Site,
    password: Option<&SitePassword>,
    now: i64,
) -> Result<Site, DbError> {
    let _rows = tx.execute(
        "UPDATE sites SET password_hash = ?2, password_version = ?3, updated_at = ?4 WHERE id = ?1",
        params![
            site.id,
            password.map(|password| &password.hash),
            password.map(|password| password.version.0),
            now
        ],
    )?;
    Ok(Site {
        password: password.map(|password| password.version),
        updated_at: now,
        ..site
    })
}

impl Database {
    /// Gives a site of `whose` this password, instead of the one it may have. From the answer on everybody has to
    /// know it, also those who are in.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. Every refusal is an outcome.
    pub fn set_site_password<'t>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        password: &SitePassword,
        whose: Whose,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let target = target.into();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, &target, whose)? {
            Ok(site) => site,
            Err(refused) => {
                answers_unless_refused(&refused, ctx);
                return Ok(refused);
            }
        };
        let site = write_password(&tx, site, Some(password), ctx.now)?;
        audit(&tx, ctx, SITE_PASSWORD_SET, SITE_KIND, &site.id.to_string())?;
        finish(tx, ctx.dry_run)?;
        answers_for_routes(ctx);
        Ok(SiteStep::Done(Change::Updated, Box::new(site)))
    }

    /// Takes the password of a site away: everybody who can reach it gets it. `owner` must be allowed to have such a site
    /// there now; `None` is the operator on the host, for whom any site will do.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`]. Every refusal is an outcome.
    pub fn remove_site_password<'t>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        owner: Option<&SiteOwner<'_>>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let target = target.into();
        let whose = owner.map_or(Whose::Everybody, |owner| Whose::Account(owner.user_id()));
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, &target, whose)? {
            Ok(site) => site,
            Err(refused) => {
                answers_unless_refused(&refused, ctx);
                return Ok(refused);
            }
        };
        if site.password.is_none() {
            answers_for_routes(ctx);
            return Ok(SiteStep::Done(Change::Unchanged, Box::new(site)));
        }
        if let Some(owner) = owner {
            let zone = zone_of(&tx, &site)?;
            if let Err(denial) = decide(&tx, &zone, &SiteHost::from(*owner), site.visibility)? {
                return Ok(SiteStep::Denied(denial));
            }
        }
        let site = write_password(&tx, site, None, ctx.now)?;
        audit(
            &tx,
            ctx,
            SITE_PASSWORD_REMOVED,
            SITE_KIND,
            &site.id.to_string(),
        )?;
        finish(tx, ctx.dry_run)?;
        answers_for_routes(ctx);
        Ok(SiteStep::Done(Change::Updated, Box::new(site)))
    }

    /// Asks for new keys: the file that is there counts as one of another database from now on, so whoever writes it next makes
    /// new ones, and every visitor of a site with a password has to give it again. A crash in between loses nothing.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn replace_pass_keys(&self, ctx: &WriteContext) -> Result<(), DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let _row = tx.execute("UPDATE edge_file SET last = NULL, next = NULL", [])?;
        audit(&tx, ctx, PASS_KEYS_REPLACED, PASS_KEYS_KIND, PASS_KEYS_KIND)?;
        finish(tx, ctx.dry_run)?;
        // The file has to follow before anybody is told that the old keys are over.
        moved_sites(ctx);
        Ok(())
    }

    /// The marks.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn edge_marks(&self) -> Result<EdgeMarks, DbError> {
        Ok(self
            .lock()?
            .query_row("SELECT last, next FROM edge_file", [], |row| {
                Ok(EdgeMarks {
                    last: row.get(0)?,
                    next: row.get(1)?,
                })
            })?)
    }

    /// Changes the marks from `seen` to `marks`. `false`: they are not what the caller has seen any more, and stay as
    /// they are.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn move_edge_marks(&self, seen: &EdgeMarks, marks: &EdgeMarks) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let rows = tx.execute(
            // What `EdgeOrigin` says follows. A file that is there now was not deleted.
            "UPDATE edge_file SET last = ?3, next = ?4, written = coalesce(?3, written), writing = ?4,
                    deleted = CASE WHEN ?4 IS NULL THEN 0 ELSE deleted END
             WHERE last IS ?1 AND next IS ?2",
            params![seen.last, seen.next, marks.last, marks.next],
        )?;
        tx.commit()?;
        Ok(rows == 1)
    }
}

#[cfg(test)]
#[path = "site_passwords_tests.rs"]
mod tests;
