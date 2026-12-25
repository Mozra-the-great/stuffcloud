//! The query string of a list with filters and pages (`GET /api/v1/admin/users`,
//! `GET /api/v1/admin/audit`): what every such list reads the same way.
//!
//! Values are percent-decoded (`+` is a space, as browsers send it), because a filter may carry free
//! text. Everything else is as strict as [`crate::query`]: an unknown or repeated parameter, a value
//! that is not allowed and a broken escape are refused, so a misspelt filter never shows a list that
//! looks filtered. No message repeats a value.

use std::fmt;

use crate::query::{MAX_QUERY_LEN, clip_name, quoted};

/// Entries on a page when the client does not say.
pub const DEFAULT_PAGE: u16 = 50;

/// Most entries on a page.
pub const MAX_PAGE: u16 = 200;

/// What [`page`] takes, for the message.
pub(crate) const PAGE_RULE: &str = "a number from 1 to 200";

/// A parameter of a list: its name and what its value has to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parameter {
    /// The name in the query string (and of the option on the command line).
    pub name: &'static str,
    /// What the value has to be, for the message.
    pub rule: &'static str,
}

impl Parameter {
    /// A parameter with its name and the rule of its value.
    #[must_use]
    pub const fn new(name: &'static str, rule: &'static str) -> Self {
        Self { name, rule }
    }
}

/// Why the query of a list was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ListQueryError {
    /// Longer than this many bytes.
    TooLong(usize),
    /// A parameter the list does not take.
    Unknown(String),
    /// A parameter given more than once.
    Repeated(&'static str),
    /// A value that is no UTF-8 text after percent-decoding, or a `%` without two hex digits.
    BrokenEscape(&'static str),
    /// A value the parameter does not take.
    Invalid(Parameter),
}

impl fmt::Display for ListQueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong(most) => write!(f, "query string is longer than {most} bytes"),
            Self::Unknown(name) => write!(f, "unknown query parameter {}", quoted(name)),
            Self::Repeated(name) => {
                write!(f, "query parameter {name:?} is given more than once")
            }
            Self::BrokenEscape(name) => write!(
                f,
                "query parameter {name:?} is not valid percent-encoded UTF-8"
            ),
            Self::Invalid(Parameter { name, rule }) => {
                write!(f, "parameter {name:?} must be {rule}")
            }
        }
    }
}

impl std::error::Error for ListQueryError {}

/// Decodes a value: `+` is a space and `%XX` a byte. `None` for a broken escape or bytes that are no
/// UTF-8.
pub(crate) fn decode(value: &str) -> Option<String> {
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
pub(crate) fn text(value: &str, max: usize) -> Option<String> {
    (value.len() <= max && !value.chars().any(char::is_control)).then(|| value.to_owned())
}

/// A page size: digits only, 1 to [`MAX_PAGE`].
pub(crate) fn page(value: &str) -> Option<u16> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value
        .parse()
        .ok()
        .filter(|limit| (1..=MAX_PAGE).contains(limit))
}

/// The parameter with this name.
pub(crate) fn find(parameters: &[Parameter], name: &str) -> Result<Parameter, ListQueryError> {
    parameters
        .iter()
        .find(|known| known.name == name)
        .copied()
        .ok_or_else(|| ListQueryError::Unknown(clip_name(name)))
}

/// Reads the query string (`None`: the URL had no `?`) and hands each parameter with its decoded
/// value to `set`, which knows what each may be.
pub(crate) fn read(
    query: Option<&str>,
    parameters: &[Parameter],
    set: impl FnMut(&str, &str) -> Result<(), ListQueryError>,
) -> Result<(), ListQueryError> {
    read_up_to(MAX_QUERY_LEN, query, parameters, set)
}

/// As [`read`], for a list whose values can be long: `most` bytes are taken.
pub(crate) fn read_up_to(
    most: usize,
    query: Option<&str>,
    parameters: &[Parameter],
    mut set: impl FnMut(&str, &str) -> Result<(), ListQueryError>,
) -> Result<(), ListQueryError> {
    let query = query.unwrap_or_default();
    if query.len() > most {
        return Err(ListQueryError::TooLong(most));
    }
    let mut seen: Vec<&'static str> = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = find(parameters, name)?.name;
        if seen.contains(&name) {
            return Err(ListQueryError::Repeated(name));
        }
        seen.push(name);
        let value = decode(value).ok_or(ListQueryError::BrokenEscape(name))?;
        set(name, &value)?;
    }
    Ok(())
}
