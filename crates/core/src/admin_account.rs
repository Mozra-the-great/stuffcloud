//! The accounts of persons as an admin manages them (A-09, ADR 0033): the writable shape (role and
//! state), the query of the list, and the rule that an instance never loses its last usable admin.
//!
//! The query string carries free text (the search), so unlike [`crate::query`] its values are
//! percent-decoded (`+` is a space, as browsers send it). Everything else is as strict: an unknown
//! or repeated parameter, a value that is not one of the allowed ones and a broken escape are
//! refused, so a misspelt filter never shows a list that looks filtered.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::account::MAX_EMAIL_LEN;
use crate::body::Writable;
use crate::query::{MAX_QUERY_LEN, clip_name, quoted};
use crate::session::{Role, UnknownName};

/// Whether an account may be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum AccountState {
    /// The person can log in.
    Active,
    /// Nobody can log in to the account, and it has no session, token or link. Its data stays.
    Disabled,
}

impl AccountState {
    /// Every state.
    pub const ALL: [Self; 2] = [Self::Active, Self::Disabled];

    /// The serialised name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    /// Parses a name.
    ///
    /// # Errors
    ///
    /// [`UnknownName`] for any other text.
    pub fn parse(text: &str) -> Result<Self, UnknownName> {
        Self::ALL
            .into_iter()
            .find(|state| state.as_str() == text)
            .ok_or_else(|| UnknownName(text.to_owned()))
    }
}

/// The writable shape of a person's account (`PUT /api/v1/admin/users/{login}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AdminAccountSpec {
    /// The role of the account (`user`, `moderator` or `admin`).
    pub role: Role,
    /// Whether the account may be used (`active` or `disabled`).
    pub state: AccountState,
}

impl Writable for AdminAccountSpec {
    const FIELDS: &'static [&'static str] = &["role", "state"];
}

impl AdminAccountSpec {
    /// Whether an account with this role and state is a **usable admin**: one that can log in and
    /// administer the instance without the identity provider. `has_password` is whether it has a
    /// password: the break-glass admin of ADR 0005 is a local one. Only a person can be one; service
    /// accounts have tokens that expire and never log in.
    #[must_use]
    pub fn is_usable_admin(self, has_password: bool) -> bool {
        self.role == Role::Admin && self.state == AccountState::Active && has_password
    }
}

/// Whether a write takes the last usable admin from the instance: the account is one before the
/// write, is none after it, and there is no other.
#[must_use]
pub const fn takes_the_last_admin(before: bool, after: bool, another: bool) -> bool {
    before && !after && !another
}

/// Longest text to search for, in bytes: a whole e-mail address.
pub const MAX_SEARCH_LEN: usize = MAX_EMAIL_LEN;

/// Longest key a page may continue after, in bytes. A login name is far shorter; the bound does not
/// ask for a valid one, because a stored name may be older than today's rules.
pub const MAX_AFTER_LEN: usize = 64;

/// Accounts on a page when the client does not say.
pub const DEFAULT_PAGE: u16 = 50;

/// Most accounts on a page.
pub const MAX_PAGE: u16 = 200;

/// Which accounts to list (`GET /api/v1/admin/users`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountQuery {
    /// Text that the login name or the e-mail address contains, in lowercase as both are stored. It
    /// is compared as it is: no character of it has a special meaning.
    pub search: Option<String>,
    /// Only accounts with this role.
    pub role: Option<Role>,
    /// Only accounts in this state.
    pub state: Option<AccountState>,
    /// Continue after this login name (exclusive), which need not exist any more.
    pub after: Option<String>,
    /// Most accounts to return, 1 to [`MAX_PAGE`].
    pub limit: u16,
}

impl Default for AccountQuery {
    fn default() -> Self {
        Self {
            search: None,
            role: None,
            state: None,
            after: None,
            limit: DEFAULT_PAGE,
        }
    }
}

