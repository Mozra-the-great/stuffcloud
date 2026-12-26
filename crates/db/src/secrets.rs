//! The stored secrets of resources (#152, ADR 0010 addendum "write-only secrets"): ciphertexts in a
//! table of their own, written in the transaction of the resource they belong to.
//!
//! This crate never sees a value or a key: the caller encrypts before the write ([`Sealed`]) and
//! decrypts after the read. What it guarantees:
//!
//! - **One transaction.** The document, its secrets and their audit rows change together or not at
//!   all ([`Database::put_with_secrets`], [`Database::delete`]), and a read returns a document with
//!   the secrets that belong to it ([`Database::get_with_secrets`]).
//! - **The entity tag follows the secret.** Every value that is written gets a version that was
//!   never used before, and the tag is derived from the document and the versions. So of two
//!   writes with the same `If-Match` one fails, also when both only replace the secret.
//! - **A kept secret stays with its server.** A write that keeps a secret but changes a field it is
//!   bound to is refused ([`SecretRefusal::NeedsReentry`]). Every secret that is read comes with
//!   the values it is bound to, from the resource as it is in the same snapshot
//!   ([`StoredSecret::bound`]); they are authenticated, so a server that was changed in the database
//!   makes the secret unusable (#366).
//! - **Encrypting again is repeatable.** [`Database::rewrap_secrets`] handles a bounded batch per
//!   transaction, and each row is either under the old key or under the new one; after a crash the
//!   next run does the rest. Versions, and so entity tags, stay.

use std::fmt::Write as _;

use rusqlite::{Connection, Row, Transaction, TransactionBehavior, params};
use stuffcloud_core::keyring::{Place, Sealed};
use stuffcloud_core::secret::{binding_of, bound_values, changed_binding};

use crate::required_factors::lacks_factor;
use crate::routes::moves_routes;
use crate::store::{
    Change, Document, Preconditions, PutOutcome, Stored, WriteContext, Written, audit, finish,
    put_in, read,
};
use crate::{Database, DbError};

/// Audit action: a secret was entered or replaced.
pub const SECRET_SET: &str = "secret.set";

/// Audit action: a stored secret was deleted.
pub const SECRET_CLEAR: &str = "secret.clear";

/// Audit action: secrets were encrypted again under the active key (the row's key is its id).
pub const SECRET_REWRAP: &str = "secret.rewrap";

/// Audit kind of [`SECRET_REWRAP`].
pub const SECRETS_KIND: &str = "secrets";

/// Most secrets one transaction of [`Database::rewrap_secrets`] looks at.
pub const REWRAP_BATCH: u32 = 100;

/// A stored secret: its place, what it is bound to, its ciphertext and when it was entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSecret {
    /// Kind of the resource.
    pub kind: String,
    /// Key of the resource.
    pub key: String,
    /// Field of the resource.
    pub field: String,
    /// The version: new for every value that was written.
    pub version: i64,
    /// When the value was entered, Unix milliseconds.
    pub set_at: i64,
    /// The values it is bound to as the resource has them now ([`bound_values`]).
    pub bound: String,
    /// The ciphertext.
    pub sealed: Sealed,
}

impl StoredSecret {
    /// The place the ciphertext is bound to.
    #[must_use]
    pub fn place(&self) -> Place<'_> {
        Place {
            kind: &self.kind,
            key: &self.key,
            field: &self.field,
            bound: &self.bound,
        }
    }
}

/// What a write does with a secret field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretAction {
    /// Store this ciphertext, in place of the one that is there.
    Set(Sealed),
    /// Leave what is stored.
    Keep,
    /// Delete what is stored, if anything is.
    Clear,
}

/// The part of a write that is about one secret field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretWrite {
    /// The field.
    pub field: &'static str,
    /// The fields the secret is bound to (`SecretSlot::binding` of `stuffcloud_core::secret`).
    pub binding: &'static [&'static str],
    /// What to do.
    pub action: SecretAction,
}

/// What a write did (or would do) with a secret field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretChange {
    /// There was none; one is stored now.
    Set,
    /// Another value took the place of the stored one (or the same: that is not compared).
    Replaced,
    /// The stored one stays.
    Kept,
    /// The stored one was deleted.
    Cleared,
}

/// A secret field and what happened to it. A field that had no stored secret and has none now is
/// not listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecretEffect {
    /// The field.
    pub field: &'static str,
    /// What happened.
    pub change: SecretChange,
}

/// Why a write that keeps a secret was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretRefusal {
    /// There is no stored secret to keep.
    NothingStored {
        /// The secret field.
        field: &'static str,
    },
    /// The write changes fields the secret is bound to.
    NeedsReentry {
        /// The secret field.
        field: &'static str,
        /// The changed fields.
        changed: Vec<&'static str>,
    },
}

/// What [`Database::rewrap_secrets`] is to do with a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reseal {
    /// Store this ciphertext: the same value under the active key.
    Sealed(Sealed),
    /// It is under the active key and opens: there is nothing to do.
    Current,
    /// It could not be decrypted or encrypted; it stays as it is.
    Failed,
}

