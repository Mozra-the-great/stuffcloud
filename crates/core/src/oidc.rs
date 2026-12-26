//! The `oidc` settings group (A-06, SPEC 6 and 10.2, ADR 0043): the identity provider people may
//! log in with, and what its answer means for an account here.
//!
//! The group is a singleton resource like the other settings groups. One that was never written
//! means that there is no single sign-on.
//!
//! - [`ProviderUrl`] is the one form of an address of the provider, for the issuer and for every
//!   endpoint its discovery document names. `https`, except on this machine: the client secret goes
//!   there, and the keys that sign a login come from there.
//! - **The client secret is a secret field** ([`crate::secret`]), bound to the issuer: whoever
//!   changes it has to enter a stored secret again.
//! - [`Oidc::role_of`] turns the groups of a person into a role, [`login_name`] the name the provider
//!   uses into a login name to propose. Neither says who a person is: that is the issuer together
//!   with the subject, never a name or an e-mail address.
//!
//! The answers of the provider are read and checked in the `oidc` crate. Nothing here opens a
//! connection.

use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::account::Login;
use crate::body::{Rule, Writable};
use crate::csrf::{Origin, Scheme};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::hidden_char::is_hidden_char;
use crate::query::quoted;
use crate::secret::{SecretField, SecretSlot};
use crate::session::Role;
use crate::smtp::{is_unsafe_char, valid_from_name};

/// Longest address of the provider in bytes.
pub const MAX_URL_LEN: usize = 512;

/// Longest client id in bytes.
pub const MAX_CLIENT_ID_LEN: usize = 256;

/// Most scopes asked for besides `openid`.
pub const MAX_SCOPES: usize = 16;

/// Longest scope in bytes.
pub const MAX_SCOPE_LEN: usize = 128;

/// Longest name of a claim in bytes.
pub const MAX_CLAIM_LEN: usize = 128;

/// Most groups that are mapped to a role.
pub const MAX_ROLES: usize = 100;

/// Longest name of a group in bytes.
pub const MAX_GROUP_LEN: usize = 256;

/// The scope every request has: without it the provider answers no login.
pub const OPENID_SCOPE: &str = "openid";

/// Where the provider sends the browser back to, below the app address.
pub const CALLBACK_PATH: &str = "/login/oidc";

/// Most characters of a name of the provider that are shown ([`shown_name`]).
pub const MAX_SHOWN_NAME_CHARS: usize = 64;

/// Where a provider describes itself, below its issuer.
const DISCOVERY_PATH: &str = "/.well-known/openid-configuration";

/// The redirect URI to register with the provider: a fixed path of the configured app address, never
/// anything a request says.
#[must_use]
pub fn redirect_uri(app: &Origin) -> String {
    format!("{app}{CALLBACK_PATH}")
}

/// What the provider calls somebody, to be shown once and never stored. It is a text of a stranger: at most
/// [`MAX_SHOWN_NAME_CHARS`] characters and an ellipsis, with a replacement character for everything that is
/// invisible or changes the direction of writing ([`is_hidden_char`]). `None` when that leaves nothing to read.
#[must_use]
pub fn shown_name(text: &str) -> Option<String> {
    let text = text.trim();
    let clean = |c| {
        if is_hidden_char(c) {
            char::REPLACEMENT_CHARACTER
        } else {
            c
        }
    };
    let mut shown: String = text.chars().take(MAX_SHOWN_NAME_CHARS).map(clean).collect();
    let says_something = |c: char| c != char::REPLACEMENT_CHARACTER && !c.is_whitespace();
    if !shown.chars().any(says_something) {
        return None;
    }
    if text.chars().nth(MAX_SHOWN_NAME_CHARS).is_some() {
        shown.push('\u{2026}');
    }
    Some(shown)
}

