//! The answer of the token endpoint and the ID token in it (OpenID Connect Core 1.0, sections 3.1.3.3
//! and 3.1.3.7).

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Validation, decode};
use serde_json::{Map, Value};
use stuffcloud_core::account::Email;
use stuffcloud_core::oidc::ProviderUrl;
use stuffcloud_core::secret::Secret;
use stuffcloud_core::token::{Token, constant_time_eq};

use crate::json::{object, text};
use crate::keys::{KeySet, algorithm};

/// Longest ID token in bytes. A person in hundreds of groups fits.
pub const MAX_ID_TOKEN_LEN: usize = 32_768;

/// How far the clocks of the provider and this server may be apart, in milliseconds.
pub const SKEW_MS: i64 = 60_000;

/// Longest subject in bytes (section 2).
pub const MAX_SUBJECT_LEN: usize = 255;

/// Longest name of a person taken over, in bytes.
const MAX_NAME_LEN: usize = 320;

/// Why an ID token is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// Not a signed token of the form we read, or a claim has the wrong type.
    Malformed,
    /// Signed with an algorithm we do not take (`none` and HMAC included).
    Algorithm,
    /// No key of the provider fits. The keys may have changed: read them again, once.
    UnknownKey,
    /// The signature is wrong.
    Signature,
    /// From another issuer.
    Issuer,
    /// For another client, or for others as well.
    Audience,
    /// Not the answer to this login.
    Nonce,
    /// No longer valid.
    Expired,
    /// Issued before this login began, or in the future.
    IssuedAt,
    /// The subject is missing, too long or not visible ASCII.
    Subject,
    /// The person was to log in again and did not.
    NotFresh,
    /// The person was to log in again, and the provider does not say when they did.
    NoAuthTime,
    /// The groups are neither a text nor a list of texts.
    Groups,
}

impl Refusal {
    /// A short stable name for logs and metrics.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::Algorithm => "algorithm",
            Self::UnknownKey => "unknown_key",
            Self::Signature => "signature",
            Self::Issuer => "issuer",
            Self::Audience => "audience",
            Self::Nonce => "nonce",
            Self::Expired => "expired",
            Self::IssuedAt => "issued_at",
            Self::Subject => "subject",
            Self::NotFresh => "not_fresh",
            Self::NoAuthTime => "no_auth_time",
            Self::Groups => "groups",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the ID token was refused: {}", self.code())
    }
}

impl std::error::Error for Refusal {}

/// What an ID token has to say.
#[derive(Debug, Clone, Copy)]
pub struct Expected<'a> {
    /// The configured issuer.
    pub issuer: &'a ProviderUrl,
    /// Our client id.
    pub client_id: &'a str,
    /// The nonce of this login.
    pub nonce: &'a Token,
    /// When this login began, in Unix milliseconds.
    pub started_at: i64,
    /// Now, in Unix milliseconds.
    pub now: i64,
    /// Whether the person had to log in to the provider again for it.
    pub reauthenticate: bool,
    /// The claim that lists the groups; `None` when groups are not looked at.
    pub groups_claim: Option<&'a str>,
}

/// Who logged in to the provider. Only the issuer (the configured one) and `subject` together say who
/// it is; the rest is what the provider says about them and can change.
#[derive(Clone, PartialEq, Eq)]
pub struct Identity {
    /// The person's fixed id with this issuer.
    pub subject: String,
    /// When they last proved who they are, in Unix milliseconds, if the provider says so; never later
    /// than now.
    pub authenticated_at: Option<i64>,
    /// What the provider calls them.
    pub username: Option<String>,
    /// Their address, only when the provider says it checked it.
    pub email: Option<Email>,
    /// Their groups.
    pub groups: Vec<String>,
}

/// Personal data stays out of logs.
impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Identity { .. }")
    }
}

/// The three parts of a signed token.
fn parts(token: &str) -> Option<(&str, &str)> {
    let (header, rest) = token.split_once('.')?;
    let (payload, signature) = rest.split_once('.')?;
    (!signature.contains('.')).then_some((header, payload))
}

/// The object in a part of a token.
fn part(encoded: &str) -> Result<Map<String, Value>, Refusal> {
    URL_SAFE_NO_PAD
        .decode(encoded)
        .ok()
        .and_then(|bytes| object(&bytes))
        .ok_or(Refusal::Malformed)
}

/// A time claim in Unix milliseconds. Whole seconds only.
fn time(claims: &Map<String, Value>, name: &str) -> Result<Option<i64>, Refusal> {
    claims
        .get(name)
        .map(|value| {
            let seconds = value.as_i64().ok_or(Refusal::Malformed)?;
            Ok(seconds.saturating_mul(1000))
        })
        .transpose()
}

