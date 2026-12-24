//! Passkeys (WebAuthn, A-04, ADR 0031): everything about them that is a pure rule. The ceremonies
//! themselves (challenges, signatures) are in the `passkey` crate, their storage in `db`.
//!
//! - [`RelyingParty::of`] derives the relying party id and the only accepted origin from the
//!   configured app address, never from a request, and says when an address cannot have passkeys.
//! - [`PasskeyId`] is the public id of a passkey (the natural key of the resource) and
//!   [`PasskeyName`] what the person calls it.
//! - [`PasskeySpec`] is the writable shape of the resource; [`PasskeyLoginOptionsRequest`],
//!   [`PasskeyAssertionRequest`] and [`PasskeyRegistrationRequest`] are the request documents of
//!   the ceremonies. The `credential` member is what
//!   `PublicKeyCredential.toJSON()` of a browser returns: members we do not use are ignored in
//!   it, everything we do use is bounded before it is decoded.
//! - [`keeps_a_login`] is the rule that the last way to log in cannot be removed.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::account::token_field;
use crate::body::{Action, Rule, Writable};
use crate::csrf::{Origin, Scheme};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::second_factor::CHALLENGE_TTL_MS;
use crate::smtp::is_unsafe_char;

/// How long a ceremony can be finished after it was started. As long as a sign-in challenge: a
/// person may have to fetch a security key or a phone.
pub const CEREMONY_TTL_MS: i64 = CHALLENGE_TTL_MS;

/// Most passkeys of one account.
pub const MAX_PASSKEYS_PER_ACCOUNT: usize = 20;

/// Random bytes of a challenge (WebAuthn asks for at least 16).
pub const CHALLENGE_BYTES: usize = 32;

/// Random bytes of a user handle: the most WebAuthn allows, as it recommends.
pub const USER_HANDLE_BYTES: usize = 64;

/// Random bytes of the public id of a passkey.
pub const PASSKEY_ID_BYTES: usize = 16;

/// Longest credential id in bytes (WebAuthn, section 4).
pub const MAX_CREDENTIAL_ID_BYTES: usize = 1023;

/// Most characters of a passkey's name.
pub const MAX_PASSKEY_NAME_CHARS: usize = 64;

/// Longest base64url text of a credential id: 1023 bytes.
const MAX_ID_TEXT: usize = 1364;
/// Longest base64url text of the client data (a few hundred bytes in practice).
const MAX_CLIENT_DATA_TEXT: usize = 4096;
/// Longest base64url text of an attestation object. We ask for none, but a client may send a
/// certificate chain all the same.
const MAX_ATTESTATION_TEXT: usize = 32_768;
/// Longest base64url text of authenticator data and of a signature.
const MAX_ASSERTION_TEXT: usize = 2048;
/// Longest base64url text of a user handle: 64 bytes.
const MAX_USER_HANDLE_TEXT: usize = 86;
/// Most transports a client may name.
const MAX_TRANSPORTS: usize = 16;

/// The transports WebAuthn names; others are not stored.
pub const TRANSPORTS: [&str; 6] = ["ble", "hybrid", "internal", "nfc", "smart-card", "usb"];

/// The known transports among `named`, each once, in the order of [`TRANSPORTS`].
#[must_use]
pub fn known_transports(named: &[String]) -> Vec<&'static str> {
    TRANSPORTS
        .into_iter()
        .filter(|known| named.iter().any(|name| name == known))
        .collect()
}

/// Whether an account can still log in when it is left with a password, a passkey of the current app
/// address, or an account at the provider of the settings (ADR 0043).
#[must_use]
pub const fn keeps_a_login(
    has_password: bool,
    usable_passkey: bool,
    usable_identity: bool,
) -> bool {
    has_password || usable_passkey || usable_identity
}

/// Why an app address cannot have passkeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoPasskeys {
    /// The host is an IP address (or not a domain name): WebAuthn wants a domain.
    NotADomain,
    /// `http` on a host other than `localhost`: a browser offers WebAuthn only in a secure context.
    NotSecure,
}

