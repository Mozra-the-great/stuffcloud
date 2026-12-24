//! The query of the audit log (`GET /api/v1/admin/audit`, A-09, ADR 0035).
//!
//! A row of the log holds internal ids and fixed names (and the id the operator gave a secrets key), so the filters are
//! about those: who (`user:7`, which covers its sessions and tokens too), what, which object and when.
//! They are compared as they are; nothing in them is a pattern.

use crate::api_token::parse_timestamp;
use crate::list_query::{
    DEFAULT_PAGE, ListQueryError, PAGE_RULE, Parameter, find, page, read, text,
};

/// How long a row of the audit log is kept when the operator does not say, in days: 12 months
/// (SPEC 16, decision 6).
pub const DEFAULT_RETENTION_DAYS: i64 = 365;

/// Shortest retention, in days. It is longer than an invitation can live, because the row of an
/// invitation says which API token made it, and revoking the token needs that (ADR 0025); a
/// test compares the two.
pub const MIN_RETENTION_DAYS: i64 = 90;

/// Longest retention, in days (ten years).
pub const MAX_RETENTION_DAYS: i64 = 3650;

/// Longest text of a filter, in bytes: longer than any name or key of a row.
pub const MAX_FILTER_LEN: usize = 256;

/// The `actor` that stands for rows without one: the operator on the host, the app itself, and
/// a request nobody was signed in for (somebody asked for a reset link).
pub const NO_ACTOR: &str = "none";

/// The two kinds of rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditCategory {
    /// A change of a resource.
    Resource,
    /// A security event: logins, sessions, credentials, roles, refusals.
    Security,
}

impl AuditCategory {
    /// Both.
    pub const ALL: [Self; 2] = [Self::Resource, Self::Security];

    /// The stored name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Resource => "resource",
            Self::Security => "security",
        }
    }
}

/// Whose rows to list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditActor {
    /// Rows without an actor ([`NO_ACTOR`]).
    Nobody,
    /// Rows of this actor and of its sessions, tokens and logins through the provider: `user:7` covers
    /// `user:7/session`, `user:7/token:3` and `user:7/provider`, not `user:70`.
    Named(String),
}

/// Which rows of the audit log to list, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditQuery {
    /// Only rows of this actor.
    pub actor: Option<AuditActor>,
    /// Only rows with this action (`user.disabled`).
    pub action: Option<String>,
    /// Only rows about this kind of object (`user`, `settings`).
    pub kind: Option<String>,
    /// Only rows about the object with this key.
    pub key: Option<String>,
    /// Only rows of this category.
    pub category: Option<AuditCategory>,
    /// Only rows from this time on (Unix milliseconds).
    pub from: Option<i64>,
    /// Only rows before this time (Unix milliseconds, exclusive).
    pub until: Option<i64>,
    /// Continue after the row with this id: only older ones. The row need not exist any more.
    pub after: Option<i64>,
    /// Most rows to return, 1 to [`crate::list_query::MAX_PAGE`].
    pub limit: u16,
}

impl Default for AuditQuery {
    fn default() -> Self {
        Self {
            actor: None,
            action: None,
            kind: None,
            key: None,
            category: None,
            from: None,
            until: None,
            after: None,
            limit: DEFAULT_PAGE,
        }
    }
}

const NAME_RULE: &str = "1 to 256 bytes without control characters";
const TIME_RULE: &str = "a time in UTC such as 2026-01-31T00:00:00Z";

/// The parameters of the list; the command line takes the same as options.
pub const PARAMETERS: [Parameter; 9] = [
    Parameter::new("actor", NAME_RULE),
    Parameter::new("action", NAME_RULE),
    Parameter::new("kind", NAME_RULE),
    Parameter::new("key", NAME_RULE),
    Parameter::new("category", "resource or security"),
    Parameter::new("from", TIME_RULE),
    Parameter::new("until", TIME_RULE),
    Parameter::new("after", "the id of the row a page continues after"),
    Parameter::new("limit", PAGE_RULE),
];

/// A row id: digits only.
fn row_id(value: &str) -> Option<i64> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

impl AuditQuery {
    /// Sets the parameter `name` to the decoded `value`: the one place that knows what each may be,
    /// for the query string and for the options of the command line.
    ///
    /// # Errors
    ///
    /// [`ListQueryError::Unknown`] and [`ListQueryError::Invalid`].
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), ListQueryError> {
        let known = find(&PARAMETERS, name)?;
        let invalid = ListQueryError::Invalid(known);
        let named = || text(value, MAX_FILTER_LEN).filter(|text| !text.is_empty());
        match known.name {
            "actor" => {
                self.actor = Some(if value == NO_ACTOR {
                    AuditActor::Nobody
                } else {
                    AuditActor::Named(named().ok_or(invalid)?)
                });
            }
            "action" => self.action = Some(named().ok_or(invalid)?),
            "kind" => self.kind = Some(named().ok_or(invalid)?),
            "key" => self.key = Some(named().ok_or(invalid)?),
            "category" => {
                let category = AuditCategory::ALL
                    .into_iter()
                    .find(|category| category.as_str() == value);
                self.category = Some(category.ok_or(invalid)?);
            }
            "from" => self.from = Some(parse_timestamp(value).map_err(|_not_a_time| invalid)?),
            "until" => self.until = Some(parse_timestamp(value).map_err(|_not_a_time| invalid)?),
            "after" => self.after = Some(row_id(value).ok_or(invalid)?),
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
#[path = "audit_tests.rs"]
mod tests;
