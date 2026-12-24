//! Passkeys (A-04, SPEC 6, ADR 0031): the relying party of this instance, the options a browser
//! gets, and the operations on stored passkeys that the routes ([`crate::passkey_api`]) and the
//! command line (`stuffcloud-app passkey`) share.
//!
//! The relying party id and the origin come from `STUFFCLOUD_APP_URL` alone. When the host of that
//! address changes, the passkeys made before do not work at the new one (a browser binds them to the
//! host); they stay listed with `usable: false`, and work again when the address comes back. A
//! change of the port or, on localhost, the scheme keeps them. An address without a domain name, or
//! with `http` anywhere but on localhost, has no passkeys: every ceremony answers
//! `409 passkeys-unavailable` and `GET /api/v1/features` says so.

use std::fmt;

use serde::Serialize;
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::passkey::{
    CEREMONY_TTL_MS, CHALLENGE_BYTES, NoPasskeys, PasskeyId, PasskeyName, PasskeySpec,
    RelyingParty, USER_HANDLE_BYTES,
};
use stuffcloud_db::{
    Database, Passkey, PasskeyRemoval, PasskeyRename, Preconditions, Rotation, User, WriteContext,
};
use stuffcloud_passkey::{ALGORITHMS, Verifier, can_check, encode};
use utoipa::ToSchema;

use crate::auth::session_ended;
use crate::ceremonies::Ceremonies;
use crate::problem::{Problem, ProblemKind};
use crate::resource::{FieldChange, WriteChange, diff, rfc3339};

/// The relying party of the instance with what checks its ceremonies.
#[derive(Debug)]
pub struct Site {
    /// The relying party.
    pub party: RelyingParty,
    /// Its verifier.
    pub verifier: Verifier,
}

/// The passkey part of the state: the relying party, if the app address can have one, and the open
/// ceremonies.
#[derive(Debug)]
pub struct Passkeys {
    site: Result<Site, NoPasskeys>,
    ceremonies: Ceremonies,
}

impl Passkeys {
    /// For the app address `app`.
    #[must_use]
    pub fn new(app: &Origin) -> Self {
        Self {
            site: RelyingParty::of(app).map(|party| Site {
                verifier: Verifier::new(&party),
                party,
            }),
            ceremonies: Ceremonies::default(),
        }
    }

    /// The relying party.
    ///
    /// # Errors
    ///
    /// `409 passkeys-unavailable` when the app address cannot have passkeys.
    pub fn site(&self) -> Result<&Site, Problem> {
        self.site.as_ref().map_err(|reason| {
            Problem::with_detail(ProblemKind::PasskeysUnavailable, reason.to_string())
        })
    }

    /// The relying party id, when there is one.
    #[must_use]
    pub fn rp_id(&self) -> Option<&str> {
        self.site.as_ref().ok().map(|site| site.party.id())
    }

    /// The open ceremonies.
    #[must_use]
    pub const fn ceremonies(&self) -> &Ceremonies {
        &self.ceremonies
    }
}

/// The relying party in the options of a registration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RelyingPartyEntity {
    /// The relying party id: the host of the app address.
    #[schema(example = "app.example.com")]
    pub id: String,
    /// What the browser shows: the same host.
    pub name: String,
}

/// The account in the options of a registration.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PasskeyUser {
    /// The user handle, base64url: random, the same for every passkey of the account.
    pub id: String,
    /// The login name, for the list of accounts of the authenticator.
    pub name: String,
    /// The login name.
    #[serde(rename = "displayName")]
    pub display_name: String,
}

/// Leaves the user handle out.
impl fmt::Debug for PasskeyUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyUser")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// A key type a new passkey may have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct KeyParameters {
    /// Always `public-key`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The COSE number of the algorithm.
    #[schema(example = -7)]
    pub alg: i64,
}

/// A passkey the browser is told about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CredentialReference {
    /// Always `public-key`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The credential id, base64url.
    pub id: String,
    /// How its authenticator can be reached.
    pub transports: Vec<String>,
}

/// What the authenticator has to be able to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AuthenticatorRequirements {
    /// Always `required`: the login does not ask for a name.
    #[serde(rename = "residentKey")]
    pub resident_key: String,
    /// Always `true`: the same for browsers that know only this member.
    #[serde(rename = "requireResidentKey")]
    pub require_resident_key: bool,
    /// Always `required`: a PIN, a fingerprint or a face.
    #[serde(rename = "userVerification")]
    pub user_verification: String,
}

