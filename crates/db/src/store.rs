//! The resource store behind the API conventions of ADR 0010 (decision 3) and the one-time
//! bootstrap (decision 8, SPEC 10.7).
//!
//! A resource is a document (`body`, canonical JSON of its writable shape) addressed by a
//! kind and a natural key. Its strong entity tag is derived from kind, key and body, so the
//! same content always has the same tag and a dry run can tell the tag a write would give. A
//! resource with stored secrets ([`crate::secrets`]) has their versions in the tag too.
//!
//! Every write runs in one `IMMEDIATE` transaction: read the current row, evaluate the
//! preconditions, then insert, replace or delete and add an audit row. A write that would
//! not change the body changes nothing at all (no timestamp, no audit row); the stored body itself
//! is compared too, so a row that was changed outside the app is repaired. A dry run runs
//! exactly the same statements and rolls the transaction back, so it reports precisely what
//! the real write would do.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};
use stuffcloud_core::etag::{Condition, EntityTag};

use crate::hosting_periods::HostingMoves;
use crate::identities::{LostLogins, lost_logins};
use crate::migrate::hex;
use crate::required_factors::{FactorDemand, factor_demand};
use crate::routes::moves_routes;
use crate::secrets::{self, SecretEffect, SecretRefusal, SecretWrite, StoredSecret};
use crate::sites::{self, StrandedSites};
use crate::{Database, DbError};

/// `instance_state` row that records when the bootstrap ran.
const BOOTSTRAP_MARKER: &str = "bootstrapped_at";

/// Audit actor of the writes made by the bootstrap.
pub const BOOTSTRAP_ACTOR: &str = "bootstrap";

/// The `If-Match` / `If-None-Match` conditions of a write.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preconditions {
    /// `If-Match`: the write goes ahead only if the current tag matches (strongly).
    pub if_match: Option<Condition>,
    /// `If-None-Match`: the write goes ahead only if no current tag matches (weakly);
    /// `*` means "create only".
    pub if_none_match: Option<Condition>,
}

impl Preconditions {
    /// Whether a write may go ahead given the current tag (`None`: no resource).
    #[must_use]
    pub fn allow(&self, current: Option<&EntityTag>) -> bool {
        self.if_match
            .as_ref()
            .is_none_or(|condition| condition.if_match(current))
            && self
                .if_none_match
                .as_ref()
                .is_none_or(|condition| condition.if_none_match(current))
    }
}

/// Who writes, when, and whether for real.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteContext {
    /// Unix time in milliseconds.
    pub now: i64,
    /// Audit actor (`None` until accounts exist).
    pub actor: Option<String>,
    /// Validate and report only; nothing is changed.
    pub dry_run: bool,
}

/// A stored resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// Internal row id (returned in `meta`, never needed to address the resource).
    pub id: i64,
    /// Canonical JSON of the writable shape.
    pub body: String,
    /// Opaque value of the strong entity tag.
    pub etag: String,
    /// Creation time, Unix milliseconds.
    pub created_at: i64,
    /// Time of the last change, Unix milliseconds.
    pub updated_at: i64,
    /// Whether it is marked as managed as code. Not part of the entity tag, which names the document.
    pub managed: bool,
}

/// What a `put` stores.
#[derive(Debug, Clone, Copy)]
pub struct Document<'a> {
    /// Canonical JSON of the writable shape.
    pub body: &'a str,
    /// One entry for each secret field.
    pub secrets: &'a [SecretWrite],
    /// Sets or clears the mark "managed as code"; `None` leaves it as it is (off for a new resource).
    pub managed: Option<bool>,
}

impl Stored {
    /// The entity tag as a value that preconditions can be compared with.
    #[must_use]
    pub fn entity_tag(&self) -> Option<EntityTag> {
        EntityTag::strong(&self.etag).ok()
    }
}

/// What a write did (or, in a dry run, would do).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The resource did not exist and was created.
    Created,
    /// The resource existed with another body and was replaced.
    Updated,
    /// The resource existed with the same body; nothing was written.
    Unchanged,
    /// The resource was deleted.
    Deleted,
}

/// Audit action of an update that replaced a row which something else than the app had changed.
pub const REPAIRED: &str = "repaired";

impl Change {
    /// The name used in API responses and audit rows.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
            Self::Unchanged => "unchanged",
            Self::Deleted => "deleted",
        }
    }
}

/// Result of a successful `put`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// What happened.
    pub change: Change,
    /// The resource before the write.
    pub previous: Option<Stored>,
    /// The resource after the write.
    pub current: Stored,
    /// What happened to its secret fields.
    pub effects: Vec<SecretEffect>,
    /// Its stored secrets after the write.
    pub secrets: Vec<StoredSecret>,
    /// Whether the row before was not as the app had left it (its tag did not fit its body), and was
    /// replaced. Its audit row is [`REPAIRED`].
    pub repaired: bool,
    /// The accounts that can no longer log in through the provider (settings group `oidc` only).
    pub lost_logins: Option<LostLogins>,
    /// How many accounts the settings ask a second factor of (settings group `second-factor` only).
    pub factor_demand: Option<FactorDemand>,
    /// What it means for the published sites (zones only).
    pub hosting: Option<Box<HostingMoves>>,
}

