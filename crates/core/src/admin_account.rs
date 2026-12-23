//! The accounts of persons as an admin manages them (A-09, ADR 0033): the writable shape (role and
//! state), the query of the list, and the rule that an instance never loses its last usable admin.
//!
//! The query string is read by [`crate::list_query`].

use serde::{Deserialize, Serialize};

use crate::account::MAX_EMAIL_LEN;
use crate::body::Writable;
use crate::list_query::{
    DEFAULT_PAGE, ListQueryError, PAGE_RULE, Parameter, find, page, read, text,
};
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
    /// Most accounts to return, 1 to [`crate::list_query::MAX_PAGE`].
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

/// The parameters of the list; the command line takes the same as options.
pub const PARAMETERS: [Parameter; 5] = [
    Parameter::new("search", "at most 254 bytes without control characters"),
    Parameter::new("role", "user, moderator or admin"),
    Parameter::new("state", "active or disabled"),
    Parameter::new("after", "the login name a page continues after"),
    Parameter::new("limit", PAGE_RULE),
];

impl AccountQuery {
    /// Sets the parameter `name` to the decoded `value`: the one place that knows what each may be,
    /// for the query string and for the options of the command line. An empty search is none, which
    /// is what an empty search field sends; spaces around it do not count.
    ///
    /// # Errors
    ///
    /// [`ListQueryError::Unknown`] and [`ListQueryError::Invalid`].
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), ListQueryError> {
        let known = find(&PARAMETERS, name)?;
        let invalid = ListQueryError::Invalid(known);
        match known.name {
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
    /// See [`ListQueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, ListQueryError> {
        let mut parsed = Self::default();
        read(query, &PARAMETERS, |name, value| parsed.set(name, value))?;
        Ok(parsed)
    }
}

#[cfg(test)]
#[path = "admin_account_tests.rs"]
mod tests;