/// `PublicKeyCredentialCreationOptionsJSON`: hand it to
/// `PublicKeyCredential.parseCreationOptionsFromJSON()`.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CreationOptions {
    /// The relying party.
    pub rp: RelyingPartyEntity,
    /// The account.
    pub user: PasskeyUser,
    /// The challenge, base64url.
    pub challenge: String,
    /// The key types, the preferred first.
    #[serde(rename = "pubKeyCredParams")]
    pub parameters: Vec<KeyParameters>,
    /// Milliseconds the browser waits.
    pub timeout: i64,
    /// The passkeys the account has: an authenticator with one of them makes no second one.
    #[serde(rename = "excludeCredentials")]
    pub exclude_credentials: Vec<CredentialReference>,
    /// What the authenticator has to be able to do.
    #[serde(rename = "authenticatorSelection")]
    pub authenticator_selection: AuthenticatorRequirements,
    /// Always `none`: we do not ask who made the authenticator.
    pub attestation: String,
}

/// Leaves the challenge out.
impl fmt::Debug for CreationOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreationOptions")
            .field("rp", &self.rp)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// `PublicKeyCredentialRequestOptionsJSON`: hand it to
/// `PublicKeyCredential.parseRequestOptionsFromJSON()`.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RequestOptions {
    /// The challenge, base64url.
    pub challenge: String,
    /// Milliseconds the browser waits.
    pub timeout: i64,
    /// The relying party id.
    #[serde(rename = "rpId")]
    #[schema(example = "app.example.com")]
    pub rp_id: String,
    /// The passkeys that may answer; empty for a login without a name (the browser offers those it
    /// has).
    #[serde(rename = "allowCredentials")]
    pub allow_credentials: Vec<CredentialReference>,
    /// Always `required`.
    #[serde(rename = "userVerification")]
    pub user_verification: String,
}

/// Leaves the challenge out.
impl fmt::Debug for RequestOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RequestOptions")
            .field("rp_id", &self.rp_id)
            .finish_non_exhaustive()
    }
}

/// The value of every `userVerification` and `residentKey` member.
const REQUIRED: &str = "required";
/// The type of every WebAuthn credential.
const PUBLIC_KEY: &str = "public-key";

/// Whether a stored passkey logs in now: it was made for the relying party `rp_id` of the app
/// address, and its key is of a kind we can check (ADR 0034 took Ed25519 away). One that does not
/// stays in the list and keeps the second step on, but it is no way to log in: the browser is not told
/// about it, so its device can be added again.
#[must_use]
pub fn is_usable(passkey: &Passkey, rp_id: Option<&str>) -> bool {
    rp_id == Some(passkey.rp_id.as_str()) && can_check(&passkey.public_key)
}

/// The passkeys of `stored` that log in at the relying party `rp_id`, as a browser is told them.
#[must_use]
pub fn references(stored: &[Passkey], rp_id: &str) -> Vec<CredentialReference> {
    stored
        .iter()
        .filter(|passkey| is_usable(passkey, Some(rp_id)))
        .map(|passkey| CredentialReference {
            kind: PUBLIC_KEY.to_owned(),
            id: encode(&passkey.credential_id),
            transports: passkey.transports.clone(),
        })
        .collect()
}

/// The options of a registration.
#[must_use]
pub fn creation_options(
    party: &RelyingParty,
    login: &str,
    user_handle: &[u8; USER_HANDLE_BYTES],
    challenge: &[u8; CHALLENGE_BYTES],
    stored: &[Passkey],
) -> CreationOptions {
    CreationOptions {
        rp: RelyingPartyEntity {
            id: party.id().to_owned(),
            name: party.id().to_owned(),
        },
        user: PasskeyUser {
            id: encode(user_handle),
            name: login.to_owned(),
            display_name: login.to_owned(),
        },
        challenge: encode(challenge),
        parameters: ALGORITHMS
            .into_iter()
            .map(|alg| KeyParameters {
                kind: PUBLIC_KEY.to_owned(),
                alg,
            })
            .collect(),
        timeout: CEREMONY_TTL_MS,
        exclude_credentials: references(stored, party.id()),
        authenticator_selection: AuthenticatorRequirements {
            resident_key: REQUIRED.to_owned(),
            require_resident_key: true,
            user_verification: REQUIRED.to_owned(),
        },
        attestation: "none".to_owned(),
    }
}

