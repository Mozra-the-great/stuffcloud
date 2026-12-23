//! The write-only secrets of the instance (#152, ADR 0010 addendum "write-only secrets"): the
//! operator's keys, encrypting and opening values, and what the API and the command line say about
//! them.
//!
//! - **The keys** are deployment configuration only: `STUFFCLOUD_SECRETS_KEY_FILE` (or, discouraged,
//!   `STUFFCLOUD_SECRETS_KEY`), read once at the start into a [`Vault`]. They are never stored, shown
//!   or logged.
//! - **It fails closed.** Without a key, or with a key file that is not one, the app starts and
//!   everything else works, but a value is refused (`secrets-not-configured`) and a stored one is
//!   *unavailable*: the feature that needs it is off and says why ([`Unavailable`]). Nothing is ever
//!   stored in plain text instead, and an unavailable secret is never overwritten or deleted by
//!   itself.
//! - **A fresh nonce for every value**, from the operating system, in the one function that encrypts
//!   ([`Vault::seal`]; `scripts/ci/check_crypto.py` lists it).
//! - **Changing the key**: a new first line in the key file and a restart, then [`rewrap`], which can
//!   be repeated at any time. [`status`] counts what is still under an old key.
//!
//! The TOTP secrets of accounts are under the same keys (#350, ADR 0020 addendum "encrypted TOTP
//! secrets"): the database encrypts and opens them with the [`Vault`] ([`SecretCipher`]). One
//! difference: without a key they are stored in plain text, with a warning at every start.
//! [`protect_totp`] encrypts the ones from before the key was there, and [`rewrap`] and [`status`]
//! cover them.
//!
//! A stored secret is authenticated with the values it is bound to (the server of the SMTP password),
//! as the settings have them when it is read: a server that was changed in the database, without the
//! key, makes it unavailable (#366, `stuffcloud_core::secret::bound_values`).
//!
//! Messages here name variables, key ids, resources and fields, never a value, a key, a piece of
//! the key file or its path (somebody may have put the key itself into the variable).

use std::collections::BTreeMap;

use serde::Serialize;
use stuffcloud_core::body::{Writable, canonical};
use stuffcloud_core::keyring::{
    KEY_BYTES, Keyring, NONCE_BYTES, OpenError, Place, Sealed, SecretCipher, key_line,
};
pub use stuffcloud_core::keyring::{SealFailure, Unavailable};
use stuffcloud_core::secret::{Secret, SecretField, bound_values, nothing_stored};
use stuffcloud_db::{
    Database, DbError, Reseal, SecretAction, SecretChange, SecretEffect, SecretRefusal,
    SecretWrite, StoredSecret, StoredTotp, TotpForm, TotpRewrap, WriteContext,
};
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::config::Environment;
use crate::problem::{Problem, ProblemKind};
use crate::resource::rfc3339;

/// The variable with the path of the key file.
pub const KEY_FILE_VARIABLE: &str = "STUFFCLOUD_SECRETS_KEY_FILE";

/// The variable with the keys themselves (discouraged: an environment is easier to read than a
/// file).
pub const KEY_VARIABLE: &str = "STUFFCLOUD_SECRETS_KEY";

/// What the vault has.
#[derive(Debug)]
enum Keys {
    /// No key was configured.
    None,
    /// What was configured is not usable: the reason, for the operator.
    Invalid(String),
    /// The keys.
    Ready(Keyring),
}

/// The keys of the instance. See the module documentation.
#[derive(Debug)]
pub struct Vault {
    keys: Keys,
}

impl From<SealFailure> for Problem {
    fn from(failure: SealFailure) -> Self {
        match failure {
            SealFailure::Unavailable(reason) => not_configured(reason),
            SealFailure::Failed(error) => Self::internal(&error),
        }
    }
}

/// The answer to a value, or a rewrap, without a usable key.
fn not_configured(reason: Unavailable) -> Problem {
    Problem::with_detail(
        ProblemKind::SecretsNotConfigured,
        format!(
            "no secret can be stored: {reason}; use a \"ref\" to a deployment variable, or ask the operator to set {KEY_FILE_VARIABLE}"
        ),
    )
}

