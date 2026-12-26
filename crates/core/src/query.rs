//! The query string of a write request (ADR 0010 decision 3: every write accepts
//! `?dry_run=true`), of the `PUT` of a resource that can be managed as code (`?managed=`) of "log out everywhere" (`?revoke_tokens=true`)
//! and of the copy of an account (`?files=true`).
//!
//! The parser is strict on purpose: a misspelt parameter (`?dryrun=true`) must not turn a
//! dry run into a real write, so every parameter other than `dry_run` is refused, as are
//! repeated parameters and values other than `true` and `false`. Parameter names and values
//! are compared byte for byte (no percent-decoding: none of the accepted forms needs it).

use std::fmt;

/// Longest query string that is parsed at all.
pub const MAX_QUERY_LEN: usize = 1024;

/// The parameters of a write request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriteQuery {
    /// `dry_run=true`: validate and report, change nothing.
    pub dry_run: bool,
}

/// Why a query string was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum QueryError {
    /// Longer than [`MAX_QUERY_LEN`] bytes.
    TooLong,
    /// A parameter this request does not take.
    Unknown(String),
    /// A parameter given more than once.
    Repeated(String),
    /// A value other than `true` or `false` (`None`: the parameter had no `=`).
    InvalidValue {
        /// The parameter.
        name: String,
        /// The value as sent.
        value: Option<String>,
    },
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => write!(f, "query string is longer than {MAX_QUERY_LEN} bytes"),
            Self::Unknown(name) => write!(f, "unknown query parameter {}", quoted(name)),
            Self::Repeated(name) => {
                write!(
                    f,
                    "query parameter {} is given more than once",
                    quoted(name)
                )
            }
            Self::InvalidValue { name, value: None } => {
                write!(
                    f,
                    "query parameter {} needs a value: true or false",
                    quoted(name)
                )
            }
            Self::InvalidValue {
                name,
                value: Some(value),
            } => write!(
                f,
                "query parameter {} must be true or false, not {}",
                quoted(name),
                quoted(value)
            ),
        }
    }
}

impl std::error::Error for QueryError {}

/// The longest prefix of `text` that is at most `max` bytes and ends on a character
/// boundary, so an echoed parameter cannot make a message arbitrarily long.
pub(crate) fn clip(text: &str, max: usize) -> String {
    text.get(..text.floor_char_boundary(max))
        .unwrap_or_default()
        .to_owned()
}

/// Longest parameter name or value echoed in an error.
const ECHO_LEN: usize = 64;

/// A stored name or value as a message shows it: quoted and escaped, then clipped again,
/// because escaping a control character makes it up to ten times longer (fuzz finding of
/// `write_query`: the message grew far beyond its bound).
pub(crate) fn quoted(text: &str) -> String {
    let most = ECHO_LEN.saturating_mul(2);
    // No character gets shorter, so what comes after `most` bytes cannot show. Escaping all of a long text would take six times its length.
    clip(&format!("{:?}", clip(text, most.saturating_mul(2))), most)
}

/// A parameter name as an error keeps it: at most [`ECHO_LEN`] bytes.
pub(crate) fn clip_name(name: &str) -> String {
    clip(name, ECHO_LEN)
}

/// Parses a query string of boolean parameters: each of `names` at most once, `true` or
/// `false`, nothing else. Returns the value of each name in the order given (`None` for one that
/// is absent). [`WriteQuery`], [`ResourceQuery`], [`ExportQuery`], [`ReleaseQuery`] and [`SessionsQuery`] are this with their own names.
fn parse_flags<const N: usize>(
    query: Option<&str>,
    names: [&str; N],
) -> Result<[Option<bool>; N], QueryError> {
    let Some(query) = query else {
        return Ok([None; N]);
    };
    if query.len() > MAX_QUERY_LEN {
        return Err(QueryError::TooLong);
    }
    let mut found: [Option<bool>; N] = [None; N];
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = match pair.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (pair, None),
        };
        let Some((_known, slot)) = names
            .iter()
            .zip(found.iter_mut())
            .find(|(known, _slot)| **known == name)
        else {
            return Err(QueryError::Unknown(clip_name(name)));
        };
        if slot.is_some() {
            return Err(QueryError::Repeated(name.to_owned()));
        }
        *slot = Some(match value {
            Some("true") => true,
            Some("false") => false,
            other => {
                return Err(QueryError::InvalidValue {
                    name: name.to_owned(),
                    value: other.map(|value| clip(value, ECHO_LEN)),
                });
            }
        });
    }
    Ok(found)
}

