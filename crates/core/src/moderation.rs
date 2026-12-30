//! What a moderator sends about reported sites (H-11, #55, ADR 0082): the query of the queue and the answer to a report.

use serde::Deserialize;

use crate::body::Action;
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::hidden_char::is_hidden_char;
use crate::list_query::{DEFAULT_PAGE, ListQueryError, PAGE_RULE, Parameter, find, page, read};

/// The longest note of a moderator, in characters.
pub const MAX_HANDLING_NOTE_CHARS: usize = 1_000;

/// Which reports to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaseState {
    /// Those that wait for somebody, the oldest first.
    #[default]
    Open,
    /// Those that somebody has dealt with, the newest first.
    Handled,
}

/// The query string of the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaseQuery {
    /// Open or handled ones.
    pub state: CaseState,
    /// Continue after the one with this id, which need not exist any more.
    pub after: Option<i64>,
    /// Most of them to return, 1 to [`crate::list_query::MAX_PAGE`].
    pub limit: u16,
}

impl Default for CaseQuery {
    fn default() -> Self {
        Self {
            state: CaseState::Open,
            after: None,
            limit: DEFAULT_PAGE,
        }
    }
}

const AFTER: Parameter = Parameter::new("after", "the id a page continues after");
const LIMIT: Parameter = Parameter::new("limit", PAGE_RULE);

/// The parameters of the queue; the command line takes the same as options.
pub const CASE_PARAMETERS: [Parameter; 3] =
    [Parameter::new("state", "open or handled"), AFTER, LIMIT];

/// Those of the list of blocked sites.
pub const BLOCK_PARAMETERS: [Parameter; 2] = [AFTER, LIMIT];

/// An id: digits only.
fn id(value: &str) -> Option<i64> {
    let digits = value.bytes().all(|byte| byte.is_ascii_digit());
    value.parse().ok().filter(|_id| digits)
}

impl CaseQuery {
    /// Sets the parameter `name` to the decoded `value`, for the query string and for the options of the command line.
    ///
    /// # Errors
    ///
    /// [`ListQueryError::Unknown`] and [`ListQueryError::Invalid`].
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), ListQueryError> {
        let known = find(&CASE_PARAMETERS, name)?;
        let invalid = ListQueryError::Invalid(known);
        match known.name {
            "state" => {
                self.state = match value {
                    "open" => CaseState::Open,
                    "handled" => CaseState::Handled,
                    _ => return Err(invalid),
                }
            }
            "after" => self.after = Some(id(value).ok_or(invalid)?),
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
        read(query, &CASE_PARAMETERS, |name, value| {
            parsed.set(name, value)
        })?;
        Ok(parsed)
    }
}

/// The query string of the list of blocked sites, by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockQuery {
    /// Continue after the site with this id, which need not be blocked any more.
    pub after: i64,
    /// Most of them to return, 1 to [`crate::list_query::MAX_PAGE`].
    pub limit: u16,
}

impl Default for BlockQuery {
    fn default() -> Self {
        Self {
            after: 0,
            limit: DEFAULT_PAGE,
        }
    }
}

impl BlockQuery {
    /// Sets the parameter `name` to the decoded `value`, for the query string and for the options of the command line.
    ///
    /// # Errors
    ///
    /// [`ListQueryError::Unknown`] and [`ListQueryError::Invalid`].
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), ListQueryError> {
        let known = find(&BLOCK_PARAMETERS, name)?;
        let invalid = ListQueryError::Invalid(known);
        if known.name == AFTER.name {
            self.after = id(value).ok_or(invalid)?;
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
        read(query, &BLOCK_PARAMETERS, |name, value| {
            parsed.set(name, value)
        })?;
        Ok(parsed)
    }
}

/// `POST /api/v1/admin/reports/{id}/handle`: what came of the reports about a site.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct HandleReportRequest {
    /// `true`: the site is blocked. It goes offline, and nothing that its owner does brings it back until a moderator releases it.
    /// `false`: nothing happens to it.
    pub take_down: bool,
    /// Why, for the other moderators. The owner of the site does not see it.
    #[serde(default)]
    #[cfg_attr(
        feature = "openapi",
        schema(example = "It copies the login page of a bank.")
    )]
    pub note: String,
}