/// Result of [`Database::put`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PutOutcome {
    /// The write went ahead (or would have, in a dry run).
    Written(Written),
    /// A precondition failed; nothing was written.
    PreconditionFailed {
        /// The resource as it is.
        current: Option<Stored>,
    },
    /// A stored secret cannot be kept; nothing was written.
    SecretRefused(SecretRefusal),
    /// Sites already have names that the group `reserved-names` would reserve; nothing was written.
    Stranded(StrandedSites),
    /// The group `second-factor` would ask a second factor of whoever writes it, and that person has none;
    /// nothing was written.
    OwnFactorMissing,
}

/// Result of [`Database::delete`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteOutcome {
    /// The resource was deleted (or would have been, in a dry run).
    Deleted {
        /// The resource before the delete.
        previous: Stored,
        /// As in [`Written::lost_logins`].
        lost_logins: Option<LostLogins>,
    },
    /// There is no such resource.
    NotFound,
    /// A precondition failed; nothing was deleted.
    PreconditionFailed {
        /// The resource as it is.
        current: Stored,
    },
}

/// One row of the audit log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    /// Row id, increasing.
    pub id: i64,
    /// Unix milliseconds.
    pub at: i64,
    /// Who acted (`None` until accounts exist).
    pub actor: Option<String>,
    /// `created`, `updated`, `repaired`, `deleted` or `bootstrap` for resources; `session.*` and
    /// `user.*` for security events ([`crate::auth`]).
    pub action: String,
    /// Resource kind.
    pub kind: String,
    /// Resource key (for security events: the internal id of the session or account).
    pub key: String,
    /// `resource` (a change of a resource) or `security` (an auth event).
    pub category: String,
    /// The value before a change of the role or the state of an account ([`crate::auth`]).
    pub before: Option<String>,
    /// The value after it.
    pub after: Option<String>,
}

/// Result of [`Database::bootstrap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootstrapOutcome {
    /// This was the first start with an empty database; the writes were applied.
    Applied {
        /// One change per write, in order.
        changes: Vec<Change>,
    },
    /// The bootstrap already ran at this time (Unix milliseconds); nothing was applied.
    AlreadyDone {
        /// When it ran.
        at: i64,
    },
    /// The database already held data without a bootstrap record (created by another
    /// path); nothing was applied, the bootstrap is now recorded as done.
    NotEmpty,
}

/// The opaque value of the strong entity tag of a resource: the first 128 bits of
/// SHA-256 over kind, key and body, in hex.
#[must_use]
pub fn etag_for(kind: &str, key: &str, body: &str) -> String {
    let mut hasher = Sha256::new();
    for part in [kind, key, body] {
        hasher.update(part.len().to_le_bytes());
        hasher.update(part.as_bytes());
    }
    let digest = hasher.finalize();
    hex(digest.get(..16).unwrap_or_default())
}

pub(crate) fn read(conn: &Connection, kind: &str, key: &str) -> Result<Option<Stored>, DbError> {
    Ok(conn
        .query_row(
            "SELECT id, body, etag, created_at, updated_at, managed FROM resources WHERE kind = ?1 AND key = ?2",
            params![kind, key],
            |row| {
                Ok(Stored {
                    id: row.get(0)?,
                    body: row.get(1)?,
                    etag: row.get(2)?,
                    created_at: row.get(3)?,
                    updated_at: row.get(4)?,
                    managed: row.get(5)?,
                })
            },
        )
        .optional()?)
}

pub(crate) fn audit(
    tx: &Transaction<'_>,
    ctx: &WriteContext,
    action: &str,
    kind: &str,
    key: &str,
) -> Result<(), DbError> {
    let _rows = tx.execute(
        "INSERT INTO audit_log (at, actor, action, kind, key) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![ctx.now, ctx.actor, action, kind, key],
    )?;
    Ok(())
}

/// Audits a change of the mark "managed as code" of a resource; nothing for no change.
pub(crate) fn audit_managed(
    tx: &Transaction<'_>,
    ctx: &WriteContext,
    was: bool,
    is: bool,
    resource: (&str, &str),
) -> Result<(), DbError> {
    let action = match (was, is) {
        (false, true) => "managed.set",
        (true, false) => "managed.cleared",
        _ => return Ok(()),
    };
    audit(tx, ctx, action, resource.0, resource.1)
}