impl fmt::Display for NoPasskeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotADomain => {
                "passkeys need an app address with a domain name, not an IP address"
            }
            Self::NotSecure => {
                "passkeys need an app address with https:// (http:// works only on localhost)"
            }
        })
    }
}

impl std::error::Error for NoPasskeys {}

/// The relying party of the instance: what every passkey is bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelyingParty {
    id: String,
    origin: String,
}

/// Whether a host is a domain name for WebAuthn: labels without an empty one, and a last label
/// that no browser reads as a number (`192.0.2.1`, `127.1` and `0x7f000001` are IP addresses).
fn is_domain(host: &str) -> bool {
    let last = host.rsplit('.').next().unwrap_or(host);
    let hex = last
        .strip_prefix("0x")
        .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()));
    !host.starts_with('[')
        && host.split('.').all(|label| !label.is_empty())
        && !hex
        && !last.bytes().all(|byte| byte.is_ascii_digit())
}

/// Whether a host is this machine for a browser (a secure context also with `http`).
fn is_localhost(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost")
}

impl RelyingParty {
    /// The relying party of the app address: its host is the relying party id, and the address
    /// itself the only origin a ceremony is accepted from.
    ///
    /// # Errors
    ///
    /// [`NoPasskeys`] for an address no browser offers WebAuthn on.
    pub fn of(app: &Origin) -> Result<Self, NoPasskeys> {
        if !is_domain(app.host()) {
            return Err(NoPasskeys::NotADomain);
        }
        if app.scheme() == Scheme::Http && !is_localhost(app.host()) {
            return Err(NoPasskeys::NotSecure);
        }
        Ok(Self {
            id: app.host().to_owned(),
            origin: app.to_string(),
        })
    }

    /// The relying party id: the host, without scheme and port.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The one origin a ceremony may come from, as a browser writes it.
    #[must_use]
    pub fn origin(&self) -> &str {
        &self.origin
    }
}

/// The public id of a passkey: random, not derived from the credential.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PasskeyId([u8; PASSKEY_ID_BYTES]);

impl PasskeyId {
    /// The id of fresh random bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; PASSKEY_ID_BYTES]) -> Self {
        Self(bytes)
    }

    /// Parses the text form: exactly 32 lowercase hexadecimal digits. `None` for anything else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.as_bytes();
        if digits.len() != PASSKEY_ID_BYTES.saturating_mul(2)
            || !digits
                .iter()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return None;
        }
        u128::from_str_radix(text, 16)
            .ok()
            .map(|value| Self(value.to_be_bytes()))
    }
}

impl fmt::Display for PasskeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", u128::from_be_bytes(self.0))
    }
}

/// What a person calls a passkey ("Phone", "Blue key").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasskeyName(String);

/// Why a text is not a passkey name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PasskeyNameError {
    /// Empty, or more than [`MAX_PASSKEY_NAME_CHARS`] characters.
    Length,
    /// White space at the start or the end.
    Edges,
    /// A control or invisible formatting character.
    Character,
}

impl fmt::Display for PasskeyNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length => write!(
                f,
                "the name must have 1 to {MAX_PASSKEY_NAME_CHARS} characters"
            ),
            Self::Edges => f.write_str("the name must not start or end with white space"),
            Self::Character => {
                f.write_str("the name has a control or invisible formatting character")
            }
        }
    }
}

impl std::error::Error for PasskeyNameError {}

