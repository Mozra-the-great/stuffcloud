//! How the TOTP secrets of accounts are stored (#350, ADR 0020 decision 4 and its addendum
//! "encrypted TOTP secrets").
//!
//! - **Encrypted when the instance has a secrets key**: the `data` of the credential is one text that
//!   names the scheme and the key ([`Sealed::to_text`]). It is bound to the account and to the
//!   credential (`place_key`), so a row copied to another account does not open. The keys belong to
//!   the caller ([`SecretCipher`], [`Database::set_cipher`]).
//! - **Plain base32 without a key**, as before #350. A key that is configured but not usable stores
//!   nothing: a new enrolment is refused.
//! - **It fails closed**: a secret that does not open is [`Unavailable`], never a wrong code.
//! - **Rows are encrypted, and encrypted again under a new key**, in batches of one transaction each
//!   ([`Database::rewrap_totp`]). Only `data` changes, so the replay guard `last_step` and the counts
//!   of wrong codes stay, and a login or a confirmation at the same time sees the old row or the new
//!   one, never something between.
//! - **Plain text that was replaced is removed from the file** ([`Database::remove_plain_text`]): the
//!   database is rebuilt without its free pages and the write-ahead log is emptied. The table
//!   `plain_text_traces` remembers that this is still to do, so a crash in between does no harm.
//! - **Plain text opens with a key too**: rows from before the key do. One that turns up after the
//!   clean-up was not written by the app, and [`Database::foreign_plain_totp`] finds it (#373).

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use rusqlite::{Connection, Transaction, params};
use stuffcloud_core::keyring::{
    Place, SEALED_PREFIX, SealFailure, Sealed, SecretCipher, Unavailable,
};
use stuffcloud_core::secret::Secret as Value;
use stuffcloud_core::totp::Secret;
use zeroize::Zeroizing;

use crate::secrets::{REWRAP_BATCH, RewrapBatch, SECRET_REWRAP};
use crate::store::{WriteContext, audit, finish};
use crate::{Database, DbError};

/// Audit kind of [`SECRET_REWRAP`] for the secrets of authenticator apps (the row's key is the id of
/// the key they are under now).
pub const TOTP_SECRETS_KIND: &str = "totp_secrets";

/// How the secret of a credential is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TotpForm {
    /// As plain text.
    Plain,
    /// Encrypted.
    Sealed(Sealed),
    /// It claims to be encrypted but is no ciphertext.
    Damaged,
}

/// The TOTP credential of an account, pending or active, without its secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTotp {
    /// The account.
    pub user_id: i64,
    /// The credential.
    pub credential_id: i64,
    /// How its secret is stored.
    pub form: TotpForm,
}

impl StoredTotp {
    /// Why the secret cannot be used with the keys of `cipher`, if it cannot.
    #[must_use]
    pub fn unavailable(&self, cipher: &dyn SecretCipher) -> Option<Unavailable> {
        match &self.form {
            TotpForm::Plain => None,
            TotpForm::Damaged => Some(Unavailable::CannotDecrypt),
            TotpForm::Sealed(sealed) => cipher
                .open(&place(&place_key(self.user_id, self.credential_id)), sealed)
                .err(),
        }
    }
}

/// Which credentials [`Database::rewrap_totp`] looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotpRewrap<'a> {
    /// The ones in plain text.
    PlainText,
    /// Every one, plain text included. One that is under this active key and opens has nothing to
    /// do; one that names it and does not open (another key with the same id) counts as failed.
    All {
        /// The id of the active key.
        active: &'a str,
    },
}

/// The part of the associated data that names the account and the credential.
fn place_key(user_id: i64, credential_id: i64) -> String {
    format!("{user_id}/{credential_id}")
}

/// The place of the secret of a credential. No resource has this kind.
fn place(key: &str) -> Place<'_> {
    Place {
        kind: "credential",
        key,
        field: "totp",
        // The key names the account and the credential: there is no server to bind it to.
        bound: "",
    }
}

/// The form of a stored text.
fn form(data: &str) -> TotpForm {
    if data.starts_with(SEALED_PREFIX) {
        Sealed::from_text(data).map_or(TotpForm::Damaged, TotpForm::Sealed)
    } else {
        TotpForm::Plain
    }
}