impl Vault {
    /// A vault without a key: no value can be stored and no stored one opens.
    #[must_use]
    pub const fn without_key() -> Self {
        Self { keys: Keys::None }
    }

    /// Reads the keys from the deployment configuration. An empty variable counts as unset.
    /// Whatever is wrong leaves a vault that says so ([`Vault::problem`]), never an error: a broken
    /// key must not keep the instance from starting.
    #[must_use]
    pub fn from_env<E: Environment + ?Sized>(env: &E) -> Self {
        let var = |name: &str| env.var(name).filter(|value| !value.is_empty());
        let (variable, text) = match (
            var(KEY_VARIABLE).map(Zeroizing::new),
            var(KEY_FILE_VARIABLE),
        ) {
            (None, None) => return Self::without_key(),
            (Some(_), Some(_)) => {
                return Self::invalid(format!(
                    "set either {KEY_VARIABLE} or {KEY_FILE_VARIABLE}, not both"
                ));
            }
            (Some(text), None) => (KEY_VARIABLE, text),
            (None, Some(path)) => match env.read_file(&path) {
                Ok(text) => (KEY_FILE_VARIABLE, Zeroizing::new(text)),
                Err(error) => {
                    return Self::invalid(format!(
                        "{KEY_FILE_VARIABLE}: cannot read the file it names: {}",
                        error.kind()
                    ));
                }
            },
        };
        match Keyring::parse(&text) {
            Ok(keyring) => Self {
                keys: Keys::Ready(keyring),
            },
            Err(error) => Self::invalid(format!("{variable}: {error}")),
        }
    }

    const fn invalid(reason: String) -> Self {
        Self {
            keys: Keys::Invalid(reason),
        }
    }

    fn keyring(&self) -> Result<&Keyring, Unavailable> {
        match &self.keys {
            Keys::None => Err(Unavailable::KeyNotConfigured),
            Keys::Invalid(_) => Err(Unavailable::KeyInvalid),
            Keys::Ready(keyring) => Ok(keyring),
        }
    }

    /// What is wrong with the configured key, for the log and the command line.
    #[must_use]
    pub fn problem(&self) -> Option<&str> {
        match &self.keys {
            Keys::Invalid(reason) => Some(reason),
            Keys::None | Keys::Ready(_) => None,
        }
    }

    /// Encrypts a value for its place under the active key, with a fresh nonce.
    ///
    /// # Errors
    ///
    /// [`SealFailure`]; then there is no ciphertext, and nothing may be stored.
    pub fn seal(&self, place: &Place<'_>, secret: &Secret) -> Result<Sealed, SealFailure> {
        let keyring = self.keyring().map_err(SealFailure::Unavailable)?;
        let mut nonce = [0_u8; NONCE_BYTES];
        getrandom::fill(&mut nonce).map_err(|error| SealFailure::Failed(error.to_string()))?;
        keyring
            .seal_with_nonce(nonce, place, secret)
            .map_err(|error| SealFailure::Failed(error.to_string()))
    }

    /// Opens a stored secret, only where its value is used.
    ///
    /// # Errors
    ///
    /// Why it is unavailable.
    pub fn open(&self, stored: &StoredSecret) -> Result<Secret, Unavailable> {
        self.open_at(&stored.place(), &stored.sealed)
    }

    fn open_at(&self, place: &Place<'_>, sealed: &Sealed) -> Result<Secret, Unavailable> {
        self.keyring()?
            .open(place, sealed)
            .map_err(|error| match error {
                OpenError::UnknownKey => Unavailable::KeyMissing,
                OpenError::Refused => Unavailable::CannotDecrypt,
            })
    }
}

impl SecretCipher for Vault {
    fn seal(&self, place: &Place<'_>, secret: &Secret) -> Result<Sealed, SealFailure> {
        Self::seal(self, place, secret)
    }