impl PasskeyName {
    /// Parses a name.
    ///
    /// # Errors
    ///
    /// The first rule it breaks, in the order of [`PasskeyNameError`].
    pub fn parse(text: &str) -> Result<Self, PasskeyNameError> {
        if text.is_empty() || text.chars().count() > MAX_PASSKEY_NAME_CHARS {
            return Err(PasskeyNameError::Length);
        }
        if text.trim() != text {
            return Err(PasskeyNameError::Edges);
        }
        if text.chars().any(is_unsafe_char) {
            return Err(PasskeyNameError::Character);
        }
        Ok(Self(text.to_owned()))
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The field errors of a name in the member `name`.
fn name_errors(name: &str) -> Vec<FieldError> {
    PasskeyName::parse(name)
        .err()
        .map(|error| {
            FieldError::new(
                JsonPointer::root().key("name"),
                FieldErrorCode::InvalidValue,
                error.to_string(),
            )
        })
        .into_iter()
        .collect()
}

/// `PUT /api/v1/account/passkeys/{id}`: what can be changed about a passkey.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct PasskeySpec {
    /// What the person calls it: 1 to 64 characters.
    #[cfg_attr(feature = "openapi", schema(example = "Phone"))]
    pub name: String,
}

impl Writable for PasskeySpec {
    const FIELDS: &'static [&'static str] = &["name"];
    const RULES: &'static [Rule<Self>] = &[|spec| name_errors(&spec.name)];
}

/// The bounds of a base64url member: 1 to `max` characters of the URL-safe alphabet without
/// padding.
fn encoded(text: &str, max: usize, at: &JsonPointer, errors: &mut Vec<FieldError>) {
    let valid = (1..=max).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    if !valid {
        errors.push(FieldError::new(
            at.clone(),
            FieldErrorCode::InvalidValue,
            format!("must be 1 to {max} characters of unpadded base64url"),
        ));
    }
}

/// The checks both kinds of credential share: the id and the type.
fn credential_errors(id: &str, kind: &str, at: &JsonPointer, errors: &mut Vec<FieldError>) {
    encoded(id, MAX_ID_TEXT, &at.key("id"), errors);
    if kind != "public-key" {
        errors.push(FieldError::new(
            at.key("type"),
            FieldErrorCode::InvalidValue,
            "must be \"public-key\"",
        ));
    }
}

/// The answer of an authenticator that made a passkey (`AuthenticatorAttestationResponseJSON`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AttestationAnswer {
    /// The client data, base64url.
    #[serde(rename = "clientDataJSON")]
    pub client_data_json: String,
    /// The attestation object, base64url.
    #[serde(rename = "attestationObject")]
    pub attestation_object: String,
    /// How the authenticator can be reached; unknown names are ignored.
    #[serde(default)]
    pub transports: Vec<String>,
}

/// A new passkey as `PublicKeyCredential.toJSON()` returns it; other members are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewCredential {
    /// The credential id, base64url.
    pub id: String,
    /// Always `public-key`.
    #[serde(rename = "type")]
    #[cfg_attr(feature = "openapi", schema(example = "public-key"))]
    pub kind: String,
    /// What the authenticator answered.
    pub response: AttestationAnswer,
}

impl NewCredential {
    fn check(&self, errors: &mut Vec<FieldError>) {
        let at = JsonPointer::root().key("credential");
        credential_errors(&self.id, &self.kind, &at, errors);
        let answer = at.key("response");
        encoded(
            &self.response.client_data_json,
            MAX_CLIENT_DATA_TEXT,
            &answer.key("clientDataJSON"),
            errors,
        );
        encoded(
            &self.response.attestation_object,
            MAX_ATTESTATION_TEXT,
            &answer.key("attestationObject"),
            errors,
        );
        if self.response.transports.len() > MAX_TRANSPORTS {
            errors.push(FieldError::new(
                answer.key("transports"),
                FieldErrorCode::InvalidValue,
                format!("must have at most {MAX_TRANSPORTS} entries"),
            ));
        }
    }
}

/// The answer of an authenticator that signed (`AuthenticatorAssertionResponseJSON`).
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AssertionAnswer {
    /// The client data, base64url.
    #[serde(rename = "clientDataJSON")]
    pub client_data_json: String,
    /// The authenticator data, base64url.
    #[serde(rename = "authenticatorData")]
    pub authenticator_data: String,
    /// The signature, base64url.
    pub signature: String,
    /// The user handle, base64url: how a login without a name finds the account.
    #[serde(rename = "userHandle", default)]
    pub user_handle: Option<String>,
}