/// The write part of `put`, inside a transaction the caller owns.
pub(crate) fn put_in(
    tx: &Transaction<'_>,
    kind: &str,
    key: &str,
    document: &Document<'_>,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<PutOutcome, DbError> {
    let Document { body, secrets, .. } = *document;
    let previous = read(tx, kind, key)?;
    let current_tag = previous.as_ref().and_then(Stored::entity_tag);
    if !preconditions.allow(current_tag.as_ref()) {
        return Ok(PutOutcome::PreconditionFailed { current: previous });
    }
    if let Some(stranded) = sites::stranded_by_group(tx, kind, key, body)? {
        return Ok(PutOutcome::Stranded(stranded));
    }
    let before = previous.as_ref().map(|old| old.body.as_str());
    let stored = secrets::of_resource(tx, kind, key, before.unwrap_or_default())?;
    if let Some(refusal) = secrets::refusal(&stored, before, body, secrets) {
        return Ok(PutOutcome::SecretRefused(refusal));
    }
    // The tag covers the body and the version of every secret, and the app never writes one without the
    // other: a body that does not fit its tag was put there by somebody else (#383, #395).
    let foreign = previous
        .as_ref()
        .is_some_and(|old| old.etag != etag_for(kind, key, &secrets::tagged(&old.body, &stored)));
    let effects = secrets::apply(tx, kind, key, secrets, ctx)?;
    let stored = secrets::of_resource(tx, kind, key, body)?;
    let etag = etag_for(kind, key, &secrets::tagged(body, &stored));
    let was_managed = previous.as_ref().is_some_and(|old| old.managed);
    let managed = document.managed.unwrap_or(was_managed);
    let (change, current) = match &previous {
        // Another body under the same tag is replaced, not taken for the same document.
        Some(old) if old.etag == etag && old.body == body && old.managed == managed => {
            (Change::Unchanged, old.clone())
        }
        Some(old) => {
            let _rows = tx.execute(
                "UPDATE resources SET body = ?1, etag = ?2, updated_at = ?3, managed = ?4 WHERE id = ?5",
                params![body, etag, ctx.now, managed, old.id],
            )?;
            let action = if foreign {
                REPAIRED
            } else {
                Change::Updated.as_str()
            };
            // Only the mark changed: its own row below says so.
            if old.etag != etag || old.body != body {
                audit(tx, ctx, action, kind, key)?;
            }
            (
                Change::Updated,
                Stored {
                    body: body.to_owned(),
                    etag,
                    updated_at: ctx.now,
                    managed,
                    ..old.clone()
                },
            )
        }
        None => {
            let _rows = tx.execute(
                "INSERT INTO resources (kind, key, body, etag, created_at, updated_at, managed)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
                params![kind, key, body, etag, ctx.now, managed],
            )?;
            let id = tx.last_insert_rowid();
            audit(tx, ctx, Change::Created.as_str(), kind, key)?;
            (
                Change::Created,
                Stored {
                    id,
                    body: body.to_owned(),
                    etag,
                    created_at: ctx.now,
                    updated_at: ctx.now,
                    managed,
                },
            )
        }
    };
    audit_managed(tx, ctx, was_managed, managed, (kind, key))?;
    Ok(PutOutcome::Written(Written {
        repaired: foreign,
        lost_logins: lost_logins(tx, (kind, key), before, Some(body))?,
        factor_demand: factor_demand(tx, (kind, key))?,
        hosting: None,
        change,
        previous,
        current,
        effects,
        secrets: stored,
    }))
}

/// The bootstrap record, if any.
fn marker(conn: &Connection) -> Result<Option<i64>, DbError> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM instance_state WHERE name = ?1",
            [BOOTSTRAP_MARKER],
            |row| row.get(0),
        )
        .optional()?;
    Ok(value.map(|text| text.parse().unwrap_or_default()))
}

/// Whether anything was ever written: then the bootstrap applies nothing.
fn has_data(conn: &Connection) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM resources) OR EXISTS (SELECT 1 FROM audit_log)",
        [],
        |row| row.get(0),
    )?)
}

/// Commits, or rolls back for a dry run.
pub(crate) fn finish(tx: Transaction<'_>, dry_run: bool) -> Result<(), DbError> {
    if dry_run {
        tx.rollback()?;
    } else {
        tx.commit()?;
    }
    Ok(())
}