    fn open(&self, place: &Place<'_>, sealed: &Sealed) -> Result<Secret, Unavailable> {
        self.open_at(place, sealed)
    }
}

/// Whether a stored secret can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretState {
    /// It is stored and opens.
    Available,
    /// It is stored but cannot be used; `reason` says why. Before it is entered again, check the
    /// settings it belongs to (for the SMTP password `host`, `port` and `security`): somebody may have
    /// changed them in the database, and a new value is sent to that server.
    Unavailable,
}

/// What the API tells about a stored secret: when it was set and under which key, never the value,
/// the ciphertext, a hash or a length.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SecretMeta {
    /// Whether it can be used.
    pub state: SecretState,
    /// Why not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Unavailable>,
    /// When the value was entered (RFC 3339, UTC).
    pub set_at: String,
    /// The id of the key it is encrypted under.
    pub key_id: String,
}

/// The stored secrets of a resource, by field.
///
/// # Errors
///
/// An internal problem for a corrupt timestamp.
pub fn secrets_meta(
    vault: &Vault,
    secrets: &[StoredSecret],
) -> Result<BTreeMap<String, SecretMeta>, Problem> {
    secrets
        .iter()
        .map(|stored| {
            let reason = vault.open(stored).err();
            let meta = SecretMeta {
                state: if reason.is_some() {
                    SecretState::Unavailable
                } else {
                    SecretState::Available
                },
                reason,
                set_at: rfc3339(stored.set_at)?,
                key_id: stored.sealed.key_id.clone(),
            };
            Ok((stored.field.clone(), meta))
        })
        .collect()
}

/// What a write did (or would do) with a stored secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretWriteChange {
    /// There was none; the value is stored now.
    Set,
    /// The value took the place of the stored one. Whether it is another one is not compared.
    Replaced,
    /// The stored value stays.
    Kept,
    /// The stored value was deleted.
    Cleared,
}

/// A secret field and what a write did (or would do) with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SecretFieldChange {
    /// JSON Pointer of the field.
    pub pointer: String,
    /// What happened to the stored value.
    pub change: SecretWriteChange,
}

impl SecretFieldChange {
    /// A change of the field `field`.
    #[must_use]
    pub fn new(field: &str, change: SecretWriteChange) -> Self {
        Self {
            pointer: format!("/{field}"),
            change,
        }
    }
}

impl From<SecretEffect> for SecretFieldChange {
    fn from(effect: SecretEffect) -> Self {
        Self::new(
            effect.field,
            match effect.change {
                SecretChange::Set => SecretWriteChange::Set,
                SecretChange::Replaced => SecretWriteChange::Replaced,
                SecretChange::Kept => SecretWriteChange::Kept,
                SecretChange::Cleared => SecretWriteChange::Cleared,
            },
        )
    }
}

/// What the write of `document` does with each of its secret fields; a value is encrypted here.
///
/// # Errors
///
/// `secrets-not-configured` for a value without a usable key.
pub fn secret_writes<T: Writable>(
    vault: &Vault,
    kind: &str,
    key: &str,
    document: &T,
) -> Result<Vec<SecretWrite>, Problem> {
    T::SECRETS
        .iter()
        .map(|slot| {
            let action = match (slot.get)(document) {
                Some(SecretField::Value(secret)) => {
                    let place = Place {
                        kind,
                        key,
                        field: slot.field,
                        bound: &bound_values(&canonical(document), slot.binding),
                    };
                    SecretAction::Set(vault.seal(&place, secret)?)
                }
                Some(SecretField::Stored) => SecretAction::Keep,
                Some(SecretField::Ref(_)) | None => SecretAction::Clear,
            };
            Ok(SecretWrite {
                field: slot.field,
                binding: slot.binding,
                action,
            })
        })
        .collect()
}