/// Shows no field: together they complete a login while the ceremony is open.
impl fmt::Debug for AssertionAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AssertionAnswer").finish_non_exhaustive()
    }
}

/// A signature of a passkey as `PublicKeyCredential.toJSON()` returns it; other members are
/// ignored.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SignedCredential {
    /// The credential id, base64url.
    pub id: String,
    /// Always `public-key`.
    #[serde(rename = "type")]
    #[cfg_attr(feature = "openapi", schema(example = "public-key"))]
    pub kind: String,
    /// What the authenticator answered.
    pub response: AssertionAnswer,
}

impl SignedCredential {
    fn check(&self, errors: &mut Vec<FieldError>) {
        let at = JsonPointer::root().key("credential");
        credential_errors(&self.id, &self.kind, &at, errors);
        let answer = at.key("response");
        for (text, max, name) in [
            (
                Some(&self.response.client_data_json),
                MAX_CLIENT_DATA_TEXT,
                "clientDataJSON",
            ),
            (
                Some(&self.response.authenticator_data),
                MAX_ASSERTION_TEXT,
                "authenticatorData",
            ),
            (
                Some(&self.response.signature),
                MAX_ASSERTION_TEXT,
                "signature",
            ),
            (
                self.response.user_handle.as_ref(),
                MAX_USER_HANDLE_TEXT,
                "userHandle",
            ),
        ] {
            if let Some(text) = text {
                encoded(text, max, &answer.key(name), errors);
            }
        }
    }
}

/// `POST /api/v1/auth/passkey/options`: starts a login with a passkey.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct PasskeyLoginOptionsRequest {
    /// The challenge of the password step (the 202 answer of `POST /api/v1/auth/login`), when the
    /// passkey is its second step. Left out for a login with a passkey alone.
    #[serde(default)]
    pub challenge: Option<String>,
}

/// Shows no field: the challenge is half a login.
impl fmt::Debug for PasskeyLoginOptionsRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyLoginOptionsRequest")
            .finish_non_exhaustive()
    }
}

impl Action for PasskeyLoginOptionsRequest {
    const REQUIRED: &'static [&'static str] = &[];
    const OPTIONAL: &'static [&'static str] = &["challenge"];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        if let Some(challenge) = &self.challenge {
            token_field(challenge, "challenge", &mut errors);
        }
        errors
    }
}

/// `POST /api/v1/auth/passkey` and `POST /api/v1/auth/step-up/passkey`: the signature that
/// finishes the ceremony.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct PasskeyAssertionRequest {
    /// The `ceremony` of the options.
    pub ceremony: String,
    /// What `navigator.credentials.get()` returned, as `toJSON()` writes it.
    pub credential: SignedCredential,
}

/// Shows no field.
impl fmt::Debug for PasskeyAssertionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyAssertionRequest")
            .finish_non_exhaustive()
    }
}

impl Action for PasskeyAssertionRequest {
    const REQUIRED: &'static [&'static str] = &["ceremony", "credential"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        token_field(&self.ceremony, "ceremony", &mut errors);
        self.credential.check(&mut errors);
        errors
    }
}

/// `POST /api/v1/account/passkeys`: the new passkey that finishes the registration.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct PasskeyRegistrationRequest {
    /// The `ceremony` of the options.
    pub ceremony: String,
    /// What the person calls the passkey: 1 to 64 characters.
    #[cfg_attr(feature = "openapi", schema(example = "Phone"))]
    pub name: String,
    /// What `navigator.credentials.create()` returned, as `toJSON()` writes it.
    pub credential: NewCredential,
}

/// Leaves the ceremony token out.
impl fmt::Debug for PasskeyRegistrationRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyRegistrationRequest")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Action for PasskeyRegistrationRequest {
    const REQUIRED: &'static [&'static str] = &["ceremony", "name", "credential"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        token_field(&self.ceremony, "ceremony", &mut errors);
        errors.extend(name_errors(&self.name));
        self.credential.check(&mut errors);
        errors
    }
}

#[cfg(test)]
#[path = "passkey_tests.rs"]
mod tests;
