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
//! Messages here name variables, key ids, resources and fields, never a value, a key or a piece of
//! the key file.

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;
use stuffcloud_core::body::Writable;
use stuffcloud_core::keyring::{KEY_BYTES, Keyring, NONCE_BYTES, Place, Sealed, key_line};
use stuffcloud_core::secret::{Secret, SecretField, nothing_stored};
use stuffcloud_db::{
    Database, DbError, SecretAction, SecretChange, SecretEffect, SecretRefusal, SecretWrite,
    StoredSecret, WriteContext,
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

/// Why a stored secret cannot be used, or no value can be stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unavailable {
    /// The instance has no secrets key.
    KeyNotConfigured,
    /// The secrets key of the instance cannot be read or is not valid; the log says why.
    KeyInvalid,
    /// The key this secret was encrypted under is not in the key file.
    KeyMissing,
    /// The secret does not decrypt: the key with its id is another one, or the stored bytes were
    /// changed.
    CannotDecrypt,
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::KeyNotConfigured => "the instance has no secrets key",
            Self::KeyInvalid => "the secrets key of the instance is not valid",
            Self::KeyMissing => "the key it was encrypted under is not in the key file",
            Self::CannotDecrypt => {
                "it does not decrypt (another key with the same id, or changed bytes)"
            }
        })
    }
}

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

/// Why a value could not be encrypted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SealFailure {
    /// There is no usable key.
    Unavailable(Unavailable),
    /// The random source or the cipher failed.
    Failed(String),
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
                        "{KEY_FILE_VARIABLE}: cannot read the file {path:?}: {}",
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
        use stuffcloud_core::keyring::OpenError;
        self.keyring()?
            .open(&stored.place(), &stored.sealed)
            .map_err(|error| match error {
                OpenError::UnknownKey => Unavailable::KeyMissing,
                OpenError::Refused => Unavailable::CannotDecrypt,
            })
    }
}

/// Whether a stored secret can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretState {
    /// It is stored and opens.
    Available,
    /// It is stored but cannot be used; `reason` says why. Enter it again or use a reference.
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
    /// How many stored secrets are encrypted under it. The line of an old key can go when this is 0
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
    /// The stored secrets that cannot be used.
    pub unavailable: Vec<UnavailableSecret>,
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
pub fn status(vault: &Vault, secrets: &[StoredSecret]) -> SecretsStatus {
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for stored in secrets {
        let count = counts.entry(&stored.sealed.key_id).or_default();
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
        unavailable: unavailable(vault, secrets),
    }
}

/// What encrypting again did (or would do).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RewrapResult {
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// The id of the active key: every rewrapped secret is under it now.
    pub active_key: String,
    /// How many secrets were encrypted again. One that is already under the active key is not
    /// counted.
    pub rewrapped: u64,
    /// How many could not be opened with any key of the key file; they are as they were
    /// (`GET /api/v1/admin/secrets` lists them).
    pub failed: u64,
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

/// Encrypts every secret that is not under the active key again under it, in batches of one
/// transaction each. It can be stopped and repeated at any time.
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
    };
    let reseal = |stored: &StoredSecret| {
        let secret = vault.open(stored).ok()?;
        vault.seal(&stored.place(), &secret).ok()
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
/// error), and every stored secret that is unavailable (a warning each). Returns how many lines it
/// wrote.
pub fn log_problems(vault: &Vault, secrets: &[StoredSecret]) -> usize {
    let mut lines = 0_usize;
    if let Some(problem) = vault.problem() {
        tracing::error!(
            target: "stuffcloud::secrets",
            problem,
            "the secrets key is not usable: no secret can be stored, and stored ones are unavailable"
        );
        lines = lines.saturating_add(1);
    }
    for secret in unavailable(vault, secrets) {
        tracing::warn!(
            target: "stuffcloud::secrets",
            kind = %secret.kind,
            key = %secret.key,
            field = %secret.field,
            reason = %secret.reason,
            "a stored secret is unavailable, so what needs it is off: configure its key, or enter it again"
        );
        lines = lines.saturating_add(1);
    }
    lines
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
pub(crate) mod tests;