/// The answer to a write whose stored secret cannot be kept.
#[must_use]
pub fn refused(refusal: &SecretRefusal) -> Problem {
    match refusal {
        SecretRefusal::NothingStored { field } => Problem::validation(vec![nothing_stored(field)]),
        SecretRefusal::NeedsReentry { field, changed } => Problem::with_detail(
            ProblemKind::SecretNeedsReentry,
            format!(
                "the stored {field} belongs to the current {}; to change that, send the {field} again (a \"value\") or use a \"ref\"",
                changed.join(" and ")
            ),
        ),
    }
}

/// How many secrets are encrypted under a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct KeyStatus {
    /// The key id.
    pub id: String,
    /// Whether the key is in the key file. Secrets under a key that is not are unavailable.
    pub configured: bool,
    /// How many stored secrets are encrypted under it, the ones of authenticator apps included. The line of an old key can go when this is 0
    /// (and no backup from its time is needed any more).
    pub secrets: u64,
}

/// A stored secret that cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct UnavailableSecret {
    /// Kind of the resource.
    #[schema(example = "settings")]
    pub kind: String,
    /// Key of the resource.
    #[schema(example = "smtp")]
    pub key: String,
    /// The field.
    #[schema(example = "password")]
    pub field: String,
    /// Why.
    pub reason: Unavailable,
}

/// How the secrets of authenticator apps (TOTP) are stored, pending enrolments included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TotpSecretsStatus {
    /// How many are encrypted (and counted in `keys`).
    pub encrypted: u64,
    /// How many are stored in plain text, because the instance had no secrets key when they were
    /// made. They are encrypted at the next start with a key, or by a rewrap.
    pub plain_text: u64,
    /// How many of the encrypted ones cannot be opened: these accounts can only use a recovery code.
    pub unavailable: u64,
    /// Whether the database file may hold plain text, in use or left over from a secret that was
    /// encrypted or deleted since.
    pub plain_text_in_file: bool,
}

/// Whether secrets can be stored, and how many are encrypted under which key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SecretsStatus {
    /// Whether a value can be stored (`{"value": ...}` in a secret field).
    pub writable: bool,
    /// Why not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Unavailable>,
    /// The id of the key that encrypts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_key: Option<String>,
    /// Every key of the key file, the active one first, then the ones only the database names.
    pub keys: Vec<KeyStatus>,
    /// The stored secrets of resources that cannot be used.
    pub unavailable: Vec<UnavailableSecret>,
    /// The secrets of authenticator apps.
    pub totp: TotpSecretsStatus,
}

/// Everything the database has under the keys, still encrypted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stored {
    /// The secrets of resources.
    pub secrets: Vec<StoredSecret>,
    /// The secrets of authenticator apps.
    pub totp: Vec<StoredTotp>,
    /// Whether the file may hold plain text ([`Database::has_plain_text`]).
    pub plain_text_in_file: bool,
}

impl Stored {
    /// Reads it.
    ///
    /// # Errors
    ///
    /// [`DbError`].
    pub fn read(db: &Database) -> Result<Self, DbError> {
        Ok(Self {
            secrets: db.secrets()?,
            totp: db.totp_secrets()?,
            plain_text_in_file: db.has_plain_text()?,
        })
    }

    /// How many of all the secrets cannot be used with the keys of `vault`.
    #[must_use]
    pub fn unavailable_count(&self, vault: &Vault) -> usize {
        unavailable(vault, &self.secrets)
            .len()
            .saturating_add(self.unavailable_totp(vault))
    }

    fn unavailable_totp(&self, vault: &Vault) -> usize {
        self.totp
            .iter()
            .filter(|totp| totp.unavailable(vault).is_some())
            .count()
    }

    fn plain_totp(&self) -> usize {
        self.totp
            .iter()
            .filter(|totp| totp.form == TotpForm::Plain)
            .count()
    }
}