/// Stores the secret of the credential `credential_id`, encrypted when there is a key. `Err` inside
/// when a key is configured but cannot be used: nothing was stored then.
pub(crate) fn store(
    tx: &Transaction<'_>,
    cipher: Option<&dyn SecretCipher>,
    user_id: i64,
    credential_id: i64,
    secret: &Secret,
) -> Result<Result<(), Unavailable>, DbError> {
    let text = Value::new(secret.to_base32());
    let sealed = cipher.map_or(
        Err(SealFailure::Unavailable(Unavailable::KeyNotConfigured)),
        |cipher| cipher.seal(&place(&place_key(user_id, credential_id)), &text),
    );
    let data = match sealed {
        Ok(sealed) => Zeroizing::new(sealed.to_text()),
        Err(SealFailure::Unavailable(Unavailable::KeyNotConfigured)) => {
            let _rows = tx.execute("UPDATE plain_text_traces SET written = written + 1", [])?;
            Zeroizing::new(text.expose().to_owned())
        }
        Err(SealFailure::Unavailable(reason)) => return Ok(Err(reason)),
        Err(SealFailure::Failed(error)) => return Err(DbError::Cipher(error)),
    };
    let _rows = tx.execute(
        "UPDATE credentials SET data = ?1 WHERE id = ?2",
        params![*data, credential_id],
    )?;
    Ok(Ok(()))
}

/// The secret of a credential from its `data`. `Err` inside when it is encrypted and does not open.
pub(crate) fn open(
    cipher: Option<&dyn SecretCipher>,
    user_id: i64,
    credential_id: i64,
    data: &str,
) -> Result<Result<Secret, Unavailable>, DbError> {
    let parse = |text: &str| {
        Secret::parse(text).map_err(|_bad| DbError::Corrupt("a stored TOTP secret is not valid"))
    };
    let opened = match form(data) {
        TotpForm::Plain => return parse(data).map(Ok),
        TotpForm::Damaged => Err(Unavailable::CannotDecrypt),
        TotpForm::Sealed(sealed) => cipher
            .ok_or(Unavailable::KeyNotConfigured)
            .and_then(|cipher| cipher.open(&place(&place_key(user_id, credential_id)), &sealed)),
    };
    match opened {
        Ok(text) => parse(text.expose()).map(Ok),
        Err(reason) => Ok(Err(reason)),
    }
}