impl Action for HandleReportRequest {
    const REQUIRED: &'static [&'static str] = &["take_down"];
    const OPTIONAL: &'static [&'static str] = &["note"];

    fn validate(&self) -> Vec<FieldError> {
        let message = if self.note.chars().count() > MAX_HANDLING_NOTE_CHARS {
            format!("a note has at most {MAX_HANDLING_NOTE_CHARS} characters")
        } else if self.note.chars().any(|c| c != '\n' && is_hidden_char(c)) {
            "a note has no characters that do not show".to_owned()
        } else {
            return Vec::new();
        };
        vec![FieldError::new(
            JsonPointer::root().key("note"),
            FieldErrorCode::InvalidValue,
            message,
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_query_of_the_queue() {
        let first = CaseQuery {
            state: CaseState::Open,
            after: None,
            limit: 50,
        };
        assert_eq!(CaseQuery::parse(None), Ok(first));
        assert_eq!(CaseQuery::parse(Some("state=open")), Ok(first));
        assert_eq!(
            CaseQuery::parse(Some("state=handled&after=7&limit=200")),
            Ok(CaseQuery {
                state: CaseState::Handled,
                after: Some(7),
                limit: 200,
            })
        );
        for (query, message) in [
            ("state=", "parameter \"state\" must be open or handled"),
            ("state=Open", "parameter \"state\" must be open or handled"),
            (
                "after=",
                "parameter \"after\" must be the id a page continues after",
            ),
            (
                "after=-1",
                "parameter \"after\" must be the id a page continues after",
            ),
            (
                "after=+1",
                "parameter \"after\" must be the id a page continues after",
            ),
        ] {
            let error = CaseQuery::parse(Some(query)).unwrap_err();
            assert_eq!(error.to_string(), message, "{query}");
        }
        assert!(CaseQuery::parse(Some("limit=0")).is_err());
        assert!(CaseQuery::parse(Some("limit=201")).is_err());
        assert!(CaseQuery::parse(Some("host=a")).is_err());
    }

    #[test]
    fn the_query_of_the_blocked_sites() {
        let first = BlockQuery {
            after: 0,
            limit: 50,
        };
        assert_eq!(BlockQuery::parse(None), Ok(first));
        assert_eq!(
            BlockQuery::parse(Some("after=7&limit=1")),
            Ok(BlockQuery { after: 7, limit: 1 })
        );
        for (query, message) in [
            (
                "after=x",
                "parameter \"after\" must be the id a page continues after",
            ),
            (
                "limit=0",
                "parameter \"limit\" must be a number from 1 to 200",
            ),
        ] {
            let error = BlockQuery::parse(Some(query)).unwrap_err();
            assert_eq!(error.to_string(), message, "{query}");
        }
        assert!(BlockQuery::parse(Some("state=open")).is_err());
    }

    #[test]
    fn a_note_of_a_moderator_shows_all_that_is_in_it() {
        let errors = |note: &str| {
            HandleReportRequest {
                take_down: true,
                note: note.to_owned(),
            }
            .validate()
        };
        for fine in ["", "a\nb", &"\u{e4}".repeat(1_000)] {
            assert_eq!(errors(fine), Vec::new());
        }
        for (note, message) in [
            ("a".repeat(1_001), "a note has at most 1000 characters"),
            (
                "a\u{202e}b".to_owned(),
                "a note has no characters that do not show",
            ),
            (
                "a\tb".to_owned(),
                "a note has no characters that do not show",
            ),
        ] {
            assert_eq!(
                errors(&note),
                vec![FieldError::new(
                    JsonPointer::root().key("note"),
                    FieldErrorCode::InvalidValue,
                    message
                )]
            );
        }
    }

    #[test]
    fn the_note_may_be_left_out() {
        let read = |body: &str| crate::body::parse_action::<HandleReportRequest>(body.as_bytes());
        let request = read(r#"{"take_down":true}"#).unwrap();
        assert_eq!((request.take_down, request.note.as_str()), (true, ""));
        assert_eq!(read(r#"{"take_down":false,"note":"a"}"#).unwrap().note, "a");
        assert!(read(r#"{"note":"a"}"#).is_err());
        assert!(read(r#"{"take_down":true,"ban":true}"#).is_err());
    }
}