/// What one transaction of [`Database::rewrap_secrets`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RewrapBatch {
    /// Secrets that are now under the active key.
    pub rewrapped: u32,
    /// Secrets that could not be decrypted; they are as they were.
    pub failed: u32,
    /// Where the next batch starts; `None` when there is nothing more to look at.
    pub next: Option<i64>,
}

const COLUMNS: &str =
    "s.kind, s.key, s.field, s.version, s.set_at, s.key_id, s.nonce, s.ciphertext";

/// Secrets with the body of their resource. One without its resource (a damaged database) is there
/// too, with a body that has no values, so it does not open.
const WITH_BODY: &str = "coalesce(r.body, '') FROM secrets s LEFT JOIN resources r ON r.kind = s.kind AND r.key = s.key";

/// A secret from [`COLUMNS`] and the body of its resource.
fn from_row(row: &Row<'_>, body: &str) -> rusqlite::Result<StoredSecret> {
    let (kind, key, field): (String, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
    Ok(StoredSecret {
        bound: bound_values(body, binding_of(&kind, &key, &field)),
        kind,
        key,
        field,
        version: row.get(3)?,
        set_at: row.get(4)?,
        sealed: Sealed {
            key_id: row.get(5)?,
            nonce: row.get(6)?,
            ciphertext: row.get(7)?,
        },
    })
}

/// A secret from [`COLUMNS`] and [`WITH_BODY`].
fn from_joined_row(row: &Row<'_>) -> rusqlite::Result<StoredSecret> {
    from_row(row, &row.get::<_, String>(8)?)
}

/// The secrets of a resource with the body `body`, by field.
pub(crate) fn of_resource(
    conn: &Connection,
    kind: &str,
    key: &str,
    body: &str,
) -> Result<Vec<StoredSecret>, DbError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM secrets s WHERE s.kind = ?1 AND s.key = ?2 ORDER BY s.field"
    ))?;
    let rows = statement.query_map([kind, key], |row| from_row(row, body))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// What the entity tag of a resource is derived from: its body and, when it has secrets, their
/// versions. (A canonical body is one line, so the first line end is where they start.)
pub(crate) fn tagged(body: &str, secrets: &[StoredSecret]) -> String {
    let mut text = body.to_owned();
    for secret in secrets {
        // Writing to a `String` cannot fail.
        let _ = write!(text, "\n{}:{}", secret.field, secret.version);
    }
    text
}

/// Why `writes` cannot be applied to a resource whose body changes from `before` to `after`.
pub(crate) fn refusal(
    stored: &[StoredSecret],
    before: Option<&str>,
    after: &str,
    writes: &[SecretWrite],
) -> Option<SecretRefusal> {
    writes
        .iter()
        .filter(|write| write.action == SecretAction::Keep)
        .find_map(|write| {
            let field = write.field;
            if !stored.iter().any(|secret| secret.field == field) {
                return Some(SecretRefusal::NothingStored { field });
            }
            let changed = changed_binding(before.unwrap_or_default(), after, write.binding);
            (!changed.is_empty()).then_some(SecretRefusal::NeedsReentry { field, changed })
        })
}

fn audit_key(key: &str, field: &str) -> String {
    format!("{key}/{field}")
}

/// Applies `writes` to the secrets of a resource, with an audit row for each change. The caller
/// has checked [`refusal`] and writes the resource in the same transaction.
pub(crate) fn apply(
    tx: &Transaction<'_>,
    kind: &str,
    key: &str,
    writes: &[SecretWrite],
    ctx: &WriteContext,
) -> Result<Vec<SecretEffect>, DbError> {
    let mut effects = Vec::new();
    for write in writes {
        let field = write.field;
        if write.action == SecretAction::Keep {
            effects.push(SecretEffect {
                field,
                change: SecretChange::Kept,
            });
            continue;
        }
        // A new row, not an update: the version of the old one is never used again.
        let had = tx.execute(
            "DELETE FROM secrets WHERE kind = ?1 AND key = ?2 AND field = ?3",
            [kind, key, field],
        )? > 0;
        let (change, action) = if let SecretAction::Set(sealed) = &write.action {
            let _rows = tx.execute(
                "INSERT INTO secrets (kind, key, field, key_id, nonce, ciphertext, set_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    kind,
                    key,
                    field,
                    sealed.key_id,
                    sealed.nonce,
                    sealed.ciphertext,
                    ctx.now
                ],
            )?;
            let change = if had {
                SecretChange::Replaced
            } else {
                SecretChange::Set
            };
            (change, SECRET_SET)
        } else if had {
            (SecretChange::Cleared, SECRET_CLEAR)
        } else {
            continue;
        };
        audit(tx, ctx, action, kind, &audit_key(key, field))?;
        effects.push(SecretEffect { field, change });
    }
    Ok(effects)
}