/// Why a text is not an address of a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProviderUrlError {
    /// Empty or longer than [`MAX_URL_LEN`] bytes.
    Length,
    /// Not `http(s)://` and a host, or not written the way it is compared: in lowercase and without
    /// the port that is the default.
    Address,
    /// `http` to another machine.
    NotSecure,
    /// A path with something else than plain segments: a query, a fragment, an escape, an empty
    /// segment, `.` or `..`.
    Path,
}

impl fmt::Display for ProviderUrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length => write!(f, "the address must have 1 to {MAX_URL_LEN} characters"),
            Self::Address => f.write_str(
                "the address must be https:// and a host in lowercase, without user information and without the default port",
            ),
            Self::NotSecure => {
                f.write_str("the address must start with https:// (http:// works only on localhost)")
            }
            Self::Path => f.write_str(
                "the path of the address has letters, digits, '-', '.', '_' and '~' between single slashes, and no query or fragment",
            ),
        }
    }
}

impl std::error::Error for ProviderUrlError {}

/// An address of the provider, exactly as it was written: an issuer is compared letter by letter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderUrl {
    text: String,
    origin: Origin,
}

/// Whether a host is this machine.
fn is_this_machine(host: &str) -> bool {
    let address = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host);
    host == "localhost"
        || host.ends_with(".localhost")
        || address.parse().is_ok_and(|ip: IpAddr| ip.is_loopback())
}

/// Whether the text after the first slash of an address is a plain path.
fn valid_path(path: &str) -> bool {
    let mut segments = path.split('/');
    // Only the last one may be empty: an issuer can end in a slash.
    let last = segments.next_back().unwrap_or_default();
    let plain = |segment: &str| {
        !matches!(segment, "." | "..")
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte))
    };
    plain(last) && segments.all(|segment| !segment.is_empty() && plain(segment))
}

impl ProviderUrl {
    /// Parses an address; see [`ProviderUrlError`] for the rules.
    ///
    /// # Errors
    ///
    /// The first rule the text breaks.
    pub fn parse(text: &str) -> Result<Self, ProviderUrlError> {
        if text.is_empty() || text.len() > MAX_URL_LEN {
            return Err(ProviderUrlError::Length);
        }
        let (scheme, rest) = text.split_once("://").ok_or(ProviderUrlError::Address)?;
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        let base = format!("{scheme}://{host}");
        let origin = Origin::parse(base.as_bytes()).map_err(|_error| ProviderUrlError::Address)?;
        if origin.to_string() != base {
            return Err(ProviderUrlError::Address);
        }
        if origin.scheme() == Scheme::Http && !is_this_machine(origin.host()) {
            return Err(ProviderUrlError::NotSecure);
        }
        if !valid_path(path) {
            return Err(ProviderUrlError::Path);
        }
        Ok(Self {
            text: text.to_owned(),
            origin,
        })
    }

    /// The address as it was written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Scheme, host and port.
    #[must_use]
    pub const fn origin(&self) -> &Origin {
        &self.origin
    }

    /// Where the provider with this issuer describes itself (OpenID Connect Discovery 1.0,
    /// section 4: a slash at the end of the issuer is left out).
    #[must_use]
    pub fn discovery(&self) -> String {
        let issuer = self.text.strip_suffix('/').unwrap_or(&self.text);
        format!("{issuer}{DISCOVERY_PATH}")
    }
}

/// What happens when somebody logs in whom no account is linked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Provisioning {
    /// An account is made for them.
    Create,
    /// The login is refused: people link the accounts they have.
    LinkedOnly,
}

/// The role that a group of the provider gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct GroupRole {
    /// The group, letter by letter as the provider names it.
    #[cfg_attr(feature = "openapi", schema(example = "stuffcloud-admins"))]
    pub group: String,
    /// The role of its members.
    pub role: Role,
}