/// The options of a login or step-up.
#[must_use]
pub fn request_options(
    party: &RelyingParty,
    challenge: &[u8; CHALLENGE_BYTES],
    allowed: &[Passkey],
) -> RequestOptions {
    RequestOptions {
        challenge: encode(challenge),
        timeout: CEREMONY_TTL_MS,
        rp_id: party.id().to_owned(),
        allow_credentials: references(allowed, party.id()),
        user_verification: REQUIRED.to_owned(),
    }
}

/// What the server says about a passkey; a client cannot write it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PasskeyMeta {
    /// The key of the resource: 32 hexadecimal digits.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub id: String,
    /// The strong entity tag, for `If-Match`.
    pub etag: String,
    /// When it was added (RFC 3339, UTC).
    pub created_at: String,
    /// When it was last renamed (RFC 3339, UTC).
    pub updated_at: String,
    /// The last login or step-up with it (RFC 3339, UTC).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
    /// Whether it was synced between devices (a cloud keychain) at its last use; a passkey that is
    /// not is lost with its device.
    pub synced: bool,
    /// The host it was made for.
    #[schema(example = "app.example.com")]
    pub rp_id: String,
    /// Whether it logs in: false after the host of the app address changed, and for a passkey with a
    /// key this version cannot check (Ed25519). Remove such a passkey and add its device again.
    pub usable: bool,
}

/// `GET /api/v1/account/passkeys/{id}`: never a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PasskeyDocument {
    /// The writable shape.
    #[serde(flatten)]
    pub body: PasskeySpec,
    /// What the server adds.
    pub meta: PasskeyMeta,
}

/// `GET /api/v1/account/passkeys`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PasskeyList {
    /// The passkeys, oldest first.
    pub passkeys: Vec<PasskeyDocument>,
}

/// The answer to a change of a passkey.
#[derive(Clone, PartialEq, Serialize, ToSchema)]
pub struct PasskeyWritten {
    /// What happened (or would, in a dry run).
    pub result: WriteChange,
    /// Whether nothing was changed because it was a dry run.
    pub dry_run: bool,
    /// The fields that changed.
    pub diff: Vec<FieldChange>,
    /// The passkey after the write; absent after a removal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<PasskeyDocument>,
    /// After a removal: send this in the `X-CSRF-Token` header of every write from now on; the
    /// matching cookie is set by the answer. The CSRF token of the request no longer works.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub csrf_token: Option<String>,
}

/// Leaves the CSRF token out.
impl fmt::Debug for PasskeyWritten {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyWritten")
            .field("result", &self.result)
            .field("dry_run", &self.dry_run)
            .field("diff", &self.diff)
            .field("resource", &self.resource)
            .finish_non_exhaustive()
    }
}

/// The document of a stored passkey, seen from the relying party `rp_id`.
///
/// # Errors
///
/// An internal problem for a corrupt timestamp.
pub fn document(passkey: &Passkey, rp_id: Option<&str>) -> Result<PasskeyDocument, Problem> {
    Ok(PasskeyDocument {
        body: PasskeySpec {
            name: passkey.name.clone(),
        },
        meta: PasskeyMeta {
            id: passkey.public_id.to_string(),
            etag: format!("\"{}\"", passkey.etag()),
            created_at: rfc3339(passkey.created_at)?,
            updated_at: rfc3339(passkey.updated_at)?,
            last_used_at: passkey.last_used_at.map(rfc3339).transpose()?,
            synced: passkey.backed_up,
            rp_id: passkey.rp_id.clone(),
            usable: is_usable(passkey, rp_id),
        },
    })
}

fn not_found() -> Problem {
    Problem::with_detail(
        ProblemKind::NotFound,
        "the account has no passkey with this id",
    )
}

/// The id in a path or an argument; a text that is no id is one nobody has.
fn id_of(text: &str) -> Result<PasskeyId, Problem> {
    PasskeyId::parse(text).ok_or_else(not_found)
}

fn precondition_failed() -> Problem {
    Problem::with_detail(
        ProblemKind::PreconditionFailed,
        "the passkey does not match If-Match / If-None-Match; read it again and retry",
    )
}