/// A count as the API shows it.
fn shown(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// The stored secrets that cannot be used, each with the reason.
#[must_use]
pub fn unavailable(vault: &Vault, secrets: &[StoredSecret]) -> Vec<UnavailableSecret> {
    secrets
        .iter()
        .filter_map(|stored| {
            vault.open(stored).err().map(|reason| UnavailableSecret {
                kind: stored.kind.clone(),
                key: stored.key.clone(),
                field: stored.field.clone(),
                reason,
            })
        })
        .collect()
}

/// The status of the vault and of everything that is stored.
#[must_use]
pub fn status(vault: &Vault, stored: &Stored) -> SecretsStatus {
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    let totp = stored.totp.iter().filter_map(|totp| match &totp.form {
        TotpForm::Sealed(sealed) => Some(sealed),
        TotpForm::Plain | TotpForm::Damaged => None,
    });
    for sealed in stored
        .secrets
        .iter()
        .map(|secret| &secret.sealed)
        .chain(totp)
    {
        let count = counts.entry(&sealed.key_id).or_default();
        *count = count.saturating_add(1);
    }
    let keyring = vault.keyring();
    let mut keys = Vec::new();
    for id in keyring.iter().flat_map(|keyring| keyring.ids()) {
        keys.push(KeyStatus {
            id: id.to_owned(),
            configured: true,
            secrets: counts.remove(id).unwrap_or(0),
        });
    }
    keys.extend(counts.into_iter().map(|(id, secrets)| KeyStatus {
        id: id.to_owned(),
        configured: false,
        secrets,
    }));
    SecretsStatus {
        writable: keyring.is_ok(),
        reason: keyring.err(),
        active_key: keyring.ok().map(|keyring| keyring.active_id().to_owned()),
        keys,
        unavailable: unavailable(vault, &stored.secrets),
        totp: TotpSecretsStatus {
            encrypted: shown(stored.totp.len().saturating_sub(stored.plain_totp())),
            plain_text: shown(stored.plain_totp()),
            unavailable: shown(stored.unavailable_totp(vault)),
            plain_text_in_file: stored.plain_text_in_file,
        },
    }
}

/// What encrypting again did (or would do).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RewrapResult {
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// The id of the active key: every rewrapped secret is under it now.
    pub active_key: String,
    /// How many secrets were encrypted (again), the ones of authenticator apps included. One that is already under the active key is not
    /// counted.
    pub rewrapped: u64,
    /// How many could not be opened with the keys of the key file, the ones under the active key
    /// included (another key with the same id does not open them); they are as they were.
    /// `GET /api/v1/admin/secrets` lists the ones of resources and counts the ones of authenticator
    /// apps. Configure the right key. Before one is entered again, check the settings it belongs to
    /// (for the SMTP password `host`, `port` and `security`): somebody may have changed them in the
    /// database, and a new value is sent to that server.
    pub failed: u64,
    /// Whether the database file may still hold the plain text of secrets of authenticator apps
    /// from before they were encrypted. After a rewrap it is only true when the clean-up did not
    /// work (the log says why) or a secret could not be encrypted; the next rewrap tries again.
    pub plain_text_in_file: bool,
}

/// Why encrypting again stopped.
#[derive(Debug)]
pub enum RewrapError {
    /// There is no usable key; nothing was changed.
    Unavailable(Unavailable),
    /// The database failed; batches before that are done, and the next run does the rest.
    Database(DbError),
}

impl From<RewrapError> for Problem {
    fn from(error: RewrapError) -> Self {
        match error {
            RewrapError::Unavailable(reason) => not_configured(reason),
            RewrapError::Database(error) => Self::database(&error),
        }
    }
}

/// Encrypts the TOTP secrets of `which`, batch after batch: how many were, and how many could not be.
fn rewrap_totp(
    db: &Database,
    vault: &Vault,
    which: TotpRewrap<'_>,
    ctx: &WriteContext,
) -> Result<(u64, u64), DbError> {
    let (mut rewrapped, mut failed) = (0_u64, 0_u64);
    let mut after = Some(0);
    while let Some(id) = after {
        let batch = db.rewrap_totp(which, id, ctx, vault)?;
        rewrapped = rewrapped.saturating_add(u64::from(batch.rewrapped));
        failed = failed.saturating_add(u64::from(batch.failed));
        after = batch.next;
    }
    Ok((rewrapped, failed))
}