/// Settings group `oidc`. A group that was never written means there is no single sign-on.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Oidc {
    /// What the provider is called on the login page.
    #[cfg_attr(feature = "openapi", schema(example = "Single sign-on"))]
    pub name: String,
    /// The issuer, letter by letter as the provider writes it (a slash at the end counts).
    #[cfg_attr(
        feature = "openapi",
        schema(example = "https://id.example.com/application/o/stuffcloud/")
    )]
    pub issuer: String,
    /// The client id the provider gave this instance.
    #[cfg_attr(feature = "openapi", schema(example = "stuffcloud"))]
    pub client_id: String,
    /// The client secret: a reference to the deployment configuration, a write-only value or the
    /// stored value; `null` for a public client.
    pub client_secret: Option<SecretField>,
    /// The scopes to ask for besides `openid`.
    #[cfg_attr(feature = "openapi", schema(example = json!(["profile", "email"])))]
    pub scopes: Vec<String>,
    /// What happens when somebody logs in whom no account is linked to.
    pub provisioning: Provisioning,
    /// The claim that lists the groups of a person; `null` when the provider gives no roles.
    #[cfg_attr(feature = "openapi", schema(example = "groups"))]
    pub groups_claim: Option<String>,
    /// Which group gives which role. With at least one, every login through the provider sets the
    /// role: the highest of the groups, `user` without one. Empty: roles are given here.
    pub roles: Vec<GroupRole>,
}

/// Whether a text has 1 to `max` bytes, all of them visible ASCII and none of `without`.
fn visible_ascii(text: &str, max: usize, without: &[u8]) -> bool {
    (1..=max).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !without.contains(&byte))
}

/// Whether a text is a scope (RFC 6749, section 3.3).
fn valid_scope(scope: &str) -> bool {
    visible_ascii(scope, MAX_SCOPE_LEN, b"\"\\")
}

/// Whether a text is a name of a group: 1 to [`MAX_GROUP_LEN`] bytes, nothing invisible.
fn valid_group(group: &str) -> bool {
    (1..=MAX_GROUP_LEN).contains(&group.len()) && !group.chars().any(is_unsafe_char)
}

/// The problems of a list at `/field`: too many entries, an invalid one, one that is there twice.
fn check_list<'a>(
    field: &str,
    max: usize,
    entries: impl ExactSizeIterator<Item = &'a str>,
    invalid: impl Fn(&str) -> Option<String>,
) -> Vec<FieldError> {
    let at = JsonPointer::root().key(field);
    let mut errors = Vec::new();
    if entries.len() > max {
        errors.push(FieldError::new(
            at.clone(),
            FieldErrorCode::TooMany,
            format!("{} entries given, at most {max} are allowed", entries.len()),
        ));
    }
    let mut first_seen: HashMap<&str, usize> = HashMap::new();
    for (index, entry) in entries.enumerate() {
        if let Some(detail) = invalid(entry) {
            errors.push(FieldError::new(
                at.index(index),
                FieldErrorCode::InvalidValue,
                detail,
            ));
        } else if let Some(first) = first_seen.get(entry) {
            errors.push(FieldError::new(
                at.index(index),
                FieldErrorCode::Duplicate,
                format!("{} is already listed at /{field}/{first}", quoted(entry)),
            ));
        } else {
            let _new = first_seen.insert(entry, index);
        }
    }
    errors
}

impl Oidc {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "oidc";

    /// The issuer as a checked address.
    ///
    /// # Errors
    ///
    /// The rule it breaks; never for a value that passed [`Writable::validate`].
    pub fn issuer_url(&self) -> Result<ProviderUrl, ProviderUrlError> {
        ProviderUrl::parse(&self.issuer)
    }

    /// The role that the provider gives a person with these groups, or `None` when it gives none
    /// because no group is mapped. The highest one counts; without a mapped group it is
    /// [`Role::User`], so whoever leaves the last group loses what it gave.
    #[must_use]
    pub fn role_of(&self, groups: &[String]) -> Option<Role> {
        if self.roles.is_empty() {
            return None;
        }
        self.roles
            .iter()
            .filter(|mapped| groups.contains(&mapped.group))
            .map(|mapped| mapped.role)
            .max()
            .or(Some(Role::User))
    }