/// Checks that `id_token` is signed by the provider, and returns its claims.
fn signed_claims(id_token: &str, keys: &KeySet) -> Result<Map<String, Value>, Refusal> {
    if id_token.len() > MAX_ID_TOKEN_LEN {
        return Err(Refusal::Malformed);
    }
    let (header, payload) = parts(id_token).ok_or(Refusal::Malformed)?;
    let header = part(header)?;
    let algorithm =
        algorithm(text(&header, "alg").ok_or(Refusal::Malformed)?).ok_or(Refusal::Algorithm)?;
    // An extension that has to be understood, and a token of another kind (RFC 8725, section 3.11).
    let is_jwt = header.get("typ").is_none_or(|kind| {
        kind.as_str()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("JWT"))
    });
    if header.contains_key("crit") || !is_jwt {
        return Err(Refusal::Malformed);
    }
    let id = match header.get("kid") {
        None => None,
        Some(id) => Some(id.as_str().ok_or(Refusal::Malformed)?),
    };
    let key = keys.find(id, algorithm).ok_or(Refusal::UnknownKey)?;
    // The library checks the signature and nothing else; it would read the clock itself.
    let mut signature_only = Validation::new(algorithm);
    signature_only.required_spec_claims.clear();
    signature_only.validate_exp = false;
    signature_only.validate_aud = false;
    let _checked =
        decode::<Value>(id_token, key, &signature_only).map_err(|_error| Refusal::Signature)?;
    part(payload)
}

/// Whether the token is for `client_id` and nobody else.
fn is_for(claims: &Map<String, Value>, client_id: &str) -> bool {
    let audience = match claims.get("aud") {
        Some(Value::Array(list)) => match list.as_slice() {
            [only] => only.as_str(),
            _ => None,
        },
        Some(only) => only.as_str(),
        None => None,
    };
    audience == Some(client_id)
        && claims
            .get("azp")
            .is_none_or(|party| party.as_str() == Some(client_id))
}

/// The groups in the claim `name`; none when it is missing.
fn groups(claims: &Map<String, Value>, name: &str) -> Result<Vec<String>, Refusal> {
    match claims.get(name) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(only)) => Ok(vec![only.clone()]),
        Some(Value::Array(list)) => list
            .iter()
            .map(|group| group.as_str().map(str::to_owned).ok_or(Refusal::Groups))
            .collect(),
        Some(_) => Err(Refusal::Groups),
    }
}

/// Checks an ID token completely and says who logged in.
///
/// # Errors
///
/// The first check that failed.
pub fn verify(id_token: &str, keys: &KeySet, expected: &Expected<'_>) -> Result<Identity, Refusal> {
    let claims = signed_claims(id_token, keys)?;
    if text(&claims, "iss") != Some(expected.issuer.as_str()) {
        return Err(Refusal::Issuer);
    }
    if !is_for(&claims, expected.client_id) {
        return Err(Refusal::Audience);
    }
    let nonce = text(&claims, "nonce").unwrap_or_default();
    if !constant_time_eq(nonce.as_bytes(), expected.nonce.to_hex().as_bytes()) {
        return Err(Refusal::Nonce);
    }
    let latest = expected.now.saturating_add(SKEW_MS);
    let earliest = expected.started_at.saturating_sub(SKEW_MS);
    let expires_at = time(&claims, "exp")?.ok_or(Refusal::Malformed)?;
    if expires_at.saturating_add(SKEW_MS) <= expected.now {
        return Err(Refusal::Expired);
    }
    let issued_at = time(&claims, "iat")?.ok_or(Refusal::Malformed)?;
    let not_before = time(&claims, "nbf")?.unwrap_or(issued_at);
    let authenticated_at = time(&claims, "auth_time")?;
    if issued_at < earliest
        || [issued_at, not_before]
            .into_iter()
            .chain(authenticated_at)
            .any(|time| time > latest)
    {
        return Err(Refusal::IssuedAt);
    }
    if expected.reauthenticate && authenticated_at.ok_or(Refusal::NoAuthTime)? < earliest {
        return Err(Refusal::NotFresh);
    }
    let subject = text(&claims, "sub")
        .filter(|subject| {
            (1..=MAX_SUBJECT_LEN).contains(&subject.len())
                && subject.bytes().all(|byte| byte.is_ascii_graphic())
        })
        .ok_or(Refusal::Subject)?;
    let groups = match expected.groups_claim {
        Some(name) => groups(&claims, name)?,
        None => Vec::new(),
    };
    let checked = claims.get("email_verified") == Some(&Value::Bool(true));
    Ok(Identity {
        subject: subject.to_owned(),
        authenticated_at: authenticated_at.map(|time| time.min(expected.now)),
        username: text(&claims, "preferred_username")
            .filter(|name| name.len() <= MAX_NAME_LEN)
            .map(str::to_owned),
        email: text(&claims, "email")
            .filter(|_address| checked)
            .and_then(|address| Email::parse(address).ok()),
        groups,
    })
}

/// The ID token in the answer of the token endpoint, or `None`. The access token next to it is not
/// read: we ask the provider for nothing else.
#[must_use]
pub fn id_token(answer: &[u8]) -> Option<Secret> {
    let members = object(answer)?;
    let token = text(&members, "id_token")?;
    (token.len() <= MAX_ID_TOKEN_LEN).then(|| Secret::new(token.to_owned()))
}

/// What the token endpoint says is wrong, for the log of the operator: one of the names of RFC 6749,
/// section 5.2, or `other`. Never a text of the provider.
#[must_use]
pub fn token_error(answer: &[u8]) -> &'static str {
    const KNOWN: [&str; 6] = [
        "invalid_request",
        "invalid_client",
        "invalid_grant",
        "unauthorized_client",
        "unsupported_grant_type",
        "invalid_scope",
    ];
    let members = object(answer).unwrap_or_default();
    let said = text(&members, "error");
    KNOWN
        .into_iter()
        .find(|known| said == Some(*known))
        .unwrap_or("other")
}
