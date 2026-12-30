//! Zones: the domains sites are hosted on, and the rules about their names (H-02, SPEC 5.2, 5.3 and
//! 10.3, ADR 0009, ADR 0047, `docs/security/hosting.md` section 5.1).
//!
//! - A [`Domain`] is the key of a zone. [`Zone`] is its writable shape, one field for each setting
//!   of SPEC 5.2; [`Zone::policy`] is the part [`crate::hosting::may_host`] decides with.
//! - The **site base** is `<domain>` or `<sub-level>.<domain>` ([`site_base`]); sites are the names
//!   directly below it, and the base itself is never a site.
//! - A name is refused when any layer has it: built in ([`Subdomain`] cannot hold such a name),
//!   instance-wide, per zone, or **derived** ([`derived_names`]: the way to the app address and to
//!   the base of another zone, also to an address the app had). [`reserved_by`] asks the last three.
//! - A deleted chosen name stays with its last owner for [`NAME_HOLD_DAYS`] days ([`held_until`]) when its site was
//!   published at least [`NAME_HOLD_AFTER_HOURS`] hours before ([`name_hold`], ADR 0055). When it was blocked or reported, nobody gets it (ADR 0082).
//!
//! Which other zones, sites and accounts there are is known to the store, so the rules about them
//! (no base twice, no site stranded, accounts that exist) are checked there, in the transaction of
//! the write.

use std::collections::{BTreeSet, HashMap};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::account::Login;
use crate::api_token::DAY_MS;
use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::hosting::ZonePolicy;
use crate::query::quoted;
use crate::session::Role;
use crate::settings::ReservedNames;
use crate::subdomain::{MAX_LEN as MAX_LABEL_LEN, Subdomain, SubdomainError};

/// Longest domain name without the final dot (RFC 1035).
pub const MAX_DOMAIN_LEN: usize = 253;

/// Longest site base: the longest site name and its dot still fit in front of it.
pub const MAX_SITE_BASE_LEN: usize = MAX_DOMAIN_LEN - MAX_LABEL_LEN - 1;

/// Most accounts the allow-list of a zone may hold.
pub const MAX_HOSTING_ACCOUNTS: usize = 1000;

/// Most names a zone may reserve.
pub const MAX_ZONE_RESERVED_NAMES: usize = 1000;

/// Longest name of a DNS provider reference.
pub const MAX_PROVIDER_LEN: usize = 64;

/// How long a deleted chosen name stays reserved for its last owner (owner answer SF41, D5).
pub const NAME_HOLD_DAYS: i64 = 90;

/// How long ago a site must have been published for the first time for its name to be held (owner's
/// decision, ADR 0055): a name that nobody had time to use is worth nothing to a stranger, and holding it
/// would let throw-away accounts block names.
pub const NAME_HOLD_AFTER_HOURS: i64 = 24;

/// [`NAME_HOLD_AFTER_HOURS`] in milliseconds.
const NAME_HOLD_AFTER_MS: i64 = NAME_HOLD_AFTER_HOURS * 60 * 60 * 1000;

/// Why a text is not a label of a domain name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LabelError {
    /// Not 1 to 63 characters long.
    Length(usize),
    /// A character outside `a-z`, `0-9` and `-`.
    Character,
    /// It starts or ends with a hyphen.
    HyphenAtEdge,
    /// Hyphens at positions 3 and 4, the shape of an encoded label, where none is allowed.
    EncodedShape,
}

impl fmt::Display for LabelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length(length) => {
                write!(f, "it has {length} characters, 1 to {MAX_LABEL_LEN} fit")
            }
            Self::Character => f.write_str("it has a character other than a-z, 0-9 or '-'"),
            Self::HyphenAtEdge => f.write_str("it starts or ends with '-'"),
            Self::EncodedShape => f.write_str("it has '--' at positions 3 and 4"),
        }
    }
}

