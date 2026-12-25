//! The list of what the accounts use of their storage (`GET /api/v1/admin/usage`, #50, ADR 0062). The query string is
//! read by [`crate::list_query`].

use std::fmt;

use crate::account::Login;
use crate::list_query::{DEFAULT_PAGE, ListQueryError, PAGE_RULE, Parameter, find, page, read};

/// Where a page of the list ends. The list is sorted by the storage, the most first, and by the login name where that is
/// the same, so both are needed to go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageCursor {
    /// The storage of the last account of the page, in bytes.
    pub storage: i64,
    /// Its login name. The account need not be there any more.
    pub login: Login,
}

impl fmt::Display for UsageCursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.storage, self.login.as_str())
    }
}

impl UsageCursor {
    /// Reads what `Display` writes, and nothing else.
    fn parse(value: &str) -> Option<Self> {
        let (storage, login) = value.split_once('-')?;
        let cursor = Self {
            storage: storage.parse().ok()?,
            login: Login::parse(login).ok()?,
        };
        // No sign, no zeros in front, no capitals.
        (cursor.to_string() == value).then_some(cursor)
    }
}

/// Which accounts to list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageQuery {
    /// Continue after this account (exclusive).
    pub after: Option<UsageCursor>,
    /// Most accounts to return, 1 to [`crate::list_query::MAX_PAGE`].
    pub limit: u16,
}

impl Default for UsageQuery {
    fn default() -> Self {
        Self {
            after: None,
            limit: DEFAULT_PAGE,
        }
    }
}

/// The parameters of the list; the command line takes the same as options.
pub const PARAMETERS: [Parameter; 2] = [
    Parameter::new("after", "the value \"next\" of the page before"),
    Parameter::new("limit", PAGE_RULE),
];

impl UsageQuery {
    /// Sets the parameter `name` to the decoded `value`, for the query string and for the options of
    /// the command line.
    ///
    /// # Errors
    ///
    /// [`ListQueryError::Unknown`] and [`ListQueryError::Invalid`].
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), ListQueryError> {
        let known = find(&PARAMETERS, name)?;
        let invalid = ListQueryError::Invalid(known);
        if known.name == "after" {
            self.after = Some(UsageCursor::parse(value).ok_or(invalid)?);
        } else {
            self.limit = page(value).ok_or(invalid)?;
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
mod tests {
    use super::*;

    fn parse(query: &str) -> Result<UsageQuery, ListQueryError> {
        UsageQuery::parse(Some(query))
    }

    fn invalid(name: &'static str, rule: &'static str) -> ListQueryError {
        ListQueryError::Invalid(Parameter { name, rule })
    }

    #[test]
    fn without_parameters_it_is_the_first_page() {
        let first = UsageQuery {
            after: None,
            limit: 50,
        };
        assert_eq!(UsageQuery::parse(None), Ok(first.clone()));
        assert_eq!(parse(""), Ok(first));
    }

    #[test]
    fn both_parameters_are_read() {
        assert_eq!(
            parse("after=4096-back%75p-bot.2&limit=200"),
            Ok(UsageQuery {
                after: Some(UsageCursor {
                    storage: 4096,
                    login: Login::parse("backup-bot.2").unwrap(),
                }),
                limit: 200,
            })
        );
        for (after, storage) in [("0-bob", 0), ("9223372036854775807-bob", i64::MAX)] {
            let cursor = parse(&format!("after={after}")).unwrap().after.unwrap();
            assert_eq!((cursor.storage, cursor.login.as_str()), (storage, "bob"));
            assert_eq!(cursor.to_string(), after);
        }
    }

    #[test]
    fn only_a_cursor_as_it_was_written_goes_on() {
        for after in [
            "",
            "-",
            "0",
            "bob",
            "0-",
            "-bob",
            "-1-bob",
            "%2B1-bob",
            "01-bob",
            "1.5-bob",
            "9223372036854775808-bob",
            "0-Bob",
            "0-b ob",
            "0-bob%0a",
        ] {
            assert_eq!(
                parse(&format!("after={after}")),
                Err(invalid("after", "the value \"next\" of the page before")),
                "{after:?}"
            );
        }
        for limit in ["0", "201", "", "ten"] {
            assert_eq!(
                parse(&format!("limit={limit}")),
                Err(invalid("limit", "a number from 1 to 200")),
                "{limit:?}"
            );
        }
        assert_eq!(
            parse("sort=login"),
            Err(ListQueryError::Unknown("sort".to_owned()))
        );
        assert_eq!(
            parse("limit=1&limit=1"),
            Err(ListQueryError::Repeated("limit"))
        );
    }
}