/// Why the query of a list was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AccountQueryError {
    /// Longer than [`MAX_QUERY_LEN`] bytes.
    TooLong,
    /// A parameter the list does not take.
    Unknown(String),
    /// A parameter given more than once.
    Repeated(&'static str),
    /// A value that is no UTF-8 text after percent-decoding, or a `%` without two hex digits.
    BrokenEscape(&'static str),
    /// A value the parameter does not take.
    Invalid(&'static str),
}

/// What the value of a parameter has to be.
const fn rule(name: &str) -> &'static str {
    match name.as_bytes() {
        b"search" => "at most 254 bytes without control characters",
        b"role" => "user, moderator or admin",
        b"state" => "active or disabled",
        b"after" => "the login name a page continues after",
        _ => "a number from 1 to 200",
    }
}

impl fmt::Display for AccountQueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => write!(f, "query string is longer than {MAX_QUERY_LEN} bytes"),
            Self::Unknown(name) => write!(f, "unknown query parameter {}", quoted(name)),
            Self::Repeated(name) => {
                write!(f, "query parameter {name:?} is given more than once")
            }
            Self::BrokenEscape(name) => write!(
                f,
                "query parameter {name:?} is not valid percent-encoded UTF-8"
            ),
            Self::Invalid(name) => {
                write!(f, "parameter {name:?} must be {}", rule(name))
            }
        }
    }
}

impl std::error::Error for AccountQueryError {}

/// The parameters the list takes.
const NAMES: [&str; 5] = ["search", "role", "state", "after", "limit"];

/// Decodes a value: `+` is a space and `%XX` a byte. `None` for a broken escape or bytes that are no
/// UTF-8.
fn decode(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let high = char::from(rest.next()?).to_digit(16)?;
                let low = char::from(rest.next()?).to_digit(16)?;
                u8::try_from(high.checked_mul(16)?.checked_add(low)?).ok()?
            }
            other => other,
        });
    }
    String::from_utf8(bytes).ok()
}

/// A text of at most `max` bytes without control characters.
fn text(value: &str, max: usize) -> Option<String> {
    (value.len() <= max && !value.chars().any(char::is_control)).then(|| value.to_owned())
}

/// A page size: digits only, 1 to [`MAX_PAGE`].
fn page(value: &str) -> Option<u16> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value
        .parse()
        .ok()
        .filter(|limit| (1..=MAX_PAGE).contains(limit))
}

impl AccountQuery {
    /// Sets the parameter `name` to the decoded `value`: the one place that knows what each may be,
    /// for the query string and for the options of the command line. An empty search is none, which
    /// is what an empty search field sends; spaces around it do not count.
    ///
    /// # Errors
    ///
    /// [`AccountQueryError::Unknown`] and [`AccountQueryError::Invalid`].
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), AccountQueryError> {
        let known = known(name)?;
        let invalid = AccountQueryError::Invalid(known);
        match known {
            "search" => {
                let wanted = text(value, MAX_SEARCH_LEN).ok_or(invalid)?;
                let wanted = wanted.trim().to_ascii_lowercase();
                self.search = (!wanted.is_empty()).then_some(wanted);
            }
            "role" => self.role = Some(Role::parse(value).map_err(|_unknown| invalid)?),
            "state" => self.state = Some(AccountState::parse(value).map_err(|_unknown| invalid)?),
            "after" => self.after = Some(text(value, MAX_AFTER_LEN).ok_or(invalid)?),
            _ => self.limit = page(value).ok_or(invalid)?,
        }
        Ok(())
    }

    /// Parses the query string (`None`: the URL had no `?`).
    ///
    /// # Errors
    ///
    /// See [`AccountQueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, AccountQueryError> {
        let mut parsed = Self::default();
        let query = query.unwrap_or_default();
        if query.len() > MAX_QUERY_LEN {
            return Err(AccountQueryError::TooLong);
        }
        let mut seen: Vec<&'static str> = Vec::new();
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let name = known(name)?;
            if seen.contains(&name) {
                return Err(AccountQueryError::Repeated(name));
            }
            seen.push(name);
            let value = decode(value).ok_or(AccountQueryError::BrokenEscape(name))?;
            parsed.set(name, &value)?;
        }
        Ok(parsed)
    }
}

/// The parameter with this name.
fn known(name: &str) -> Result<&'static str, AccountQueryError> {
    NAMES
        .into_iter()
        .find(|known| *known == name)
        .ok_or_else(|| AccountQueryError::Unknown(clip_name(name)))
}

#[cfg(test)]
#[path = "admin_account_tests.rs"]
mod tests;