/// The passkeys of an account.
///
/// # Errors
///
/// 500 when the database fails.
pub fn list(db: &Database, user: &User, rp_id: Option<&str>) -> Result<PasskeyList, Problem> {
    Ok(PasskeyList {
        passkeys: db
            .passkeys(user.id)
            .map_err(|error| Problem::database(&error))?
            .iter()
            .map(|passkey| document(passkey, rp_id))
            .collect::<Result<_, _>>()?,
    })
}

/// One passkey of an account.
///
/// # Errors
///
/// 404, 500.
pub fn read(
    db: &Database,
    user: &User,
    id: &str,
    rp_id: Option<&str>,
) -> Result<PasskeyDocument, Problem> {
    let passkey = db
        .passkey(user.id, id_of(id)?)
        .map_err(|error| Problem::database(&error))?
        .ok_or_else(not_found)?;
    document(&passkey, rp_id)
}

/// The JSON of what a client can write about a passkey, for the diff.
fn writable(name: &str) -> serde_json::Value {
    serde_json::json!({ "name": name })
}

/// The writable fields, for the diff.
const FIELDS: &[&str] = &["name"];

/// Renames a passkey.
///
/// # Errors
///
/// 404, 412, 422, 500, and what [`Problem::database`] says when the caller is gone.
pub fn rename(
    db: &Database,
    user: &User,
    id: &str,
    spec: &PasskeySpec,
    preconditions: &Preconditions,
    ctx: &WriteContext,
    rp_id: Option<&str>,
) -> Result<PasskeyWritten, Problem> {
    let id = id_of(id)?;
    // The document was validated when it was read; this cannot fail for one that was.
    let name = PasskeyName::parse(&spec.name)
        .map_err(|_invalid| Problem::validation(stuffcloud_core::body::Writable::validate(spec)))?;
    match db
        .rename_passkey(user.id, id, &name, preconditions, ctx)
        .map_err(|error| Problem::database(&error))?
    {
        PasskeyRename::Written {
            change,
            previous,
            current,
        } => Ok(PasskeyWritten {
            result: change.into(),
            dry_run: ctx.dry_run,
            diff: diff(
                FIELDS,
                Some(&writable(&previous.name)),
                Some(&writable(&current.name)),
            ),
            resource: Some(document(&current, rp_id)?),
            csrf_token: None,
        }),
        PasskeyRename::Unknown => Err(not_found()),
        PasskeyRename::PreconditionFailed => Err(precondition_failed()),
    }
}

/// The last factor that can pass a second step that stays on is not taken away (ADR 0042).
pub(crate) fn last_second_factor() -> Problem {
    Problem::with_detail(
        ProblemKind::LastSecondFactor,
        "nothing else could pass the second step, which a passkey that cannot be used here keeps on: renew the recovery codes or remove that passkey first",
    )
}

/// Removes a passkey. `keep` is the session that stays, with its new tokens.
///
/// # Errors
///
/// 404, 409 (`last-login-method`, `last-second-factor`), 412, 500, and what [`Problem::database`] says when the caller
/// is gone.
pub fn remove(
    db: &Database,
    user: &User,
    id: &str,
    preconditions: &Preconditions,
    keep: Option<(i64, Rotation)>,
    ctx: &WriteContext,
    rp_id: Option<&str>,
) -> Result<PasskeyWritten, Problem> {
    match db
        .delete_passkey(
            user.id,
            id_of(id)?,
            &|passkey| is_usable(passkey, rp_id),
            preconditions,
            keep,
            ctx,
        )
        .map_err(|error| Problem::database(&error))?
    {
        PasskeyRemoval::Deleted { previous } => Ok(PasskeyWritten {
            result: WriteChange::Deleted,
            dry_run: ctx.dry_run,
            diff: diff(FIELDS, Some(&writable(&previous.name)), None),
            resource: None,
            csrf_token: None,
        }),
        PasskeyRemoval::Unknown => Err(not_found()),
        PasskeyRemoval::PreconditionFailed => Err(precondition_failed()),
        PasskeyRemoval::LastLogin => Err(Problem::with_detail(
            ProblemKind::LastLoginMethod,
            "this passkey is the only way left to log in: set a password (a reset link does it) or add another passkey first",
        )),
        PasskeyRemoval::LastSecondFactor => Err(last_second_factor()),
        PasskeyRemoval::NoSession => Err(session_ended()),
    }
}

#[cfg(test)]
#[path = "passkeys_tests.rs"]
pub(crate) mod tests;