/// Checks one label. `encoded`: whether an `xn--` label is fine.
fn check_label(label: &str, encoded: bool) -> Result<(), LabelError> {
    if !label
        .bytes()
        .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
    {
        return Err(LabelError::Character);
    }
    if label.is_empty() || label.len() > MAX_LABEL_LEN {
        return Err(LabelError::Length(label.len()));
    }
    if label.starts_with('-') || label.ends_with('-') {
        return Err(LabelError::HyphenAtEdge);
    }
    if label.get(2..4) == Some("--") && !(encoded && label.starts_with("xn--")) {
        return Err(LabelError::EncodedShape);
    }
    Ok(())
}

/// Why a text is not the [`Domain`] of a zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DomainError {
    /// Longer than [`MAX_SITE_BASE_LEN`].
    TooLong(usize),
    /// Only one label.
    SingleLabel,
    /// A label breaks a rule.
    Label {
        /// Which one, from the left, starting at 1.
        position: usize,
        /// The rule.
        error: LabelError,
    },
    /// The last label does not start with a letter, as in an IP address.
    LastLabel,
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong(length) => write!(
                f,
                "it has {length} characters, at most {MAX_SITE_BASE_LEN} leave room for the names of sites"
            ),
            Self::SingleLabel => f.write_str("it has only one label; example.com has two"),
            Self::Label { position, error } => write!(f, "label {position}: {error}"),
            Self::LastLabel => f.write_str("its last label does not start with a letter"),
        }
    }
}

impl std::error::Error for DomainError {}

/// The domain of a zone in canonical form: lowercase ASCII, two labels or more, no final dot.
///
/// An internationalised domain is written in its encoded form (`xn--...`). A wildcard, a port and
/// an IP address are not domains.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Domain(String);

impl Domain {
    /// Parses a domain; nothing is trimmed or lowercased.
    ///
    /// # Errors
    ///
    /// The first rule the text breaks.
    pub fn parse(text: &str) -> Result<Self, DomainError> {
        if text.len() > MAX_SITE_BASE_LEN {
            return Err(DomainError::TooLong(text.len()));
        }
        for (position, label) in (1..).zip(text.split('.')) {
            check_label(label, true).map_err(|error| DomainError::Label { position, error })?;
        }
        let Some((_, last)) = text.rsplit_once('.') else {
            return Err(DomainError::SingleLabel);
        };
        if last.starts_with(|first: char| first.is_ascii_lowercase()) {
            Ok(Self(text.to_owned()))
        } else {
            Err(DomainError::LastLabel)
        }
    }

    /// The domain as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Domain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The name that the sites of a zone are directly below: `<domain>` or `<sub-level>.<domain>`.
#[must_use]
pub fn site_base(domain: &Domain, sub_level: Option<&str>) -> String {
    sub_level.map_or_else(
        || domain.as_str().to_owned(),
        |label| format!("{label}.{domain}"),
    )
}

/// The address of the site `name` below a site base.
#[must_use]
pub fn site_address(name: &str, base: &str) -> String {
    format!("{name}.{base}")
}

/// The label directly below `base` on the way to `address`; `None` when `address` does not lie
/// inside `base` or is `base` itself. A site of that name would be the address or a parent of it.
#[must_use]
pub fn label_towards<'a>(base: &str, address: &'a str) -> Option<&'a str> {
    let address = address.strip_suffix('.').unwrap_or(address);
    address
        .strip_suffix(base)?
        .strip_suffix('.')?
        .rsplit('.')
        .next()
        .filter(|label| !label.is_empty())
}

/// What a derived name leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DerivedFrom {
    /// The address of the app.
    App,
    /// An address the app had until a short time ago, or has too ([`NAME_HOLD_DAYS`] days, #457):
    /// bookmarks, password managers and browser storage still belong to the app there.
    FormerApp,
    /// The site base of another zone.
    Zone,
}

/// A name nobody can take in a zone, because something else lives (or lived) at it or below it.
/// Computed when it is needed and never stored.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DerivedName {
    /// The reserved name.
    #[cfg_attr(feature = "openapi", schema(example = "stuff"))]
    pub name: String,
    /// What it leads to.
    pub from: DerivedFrom,
    /// The address of that: of the app (now or before), or the site base of the other zone.
    #[cfg_attr(feature = "openapi", schema(example = "stuff.example.org"))]
    pub address: String,
}