impl WriteQuery {
    /// Parses the query string of a write request (`None`: the URL had no `?`).
    ///
    /// # Errors
    ///
    /// See [`QueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, QueryError> {
        let [dry_run] = parse_flags(query, ["dry_run"])?;
        Ok(Self {
            dry_run: dry_run.unwrap_or(false),
        })
    }
}

/// The parameters of the `PUT` of a resource that can be managed as code (ADR 0010 addendum).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResourceQuery {
    /// `dry_run=true`: validate and report, change nothing.
    pub dry_run: bool,
    /// `managed=true` or `managed=false`: set or clear the mark; absent: leave it as it is.
    pub managed: Option<bool>,
}

impl ResourceQuery {
    /// Parses the query string (`None`: the URL had no `?`), as strict as [`WriteQuery`].
    ///
    /// # Errors
    ///
    /// See [`QueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, QueryError> {
        let [dry_run, managed] = parse_flags(query, ["dry_run", "managed"])?;
        Ok(Self {
            dry_run: dry_run.unwrap_or(false),
            managed,
        })
    }
}

/// The parameters of the copy of an account (`POST /api/v1/account/export`, ADR 0058).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExportQuery {
    /// `dry_run=true`: as for every write. The copy is given out all the same, and the audit log has it.
    pub dry_run: bool,
    /// `files=true`: a ZIP archive with the files of the sites and the document, not the document alone.
    pub files: bool,
}

impl ExportQuery {
    /// Parses the query string (`None`: the URL had no `?`), as strict as [`WriteQuery`].
    ///
    /// # Errors
    ///
    /// See [`QueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, QueryError> {
        let [dry_run, files] = parse_flags(query, ["dry_run", "files"])?;
        Ok(Self {
            dry_run: dry_run.unwrap_or(false),
            files: files.unwrap_or(false),
        })
    }
}

/// The parameters of the release of a held name (`DELETE /api/v1/zones/{domain}/held-names/{name}`, ADR 0047
/// addendum).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReleaseQuery {
    /// `dry_run=true`: validate and report, change nothing.
    pub dry_run: bool,
    /// `former_app=true`: release the name although the app was there a short time ago.
    pub former_app: bool,
}

impl ReleaseQuery {
    /// Parses the query string (`None`: the URL had no `?`), as strict as [`WriteQuery`].
    ///
    /// # Errors
    ///
    /// See [`QueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, QueryError> {
        let [dry_run, former_app] = parse_flags(query, ["dry_run", "former_app"])?;
        Ok(Self {
            dry_run: dry_run.unwrap_or(false),
            former_app: former_app.unwrap_or(false),
        })
    }
}

/// The parameters of "log out everywhere" (`DELETE /api/v1/auth/sessions`, ADR 0023 addendum).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionsQuery {
    /// `revoke_tokens=true`: also revoke every API token of the account (and what they made).
    pub revoke_tokens: bool,
    /// `end_edit_links=true`: also end the edit links of the texts of the account (ADR 0069).
    pub end_edit_links: bool,
}