/// The count of secrets written as plain text, and whether some of them may still be in the file.
fn traces(conn: &Connection) -> Result<(i64, bool), DbError> {
    Ok(conn.query_row(
        "SELECT written, written > removed FROM plain_text_traces",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

impl Database {
    /// Gives this handle, and every one made from it, the keys that encrypt TOTP secrets. Without
    /// them it stores plain text and opens no encrypted secret.
    pub fn set_cipher(&self, cipher: Arc<dyn SecretCipher>) {
        *self.cipher.write().unwrap_or_else(PoisonError::into_inner) = Some(cipher);
    }

    /// The keys of [`Database::set_cipher`].
    pub(crate) fn cipher(&self) -> Option<Arc<dyn SecretCipher>> {
        self.cipher
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Every TOTP credential, by id, and how its secret is stored.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn totp_secrets(&self) -> Result<Vec<StoredTotp>, DbError> {
        let conn = self.lock()?;
        let mut statement = conn
            .prepare("SELECT user_id, id, data FROM credentials WHERE kind = 'totp' ORDER BY id")?;
        let rows = statement.query_map([], |row| {
            Ok(StoredTotp {
                user_id: row.get(0)?,
                credential_id: row.get(1)?,
                form: form(&Zeroizing::new(row.get::<_, String>(2)?)),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Encrypts TOTP secrets under the active key of `cipher`: one transaction over at most
    /// [`REWRAP_BATCH`] credentials of `which` with an id above `after` (start with 0, go on with
    /// [`RewrapBatch::next`]). One that does not open stays as it is. Because the transaction holds
    /// the write lock from its start, no enrolment, confirmation or login comes between reading a row
    /// and replacing it.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`]; then nothing of this batch is written.
    pub fn rewrap_totp(
        &self,
        which: TotpRewrap<'_>,
        after: i64,
        ctx: &WriteContext,
        cipher: &dyn SecretCipher,
    ) -> Result<RewrapBatch, DbError> {
        let active = match which {
            TotpRewrap::PlainText => None,
            TotpRewrap::All { active } => Some(active),
        };
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let rows: Vec<(i64, i64, Zeroizing<String>)> = tx
            .prepare(
                "SELECT user_id, id, data FROM credentials
                 WHERE kind = 'totp' AND id > ?1 AND (?4 OR substr(data, 1, length(?2)) <> ?2)
                 ORDER BY id LIMIT ?3",
            )?
            .query_map(
                params![after, SEALED_PREFIX, REWRAP_BATCH, active.is_some()],
                |row| Ok((row.get(0)?, row.get(1)?, Zeroizing::new(row.get(2)?))),
            )?
            .collect::<Result<_, _>>()?;
        let mut batch = RewrapBatch {
            rewrapped: 0,
            failed: 0,
            next: rows.last().map(|(_user, id, _data)| *id),
        };
        let mut under = String::new();
        for (user_id, id, data) in &rows {
            let key = place_key(*user_id, *id);
            let value = match form(data) {
                TotpForm::Plain => Some(Value::new(data.as_str().to_owned())),
                TotpForm::Sealed(sealed) => {
                    let opened = cipher.open(&place(&key), &sealed).ok();
                    if opened.is_some() && active == Some(sealed.key_id.as_str()) {
                        continue;
                    }
                    opened
                }
                TotpForm::Damaged => None,
            };
            if let Some(sealed) = value.and_then(|value| cipher.seal(&place(&key), &value).ok()) {
                let _rows = tx.execute(
                    "UPDATE credentials SET data = ?1 WHERE id = ?2",
                    params![sealed.to_text(), id],
                )?;
                under = sealed.key_id;
                batch.rewrapped = batch.rewrapped.saturating_add(1);
            } else {
                batch.failed = batch.failed.saturating_add(1);
            }
        }
        if batch.rewrapped > 0 {
            audit(&tx, ctx, SECRET_REWRAP, TOTP_SECRETS_KIND, &under)?;
        }
        finish(tx, ctx.dry_run)?;
        Ok(batch)
    }

    /// Whether plain text of TOTP secrets may be in the file: in a credential, in a free page or in
    /// the write-ahead log.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn has_plain_text(&self) -> Result<bool, DbError> {
        Ok(traces(&*self.lock()?)?.1)
    }

    /// The accounts whose TOTP secret is plain text although all the app ever wrote was encrypted or
    /// removed: somebody else put these rows there, or the text in them (#373). Nothing while plain
    /// text of the app itself may be in the file ([`Database::has_plain_text`]).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn foreign_plain_totp(&self) -> Result<Vec<i64>, DbError> {
        let conn = self.lock()?;
        // One statement, so a write of another process never comes between the two halves.
        let mut statement = conn.prepare(
            "SELECT user_id FROM credentials
             WHERE kind = 'totp' AND substr(data, 1, length(?1)) <> ?1
               AND NOT EXISTS (SELECT 1 FROM plain_text_traces WHERE written > removed)
             ORDER BY user_id",
        )?;
        let rows = statement.query_map([SEALED_PREFIX], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Removes the plain text that replaced or deleted TOTP secrets left in the file: rebuilds the
    /// database without its free pages (`VACUUM`) and empties the write-ahead log. Does nothing when
    /// there is none, and nothing while a credential still is plain text. Returns whether some may
    /// still be there: another process that reads the database can keep the log from being emptied;
    /// the next call tries again.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] (for example when the disk is full or another process writes for longer
    /// than [`crate::BUSY_TIMEOUT`]) or [`DbError::Poisoned`]. The data is intact and the clean-up is
    /// still to do.
    pub fn remove_plain_text(&self) -> Result<bool, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let (written, left) = traces(&tx)?;
        let in_use: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM credentials
                            WHERE kind = 'totp' AND substr(data, 1, length(?1)) <> ?1)",
            [SEALED_PREFIX],
            |row| row.get(0),
        )?;
        tx.commit()?;
        if !left || in_use {
            return Ok(left);
        }
        self.rebuild(&mut conn)?;
        if empty_log(&conn)? {
            return Ok(true);
        }
        // Counted, not set to "clean": another process may have written one meanwhile.
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute("UPDATE plain_text_traces SET removed = ?1", [written])?;
        let (_written, left) = traces(&tx)?;
        tx.commit()?;
        Ok(left)
    }

    /// Rebuilds the database without its free space (`VACUUM`), so that nothing deleted is left in it. The
    /// old pages are gone once the write-ahead log is emptied after it ([`empty_log`]).
    ///
    /// `secure_delete` alone is not enough: when SQLite moves a row to another page, the copy it leaves is
    /// overwritten only when something else needs the space.
    ///
    /// The copy is a temporary file next to the database, the one place the container can write to. In memory
    /// it needs as much of it as the database is big. SQLite makes the file for its owner only and, on Unix,
    /// takes its name away at once, so a crash leaves none.
    pub(crate) fn rebuild(&self, conn: &mut Connection) -> Result<(), DbError> {
        // `VACUUM` runs in no transaction, so the caller of the handle is checked before it.
        self.begin(conn)?.commit()?;
        // SQLite has one place for temporary files, for the whole process.
        let _alone = TEMPORARY_FILES
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let directory = conn
            .path()
            .and_then(|path| Path::new(path).parent()?.to_str())
            .unwrap_or_default()
            .to_owned();
        conn.pragma_update(None, "temp_store_directory", &directory)?;
        conn.execute_batch("PRAGMA temp_store = FILE;")?;
        let rebuilt = conn.execute_batch("VACUUM;");
        conn.execute_batch("PRAGMA temp_store = DEFAULT; PRAGMA temp_store_directory = '';")?;
        Ok(rebuilt?)
    }
}

/// Held while SQLite puts its temporary files next to a database.
static TEMPORARY_FILES: Mutex<()> = Mutex::new(());

/// Writes the log into the database file and empties it. Returns whether it is still there, because another
/// process reads the database.
pub(crate) fn empty_log(conn: &Connection) -> Result<bool, DbError> {
    Ok(conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?)
}

#[cfg(test)]
#[path = "totp_secrets_tests.rs"]
mod tests;