/// The derived names of the site base `base`, by name. `former` are the other addresses of the app
/// that are still held; `bases` are the site bases of all zones, disabled ones too; `base` itself
/// among them changes nothing.
#[must_use]
pub fn derived_names<'a>(
    base: &str,
    app_host: &'a str,
    former: impl IntoIterator<Item = &'a str>,
    bases: impl IntoIterator<Item = &'a str>,
) -> Vec<DerivedName> {
    let others = former
        .into_iter()
        .map(|address| (DerivedFrom::FormerApp, address))
        .chain(
            bases
                .into_iter()
                .map(|address| (DerivedFrom::Zone, address)),
        );
    let mut names: Vec<DerivedName> = std::iter::once((DerivedFrom::App, app_host))
        .chain(others)
        .filter_map(|(from, address)| {
            Some(DerivedName {
                name: label_towards(base, address)?.to_owned(),
                from,
                address: address.to_owned(),
            })
        })
        .collect();
    names.sort_unstable();
    names
}

/// Which layer reserves a name (`docs/security/hosting.md` section 5.1). The built-in names are
/// no layer here: a [`Subdomain`] is never one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservedBy {
    /// The settings group `reserved-names`.
    Instance,
    /// The zone.
    Zone,
    /// An address of the app or another zone ([`derived_names`]).
    Derived,
}

/// The layer that reserves `name`, if one does.
#[must_use]
pub fn reserved_by(
    name: &Subdomain,
    instance: &ReservedNames,
    zone: &Zone,
    derived: &[DerivedName],
) -> Option<ReservedBy> {
    let name = name.as_str();
    if instance.names.iter().any(|entry| entry == name) {
        Some(ReservedBy::Instance)
    } else if zone.reserved_names.iter().any(|entry| entry == name) {
        Some(ReservedBy::Zone)
    } else if derived.iter().any(|entry| entry.name == name) {
        Some(ReservedBy::Derived)
    } else {
        None
    }
}

/// Until when a chosen name that is deleted at `deleted_at` stays reserved for its last owner
/// (Unix milliseconds); from that moment on anybody can take it.
#[must_use]
pub const fn held_until(deleted_at: i64) -> i64 {
    deleted_at.saturating_add(NAME_HOLD_DAYS.saturating_mul(DAY_MS))
}

/// Until when the chosen name of a site is held that was published for the first time at
/// `first_published_at` and is deleted at `deleted_at`; `None` when it is free at once.
///
/// A deletion that seems to come before the publication means that the clock jumped back. How long the
/// site was in use is not known then, so its name is held.
#[must_use]
pub const fn name_hold(first_published_at: Option<i64>, deleted_at: i64) -> Option<i64> {
    match first_published_at {
        Some(at) if deleted_at < at || deleted_at.saturating_sub(at) >= NAME_HOLD_AFTER_MS => {
            Some(held_until(deleted_at))
        }
        _ => None,
    }
}