/// Removes the plain text of encrypted and deleted TOTP secrets from the database file. Returns
/// whether some may still be there; a failure is in the log and never stops the caller, because the
/// data is intact and the next start or rewrap tries again.
fn clean_file(db: &Database) -> bool {
    match db.remove_plain_text() {
        Ok(left) => left,
        Err(error) => {
            tracing::warn!(
                target: "stuffcloud::secrets",
                %error,
                "the plain text of old TOTP secrets could not be removed from the database file; the next start or `stuffcloud-app secrets rewrap` tries again"
            );
            true
        }
    }
}

/// The most accounts [`foreign_plain_totp`] names.
const NAMED_ACCOUNTS: usize = 10;

/// What to say about TOTP secrets in plain text that the app did not write
/// ([`Database::foreign_plain_totp`]); `None` when there are none. They are used and encrypted like any
/// other: refusing them would only lock people out, because whoever can write them can also replace a
/// password hash or remove the second factor (ADR 0020 addendum).
///
/// # Errors
///
/// [`DbError`].
pub fn foreign_plain_totp(db: &Database) -> Result<Option<String>, DbError> {
    let accounts = db.foreign_plain_totp()?;
    if accounts.is_empty() {
        return Ok(None);
    }
    let named: Vec<String> = accounts
        .iter()
        .take(NAMED_ACCOUNTS)
        .map(i64::to_string)
        .collect();
    let more = if accounts.len() > NAMED_ACCOUNTS {
        ", ..."
    } else {
        ""
    };
    Ok(Some(format!(
        "{} TOTP secret(s) are in plain text although the app had encrypted all of them: something else wrote to the database, perhaps to replace an authenticator app (accounts with the ids {}{more}). Find out who can write to it; `stuffcloud-app 2fa-reset <login>` switches a second factor off that its owner does not know",
        accounts.len(),
        named.join(", ")
    )))
}

/// Says in the log what [`foreign_plain_totp`] found, before the rows are encrypted and look like
/// all others. Returns whether there was something.
fn warn_about_foreign_plain_totp(db: &Database) -> Result<bool, DbError> {
    let Some(finding) = foreign_plain_totp(db)? else {
        return Ok(false);
    };
    tracing::warn!(target: "stuffcloud::secrets", "{finding}");
    Ok(true)
}

/// Encrypts the TOTP secrets that are stored in plain text and cleans the file, at the start of an
/// instance with a usable key: how many were encrypted. Secrets under an older key stay for
/// [`rewrap`]. It can be stopped and repeated at any time. Without a key it does nothing. Rows in
/// plain text that the app did not write are named in the log first.
///
/// # Errors
///
/// [`DbError`]; batches before that are done.
pub fn protect_totp(db: &Database, vault: &Vault, ctx: &WriteContext) -> Result<u64, DbError> {
    if vault.keyring().is_err() {
        return Ok(0);
    }
    let _warned = warn_about_foreign_plain_totp(db)?;
    let (encrypted, _failed) = rewrap_totp(db, vault, TotpRewrap::PlainText, ctx)?;
    let plain_text_in_file = clean_file(db);
    tracing::info!(
        target: "stuffcloud::secrets",
        encrypted,
        plain_text_in_file,
        "TOTP secrets in plain text encrypted"
    );
    Ok(encrypted)
}