    fn check_client(&self) -> Vec<FieldError> {
        let root = JsonPointer::root();
        let mut errors = Vec::new();
        if !valid_from_name(&self.name) {
            errors.push(FieldError::new(
                root.key("name"),
                FieldErrorCode::InvalidValue,
                "the name must have 1 to 64 characters, no control character, no '<', '>', '\"' or '\\' and no space at either end",
            ));
        }
        if let Err(error) = self.issuer_url() {
            errors.push(FieldError::new(
                root.key("issuer"),
                FieldErrorCode::InvalidValue,
                error.to_string(),
            ));
        }
        if !visible_ascii(&self.client_id, MAX_CLIENT_ID_LEN, b"") {
            errors.push(FieldError::new(
                root.key("client_id"),
                FieldErrorCode::InvalidValue,
                format!(
                    "the client id must have 1 to {MAX_CLIENT_ID_LEN} visible ASCII characters"
                ),
            ));
        }
        errors.extend(
            self.client_secret
                .as_ref()
                .and_then(|secret| secret.check(&root.key("client_secret"))),
        );
        errors
    }

    fn check_scopes(&self) -> Vec<FieldError> {
        check_list(
            "scopes",
            MAX_SCOPES,
            self.scopes.iter().map(String::as_str),
            |scope| {
                if scope == OPENID_SCOPE {
                    Some("openid is always asked for and is not listed".to_owned())
                } else if valid_scope(scope) {
                    None
                } else {
                    Some(format!(
                        "a scope has 1 to {MAX_SCOPE_LEN} visible ASCII characters other than '\"' and '\\'"
                    ))
                }
            },
        )
    }

    fn check_roles(&self) -> Vec<FieldError> {
        let root = JsonPointer::root();
        let mut errors = Vec::new();
        match &self.groups_claim {
            Some(claim) if !visible_ascii(claim, MAX_CLAIM_LEN, b"") => {
                errors.push(FieldError::new(
                    root.key("groups_claim"),
                    FieldErrorCode::InvalidValue,
                    format!(
                        "the name of the claim must have 1 to {MAX_CLAIM_LEN} visible ASCII characters"
                    ),
                ));
            }
            Some(_) if self.roles.is_empty() => errors.push(FieldError::new(
                root.key("roles"),
                FieldErrorCode::MissingField,
                "a groups claim needs at least one group with a role",
            )),
            None if !self.roles.is_empty() => errors.push(FieldError::new(
                root.key("groups_claim"),
                FieldErrorCode::MissingField,
                "groups with a role need the claim that lists the groups",
            )),
            _ => {}
        }
        errors.extend(check_list(
            "roles",
            MAX_ROLES,
            self.roles.iter().map(|mapped| mapped.group.as_str()),
            |group| {
                (!valid_group(group)).then(|| {
                    format!("a group has 1 to {MAX_GROUP_LEN} bytes and no control or invisible character")
                })
            },
        ));
        errors
    }
}

impl Writable for Oidc {
    const FIELDS: &'static [&'static str] = &[
        "name",
        "issuer",
        "client_id",
        "client_secret",
        "scopes",
        "provisioning",
        "groups_claim",
        "roles",
    ];
    const RULES: &'static [Rule<Self>] =
        &[Self::check_client, Self::check_scopes, Self::check_roles];
    // The endpoints are the issuer's own and on its origin, so the issuer says who receives the
    // secret. The client id is not bound, like the username of a mail server.
    const SECRETS: &'static [SecretSlot<Self>] = &[SecretSlot {
        field: "client_secret",
        get: |oidc| oidc.client_secret.as_ref(),
        binding: &["issuer"],
    }];
}

/// The login name to propose for somebody whom the provider calls `name`: in lowercase, and only the
/// part before the `@` of an address. `None` when that is no login name; the person then chooses one.
#[must_use]
pub fn login_name(name: &str) -> Option<Login> {
    let name = name.split('@').next().unwrap_or_default();
    Login::parse(&name.to_ascii_lowercase()).ok()
}

#[cfg(test)]
#[path = "oidc_tests.rs"]
mod tests;