/// The writable shape of a zone (`PUT /api/v1/zones/{domain}`): its settings (SPEC 5.2). The domain
/// is the key and not a field.
///
/// The three lists are sets: their order means nothing, and they are stored sorted
/// ([`Zone::canonical`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "a document with the four independent switches of SPEC 5.2, named by ADR 0010 decision 9"
)]
pub struct Zone {
    /// One label between the names of the sites and the domain: with `web`, sites are
    /// `<name>.web.example.com` and the rest of the domain stays untouched. `null`: sites are directly below
    /// the domain. It cannot change while the zone has sites.
    #[cfg_attr(feature = "openapi", schema(required, example = "web"))]
    pub sub_level: Option<String>,
    /// A disabled zone serves nothing and accepts no new sites. Its sites and names stay.
    pub enabled: bool,
    /// The roles that may create sites here; not used while `hosting_accounts` is a list.
    pub hosting_roles: Vec<Role>,
    /// Login names of the only accounts that may create sites here, whatever their role ("trusted
    /// accounts only"); an empty list means nobody. `null`: `hosting_roles` decides. A deleted
    /// account leaves the list.
    #[cfg_attr(feature = "openapi", schema(required, example = json!(null)))]
    pub hosting_accounts: Option<Vec<String>>,
    /// Whether anonymous clients may create sites here. Such a site is always internal and temporary.
    pub anonymous_hosting: bool,
    /// Whether the owner of a site may make it public. It cannot be switched off while there are public
    /// sites.
    pub public_sites: bool,
    /// Names nobody can take in this zone, on top of the built-in and the instance-wide ones; those
    /// may be repeated here.
    #[cfg_attr(feature = "openapi", schema(example = json!(["auth", "vault"])))]
    pub reserved_names: Vec<String>,
    /// Whether visitors of a public site see a warning page first.
    pub interstitial: bool,
    /// The name of the DNS provider in the deployment configuration that proves the domain for its
    /// certificate. Only this name is stored, never credentials, and the app does nothing with it.
    #[cfg_attr(feature = "openapi", schema(required, example = "example-dns"))]
    pub dns_provider: Option<String>,
}

impl Default for Zone {
    /// The defaults of SPEC 5.2.
    fn default() -> Self {
        let policy = ZonePolicy::default();
        Self {
            sub_level: None,
            enabled: policy.enabled,
            hosting_roles: policy.hosting_roles.into_iter().collect(),
            hosting_accounts: None,
            anonymous_hosting: policy.anonymous_hosting,
            public_sites: policy.public_sites,
            reserved_names: Vec::new(),
            interstitial: true,
            dns_provider: None,
        }
    }
}

/// An error for each entry of a list that is there already.
fn repeated<'a>(
    field: &JsonPointer,
    entries: impl IntoIterator<Item = &'a str>,
) -> Vec<FieldError> {
    let mut first_seen: HashMap<&str, usize> = HashMap::new();
    let mut errors = Vec::new();
    for (index, entry) in entries.into_iter().enumerate() {
        let first = *first_seen.entry(entry).or_insert(index);
        if first != index {
            errors.push(FieldError::new(
                field.index(index),
                FieldErrorCode::Duplicate,
                format!("{} is already listed at {field}/{first}", quoted(entry)),
            ));
        }
    }
    errors
}

/// An error for a list with more than `most` entries.
fn too_many(field: &JsonPointer, count: usize, most: usize) -> Option<FieldError> {
    (count > most).then(|| {
        FieldError::new(
            field.clone(),
            FieldErrorCode::TooMany,
            format!("{count} entries given, at most {most} are allowed"),
        )
    })
}