impl SessionsQuery {
    /// Parses the query string (`None`: the URL had no `?`). As strict as [`WriteQuery`]: a
    /// misspelt `revoke_tokens` or `end_edit_links` is refused rather than ignored, so a caller never
    /// believes it cut the tokens or the links when it did not.
    ///
    /// # Errors
    ///
    /// See [`QueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, QueryError> {
        let [revoke_tokens, end_edit_links] =
            parse_flags(query, ["revoke_tokens", "end_edit_links"])?;
        Ok(Self {
            revoke_tokens: revoke_tokens.unwrap_or(false),
            end_edit_links: end_edit_links.unwrap_or(false),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_query_and_empty_query_mean_a_real_write() {
        assert_eq!(WriteQuery::parse(None), Ok(WriteQuery { dry_run: false }));
        assert_eq!(
            WriteQuery::parse(Some("")),
            Ok(WriteQuery { dry_run: false })
        );
        assert_eq!(
            WriteQuery::parse(Some("&&")),
            Ok(WriteQuery { dry_run: false })
        );
    }

    #[test]
    fn dry_run_values() {
        assert_eq!(
            WriteQuery::parse(Some("dry_run=true")),
            Ok(WriteQuery { dry_run: true })
        );
        assert_eq!(
            WriteQuery::parse(Some("&dry_run=false&")),
            Ok(WriteQuery { dry_run: false })
        );
        for bad in ["TRUE", "1", "yes", "", "true "] {
            assert_eq!(
                WriteQuery::parse(Some(&format!("dry_run={bad}"))),
                Err(QueryError::InvalidValue {
                    name: "dry_run".to_owned(),
                    value: Some(bad.to_owned())
                }),
                "{bad:?}"
            );
        }
        assert_eq!(
            WriteQuery::parse(Some("dry_run")),
            Err(QueryError::InvalidValue {
                name: "dry_run".to_owned(),
                value: None
            })
        );
    }

    #[test]
    fn a_resource_write_also_takes_the_mark() {
        for (query, dry_run, managed) in [
            (None, false, None),
            (Some(""), false, None),
            (Some("dry_run=true"), true, None),
            (Some("managed=true"), false, Some(true)),
            (Some("managed=false&dry_run=true"), true, Some(false)),
        ] {
            assert_eq!(
                ResourceQuery::parse(query),
                Ok(ResourceQuery { dry_run, managed }),
                "{query:?}"
            );
        }
        for (query, error) in [
            ("manage=true", QueryError::Unknown("manage".to_owned())),
            (
                "managed=true&managed=true",
                QueryError::Repeated("managed".to_owned()),
            ),
            (
                "managed=yes",
                QueryError::InvalidValue {
                    name: "managed".to_owned(),
                    value: Some("yes".to_owned()),
                },
            ),
        ] {
            assert_eq!(ResourceQuery::parse(Some(query)), Err(error), "{query}");
        }
        assert_eq!(
            WriteQuery::parse(Some("managed=true")),
            Err(QueryError::Unknown("managed".to_owned())),
            "no other write takes it"
        );
    }

    #[test]
    fn refuses_unknown_and_repeated_parameters() {
        for (query, name) in [
            ("dryrun=true", "dryrun"),
            ("dry_run=true&x=1", "x"),
            ("dry%5Frun=true", "dry%5Frun"),
            ("=true", ""),
        ] {
            assert_eq!(
                WriteQuery::parse(Some(query)),
                Err(QueryError::Unknown(name.to_owned())),
                "{query:?}"
            );
        }
        assert_eq!(
            WriteQuery::parse(Some("dry_run=false&dry_run=true")),
            Err(QueryError::Repeated("dry_run".to_owned()))
        );
    }

    #[test]
    fn length_limit() {
        let padding = "&".repeat(MAX_QUERY_LEN - "dry_run=true".len());
        let at_limit = format!("dry_run=true{padding}");
        assert_eq!(at_limit.len(), MAX_QUERY_LEN);
        assert_eq!(
            WriteQuery::parse(Some(&at_limit)),
            Ok(WriteQuery { dry_run: true })
        );
        assert_eq!(
            WriteQuery::parse(Some(&format!("{at_limit}&"))),
            Err(QueryError::TooLong)
        );
    }

    #[test]
    fn echoed_names_and_values_are_clipped() {
        let long = "ä".repeat(40);
        match WriteQuery::parse(Some(&long)) {
            Err(QueryError::Unknown(name)) => assert_eq!(name, "ä".repeat(32)),
            other => panic!("{other:?}"),
        }
        match WriteQuery::parse(Some(&format!("dry_run={}", "x".repeat(100)))) {
            Err(QueryError::InvalidValue {
                value: Some(value), ..
            }) => assert_eq!(value, "x".repeat(ECHO_LEN)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn quoted_echoes_stay_bounded_after_escaping() {
        assert_eq!(quoted("ok"), "\"ok\"");
        assert_eq!(quoted("a\nb"), "\"a\\nb\"");
        let control = "\u{1}".repeat(ECHO_LEN);
        assert_eq!(quoted(&control).len(), 2 * ECHO_LEN);
        assert_eq!(quoted(&"x".repeat(2 * ECHO_LEN)).len(), 2 * ECHO_LEN);
        let error = WriteQuery::parse(Some(&control)).unwrap_err();
        assert!(error.to_string().len() < 160, "{error}");
    }

    #[test]
    fn clip_cuts_on_character_boundaries() {
        assert_eq!(clip("abc", 2), "ab");
        assert_eq!(clip("abc", 3), "abc");
        assert_eq!(clip("abc", 10), "abc");
        assert_eq!(clip("aä", 2), "a");
        assert_eq!(clip("aä", 3), "aä");
        assert_eq!(clip("ä", 0), "");
    }

    #[test]
    fn error_messages() {
        assert_eq!(
            QueryError::TooLong.to_string(),
            "query string is longer than 1024 bytes"
        );
        assert_eq!(
            QueryError::Unknown("x".to_owned()).to_string(),
            "unknown query parameter \"x\""
        );
        assert_eq!(
            QueryError::Repeated("dry_run".to_owned()).to_string(),
            "query parameter \"dry_run\" is given more than once"
        );
        assert_eq!(
            QueryError::InvalidValue {
                name: "dry_run".to_owned(),
                value: None
            }
            .to_string(),
            "query parameter \"dry_run\" needs a value: true or false"
        );
        assert_eq!(
            QueryError::InvalidValue {
                name: "dry_run".to_owned(),
                value: Some("1".to_owned())
            }
            .to_string(),
            "query parameter \"dry_run\" must be true or false, not \"1\""
        );
    }

    #[test]
    fn the_release_query_takes_a_dry_run_and_the_confirmation() {
        for (query, dry_run, former_app) in [
            (None, false, false),
            (Some(""), false, false),
            (Some("dry_run=true"), true, false),
            (Some("former_app=true"), false, true),
            (Some("former_app=true&dry_run=true"), true, true),
            (Some("former_app=false&dry_run=false"), false, false),
        ] {
            assert_eq!(
                ReleaseQuery::parse(query),
                Ok(ReleaseQuery {
                    dry_run,
                    former_app
                }),
                "{query:?}"
            );
        }
        assert_eq!(
            ReleaseQuery::parse(Some("managed=true")),
            Err(QueryError::Unknown("managed".to_owned()))
        );
        assert_eq!(
            ReleaseQuery::parse(Some("former_app=yes")),
            Err(QueryError::InvalidValue {
                name: "former_app".to_owned(),
                value: Some("yes".to_owned()),
            })
        );
    }

    #[test]
    fn the_export_query_takes_two_flags() {
        for (query, dry_run, files) in [
            (None, false, false),
            (Some("files=true"), false, true),
            (Some("files=false&dry_run=true"), true, false),
            (Some("dry_run=true&files=true"), true, true),
        ] {
            assert_eq!(
                ExportQuery::parse(query),
                Ok(ExportQuery { dry_run, files }),
                "{query:?}"
            );
        }
        assert_eq!(
            ExportQuery::parse(Some("file=true")),
            Err(QueryError::Unknown("file".to_owned()))
        );
        assert_eq!(
            ExportQuery::parse(Some("files=zip")),
            Err(QueryError::InvalidValue {
                name: "files".to_owned(),
                value: Some("zip".to_owned()),
            })
        );
    }

    #[test]
    fn the_sessions_query_takes_its_two_flags_and_nothing_else() {
        let flags = |revoke_tokens, end_edit_links| {
            Ok(SessionsQuery {
                revoke_tokens,
                end_edit_links,
            })
        };
        assert_eq!(SessionsQuery::parse(None), flags(false, false));
        assert_eq!(SessionsQuery::parse(Some("")), Ok(SessionsQuery::default()));
        assert_eq!(
            SessionsQuery::parse(Some("revoke_tokens=true")),
            flags(true, false)
        );
        assert_eq!(
            SessionsQuery::parse(Some("&revoke_tokens=false&")),
            flags(false, false)
        );
        assert_eq!(
            SessionsQuery::parse(Some("end_edit_links=true")),
            flags(false, true)
        );
        assert_eq!(
            SessionsQuery::parse(Some("end_edit_links=true&revoke_tokens=true")),
            flags(true, true)
        );
        for (query, error) in [
            ("dry_run=true", QueryError::Unknown("dry_run".to_owned())),
            (
                "revoke_token=true",
                QueryError::Unknown("revoke_token".to_owned()),
            ),
            (
                "end_edit_link=true",
                QueryError::Unknown("end_edit_link".to_owned()),
            ),
            (
                "end_edit_links=true&end_edit_links=false",
                QueryError::Repeated("end_edit_links".to_owned()),
            ),
            (
                "revoke_tokens=true&revoke_tokens=true",
                QueryError::Repeated("revoke_tokens".to_owned()),
            ),
            (
                "revoke_tokens=1",
                QueryError::InvalidValue {
                    name: "revoke_tokens".to_owned(),
                    value: Some("1".to_owned()),
                },
            ),
            (
                "revoke_tokens",
                QueryError::InvalidValue {
                    name: "revoke_tokens".to_owned(),
                    value: None,
                },
            ),
        ] {
            assert_eq!(SessionsQuery::parse(Some(query)), Err(error), "{query:?}");
        }
        // The other parameter of a write is not this one's, and the other way round.
        assert_eq!(
            WriteQuery::parse(Some("revoke_tokens=true")),
            Err(QueryError::Unknown("revoke_tokens".to_owned()))
        );
        let long = format!("revoke_tokens=true{}", "&".repeat(MAX_QUERY_LEN));
        assert_eq!(SessionsQuery::parse(Some(&long)), Err(QueryError::TooLong));
    }
}
