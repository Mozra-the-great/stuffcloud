//! The list of the names of a zone that are held for the last owner of a deleted site
//! (`GET /api/v1/zones/{domain}/held-names`, #457, ADR 0047). The query string is read by
//! [`crate::list_query`].

use crate::list_query::{
    DEFAULT_PAGE, ListQueryError, PAGE_RULE, Parameter, find, page, read, text,
};

/// Longest name a page may continue after, in bytes. A name is shorter; the bound does not ask for
/// a valid one, because a held name may be older than today's rules.
pub const MAX_AFTER_LEN: usize = 64;

/// Which held names to list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldNameQuery {
    /// Continue after this name (exclusive), which need not be held any more.
    pub after: Option<String>,
    /// Most names to return, 1 to [`crate::list_query::MAX_PAGE`].
    pub limit: u16,
}

impl Default for HeldNameQuery {
    fn default() -> Self {
        Self {
            after: None,
            limit: DEFAULT_PAGE,
        }
    }
}

/// The parameters of the list; the command line takes the same as options.
pub const PARAMETERS: [Parameter; 2] = [
    Parameter::new("after", "the name a page continues after"),
    Parameter::new("limit", PAGE_RULE),
];

impl HeldNameQuery {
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
            self.after = Some(text(value, MAX_AFTER_LEN).ok_or(invalid)?);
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

    fn parse(query: &str) -> Result<HeldNameQuery, ListQueryError> {
        HeldNameQuery::parse(Some(query))
    }

    fn invalid(name: &'static str, rule: &'static str) -> ListQueryError {
        ListQueryError::Invalid(Parameter { name, rule })
    }

    #[test]
    fn without_parameters_it_is_the_first_page() {
        let first = HeldNameQuery {
            after: None,
            limit: 50,
        };
        assert_eq!(HeldNameQuery::parse(None), Ok(first.clone()));
        assert_eq!(parse(""), Ok(first));
    }

    #[test]
    fn both_parameters_are_read_and_bounded() {
        assert_eq!(
            parse("after=gar%64en&limit=200"),
            Ok(HeldNameQuery {
                after: Some("garden".to_owned()),
                limit: 200,
            })
        );
        let name = "n".repeat(64);
        assert_eq!(parse(&format!("after={name}")).unwrap().after, Some(name));
        let after = "the name a page continues after";
        assert_eq!(
            parse(&format!("after={}", "n".repeat(65))),
            Err(invalid("after", after))
        );
        assert_eq!(parse("after=%0a"), Err(invalid("after", after)));
        for limit in ["0", "201", "", "ten"] {
            assert_eq!(
                parse(&format!("limit={limit}")),
                Err(invalid("limit", "a number from 1 to 200")),
                "{limit:?}"
            );
        }
        assert_eq!(
            parse("owner=alice"),
            Err(ListQueryError::Unknown("owner".to_owned()))
        );
        assert_eq!(
            parse("limit=1&limit=1"),
            Err(ListQueryError::Repeated("limit"))
        );
    }
}