/// Deletes every secret of a resource that is about to be deleted, with an audit row for each.
pub(crate) fn clear_all(
    tx: &Transaction<'_>,
    kind: &str,
    key: &str,
    body: &str,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    for secret in of_resource(tx, kind, key, body)? {
        let _rows = tx.execute("DELETE FROM secrets WHERE version = ?1", [secret.version])?;
        audit(tx, ctx, SECRET_CLEAR, kind, &audit_key(key, &secret.field))?;
    }
    Ok(())
}

impl Database {
    /// [`Database::put`] of a resource with secret fields: `secrets` has one entry for each of
    /// them.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]. A failed precondition and a refused secret
    /// ([`PutOutcome::SecretRefused`]) are outcomes, not errors.
    pub fn put_with_secrets(
        &self,
        kind: &str,
        key: &str,
        body: &str,
        secrets: &[SecretWrite],
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<PutOutcome, DbError> {
        let document = Document {
            body,
            secrets,
            managed: None,
        };
        self.put_document(kind, key, &document, preconditions, ctx)
    }

    /// [`Database::put_with_secrets`] that can also set or clear the mark "managed as code".
    ///
    /// # Errors
    ///
    /// As [`Database::put_with_secrets`].
    pub fn put_document(
        &self,
        kind: &str,
        key: &str,
        document: &Document<'_>,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<PutOutcome, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let outcome = put_in(&tx, kind, key, document, preconditions, ctx)?;
        // Asked of the group as it is written now, before it counts: nobody locks themselves out (ADR 0077).
        if let PutOutcome::Written(Written {
            factor_demand: Some(_),
            ..
        }) = &outcome
            && let Some(person) = self.person_acting(&tx)?
            && lacks_factor(&tx, person)?
        {
            return Ok(PutOutcome::OwnFactorMissing);
        }
        finish(tx, ctx.dry_run)?;
        if let PutOutcome::Written(written) = &outcome {
            moves_routes((kind, key), written.change != Change::Unchanged, ctx);
        }
        Ok(outcome)
    }

    /// Reads a resource together with its secrets, in one snapshot.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn get_with_secrets(
        &self,
        kind: &str,
        key: &str,
    ) -> Result<Option<(Stored, Vec<StoredSecret>)>, DbError> {
        let mut conn = self.lock()?;
        // Another process (the command line) may write between two statements.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
        let Some(stored) = read(&tx, kind, key)? else {
            return Ok(None);
        };
        let secrets = of_resource(&tx, kind, key, &stored.body)?;
        Ok(Some((stored, secrets)))
    }

    /// Every stored secret, in the order they were entered.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn secrets(&self) -> Result<Vec<StoredSecret>, DbError> {
        let conn = self.lock()?;
        let mut statement =
            conn.prepare(&format!("SELECT {COLUMNS}, {WITH_BODY} ORDER BY s.version"))?;
        let rows = statement.query_map([], from_joined_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Encrypts secrets again under the key `active`: one transaction over at most
    /// [`REWRAP_BATCH`] of them with a version above `after` (start with 0, go on with
    /// [`RewrapBatch::next`]). `reseal` decrypts one and encrypts it under the active key
    /// ([`Reseal`]). It gets the ones that name the active key too: another key can have the same id,
    /// and then they do not open. Because the transaction holds the write lock from its start, no
    /// value can be written between reading a row and replacing it.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]; then nothing of this batch is written.
    pub fn rewrap_secrets(
        &self,
        active: &str,
        after: i64,
        ctx: &WriteContext,
        reseal: &dyn Fn(&StoredSecret) -> Reseal,
    ) -> Result<RewrapBatch, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let rows: Vec<StoredSecret> = tx
            .prepare(&format!(
                "SELECT {COLUMNS}, {WITH_BODY} WHERE s.version > ?1 ORDER BY s.version LIMIT ?2"
            ))?
            .query_map(params![after, REWRAP_BATCH], from_joined_row)?
            .collect::<Result<_, _>>()?;
        let mut batch = RewrapBatch {
            rewrapped: 0,
            failed: 0,
            next: rows.last().map(|secret| secret.version),
        };
        for secret in &rows {
            match reseal(secret) {
                Reseal::Sealed(sealed) => {
                    let _rows = tx.execute(
                        "UPDATE secrets SET key_id = ?1, nonce = ?2, ciphertext = ?3 WHERE version = ?4",
                        params![
                            sealed.key_id,
                            sealed.nonce,
                            sealed.ciphertext,
                            secret.version
                        ],
                    )?;
                    batch.rewrapped = batch.rewrapped.saturating_add(1);
                }
                Reseal::Current => {}
                Reseal::Failed => batch.failed = batch.failed.saturating_add(1),
            }
        }
        if batch.rewrapped > 0 {
            audit(&tx, ctx, SECRET_REWRAP, SECRETS_KIND, active)?;
        }
        finish(tx, ctx.dry_run)?;
        Ok(batch)
    }
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;