/// Encrypts every secret that is not under the active key again under it, TOTP secrets included, in
/// batches of one transaction each, then removes old plain text from the file. It can be stopped and
/// repeated at any time. The ones that name the active key are opened too and counted as failed when
/// they do not: a new key that got the id of the old one leaves every secret unusable.
///
/// # Errors
///
/// [`RewrapError`].
pub fn rewrap(
    db: &Database,
    vault: &Vault,
    ctx: &WriteContext,
) -> Result<RewrapResult, RewrapError> {
    let active = vault
        .keyring()
        .map_err(RewrapError::Unavailable)?
        .active_id();
    let mut result = RewrapResult {
        dry_run: ctx.dry_run,
        active_key: active.to_owned(),
        rewrapped: 0,
        failed: 0,
        plain_text_in_file: false,
    };
    let reseal = |stored: &StoredSecret| match vault.open(stored) {
        Err(_unavailable) => Reseal::Failed,
        Ok(_same) if stored.sealed.key_id == active => Reseal::Current,
        Ok(secret) => vault
            .seal(&stored.place(), &secret)
            .map_or(Reseal::Failed, Reseal::Sealed),
    };
    let mut after = Some(0);
    while let Some(version) = after {
        let batch = db
            .rewrap_secrets(active, version, ctx, &reseal)
            .map_err(RewrapError::Database)?;
        result.rewrapped = result.rewrapped.saturating_add(u64::from(batch.rewrapped));
        result.failed = result.failed.saturating_add(u64::from(batch.failed));
        after = batch.next;
    }
    let _warned = warn_about_foreign_plain_totp(db).map_err(RewrapError::Database)?;
    let (rewrapped, failed) =
        rewrap_totp(db, vault, TotpRewrap::All { active }, ctx).map_err(RewrapError::Database)?;
    result.rewrapped = result.rewrapped.saturating_add(rewrapped);
    result.failed = result.failed.saturating_add(failed);
    result.plain_text_in_file = if ctx.dry_run {
        db.has_plain_text().map_err(RewrapError::Database)?
    } else {
        clean_file(db)
    };
    Ok(result)
}

/// A new line for the key file with 32 random bytes; `None` when `id` is not a key id.
///
/// # Errors
///
/// What the random source reports.
pub fn generate_key(id: &str) -> Result<Option<Zeroizing<String>>, getrandom::Error> {
    let mut bytes = Zeroizing::new([0_u8; KEY_BYTES]);
    getrandom::fill(&mut *bytes)?;
    Ok(key_line(id, &bytes))
}

/// Says in the log, at the start, what is wrong with the secrets: a key that is not usable (an
/// error), every stored secret of a resource that is unavailable (a warning each), how many TOTP
/// secrets do not open (an error: these people cannot use their authenticator app), and, without a
/// key, that TOTP secrets are stored in plain text (a warning). Returns how many lines it wrote.
pub fn log_problems(vault: &Vault, stored: &Stored) -> usize {
    let mut lines = 0_usize;
    if let Some(problem) = vault.problem() {
        tracing::error!(
            target: "stuffcloud::secrets",
            problem,
            "the secrets key is not usable: no secret can be stored, and stored ones are unavailable"
        );
        lines = lines.saturating_add(1);
    }
    for secret in unavailable(vault, &stored.secrets) {
        tracing::warn!(
            target: "stuffcloud::secrets",
            kind = %secret.kind,
            key = %secret.key,
            field = %secret.field,
            reason = %secret.reason,
            "a stored secret is unavailable, so what needs it is off: its key is missing, or the settings it belongs to were changed, perhaps by a stranger. First check these settings (for the SMTP password host, port and security), because a secret that is entered again is sent to that server; then configure its key, or enter it again"
        );
        lines = lines.saturating_add(1);
    }
    let accounts = stored.unavailable_totp(vault);
    if accounts > 0 {
        tracing::error!(
            target: "stuffcloud::secrets",
            accounts,
            "the TOTP secrets of these accounts do not open, so their authenticator apps do not work: configure the key they were encrypted under; until then a recovery code signs them in, and `stuffcloud-app 2fa-reset <login>` switches the second factor off"
        );
        lines = lines.saturating_add(1);
    }
    if vault.keyring().err() == Some(Unavailable::KeyNotConfigured) {
        tracing::warn!(
            target: "stuffcloud::secrets",
            accounts = stored.plain_totp(),
            "no secrets key is configured, so the TOTP secrets of accounts are stored in plain text: whoever reads the database file or a backup can make their codes. Set STUFFCLOUD_SECRETS_KEY_FILE (`stuffcloud-app secrets generate-key <id>`); the next start encrypts them"
        );
        lines = lines.saturating_add(1);
    }
    lines
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
pub(crate) mod tests;