/// Whether a text can name a DNS provider: 1 to [`MAX_PROVIDER_LEN`] of `a-z`, `0-9`, `-` and `_`, a
/// letter or digit first.
fn is_provider_name(text: &str) -> bool {
    text.len() <= MAX_PROVIDER_LEN
        && text.starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
        && text
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

impl Zone {
    fn sub_level_field() -> JsonPointer {
        JsonPointer::root().key("sub_level")
    }

    fn check_sub_level(&self) -> Vec<FieldError> {
        let error = self
            .sub_level
            .as_deref()
            .and_then(|label| check_label(label, false).err().map(|error| (label, error)));
        error
            .map(|(label, error)| {
                FieldError::new(
                    Self::sub_level_field(),
                    FieldErrorCode::InvalidValue,
                    format!("{} is not a label of a domain name: {error}", quoted(label)),
                )
            })
            .into_iter()
            .collect()
    }

    fn check_roles(&self) -> Vec<FieldError> {
        repeated(
            &JsonPointer::root().key("hosting_roles"),
            self.hosting_roles.iter().map(|role| role.as_str()),
        )
    }

    fn check_accounts(&self) -> Vec<FieldError> {
        let field = JsonPointer::root().key("hosting_accounts");
        let accounts = self.hosting_accounts.as_deref().unwrap_or_default();
        let mut errors: Vec<FieldError> = too_many(&field, accounts.len(), MAX_HOSTING_ACCOUNTS)
            .into_iter()
            .collect();
        for (index, login) in accounts.iter().enumerate() {
            if let Err(error) = Login::parse(login) {
                errors.push(FieldError::new(
                    field.index(index),
                    FieldErrorCode::InvalidValue,
                    format!("{} is not a login name: {error}", quoted(login)),
                ));
            }
        }
        errors.extend(repeated(&field, accounts.iter().map(String::as_str)));
        errors
    }

    fn check_reserved_names(&self) -> Vec<FieldError> {
        let field = JsonPointer::root().key("reserved_names");
        let names = &self.reserved_names;
        let mut errors: Vec<FieldError> = too_many(&field, names.len(), MAX_ZONE_RESERVED_NAMES)
            .into_iter()
            .collect();
        for (index, name) in names.iter().enumerate() {
            match Subdomain::parse(name) {
                // A built-in name says twice what holds anyway: the operator lists the names of the
                // services on the domain without having to know which are built in.
                Ok(_) | Err(SubdomainError::Reserved) => {}
                Err(error) => errors.push(FieldError::new(
                    field.index(index),
                    FieldErrorCode::InvalidValue,
                    format!(
                        "{} is not a site name that can be reserved: {error}",
                        quoted(name)
                    ),
                )),
            }
        }
        errors.extend(repeated(&field, names.iter().map(String::as_str)));
        errors
    }

    fn check_provider(&self) -> Vec<FieldError> {
        match self.dns_provider.as_deref() {
            Some(name) if !is_provider_name(name) => vec![FieldError::new(
                JsonPointer::root().key("dns_provider"),
                FieldErrorCode::InvalidValue,
                format!(
                    "this is the name of a DNS provider in the deployment configuration, not a credential: 1 to {MAX_PROVIDER_LEN} of a-z, 0-9, '-' and '_', a letter or digit first"
                ),
            )],
            _ => Vec::new(),
        }
    }

    /// The rule that needs the key: the site base leaves room for the names of sites.
    ///
    /// # Errors
    ///
    /// The error of the field `sub_level`.
    pub fn check_for(&self, domain: &Domain) -> Result<(), FieldError> {
        let length = site_base(domain, self.sub_level.as_deref()).len();
        if length > MAX_SITE_BASE_LEN {
            return Err(FieldError::new(
                Self::sub_level_field(),
                FieldErrorCode::InvalidValue,
                format!(
                    "with the domain it has {length} characters, at most {MAX_SITE_BASE_LEN} leave room for the names of sites"
                ),
            ));
        }
        Ok(())
    }

    /// The same settings with sorted lists: the form that is stored and compared, so a document whose
    /// lists have another order is the same document.
    #[must_use]
    pub fn canonical(mut self) -> Self {
        self.hosting_roles.sort_unstable();
        if let Some(accounts) = &mut self.hosting_accounts {
            accounts.sort_unstable();
        }
        self.reserved_names.sort_unstable();
        self
    }

    /// What [`crate::hosting::may_host`] decides with.
    #[must_use]
    pub fn policy(&self) -> ZonePolicy {
        ZonePolicy {
            enabled: self.enabled,
            hosting_roles: self.hosting_roles.iter().copied().collect(),
            hosting_accounts: self
                .hosting_accounts
                .as_ref()
                .map(|accounts| accounts.iter().cloned().collect::<BTreeSet<String>>()),
            anonymous_hosting: self.anonymous_hosting,
            public_sites: self.public_sites,
        }
    }
}

impl Writable for Zone {
    const FIELDS: &'static [&'static str] = &[
        "sub_level",
        "enabled",
        "hosting_roles",
        "hosting_accounts",
        "anonymous_hosting",
        "public_sites",
        "reserved_names",
        "interstitial",
        "dns_provider",
    ];
    const RULES: &'static [Rule<Self>] = &[
        Self::check_sub_level,
        Self::check_roles,
        Self::check_accounts,
        Self::check_reserved_names,
        Self::check_provider,
    ];
}

#[cfg(test)]
#[path = "zone_tests.rs"]
mod tests;