impl Database {
    /// Reads one resource.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn get(&self, kind: &str, key: &str) -> Result<Option<Stored>, DbError> {
        read(&*self.lock()?, kind, key)
    }

    /// Creates or replaces a resource with `body` (idempotent; see the module docs).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]. A failed precondition is an outcome,
    /// not an error.
    pub fn put(
        &self,
        kind: &str,
        key: &str,
        body: &str,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<PutOutcome, DbError> {
        self.put_with_secrets(kind, key, body, &[], preconditions, ctx)
    }

    /// Deletes a resource and its secrets.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]. A missing resource and a failed
    /// precondition are outcomes, not errors.
    pub fn delete(
        &self,
        kind: &str,
        key: &str,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<DeleteOutcome, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(previous) = read(&tx, kind, key)? else {
            moves_routes((kind, key), false, ctx);
            return Ok(DeleteOutcome::NotFound);
        };
        if !preconditions.allow(previous.entity_tag().as_ref()) {
            return Ok(DeleteOutcome::PreconditionFailed { current: previous });
        }
        let lost_logins = lost_logins(&tx, (kind, key), Some(&previous.body), None)?;
        secrets::clear_all(&tx, kind, key, &previous.body, ctx)?;
        let _rows = tx.execute("DELETE FROM resources WHERE id = ?1", [previous.id])?;
        audit(&tx, ctx, Change::Deleted.as_str(), kind, key)?;
        // The mark goes with the row, and that has its row like every change of it (#414).
        audit_managed(&tx, ctx, previous.managed, false, (kind, key))?;
        finish(tx, ctx.dry_run)?;
        moves_routes((kind, key), true, ctx);
        Ok(DeleteOutcome::Deleted {
            previous,
            lost_logins,
        })
    }

    /// The whole audit log, oldest first: for tests. [`Database::audit_page`] reads a page of it.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn audit_log(&self) -> Result<Vec<AuditEntry>, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(&format!(
            "SELECT {} FROM audit_log ORDER BY id",
            crate::audit_log::COLUMNS
        ))?;
        let rows = statement.query_map([], crate::audit_log::entry)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// When the bootstrap ran (Unix milliseconds), `None` before the first start.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn bootstrapped_at(&self) -> Result<Option<i64>, DbError> {
        marker(&*self.lock()?)
    }

    /// Whether the bootstrap is still to come: it has not run, and the database is as empty as it
    /// needs it to be. A write from outside the app would take that away, and the instance would
    /// start without its first admin, its token and its settings, so the command line writes
    /// nothing while this holds (#348). A database with data but without the record of a bootstrap
    /// is not waiting for one.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn awaits_bootstrap(&self) -> Result<bool, DbError> {
        let conn = self.lock()?;
        Ok(marker(&conn)?.is_none() && !has_data(&conn)?)
    }

    /// Applies the bootstrap writes `(kind, key, body)` and creates the first admin (the local
    /// break-glass admin, SPEC 10.7) exactly once: on the first start with an empty database,
    /// all in one transaction, together with the record that the bootstrap ran. Every later
    /// call changes nothing.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]; on an error nothing is applied.
    pub fn bootstrap(
        &self,
        writes: &[(&str, &str, String)],
        admin: Option<&crate::accounts::NewAccount<'_>>,
        now: i64,
    ) -> Result<BootstrapOutcome, DbError> {
        self.bootstrap_with(writes, admin, None, now)
    }

    /// [`Database::bootstrap`], and also the bootstrap token (SPEC 10.7): a service account
    /// with the role `admin` and its token, whose secret the operator supplied (stored as its
    /// hash), in the same transaction.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]; on an error nothing is applied.
    pub fn bootstrap_with(
        &self,
        writes: &[(&str, &str, String)],
        admin: Option<&crate::accounts::NewAccount<'_>>,
        token: Option<&crate::tokens::BootstrapToken<'_>>,
        now: i64,
    ) -> Result<BootstrapOutcome, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if let Some(at) = marker(&tx)? {
            return Ok(BootstrapOutcome::AlreadyDone { at });
        }
        let ctx = WriteContext {
            now,
            actor: Some(BOOTSTRAP_ACTOR.to_owned()),
            dry_run: false,
        };
        let outcome = if has_data(&tx)? {
            BootstrapOutcome::NotEmpty
        } else {
            let mut changes = Vec::with_capacity(writes.len());
            for (kind, key, body) in writes {
                let document = Document {
                    body,
                    secrets: &[],
                    managed: None,
                };
                if let PutOutcome::Written(written) =
                    put_in(&tx, kind, key, &document, &Preconditions::default(), &ctx)?
                {
                    changes.push(written.change);
                }
            }
            if let Some(admin) = admin {
                let _admin =
                    crate::accounts::insert_account(&tx, admin, Some(BOOTSTRAP_ACTOR), now)?;
            }
            if let Some(token) = token {
                let _token =
                    crate::tokens::insert_bootstrap_token(&tx, token, BOOTSTRAP_ACTOR, now)?;
            }
            audit(&tx, &ctx, "bootstrap", "instance", "bootstrap")?;
            BootstrapOutcome::Applied { changes }
        };
        let _rows = tx.execute(
            "INSERT INTO instance_state (name, value) VALUES (?1, ?2)",
            params![BOOTSTRAP_MARKER, now.to_string()],
        )?;
        tx.commit()?;
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIND: &str = "settings";
    const KEY: &str = "reserved-names";

    fn db() -> (tempfile::TempDir, Database) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("store.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        (dir, db)
    }

    fn ctx(now: i64, dry_run: bool) -> WriteContext {
        WriteContext {
            now,
            actor: None,
            dry_run,
        }
    }

    fn written(outcome: PutOutcome) -> Written {
        match outcome {
            PutOutcome::Written(written) => written,
            _ => panic!("nothing was written"),
        }
    }

    fn if_match(header: &str) -> Preconditions {
        Preconditions {
            if_match: Some(Condition::parse(header).unwrap()),
            if_none_match: None,
        }
    }

    fn if_none_match(header: &str) -> Preconditions {
        Preconditions {
            if_match: None,
            if_none_match: Some(Condition::parse(header).unwrap()),
        }
    }

    fn actions(db: &Database) -> Vec<String> {
        db.audit_log()
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect()
    }

    #[test]
    fn etag_depends_on_kind_key_and_body() {
        let base = etag_for("a", "b", "c");
        assert_eq!(base.len(), 32);
        assert!(base.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(etag_for("a", "b", "c"), base);
        assert_ne!(etag_for("x", "b", "c"), base);
        assert_ne!(etag_for("a", "x", "c"), base);
        assert_ne!(etag_for("a", "b", "x"), base);
        // Length prefixes keep the parts apart.
        assert_ne!(etag_for("ab", "", "c"), etag_for("a", "b", "c"));
        assert!(EntityTag::strong(&base).is_ok());
    }

    #[test]
    fn change_names() {
        assert_eq!(Change::Created.as_str(), "created");
        assert_eq!(Change::Updated.as_str(), "updated");
        assert_eq!(Change::Unchanged.as_str(), "unchanged");
        assert_eq!(Change::Deleted.as_str(), "deleted");
    }

    #[test]
    fn preconditions_combine() {
        let tag = EntityTag::strong("v1").unwrap();
        assert!(Preconditions::default().allow(None));
        assert!(Preconditions::default().allow(Some(&tag)));
        assert!(if_match("\"v1\"").allow(Some(&tag)));
        assert!(!if_match("\"v0\"").allow(Some(&tag)));
        assert!(!if_match("*").allow(None));
        assert!(if_none_match("*").allow(None));
        assert!(!if_none_match("*").allow(Some(&tag)));
        let both = Preconditions {
            if_match: Some(Condition::Any),
            if_none_match: Some(Condition::parse("\"v0\"").unwrap()),
        };
        assert!(both.allow(Some(&tag)));
        assert!(!both.allow(None));
        let conflicting = Preconditions {
            if_match: Some(Condition::Any),
            if_none_match: Some(Condition::Any),
        };
        assert!(!conflicting.allow(Some(&tag)));
    }

    #[test]
    fn create_update_unchanged() {
        let (_dir, db) = db();
        assert_eq!(db.get(KIND, KEY).unwrap(), None);

        let created = written(
            db.put(
                KIND,
                KEY,
                "{\"a\":1}",
                &Preconditions::default(),
                &ctx(10, false),
            )
            .unwrap(),
        );
        assert_eq!(created.change, Change::Created);
        assert_eq!(created.previous, None);
        assert_eq!(created.current.body, "{\"a\":1}");
        assert_eq!(created.current.etag, etag_for(KIND, KEY, "{\"a\":1}"));
        assert_eq!(
            (created.current.created_at, created.current.updated_at),
            (10, 10)
        );
        assert_eq!(db.get(KIND, KEY).unwrap(), Some(created.current.clone()));

        let same = written(
            db.put(
                KIND,
                KEY,
                "{\"a\":1}",
                &Preconditions::default(),
                &ctx(20, false),
            )
            .unwrap(),
        );
        assert_eq!(same.change, Change::Unchanged);
        assert_eq!(
            same.current, created.current,
            "not even a timestamp changes"
        );
        assert_eq!(db.get(KIND, KEY).unwrap(), Some(created.current.clone()));

        let updated = written(
            db.put(
                KIND,
                KEY,
                "{\"a\":2}",
                &Preconditions::default(),
                &ctx(30, false),
            )
            .unwrap(),
        );
        assert_eq!(updated.change, Change::Updated);
        assert_eq!(updated.previous, Some(created.current.clone()));
        assert_eq!(updated.current.id, created.current.id);
        assert_eq!(
            (updated.current.created_at, updated.current.updated_at),
            (10, 30)
        );
        assert_eq!(updated.current.etag, etag_for(KIND, KEY, "{\"a\":2}"));
        assert_eq!(db.get(KIND, KEY).unwrap(), Some(updated.current));

        assert_eq!(
            actions(&db),
            vec!["created", "updated"],
            "no audit row for unchanged"
        );
        let log = db.audit_log().unwrap();
        assert_eq!((log[0].at, log[1].at), (10, 30));
        assert_eq!((log[0].kind.as_str(), log[0].key.as_str()), (KIND, KEY));
        assert_eq!(log[0].actor, None);
        assert!(log[0].id < log[1].id);
    }

    /// #383: a row that somebody changed outside the app keeps its tag, so the right document looked
    /// like no change and repaired nothing.
    #[test]
    fn a_body_changed_outside_the_app_is_repaired() {
        let (_dir, db) = db();
        let put = |body: &str, dry_run: bool| {
            written(
                db.put(KIND, KEY, body, &Preconditions::default(), &ctx(9, dry_run))
                    .unwrap(),
            )
        };
        let right = "{\"a\":1}";
        let created = put(right, false).current;
        // Another value, and the same one in another form or twice.
        for foreign in ["{\"a\":2}", "{ \"a\": 1 }", "{\"a\":2,\"a\":1}"] {
            let _rows = db
                .lock()
                .unwrap()
                .execute("UPDATE resources SET body = ?1", [foreign])
                .unwrap();
            let before = actions(&db).len();
            for dry_run in [true, false] {
                let repaired = put(right, dry_run);
                assert_eq!(repaired.change, Change::Updated, "{foreign}");
                assert_eq!(repaired.previous.unwrap().body, foreign);
                assert_eq!(repaired.current.body, right);
                assert!(repaired.repaired, "{foreign}");
                // The tag is the one of the document, as ever.
                assert_eq!(repaired.current.etag, created.etag);
            }
            assert_eq!(db.get(KIND, KEY).unwrap().unwrap().body, right);
            // One audit row, which says that it was no ordinary update (#395).
            assert_eq!(actions(&db)[before..], [REPAIRED]);
            let again = put(right, false);
            assert_eq!((again.change, again.repaired), (Change::Unchanged, false));
            assert_eq!(actions(&db).len(), before + 1);
        }
        // Also when the new document is another one than the app had stored.
        let _rows = db
            .lock()
            .unwrap()
            .execute("UPDATE resources SET body = '{'", [])
            .unwrap();
        assert!(put("{\"a\":3}", false).repaired);
        let ordinary = put(right, false);
        assert_eq!(
            (ordinary.change, ordinary.repaired),
            (Change::Updated, false)
        );
        assert_eq!(
            actions(&db).iter().rev().take(2).collect::<Vec<_>>(),
            ["updated", REPAIRED]
        );
        // With a new mark in the same write both rows are there.
        let _rows = db
            .lock()
            .unwrap()
            .execute("UPDATE resources SET body = '{}'", [])
            .unwrap();
        let before = actions(&db).len();
        let document = Document {
            body: right,
            secrets: &[],
            managed: Some(true),
        };
        let marked = db
            .put_document(
                KIND,
                KEY,
                &document,
                &Preconditions::default(),
                &ctx(9, false),
            )
            .unwrap();
        assert!(written(marked).repaired);
        assert_eq!(actions(&db)[before..], [REPAIRED, "managed.set"]);
    }

    #[test]
    fn keys_and_kinds_are_separate() {
        let (_dir, db) = db();
        let _ = db
            .put(KIND, "one", "{}", &Preconditions::default(), &ctx(1, false))
            .unwrap();
        let _ = db
            .put(
                "other",
                KEY,
                "{}",
                &Preconditions::default(),
                &ctx(1, false),
            )
            .unwrap();
        assert_eq!(db.get(KIND, KEY).unwrap(), None);
        assert!(db.get(KIND, "one").unwrap().is_some());
        assert!(db.get("other", KEY).unwrap().is_some());
    }

    #[test]
    fn dry_runs_change_nothing_but_report_everything() {
        let (_dir, db) = db();
        let would_create = written(
            db.put(
                KIND,
                KEY,
                "{\"a\":1}",
                &Preconditions::default(),
                &ctx(10, true),
            )
            .unwrap(),
        );
        assert_eq!(would_create.change, Change::Created);
        assert_eq!(would_create.current.etag, etag_for(KIND, KEY, "{\"a\":1}"));
        assert_eq!(db.get(KIND, KEY).unwrap(), None);
        assert_eq!(actions(&db), Vec::<String>::new());

        let created = written(
            db.put(
                KIND,
                KEY,
                "{\"a\":1}",
                &Preconditions::default(),
                &ctx(20, false),
            )
            .unwrap(),
        );
        let would_update = written(
            db.put(
                KIND,
                KEY,
                "{\"a\":2}",
                &Preconditions::default(),
                &ctx(30, true),
            )
            .unwrap(),
        );
        assert_eq!(would_update.change, Change::Updated);
        assert_eq!(would_update.previous, Some(created.current.clone()));
        assert_eq!(db.get(KIND, KEY).unwrap(), Some(created.current.clone()));

        match db
            .delete(KIND, KEY, &Preconditions::default(), &ctx(40, true))
            .unwrap()
        {
            DeleteOutcome::Deleted { previous, .. } => assert_eq!(previous, created.current),
            other => panic!("{other:?}"),
        }
        assert_eq!(db.get(KIND, KEY).unwrap(), Some(created.current));
        assert_eq!(actions(&db), vec!["created"]);
    }

    #[test]
    fn stale_if_match_fails_and_writes_nothing() {
        let (_dir, db) = db();
        let created = written(
            db.put(
                KIND,
                KEY,
                "{\"a\":1}",
                &Preconditions::default(),
                &ctx(1, false),
            )
            .unwrap(),
        );
        let stale = if_match("\"0123\"");
        for dry_run in [false, true] {
            assert_eq!(
                db.put(KIND, KEY, "{\"a\":2}", &stale, &ctx(2, dry_run))
                    .unwrap(),
                PutOutcome::PreconditionFailed {
                    current: Some(created.current.clone())
                }
            );
            assert_eq!(
                db.delete(KIND, KEY, &stale, &ctx(2, dry_run)).unwrap(),
                DeleteOutcome::PreconditionFailed {
                    current: created.current.clone()
                }
            );
        }
        let fresh = if_match(&format!("\"{}\"", created.current.etag));
        let updated = written(
            db.put(KIND, KEY, "{\"a\":2}", &fresh, &ctx(3, false))
                .unwrap(),
        );
        assert_eq!(updated.change, Change::Updated);
        assert_eq!(actions(&db), vec!["created", "updated"]);
    }

    #[test]
    fn if_match_on_a_missing_resource_fails() {
        let (_dir, db) = db();
        assert_eq!(
            db.put(KIND, KEY, "{}", &if_match("*"), &ctx(1, false))
                .unwrap(),
            PutOutcome::PreconditionFailed { current: None }
        );
        assert_eq!(db.get(KIND, KEY).unwrap(), None);
    }

    #[test]
    fn if_none_match_star_creates_only() {
        let (_dir, db) = db();
        let created = written(
            db.put(KIND, KEY, "{}", &if_none_match("*"), &ctx(1, false))
                .unwrap(),
        );
        assert_eq!(created.change, Change::Created);
        assert_eq!(
            db.put(KIND, KEY, "{\"b\":1}", &if_none_match("*"), &ctx(2, false))
                .unwrap(),
            PutOutcome::PreconditionFailed {
                current: Some(created.current)
            }
        );
    }

    #[test]
    fn delete() {
        let (_dir, db) = db();
        assert_eq!(
            db.delete(KIND, KEY, &Preconditions::default(), &ctx(1, false))
                .unwrap(),
            DeleteOutcome::NotFound
        );
        let created = written(
            db.put(KIND, KEY, "{}", &Preconditions::default(), &ctx(2, false))
                .unwrap(),
        );
        let fresh = if_match(&format!("\"{}\"", created.current.etag));
        assert_eq!(
            db.delete(KIND, KEY, &fresh, &ctx(3, false)).unwrap(),
            DeleteOutcome::Deleted {
                previous: created.current,
                lost_logins: None,
            }
        );
        assert_eq!(db.get(KIND, KEY).unwrap(), None);
        assert_eq!(actions(&db), vec!["created", "deleted"]);
        assert_eq!(db.audit_log().unwrap()[1].at, 3);
    }

    #[test]
    fn actor_is_recorded() {
        let (_dir, db) = db();
        let context = WriteContext {
            now: 5,
            actor: Some("someone".to_owned()),
            dry_run: false,
        };
        let _ = db
            .put(KIND, KEY, "{}", &Preconditions::default(), &context)
            .unwrap();
        assert_eq!(db.audit_log().unwrap()[0].actor.as_deref(), Some("someone"));
    }

    /// The mark "managed as code": set and cleared only when asked for, kept by every other write,
    /// with an audit row of its own and never a reason to refuse.
    #[test]
    fn the_mark_managed_as_code() {
        let (_dir, db) = db();
        let put = |body: &str, managed: Option<bool>, now: i64, dry_run: bool| {
            let document = Document {
                body,
                secrets: &[],
                managed,
            };
            let any = Preconditions::default();
            match db.put_document(KIND, KEY, &document, &any, &ctx(now, dry_run)) {
                Ok(PutOutcome::Written(written)) => written,
                other => panic!("{other:?}"),
            }
        };
        let stored = || db.get(KIND, KEY).unwrap().unwrap();
        let first = put("{}", Some(false), 1, false);
        assert_eq!(
            (first.change, first.current.managed),
            (Change::Created, false)
        );
        // A dry run says what would happen and leaves the mark alone.
        let planned = put("{}", Some(true), 2, true);
        assert_eq!(
            (planned.change, planned.current.managed),
            (Change::Updated, true)
        );
        assert!(!stored().managed);
        let marked = put("{}", Some(true), 3, false);
        assert_eq!(
            (marked.change, marked.current.managed),
            (Change::Updated, true)
        );
        assert_eq!(marked.current, stored());
        assert_eq!(
            marked.current.etag, first.current.etag,
            "the document is the same"
        );
        assert_eq!(marked.current.updated_at, 3);
        assert_eq!(put("{}", Some(true), 4, false).change, Change::Unchanged);
        assert_eq!(put("{}", None, 5, false).change, Change::Unchanged);
        // Somebody edits it by hand: allowed, and the mark stays.
        let edited = put("[1]", None, 6, false);
        assert_eq!(
            (edited.change, edited.current.managed),
            (Change::Updated, true)
        );
        assert_eq!(edited.current, stored());
        let cleared = put("[2]", Some(false), 7, false);
        assert_eq!(cleared.current, stored());
        assert!(!cleared.current.managed);
        let any = Preconditions::default();
        let _gone = db.delete(KIND, KEY, &any, &ctx(8, false)).unwrap();
        assert!(put("{}", Some(true), 9, false).current.managed);
        let _gone = db.delete(KIND, KEY, &any, &ctx(10, false)).unwrap();
        assert!(
            !put("{}", None, 11, false).current.managed,
            "it goes with the resource"
        );
        let rows: Vec<(i64, String)> = db
            .audit_log()
            .unwrap()
            .into_iter()
            .map(|row| (row.at, row.action))
            .collect();
        let rows: Vec<(i64, &str)> = rows
            .iter()
            .map(|(at, action)| (*at, action.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                (1, "created"),
                (3, "managed.set"),
                (6, "updated"),
                (7, "updated"),
                (7, "managed.cleared"),
                (8, "deleted"),
                (9, "created"),
                (9, "managed.set"),
                (10, "deleted"),
                (10, "managed.cleared"),
                (11, "created"),
            ]
        );
    }

    #[test]
    fn stored_entity_tag() {
        let stored = Stored {
            id: 1,
            body: String::new(),
            etag: "abc".to_owned(),
            created_at: 0,
            updated_at: 0,
            managed: false,
        };
        assert_eq!(stored.entity_tag(), EntityTag::strong("abc").ok());
        let broken = Stored {
            etag: "a b".to_owned(),
            ..stored
        };
        assert_eq!(broken.entity_tag(), None);
    }

    #[test]
    fn bootstrap_applies_exactly_once() {
        let (_dir, db) = db();
        assert_eq!(db.bootstrapped_at().unwrap(), None);
        let writes = [
            (KIND, KEY, "{\"a\":1}".to_owned()),
            (KIND, "other", "{}".to_owned()),
        ];
        assert_eq!(
            db.bootstrap(&writes, None, 100).unwrap(),
            BootstrapOutcome::Applied {
                changes: vec![Change::Created, Change::Created]
            }
        );
        let stored = db.get(KIND, KEY).unwrap().unwrap();
        assert_eq!(
            (stored.body.as_str(), stored.created_at),
            ("{\"a\":1}", 100)
        );
        let log = db.audit_log().unwrap();
        let summary: Vec<(&str, Option<&str>)> = log
            .iter()
            .map(|e| (e.action.as_str(), e.actor.as_deref()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("created", Some(BOOTSTRAP_ACTOR)),
                ("created", Some(BOOTSTRAP_ACTOR)),
                ("bootstrap", Some(BOOTSTRAP_ACTOR)),
            ]
        );
        assert_eq!(
            (log[2].kind.as_str(), log[2].key.as_str()),
            ("instance", "bootstrap")
        );

        assert_eq!(db.bootstrapped_at().unwrap(), Some(100));
        let later = [(KIND, KEY, "{\"a\":2}".to_owned())];
        assert_eq!(
            db.bootstrap(&later, None, 200).unwrap(),
            BootstrapOutcome::AlreadyDone { at: 100 }
        );
        assert_eq!(db.get(KIND, KEY).unwrap(), Some(stored));
        assert_eq!(db.audit_log().unwrap().len(), 3);
    }

    #[test]
    fn bootstrap_without_writes_still_counts() {
        let (_dir, db) = db();
        assert_eq!(
            db.bootstrap(&[], None, 7).unwrap(),
            BootstrapOutcome::Applied { changes: vec![] }
        );
        assert_eq!(
            db.bootstrap(&[(KIND, KEY, "{}".to_owned())], None, 8)
                .unwrap(),
            BootstrapOutcome::AlreadyDone { at: 7 }
        );
        assert_eq!(db.get(KIND, KEY).unwrap(), None);
    }

    #[test]
    fn bootstrap_skips_a_database_with_data() {
        for seed_audit_only in [false, true] {
            let (_dir, db) = db();
            if seed_audit_only {
                let conn = db.lock().unwrap();
                let _ = conn
                    .execute(
                        "INSERT INTO audit_log (at, action, kind, key) VALUES (1, 'x', 'y', 'z')",
                        [],
                    )
                    .unwrap();
            } else {
                let _ = db
                    .put(
                        KIND,
                        "manual",
                        "{}",
                        &Preconditions::default(),
                        &ctx(1, false),
                    )
                    .unwrap();
            }
            assert_eq!(
                db.bootstrap(&[(KIND, KEY, "{}".to_owned())], None, 5)
                    .unwrap(),
                BootstrapOutcome::NotEmpty
            );
            assert_eq!(db.get(KIND, KEY).unwrap(), None);
            assert_eq!(
                db.bootstrap(&[], None, 6).unwrap(),
                BootstrapOutcome::AlreadyDone { at: 5 }
            );
        }
    }

    /// #348: only a database that the bootstrap would still fill is waiting for it.
    #[test]
    fn a_database_awaits_the_bootstrap_until_it_has_run_or_holds_data() {
        let (_dir, fresh) = db();
        assert!(fresh.awaits_bootstrap().unwrap());
        let _ = fresh.bootstrap(&[], None, 7).unwrap();
        assert!(!fresh.awaits_bootstrap().unwrap());
        for (statement, waits) in [
            (
                "INSERT INTO instance_state (name, value) VALUES ('other', '1')",
                true,
            ),
            (
                "INSERT INTO instance_state (name, value) VALUES ('bootstrapped_at', '1')",
                false,
            ),
            (
                "INSERT INTO audit_log (at, action, kind, key) VALUES (1, 'x', 'y', 'z')",
                false,
            ),
        ] {
            let (_dir, db) = db();
            db.lock().unwrap().execute_batch(statement).unwrap();
            assert_eq!(db.awaits_bootstrap().unwrap(), waits, "{statement}");
        }
    }

    #[test]
    fn a_failing_bootstrap_applies_nothing() {
        let (_dir, db) = db();
        {
            let conn = db.lock().unwrap();
            conn.execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON resources WHEN NEW.key = 'bad'
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        }
        let writes = [(KIND, KEY, "{}".to_owned()), (KIND, "bad", "{}".to_owned())];
        assert!(matches!(
            db.bootstrap(&writes, None, 1),
            Err(DbError::Sqlite(_))
        ));
        assert_eq!(db.get(KIND, KEY).unwrap(), None);
        assert_eq!(db.audit_log().unwrap(), Vec::new());
        assert_eq!(
            db.bootstrap(&[(KIND, KEY, "{}".to_owned())], None, 2)
                .unwrap(),
            BootstrapOutcome::Applied {
                changes: vec![Change::Created]
            }
        );
    }
}
