//! API tokens for the CLI and automation (A-08, SPEC 10.4, ADR 0010 decision 5, ADR 0023).
//!
//! - A token **secret** is [`SECRET_PREFIX`] followed by the 64 lowercase hex digits of 32
//!   random bytes (256 bits, a [`Token`]): `sct_0f3a...`. The prefix makes a leaked secret easy
//!   to recognise (secret scanners, logs) and tells it apart from a session token. The database
//!   stores only the SHA-256 of the 32 bytes, like every other token of the app. The first
//!   [`VISIBLE_HEX`] hex digits after the prefix are the token's **visible prefix**
//!   ([`ApiSecret::visible_prefix`]): stored in clear and shown in lists, so a person can tell
//!   which token a secret in a file is. That reveals 32 of the 256 bits; 224 stay secret.
//! - A token has a **name** ([`TokenName`]), unique per owner: tokens are resources keyed by
//!   owner and name (SPEC 10.2).
//! - Its writable shape is [`TokenSpec`]: the scopes and an optional expiry
//!   (`YYYY-MM-DDTHH:MM:SSZ`, [`parse_timestamp`]).
//! - [`check_grant`] holds the rules of issuing one: a creator never grants a scope it does not
//!   have itself (a token creates tokens only with a subset of its own scopes and never widens
//!   its own), a token never outlives the token that made it, every scope must be within the
//!   owner's role, and a token with an admin scope ([`crate::scope::Area::is_admin`]) needs an
//!   expiry no further ahead than the instance's maximum (settings group `tokens`,
//!   [`crate::settings::TokenLimits`]).
//!
//! Everything here is pure and total. Nothing ever formats a secret except
//! [`ApiSecret::expose`]; every error message and every `Debug` output leaves it out.

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::policy::role_permissions;
use crate::query::quoted;
use crate::scope::{Permission, Scopes, beyond};
use crate::session::Role;
use crate::token::{TOKEN_BYTES, TOKEN_HEX_LEN, Token, TokenError};

/// What every token secret starts with ("stuffcloud token").
pub const SECRET_PREFIX: &str = "sct_";

/// Length of a token secret in bytes: the prefix and 64 hex digits.
pub const SECRET_LEN: usize = SECRET_PREFIX.len() + TOKEN_HEX_LEN;

/// Hex digits of the secret that are stored in clear and shown as the token's visible prefix.
pub const VISIBLE_HEX: usize = 8;

/// Length of a visible prefix: [`SECRET_PREFIX`] and [`VISIBLE_HEX`] hex digits.
pub const VISIBLE_LEN: usize = SECRET_PREFIX.len() + VISIBLE_HEX;

/// Fewest distinct hex digits a secret supplied from outside (the bootstrap token file) must
/// have, so a value like `sct_000...` or `sct_abab...` is refused. 64 random hex digits have at
/// most 7 distinct ones with a probability of at most C(16, 7) * (7/16)^64 = 11 440 * 1.05e-23 =
/// 1.2e-19 (choose the 7 digits, then every place takes one of them).
pub const MIN_DISTINCT_DIGITS: usize = 8;

/// The longest text (in hex digits) whose repetition is not taken for a random secret: half of it.
const MAX_PERIOD: usize = TOKEN_HEX_LEN / 2;

/// A secret that differs from the documented example ([`ApiSecret::documented_example`]) in at most
/// this many of its 64 digits is taken for an edited copy of it.
pub const EXAMPLE_DISTANCE: usize = 8;

/// A token secret: the prefix and the 256-bit token. `Debug` is redacted.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiSecret(Token);

/// Why a text is not a token secret. The secret itself is never part of the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretError {
    /// The text is not [`SECRET_LEN`] bytes long.
    WrongLength(usize),
    /// The text does not start with [`SECRET_PREFIX`].
    MissingPrefix,
    /// The byte at this position (in the whole text) is not a lowercase hex digit.
    InvalidCharacter(usize),
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength(length) => write!(
                f,
                "a token secret has {SECRET_LEN} characters, not {length}"
            ),
            Self::MissingPrefix => write!(f, "a token secret starts with {SECRET_PREFIX:?}"),
            Self::InvalidCharacter(index) => write!(
                f,
                "character {index} of the token secret is not a lowercase hex digit"
            ),
        }
    }
}

impl std::error::Error for SecretError {}

impl ApiSecret {
    /// Wraps a token (fresh random bytes from the operating system, in `app`).
    #[must_use]
    pub const fn new(token: Token) -> Self {
        Self(token)
    }

    /// Parses the text form: exactly [`SECRET_PREFIX`] and 64 lowercase hex digits.
    ///
    /// # Errors
    ///
    /// [`SecretError`]: the length first, then the prefix, then the first bad hex digit.
    pub fn parse(text: &[u8]) -> Result<Self, SecretError> {
        if text.len() != SECRET_LEN {
            return Err(SecretError::WrongLength(text.len()));
        }
        let Some(hex) = text.strip_prefix(SECRET_PREFIX.as_bytes()) else {
            return Err(SecretError::MissingPrefix);
        };
        Token::parse(hex).map(Self).map_err(|error| match error {
            TokenError::InvalidCharacter(index) => {
                SecretError::InvalidCharacter(index.saturating_add(SECRET_PREFIX.len()))
            }
            // The length was checked above; any other verdict is reported as a length.
            _ => SecretError::WrongLength(text.len()),
        })
    }

    /// The text form. This exposes the secret: it goes only into the one answer that creates
    /// or rotates a token.
    #[must_use]
    pub fn expose(&self) -> String {
        format!("{SECRET_PREFIX}{}", self.0.to_hex())
    }

    /// The token (its bytes are what the database hashes).
    #[must_use]
    pub const fn token(&self) -> &Token {
        &self.0
    }

    /// The visible prefix: [`SECRET_PREFIX`] and the first [`VISIBLE_HEX`] hex digits.
    #[must_use]
    pub fn visible_prefix(&self) -> String {
        let hex = self.0.to_hex();
        let shown: String = hex.chars().take(VISIBLE_HEX).collect();
        format!("{SECRET_PREFIX}{shown}")
    }

    /// The example secret of the API documentation: the bytes 0 to 31. Everybody can read it, so
    /// no instance may accept it.
    #[must_use]
    pub fn documented_example() -> Self {
        let mut next = 0_u8;
        Self(Token::from_bytes([(); TOKEN_BYTES].map(|()| {
            let byte = next;
            next = next.wrapping_add(1);
            byte
        })))
    }

    /// Whether the secret plausibly came from a random source. Only for secrets supplied from
    /// outside. Refused are four things that people type or copy, each a general rule and not a
    /// list of known values:
    ///
    /// - fewer than [`MIN_DISTINCT_DIGITS`] distinct hex digits;
    /// - a text of up to 32 digits written again and again (`1234567890`, or
    ///   `0123456789abcdef` and its reverse), also when the last repetition is cut off;
    /// - bytes with the same step between all neighbours (counting up or down);
    /// - the documented example, or a copy with at most [`EXAMPLE_DISTANCE`] digits changed.
    ///
    /// A random secret is refused with a probability below 1.3e-19, nearly all of it from the first
    /// rule (1.2e-19). A period p leaves p free digits of 64: the sum of 16^(p-64) for p = 1 to
    /// 32 is below 3.2e-39. The same step: 2^16 of 2^256 values, 5.7e-73. The example: the sum of
    /// C(64, k) * 15^k for k = 0 to 8, over 16^64, is 9.9e-59. One refusal in 10^18 tries costs the
    /// operator a second try.
    #[must_use]
    pub fn looks_random(&self) -> bool {
        let hex = self.0.to_hex();
        let digits: BTreeSet<u8> = hex.bytes().collect();
        let repeats = (1..=MAX_PERIOD).any(|period| {
            hex.bytes()
                .zip(hex.bytes().skip(period))
                .all(|(a, b)| a == b)
        });
        let from_example = hex
            .bytes()
            .zip(Self::documented_example().0.to_hex().bytes())
            .filter(|(digit, example)| digit != example)
            .count();
        let bytes = self.0.as_bytes();
        let steps: BTreeSet<u8> = bytes
            .iter()
            .zip(bytes.iter().skip(1))
            .map(|(byte, next)| next.wrapping_sub(*byte))
            .collect();
        digits.len() >= MIN_DISTINCT_DIGITS
            && !repeats
            && steps.len() > 1
            && from_example > EXAMPLE_DISTANCE
    }
}

impl fmt::Debug for ApiSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiSecret(<redacted>)")
    }
}

/// Whether a text is a visible prefix as [`ApiSecret::visible_prefix`] makes them.
#[must_use]
pub fn is_visible_prefix(text: &str) -> bool {
    text.len() == VISIBLE_LEN
        && text.strip_prefix(SECRET_PREFIX).is_some_and(|hex| {
            hex.bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

/// Longest token name in bytes.
pub const MAX_NAME_LEN: usize = 64;

/// The name of a token: unique per owner, the last part of its key. 1 to [`MAX_NAME_LEN`] of
/// `a-z 0-9 . _ -`, starting with a letter or a digit, so it is safe in a URL path segment
/// and in a log line.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TokenName(String);

/// Why a text is not a token name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    /// The text is empty.
    Empty,
    /// The text has more than [`MAX_NAME_LEN`] bytes.
    TooLong(usize),
    /// The byte at this position is not one of `a-z 0-9 . _ -`.
    InvalidCharacter(usize),
    /// The name starts with `.`, `_` or `-`.
    LeadingPunctuation,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a token name is not empty"),
            Self::TooLong(length) => write!(
                f,
                "a token name has at most {MAX_NAME_LEN} characters, not {length}"
            ),
            Self::InvalidCharacter(index) => write!(
                f,
                "character {index} is not one of a-z, 0-9, '.', '_' or '-' (lowercase only)"
            ),
            Self::LeadingPunctuation => f.write_str("a token name starts with a letter or a digit"),
        }
    }
}

impl std::error::Error for NameError {}

impl TokenName {
    /// Parses a name (exact: nothing is trimmed or case-folded).
    ///
    /// # Errors
    ///
    /// [`NameError`]: emptiness, then the length, then the first bad byte, then the first
    /// byte.
    pub fn parse(text: &str) -> Result<Self, NameError> {
        if text.is_empty() {
            return Err(NameError::Empty);
        }
        if text.len() > MAX_NAME_LEN {
            return Err(NameError::TooLong(text.len()));
        }
        if let Some(index) = text.bytes().position(|byte| {
            !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte))
        }) {
            return Err(NameError::InvalidCharacter(index));
        }
        if text.starts_with(['.', '_', '-']) {
            return Err(NameError::LeadingPunctuation);
        }
        Ok(Self(text.to_owned()))
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TokenName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Milliseconds per second.
const SECOND_MS: i64 = 1000;

/// Seconds per day.
const DAY_SECS: i64 = 86_400;

/// Milliseconds per day.
pub const DAY_MS: i64 = DAY_SECS * SECOND_MS;

/// The latest time a timestamp can name: 9999-12-31T23:59:59Z, in Unix milliseconds.
pub const MAX_TIMESTAMP_MS: i64 = 253_402_300_799_000;

/// Why a text is not a timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeError {
    /// The text is not `YYYY-MM-DDTHH:MM:SSZ` (UTC, whole seconds, upper-case `T` and `Z`).
    Format,
    /// The fields name no time: a month, day, hour, minute or second out of range, or a year
    /// before 1970.
    NoSuchTime,
}

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Format => "a time is written YYYY-MM-DDTHH:MM:SSZ (UTC, whole seconds)",
            Self::NoSuchTime => "this date or time does not exist (or lies before 1970)",
        })
    }
}

impl std::error::Error for TimeError {}

/// The value of a run of ASCII digits; `None` when one is not a digit.
fn number(digits: &[u8]) -> Option<i64> {
    digits.iter().try_fold(0_i64, |value, byte| {
        byte.is_ascii_digit().then(|| {
            value
                .saturating_mul(10)
                .saturating_add(i64::from(byte.wrapping_sub(b'0')))
        })
    })
}

/// Whether `year` is a leap year of the Gregorian calendar.
const fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// The days of a month of a year (0 for a month that does not exist).
const fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days since 1970-01-01 of a date in the proleptic Gregorian calendar (H. Hinnant's
/// `days_from_civil`). Only called with years 1970 to 9999 and valid months and days, where no
/// step comes near the range of `i64` (the wrapping operations never wrap).
const fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 {
        year.wrapping_sub(1)
    } else {
        year
    };
    let era = year.wrapping_div(400);
    let year_of_era = year.wrapping_sub(era.wrapping_mul(400));
    let shifted_month = if month > 2 {
        month.wrapping_sub(3)
    } else {
        month.wrapping_add(9)
    };
    let day_of_year = shifted_month
        .wrapping_mul(153)
        .wrapping_add(2)
        .wrapping_div(5)
        .wrapping_add(day)
        .wrapping_sub(1);
    let day_of_era = year_of_era
        .wrapping_mul(365)
        .wrapping_add(year_of_era.wrapping_div(4))
        .wrapping_sub(year_of_era.wrapping_div(100))
        .wrapping_add(day_of_year);
    era.wrapping_mul(146_097)
        .wrapping_add(day_of_era)
        .wrapping_sub(719_468)
}

/// The date of a day since 1970-01-01 (H. Hinnant's `civil_from_days`); `days` is 0 to the
/// day of 9999-12-31, where the wrapping operations never wrap.
const fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days.wrapping_add(719_468);
    let era = shifted.wrapping_div(146_097);
    let day_of_era = shifted.wrapping_sub(era.wrapping_mul(146_097));
    let year_of_era = day_of_era
        .wrapping_sub(day_of_era.wrapping_div(1460))
        .wrapping_add(day_of_era.wrapping_div(36_524))
        .wrapping_sub(day_of_era.wrapping_div(146_096))
        .wrapping_div(365);
    let day_of_year = day_of_era.wrapping_sub(
        year_of_era
            .wrapping_mul(365)
            .wrapping_add(year_of_era.wrapping_div(4))
            .wrapping_sub(year_of_era.wrapping_div(100)),
    );
    let shifted_month = day_of_year
        .wrapping_mul(5)
        .wrapping_add(2)
        .wrapping_div(153);
    let day = day_of_year
        .wrapping_sub(
            shifted_month
                .wrapping_mul(153)
                .wrapping_add(2)
                .wrapping_div(5),
        )
        .wrapping_add(1);
    let month = if shifted_month < 10 {
        shifted_month.wrapping_add(3)
    } else {
        shifted_month.wrapping_sub(9)
    };
    let year = year_of_era
        .wrapping_add(era.wrapping_mul(400))
        .wrapping_add(if month <= 2 { 1 } else { 0 });
    (year, month, day)
}

/// Parses `YYYY-MM-DDTHH:MM:SSZ` (UTC, whole seconds, years 1970 to 9999) into Unix
/// milliseconds. Nothing else is accepted: no offset, no fraction, no lower-case `t` or `z`,
/// no leap second; so every accepted text has exactly one spelling and
/// [`format_timestamp`] gives it back.
///
/// # Errors
///
/// [`TimeError::Format`] for any other shape, [`TimeError::NoSuchTime`] for fields out of
/// range.
pub fn parse_timestamp(text: &str) -> Result<i64, TimeError> {
    let [
        y0,
        y1,
        y2,
        y3,
        b'-',
        mo0,
        mo1,
        b'-',
        d0,
        d1,
        b'T',
        h0,
        h1,
        b':',
        mi0,
        mi1,
        b':',
        s0,
        s1,
        b'Z',
    ] = *text.as_bytes()
    else {
        return Err(TimeError::Format);
    };
    let field = |digits: &[u8]| number(digits).ok_or(TimeError::Format);
    let year = field(&[y0, y1, y2, y3])?;
    let month = field(&[mo0, mo1])?;
    let day = field(&[d0, d1])?;
    let hour = field(&[h0, h1])?;
    let minute = field(&[mi0, mi1])?;
    let second = field(&[s0, s1])?;
    if year < 1970
        || !(1..=days_in_month(year, month)).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return Err(TimeError::NoSuchTime);
    }
    let seconds = days_from_civil(year, month, day)
        .saturating_mul(DAY_SECS)
        .saturating_add(hour.saturating_mul(3600))
        .saturating_add(minute.saturating_mul(60))
        .saturating_add(second);
    Ok(seconds.saturating_mul(SECOND_MS))
}

/// Formats Unix milliseconds as `YYYY-MM-DDTHH:MM:SSZ` (the fraction of a second is dropped);
/// `None` before 1970 and after [`MAX_TIMESTAMP_MS`].
#[must_use]
pub fn format_timestamp(millis: i64) -> Option<String> {
    if !(0..=MAX_TIMESTAMP_MS).contains(&millis) {
        return None;
    }
    let seconds = millis.div_euclid(SECOND_MS);
    let days = seconds.div_euclid(DAY_SECS);
    let rest = seconds.rem_euclid(DAY_SECS);
    let (year, month, day) = civil_from_days(days);
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest.div_euclid(3600),
        rest.rem_euclid(3600).div_euclid(60),
        rest.rem_euclid(60)
    ))
}

/// Most scopes one token may list (every permission once).
pub const MAX_SCOPES: usize = 20;

/// The writable shape of a token resource (`PUT /api/v1/tokens/{name}`): what it may do and
/// until when. The secret is not part of it: it is made by the server, shown once when the
/// token is created or rotated, and never again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct TokenSpec {
    /// The scopes, `<area>:<read|write>` (docs/api/permissions.md). `write` includes `read` of
    /// the same area. Stored and returned in a fixed order.
    #[cfg_attr(feature = "openapi", schema(example = json!(["sites:write", "tokens:read"])))]
    pub scopes: Vec<String>,
    /// When the token stops working, `YYYY-MM-DDTHH:MM:SSZ` (UTC); `null` for never. A token
    /// with an admin scope (`admin:*`, `moderation:*`) needs one, at most the instance's
    /// maximum ahead (settings group `tokens`).
    #[cfg_attr(feature = "openapi", schema(example = "2027-01-31T00:00:00Z"))]
    pub expires_at: Option<String>,
}

impl TokenSpec {
    /// Every scope must be one, at most [`MAX_SCOPES`], none twice.
    fn check_scopes(&self) -> Vec<FieldError> {
        let field = JsonPointer::root().key("scopes");
        let mut errors = Vec::new();
        if self.scopes.len() > MAX_SCOPES {
            errors.push(FieldError::new(
                field.clone(),
                FieldErrorCode::TooMany,
                format!(
                    "{} scopes given, at most {MAX_SCOPES} are allowed",
                    self.scopes.len()
                ),
            ));
        }
        let mut seen: BTreeSet<Permission> = BTreeSet::new();
        for (index, text) in self.scopes.iter().enumerate() {
            match Permission::parse(text) {
                Err(error) => errors.push(FieldError::new(
                    field.index(index),
                    FieldErrorCode::InvalidValue,
                    format!("{} is not a scope: {error}", quoted(text)),
                )),
                Ok(permission) if !seen.insert(permission) => errors.push(FieldError::new(
                    field.index(index),
                    FieldErrorCode::Duplicate,
                    format!("{} is listed twice", quoted(text)),
                )),
                Ok(_new) => {}
            }
        }
        errors
    }

    /// The expiry is `null` or a timestamp.
    fn check_expiry(&self) -> Vec<FieldError> {
        match &self.expires_at {
            Some(text) => match parse_timestamp(text) {
                Ok(_millis) => Vec::new(),
                Err(error) => vec![FieldError::new(
                    JsonPointer::root().key("expires_at"),
                    FieldErrorCode::InvalidValue,
                    format!("{} is not a time: {error}", quoted(text)),
                )],
            },
            None => Vec::new(),
        }
    }

    /// The scopes in document order (entries that are no scope are skipped; only meaningful
    /// for a value that passed [`Writable::validate`]).
    #[must_use]
    pub fn permissions(&self) -> Vec<Permission> {
        self.scopes
            .iter()
            .filter_map(|text| Permission::parse(text).ok())
            .collect()
    }

    /// The scopes as a set.
    #[must_use]
    pub fn scope_set(&self) -> Scopes {
        Scopes::of(self.permissions())
    }

    /// The expiry in Unix milliseconds (`None`: never, or not a time).
    #[must_use]
    pub fn expiry(&self) -> Option<i64> {
        self.expires_at
            .as_deref()
            .and_then(|text| parse_timestamp(text).ok())
    }

    /// The document of a stored token: the scopes in their fixed order and the expiry in its
    /// one spelling, so a `GET` answer sent back with `PUT` is `unchanged`.
    #[must_use]
    pub fn of(scopes: &Scopes, expires_at: Option<i64>) -> Self {
        Self {
            scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
            expires_at: expires_at.and_then(format_timestamp),
        }
    }
}

impl Writable for TokenSpec {
    const FIELDS: &'static [&'static str] = &["scopes", "expires_at"];
    const RULES: &'static [Rule<Self>] = &[Self::check_scopes, Self::check_expiry];
}

/// The writable shape of a service account (`PUT /api/v1/admin/service-accounts/{login}`): its
/// role. A service account has no password, no session and no second factor; it acts through
/// its tokens only, and a token never does more than the role allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ServiceAccountSpec {
    /// The role of the account (`user`, `moderator` or `admin`).
    pub role: Role,
}

impl Writable for ServiceAccountSpec {
    const FIELDS: &'static [&'static str] = &["role"];
}

/// Who issues a token, as far as the rules of [`check_grant`] care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issuer<'a> {
    /// A browser session (stepped up): it may grant what its account may do.
    Session {
        /// The permissions of the session ([`crate::policy::effective`]).
        has: &'a BTreeSet<Permission>,
    },
    /// An API token: it may grant what it may do itself, and nothing that outlives it.
    Token {
        /// The permissions of the token: its scopes within its owner's role
        /// ([`crate::policy::effective`]).
        has: &'a BTreeSet<Permission>,
        /// When the issuing token expires (`None`: never).
        expires_at: Option<i64>,
    },
    /// The operator on the host (the command line and the bootstrap token): no issuer limit.
    Operator,
}

/// The instance-wide numbers [`check_grant`] needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GrantLimits {
    /// Now, in Unix milliseconds.
    pub now: i64,
    /// The longest a token with an admin scope may live from now (milliseconds).
    pub admin_max_ms: i64,
}

/// Why a token may not be issued (or changed) as asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrantRefusal {
    /// The issuer asked for scopes it does not have itself (answered 403): a token can only
    /// grant a subset of its own scopes, never widen itself, and a session only what its
    /// account may do.
    Wider(Vec<Permission>),
    /// The request breaks a rule of the token (answered 422, every field listed).
    Invalid(Vec<FieldError>),
}

impl fmt::Display for GrantRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wider(scopes) => {
                let names: Vec<String> = scopes.iter().map(ToString::to_string).collect();
                write!(
                    f,
                    "the issuer does not have {} itself; a token can only grant scopes it has",
                    names.join(", ")
                )
            }
            Self::Invalid(errors) => {
                f.write_str("the token is invalid:")?;
                for error in errors {
                    write!(f, " {error};")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for GrantRefusal {}

/// Whole days of a span in milliseconds, rounded down (for messages).
fn whole_days(millis: i64) -> i64 {
    millis.div_euclid(DAY_MS)
}

/// The rules of the expiry; `admin`: the first admin scope, if the token has one.
fn check_expiry_rules(
    issuer: &Issuer<'_>,
    admin: Option<Permission>,
    expires_at: Option<i64>,
    limits: GrantLimits,
) -> Vec<FieldError> {
    let field = JsonPointer::root().key("expires_at");
    let mut errors = Vec::new();
    let invalid =
        |detail: String| FieldError::new(field.clone(), FieldErrorCode::InvalidValue, detail);
    if let Some(at) = expires_at
        && at <= limits.now
    {
        errors.push(invalid("the expiry must lie in the future".to_owned()));
    }
    if let Some(scope) = admin {
        let days = whole_days(limits.admin_max_ms);
        match expires_at {
            None => errors.push(invalid(format!(
                "a token with an admin scope ({scope}) needs an expiry, at most {days} days ahead"
            ))),
            Some(at) if at.saturating_sub(limits.now) > limits.admin_max_ms => {
                errors.push(invalid(format!(
                    "a token with an admin scope ({scope}) may live at most {days} days (settings group tokens)"
                )));
            }
            Some(_within) => {}
        }
    }
    if let Issuer::Token {
        expires_at: Some(limit),
        ..
    } = issuer
    {
        match expires_at {
            Some(at) if at <= *limit => {}
            _ => errors.push(invalid(
                "a token made by a token that expires must expire too, no later than it".to_owned(),
            )),
        }
    }
    errors
}

/// Checks a token that `issuer` wants to create or change for an owner of `owner_role`, with
/// `scopes` in document order (pointers name their index) and `expires_at` (Unix
/// milliseconds, `None`: never). See the module documentation for the rules.
///
/// # Errors
///
/// [`GrantRefusal::Wider`] when the issuer lacks a scope (that comes first: no field rule is
/// reported to an issuer that may not grant the token at all), otherwise
/// [`GrantRefusal::Invalid`] with every broken rule.
pub fn check_grant(
    issuer: &Issuer<'_>,
    owner_role: Role,
    scopes: &[Permission],
    expires_at: Option<i64>,
    limits: GrantLimits,
) -> Result<(), GrantRefusal> {
    if let Issuer::Session { has } | Issuer::Token { has, .. } = issuer {
        let wider = beyond(has, scopes.iter().copied());
        if !wider.is_empty() {
            return Err(GrantRefusal::Wider(wider.into_iter().collect()));
        }
    }
    let owner = role_permissions(owner_role);
    let field = JsonPointer::root().key("scopes");
    let mut errors: Vec<FieldError> = scopes
        .iter()
        .enumerate()
        .filter(|(_index, scope)| !owner.contains(scope))
        .map(|(index, scope)| {
            FieldError::new(
                field.index(index),
                FieldErrorCode::InvalidValue,
                format!(
                    "the owner's role ({}) does not have {scope}",
                    owner_role.as_str()
                ),
            )
        })
        .collect();
    let admin = scopes.iter().copied().find(|scope| scope.area.is_admin());
    errors.extend(check_expiry_rules(issuer, admin, expires_at, limits));
    if errors.is_empty() {
        Ok(())
    } else {
        Err(GrantRefusal::Invalid(errors))
    }
}

/// Whether a token made by another token still lies within it: every scope of the child is
/// granted by the parent's scopes ([`beyond`], the rule [`check_grant`] asks too), and the child ends no later than the parent (a parent that
/// never expires bounds nothing; a child that never expires outlives every parent that does).
///
/// [`check_grant`] keeps this true when a child is made; the store asks it again when a parent
/// is narrowed (fewer scopes or an earlier expiry) and revokes the children that no longer meet
/// it (ADR 0023 addendum, #299), so a token never keeps what its issuer no longer has.
#[must_use]
pub fn within_issuer(
    parent_scopes: &Scopes,
    parent_expires_at: Option<i64>,
    child_scopes: &Scopes,
    child_expires_at: Option<i64>,
) -> bool {
    let ends_in_time = match (parent_expires_at, child_expires_at) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(parent), Some(child)) => child <= parent,
    };
    ends_in_time && beyond(parent_scopes.as_set(), child_scopes.iter()).is_empty()
}

/// A fresh secret from 32 random bytes (the `app` crate fills them from the operating system).
#[must_use]
pub const fn secret_from(bytes: [u8; TOKEN_BYTES]) -> ApiSecret {
    ApiSecret(Token::from_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::effective;
    use crate::policy::{Account, Subject};
    use crate::scope::{Area, Level};
    use crate::session::UserKind;

    const HEX: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

    #[test]
    fn a_service_account_document_is_its_role() {
        use crate::body::{BodyError, parse_writable};
        let parsed: ServiceAccountSpec = parse_writable(br#"{"role":"moderator"}"#).unwrap();
        assert_eq!(
            parsed,
            ServiceAccountSpec {
                role: Role::Moderator
            }
        );
        assert_eq!(
            serde_json::to_string(&ServiceAccountSpec { role: Role::Admin }).unwrap(),
            r#"{"role":"admin"}"#
        );
        assert!(matches!(
            parse_writable::<ServiceAccountSpec>(br#"{"role":"root"}"#),
            Err(BodyError::Invalid(_))
        ));
        assert!(matches!(
            parse_writable::<ServiceAccountSpec>(br#"{"role":"user","x":1}"#),
            Err(BodyError::Invalid(_))
        ));
        assert!(matches!(
            parse_writable::<ServiceAccountSpec>(b"{}"),
            Err(BodyError::Invalid(_))
        ));
        assert_eq!(ServiceAccountSpec::FIELDS, ["role"]);
        assert_eq!(
            ServiceAccountSpec { role: Role::User }.validate(),
            Vec::new()
        );
    }

    fn counting() -> ApiSecret {
        let mut bytes = [0_u8; TOKEN_BYTES];
        for (value, slot) in (0_u8..).zip(bytes.iter_mut()) {
            *slot = value;
        }
        secret_from(bytes)
    }

    fn p(text: &str) -> Permission {
        Permission::parse(text).unwrap()
    }

    #[test]
    fn secrets_round_trip() {
        let secret = counting();
        let text = format!("sct_{HEX}");
        assert_eq!(secret.expose(), text);
        assert_eq!(ApiSecret::parse(text.as_bytes()).unwrap(), secret);
        assert_eq!(secret.token().as_bytes()[31], 31);
        assert_eq!(secret.visible_prefix(), "sct_00010203");
        assert_eq!(SECRET_LEN, 68);
        assert_eq!(VISIBLE_LEN, 12);
        assert_eq!(
            ApiSecret::new(Token::from_bytes([7; 32])),
            secret_from([7; 32])
        );
    }

    #[test]
    fn secrets_are_refused_with_the_reason() {
        let good = format!("sct_{HEX}");
        assert_eq!(
            ApiSecret::parse(&good.as_bytes()[..67]),
            Err(SecretError::WrongLength(67))
        );
        assert_eq!(
            ApiSecret::parse(format!("{good}0").as_bytes()),
            Err(SecretError::WrongLength(69))
        );
        assert_eq!(ApiSecret::parse(b""), Err(SecretError::WrongLength(0)));
        // The bare token of a session has the right digits but no prefix.
        assert_eq!(
            ApiSecret::parse(format!("{HEX}0000").as_bytes()),
            Err(SecretError::MissingPrefix)
        );
        for prefix in ["SCT_", "sct-", "scu_", "sc_t", "xct_"] {
            assert_eq!(
                ApiSecret::parse(format!("{prefix}{HEX}").as_bytes()),
                Err(SecretError::MissingPrefix),
                "{prefix}"
            );
        }
        for (index, bad) in [(4, b'A'), (5, b'g'), (67, b'F'), (40, b' '), (66, b'/')] {
            let mut text = good.clone().into_bytes();
            text[index] = bad;
            assert_eq!(
                ApiSecret::parse(&text),
                Err(SecretError::InvalidCharacter(index)),
                "{index}"
            );
        }
        assert_eq!(
            SecretError::WrongLength(3).to_string(),
            "a token secret has 68 characters, not 3"
        );
        assert_eq!(
            SecretError::MissingPrefix.to_string(),
            "a token secret starts with \"sct_\""
        );
        assert_eq!(
            SecretError::InvalidCharacter(9).to_string(),
            "character 9 of the token secret is not a lowercase hex digit"
        );
    }

    #[test]
    fn a_secret_never_shows_in_debug() {
        assert_eq!(format!("{:?}", counting()), "ApiSecret(<redacted>)");
        assert!(!format!("{:?}", Some(counting())).contains("0001"));
    }

    #[test]
    fn secrets_that_do_not_look_random() {
        // The published example: the bytes 0 to 31. It has all sixteen digits.
        assert!(!counting().looks_random());
        assert!(!secret_from([0; 32]).looks_random());
        assert!(!secret_from([0xab; 32]).looks_random());
        // Exactly the minimum of distinct digits passes, one fewer does not.
        let digits = |count: u8| {
            let mut bytes = [0_u8; 32];
            for (index, slot) in bytes.iter_mut().enumerate() {
                let index = u8::try_from(index).unwrap();
                *slot = (index % count) * 0x11;
            }
            bytes[31] = 0x10;
            secret_from(bytes)
        };
        assert!(digits(8).looks_random());
        assert!(!digits(7).looks_random());
    }

    /// Bytes from `start` that grow by `step` each (modulo 256).
    fn stepping(start: u8, step: u8) -> [u8; 32] {
        let mut value = start;
        [(); 32].map(|()| {
            let byte = value;
            value = value.wrapping_add(step);
            byte
        })
    }

    #[test]
    fn counting_and_repeating_secrets_do_not_look_random() {
        for (start, step) in [(0, 1), (1, 1), (0xe0, 1), (0xf8, 1), (31, 0xff), (3, 7)] {
            let bytes = stepping(start, step);
            assert!(!secret_from(bytes).looks_random(), "{start} {step}");
            // One byte out of step, at either end or inside, and it is no such sequence.
            for index in [0, 15, 31] {
                let mut changed = bytes;
                changed[index] ^= 0x80;
                // The example with a byte changed is still the example.
                assert_eq!(
                    secret_from(changed).looks_random(),
                    (start, step) != (0, 1),
                    "{start} {step} {index}"
                );
            }
        }
        // `0123456789abcdef` four times, and any half written twice.
        let digits = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
        let mut bytes = [0_u8; 32];
        for (index, slot) in bytes.iter_mut().enumerate() {
            *slot = digits[index % 8];
        }
        assert!(!secret_from(bytes).looks_random());
        bytes[3] = 0x42;
        assert!(secret_from(bytes).looks_random());
        bytes[19] = 0x42;
        assert!(!secret_from(bytes).looks_random());
    }

    /// The first `period` of these 33 digits, repeated to `length` digits.
    fn repeated(period: usize, length: usize) -> String {
        "0123456789abcdeffedcba98765432100"
            .chars()
            .take(period)
            .cycle()
            .take(length)
            .collect()
    }

    fn from_digits(hex: &str) -> ApiSecret {
        ApiSecret::parse(format!("{SECRET_PREFIX}{hex}").as_bytes()).unwrap()
    }

    #[test]
    fn a_repeated_text_of_up_to_32_digits_does_not_look_random() {
        // Below eight digits the count of digits refuses it anyway.
        for period in 8..=32 {
            let text = repeated(period, 64);
            assert!(!from_digits(&text).looks_random(), "{period}");
            // One digit off, at the very end, and it repeats no more.
            let changed = if text.ends_with('5') { '6' } else { '5' };
            let almost = format!("{}{changed}", repeated(period, 63));
            assert!(from_digits(&almost).looks_random(), "{period}");
        }
        assert!(from_digits(&repeated(33, 64)).looks_random());
    }

    #[test]
    fn a_copy_of_the_example_with_a_few_digits_changed_does_not_look_random() {
        let example = ApiSecret::documented_example();
        assert_eq!(example, counting());
        assert!(!example.looks_random());
        let changed = |count: usize| {
            let hex: String = example
                .0
                .to_hex()
                .chars()
                .enumerate()
                // Every seventh digit, so that the changes are spread.
                .map(|(index, digit)| match digit {
                    'e' if index % 7 == 0 && index / 7 < count => 'd',
                    _ if index % 7 == 0 && index / 7 < count => 'e',
                    other => other,
                })
                .collect();
            from_digits(&hex)
        };
        for count in 1..=8 {
            assert!(!changed(count).looks_random(), "{count}");
        }
        assert!(changed(9).looks_random());
    }

    #[test]
    fn visible_prefixes() {
        assert!(is_visible_prefix("sct_00010203"));
        assert!(is_visible_prefix("sct_abcdef09"));
        for bad in [
            "",
            "sct_0001020",
            "sct_000102030",
            "sct_0001020A",
            "sct_0001020g",
            "SCT_00010203",
            "xct_00010203",
            "sct-00010203",
        ] {
            assert!(!is_visible_prefix(bad), "{bad}");
        }
        assert!(is_visible_prefix(&counting().visible_prefix()));
    }

    #[test]
    fn token_names() {
        for good in ["a", "0", "ci", "deploy.prod", "a_b-c.d", &"x".repeat(64)] {
            assert_eq!(TokenName::parse(good).unwrap().as_str(), good);
        }
        assert_eq!(TokenName::parse("ci").unwrap().to_string(), "ci");
        assert_eq!(TokenName::parse(""), Err(NameError::Empty));
        assert_eq!(
            TokenName::parse(&"x".repeat(65)),
            Err(NameError::TooLong(65))
        );
        for (bad, index) in [
            ("A", 0),
            ("ab C", 2),
            ("a/b", 1),
            ("a%2f", 1),
            ("ä", 0),
            ("a\n", 1),
            ("a:b", 1),
        ] {
            assert_eq!(
                TokenName::parse(bad),
                Err(NameError::InvalidCharacter(index)),
                "{bad:?}"
            );
        }
        for bad in [".", "_a", "-a", ".."] {
            assert_eq!(
                TokenName::parse(bad),
                Err(NameError::LeadingPunctuation),
                "{bad:?}"
            );
        }
        assert_eq!(NameError::Empty.to_string(), "a token name is not empty");
        assert_eq!(
            NameError::TooLong(70).to_string(),
            "a token name has at most 64 characters, not 70"
        );
        assert_eq!(
            NameError::InvalidCharacter(2).to_string(),
            "character 2 is not one of a-z, 0-9, '.', '_' or '-' (lowercase only)"
        );
        assert_eq!(
            NameError::LeadingPunctuation.to_string(),
            "a token name starts with a letter or a digit"
        );
    }

    #[test]
    fn timestamps() {
        let cases = [
            ("1970-01-01T00:00:00Z", 0),
            ("1970-01-01T00:00:01Z", 1000),
            ("1970-01-02T00:00:00Z", DAY_MS),
            ("2000-02-29T12:34:56Z", 951_827_696_000),
            ("2024-12-31T23:59:59Z", 1_735_689_599_000),
            ("2025-03-01T00:00:00Z", 1_740_787_200_000),
            ("9999-12-31T23:59:59Z", MAX_TIMESTAMP_MS),
        ];
        for (text, millis) in cases {
            assert_eq!(parse_timestamp(text), Ok(millis), "{text}");
            assert_eq!(format_timestamp(millis).as_deref(), Some(text), "{text}");
        }
        // The fraction of a second is dropped when formatting.
        assert_eq!(
            format_timestamp(1999).as_deref(),
            Some("1970-01-01T00:00:01Z")
        );
        assert_eq!(format_timestamp(-1), None);
        assert_eq!(format_timestamp(MAX_TIMESTAMP_MS + 1), None);
        assert_eq!(format_timestamp(MAX_TIMESTAMP_MS + 999).as_deref(), None);
    }

    #[test]
    fn timestamps_have_one_spelling() {
        for bad in [
            "",
            "2025-01-01",
            "2025-01-01T00:00:00",
            "2025-01-01t00:00:00Z",
            "2025-01-01T00:00:00z",
            "2025-01-01 00:00:00Z",
            "2025-01-01T00:00:00.000Z",
            "2025-01-01T00:00:00+00:00",
            "2025-1-01T00:00:00Z",
            "+025-01-01T00:00:00Z",
            "2025-01-01T00:00:0aZ",
            "2025/01/01T00:00:00Z",
            " 2025-01-01T00:00:00Z",
            "２０２５-01-01T00:00:00Z",
        ] {
            assert_eq!(parse_timestamp(bad), Err(TimeError::Format), "{bad:?}");
        }
        for bad in [
            "1969-12-31T23:59:59Z",
            "2025-00-01T00:00:00Z",
            "2025-13-01T00:00:00Z",
            "2025-01-00T00:00:00Z",
            "2025-01-32T00:00:00Z",
            "2025-02-29T00:00:00Z",
            "1900-02-29T00:00:00Z",
            "2025-04-31T00:00:00Z",
            "2025-01-01T24:00:00Z",
            "2025-01-01T00:60:00Z",
            "2025-01-01T00:00:60Z",
        ] {
            assert_eq!(parse_timestamp(bad), Err(TimeError::NoSuchTime), "{bad:?}");
        }
        assert!(parse_timestamp("2024-02-29T00:00:00Z").is_ok());
        assert!(parse_timestamp("2000-02-29T00:00:00Z").is_ok());
        assert!(parse_timestamp("2025-04-30T00:00:00Z").is_ok());
        assert_eq!(
            TimeError::Format.to_string(),
            "a time is written YYYY-MM-DDTHH:MM:SSZ (UTC, whole seconds)"
        );
        assert_eq!(
            TimeError::NoSuchTime.to_string(),
            "this date or time does not exist (or lies before 1970)"
        );
    }

    #[test]
    fn the_calendar_helpers() {
        assert!(is_leap(2024));
        assert!(is_leap(2000));
        assert!(!is_leap(1900));
        assert!(!is_leap(2025));
        assert_eq!(days_in_month(2025, 2), 28);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2025, 1), 31);
        assert_eq!(days_in_month(2025, 4), 30);
        assert_eq!(days_in_month(2025, 13), 0);
        assert_eq!(days_in_month(2025, 0), 0);
        assert_eq!(number(b"0042"), Some(42));
        assert_eq!(number(b"4a"), None);
        assert_eq!(number(b""), Some(0));
        for days in [0, 59, 60, 365, 10_957, 2_932_896] {
            let (year, month, day) = civil_from_days(days);
            assert_eq!(days_from_civil(year, month, day), days, "{days}");
        }
    }

    fn spec(scopes: &[&str], expires_at: Option<&str>) -> TokenSpec {
        TokenSpec {
            scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
            expires_at: expires_at.map(str::to_owned),
        }
    }

    #[test]
    fn the_writable_shape_and_its_rules() {
        assert_eq!(TokenSpec::FIELDS, ["scopes", "expires_at"]);
        assert_eq!(spec(&[], None).validate(), Vec::new());
        assert_eq!(
            spec(
                &["sites:write", "admin:zones:read"],
                Some("2030-01-01T00:00:00Z")
            )
            .validate(),
            Vec::new()
        );
        let errors = spec(
            &["sites:write", "nope", "sites:write", "admin:x:read"],
            Some("tomorrow"),
        )
        .validate();
        let summary: Vec<(&str, FieldErrorCode, &str)> = errors
            .iter()
            .map(|error| (error.pointer.as_str(), error.code, error.detail.as_str()))
            .collect();
        assert_eq!(
            summary,
            [
                (
                    "/scopes/1",
                    FieldErrorCode::InvalidValue,
                    "\"nope\" is not a scope: a scope is <area>:<read|write>"
                ),
                (
                    "/scopes/2",
                    FieldErrorCode::Duplicate,
                    "\"sites:write\" is listed twice"
                ),
                (
                    "/scopes/3",
                    FieldErrorCode::InvalidValue,
                    "\"admin:x:read\" is not a scope: this scope names no area"
                ),
                (
                    "/expires_at",
                    FieldErrorCode::InvalidValue,
                    "\"tomorrow\" is not a time: a time is written YYYY-MM-DDTHH:MM:SSZ (UTC, whole seconds)"
                ),
            ]
        );
        let all: Vec<String> = Permission::all().map(|scope| scope.to_string()).collect();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        assert_eq!(spec(&all, None).validate(), Vec::new());
        let mut too_many = all.clone();
        too_many.push("sites:read");
        let errors = spec(&too_many, None).validate();
        assert_eq!(errors[0].code, FieldErrorCode::TooMany);
        assert_eq!(errors[0].pointer.as_str(), "/scopes");
        assert_eq!(errors[0].detail, "21 scopes given, at most 20 are allowed");
        assert_eq!(errors.len(), 2, "and the duplicate");
    }

    #[test]
    fn the_stored_form_of_a_spec() {
        let document = spec(
            &["tokens:read", "sites:write", "nope"],
            Some("2030-01-01T00:00:00Z"),
        );
        assert_eq!(document.permissions(), [p("tokens:read"), p("sites:write")]);
        assert_eq!(document.expiry(), Some(1_893_456_000_000));
        assert_eq!(spec(&[], Some("x")).expiry(), None);
        assert_eq!(spec(&[], None).expiry(), None);
        let stored = TokenSpec::of(&document.scope_set(), document.expiry());
        assert_eq!(
            stored,
            spec(
                &["sites:write", "tokens:read"],
                Some("2030-01-01T00:00:00Z")
            )
        );
        assert_eq!(TokenSpec::of(&Scopes::none(), None), spec(&[], None));
        assert_eq!(
            serde_json::to_value(spec(&["sites:read"], None)).unwrap(),
            serde_json::json!({"scopes": ["sites:read"], "expires_at": null})
        );
    }

    const NOW: i64 = 1_800_000_000_000;
    const LIMITS: GrantLimits = GrantLimits {
        now: NOW,
        admin_max_ms: 90 * DAY_MS,
    };

    fn person(role: Role) -> Account<'static> {
        Account {
            login: "someone",
            kind: UserKind::Person,
            role,
        }
    }

    fn invalid(refusal: Result<(), GrantRefusal>) -> Vec<(String, String)> {
        match refusal {
            Err(GrantRefusal::Invalid(errors)) => errors
                .into_iter()
                .map(|error| (error.pointer.as_str().to_owned(), error.detail))
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_session_grants_what_its_account_may_do() {
        let user = effective(&Subject::FreshSession(person(Role::User)));
        let issuer = Issuer::Session { has: &user };
        assert_eq!(
            check_grant(
                &issuer,
                Role::User,
                &[p("sites:write"), p("tokens:read")],
                None,
                LIMITS
            ),
            Ok(())
        );
        assert_eq!(
            check_grant(
                &issuer,
                Role::User,
                &[
                    p("sites:write"),
                    p("admin:zones:read"),
                    p("moderation:read")
                ],
                None,
                LIMITS
            ),
            Err(GrantRefusal::Wider(vec![
                p("admin:zones:read"),
                p("moderation:read")
            ]))
        );
    }

    #[test]
    fn a_token_grants_only_a_subset_of_its_own_scopes() {
        let scopes = Scopes::parse(["sites:write", "tokens:write"]).unwrap();
        let has = effective(&Subject::Token {
            owner: person(Role::Admin),
            scopes: &scopes,
        });
        let issuer = Issuer::Token {
            has: &has,
            expires_at: None,
        };
        for granted in [
            &[][..],
            &[p("sites:read")],
            &[p("sites:write"), p("tokens:write")],
            &[p("tokens:read")],
        ] {
            assert_eq!(
                check_grant(&issuer, Role::Admin, granted, None, LIMITS),
                Ok(()),
                "{granted:?}"
            );
        }
        // Its owner is an admin, but the token itself has no admin scope: no widening.
        assert_eq!(
            check_grant(
                &issuer,
                Role::Admin,
                &[p("sites:write"), p("admin:users:write"), p("account:read")],
                Some(NOW + DAY_MS),
                LIMITS
            ),
            Err(GrantRefusal::Wider(vec![
                p("account:read"),
                p("admin:users:write")
            ]))
        );
        // A scope the owner's role lost is not the token's any more either.
        let admin_scopes = Scopes::parse(["admin:zones:write"]).unwrap();
        let demoted = effective(&Subject::Token {
            owner: person(Role::User),
            scopes: &admin_scopes,
        });
        assert_eq!(
            check_grant(
                &Issuer::Token {
                    has: &demoted,
                    expires_at: None
                },
                Role::User,
                &[p("admin:zones:read")],
                Some(NOW + DAY_MS),
                LIMITS
            ),
            Err(GrantRefusal::Wider(vec![p("admin:zones:read")]))
        );
    }

    #[test]
    fn a_token_never_outlives_the_token_that_made_it() {
        let scopes = Scopes::parse(["sites:write"]).unwrap();
        let has = effective(&Subject::Token {
            owner: person(Role::User),
            scopes: &scopes,
        });
        let issuer = Issuer::Token {
            has: &has,
            expires_at: Some(NOW + 10 * DAY_MS),
        };
        let grant =
            |expires_at| check_grant(&issuer, Role::User, &[p("sites:read")], expires_at, LIMITS);
        assert_eq!(grant(Some(NOW + 10 * DAY_MS)), Ok(()));
        assert_eq!(grant(Some(NOW + DAY_MS)), Ok(()));
        let message = "a token made by a token that expires must expire too, no later than it";
        assert_eq!(
            invalid(grant(Some(NOW + 10 * DAY_MS + 1))),
            [("/expires_at".to_owned(), message.to_owned())]
        );
        assert_eq!(
            invalid(grant(None)),
            [("/expires_at".to_owned(), message.to_owned())]
        );
    }

    #[test]
    fn every_scope_must_be_within_the_owners_role() {
        // An admin issues a token for a service account with the role `user`.
        let admin = effective(&Subject::FreshSession(person(Role::Admin)));
        assert_eq!(
            invalid(check_grant(
                &Issuer::Session { has: &admin },
                Role::User,
                &[
                    p("sites:write"),
                    p("admin:zones:read"),
                    p("moderation:write")
                ],
                Some(NOW + DAY_MS),
                LIMITS
            )),
            [
                (
                    "/scopes/1".to_owned(),
                    "the owner's role (user) does not have admin:zones:read".to_owned()
                ),
                (
                    "/scopes/2".to_owned(),
                    "the owner's role (user) does not have moderation:write".to_owned()
                ),
            ]
        );
        assert_eq!(
            check_grant(
                &Issuer::Operator,
                Role::Moderator,
                &[p("moderation:write")],
                Some(NOW + DAY_MS),
                LIMITS
            ),
            Ok(())
        );
        assert_eq!(
            invalid(check_grant(
                &Issuer::Operator,
                Role::Moderator,
                &[p("admin:users:read")],
                Some(NOW + DAY_MS),
                LIMITS
            )),
            [(
                "/scopes/0".to_owned(),
                "the owner's role (moderator) does not have admin:users:read".to_owned()
            )]
        );
    }

    #[test]
    fn admin_scopes_need_an_expiry_within_the_maximum() {
        let admin = effective(&Subject::FreshSession(person(Role::Admin)));
        let issuer = Issuer::Session { has: &admin };
        let grant = |scopes: &[Permission], expires_at| {
            check_grant(&issuer, Role::Admin, scopes, expires_at, LIMITS)
        };
        for scope in [
            "admin:zones:read",
            "admin:users:write",
            "admin:settings:read",
            "admin:blocklist:write",
            "admin:tokens:read",
            "moderation:read",
        ] {
            assert_eq!(
                invalid(grant(&[p("sites:read"), p(scope)], None)),
                [(
                    "/expires_at".to_owned(),
                    format!(
                        "a token with an admin scope ({scope}) needs an expiry, at most 90 days ahead"
                    )
                )],
                "{scope}"
            );
            assert_eq!(grant(&[p(scope)], Some(NOW + 90 * DAY_MS)), Ok(()));
            assert_eq!(
                invalid(grant(&[p(scope)], Some(NOW + 90 * DAY_MS + 1))),
                [(
                    "/expires_at".to_owned(),
                    format!(
                        "a token with an admin scope ({scope}) may live at most 90 days (settings group tokens)"
                    )
                )]
            );
        }
        // Scopes of the person's own areas need no expiry.
        assert_eq!(
            grant(
                &[p("sites:write"), p("account:write"), p("tokens:write")],
                None
            ),
            Ok(())
        );
    }

    #[test]
    fn the_expiry_lies_in_the_future() {
        let issuer = Issuer::Operator;
        let grant = |expires_at| check_grant(&issuer, Role::User, &[], expires_at, LIMITS);
        assert_eq!(grant(Some(NOW + 1)), Ok(()));
        for past in [NOW, NOW - 1, 0] {
            assert_eq!(
                invalid(grant(Some(past))),
                [(
                    "/expires_at".to_owned(),
                    "the expiry must lie in the future".to_owned()
                )],
                "{past}"
            );
        }
        // Every broken rule is listed: past, and an admin scope beyond the owner's role.
        assert_eq!(
            invalid(check_grant(
                &issuer,
                Role::User,
                &[p("admin:tokens:read")],
                Some(NOW),
                LIMITS
            ))
            .len(),
            2
        );
    }

    #[test]
    fn refusals_say_what_is_wrong() {
        assert_eq!(
            GrantRefusal::Wider(vec![p("sites:write"), p("admin:zones:read")]).to_string(),
            "the issuer does not have sites:write, admin:zones:read itself; a token can only grant scopes it has"
        );
        assert_eq!(
            GrantRefusal::Invalid(vec![FieldError::new(
                JsonPointer::root().key("expires_at"),
                FieldErrorCode::InvalidValue,
                "x"
            )])
            .to_string(),
            "the token is invalid: /expires_at: x;"
        );
        assert_eq!(whole_days(DAY_MS - 1), 0);
        assert_eq!(whole_days(3 * DAY_MS), 3);
    }

    #[test]
    fn admin_areas() {
        let admin: Vec<&str> = Area::ALL
            .into_iter()
            .filter(|area| area.is_admin())
            .map(Area::as_str)
            .collect();
        assert_eq!(
            admin,
            [
                "admin:zones",
                "admin:users",
                "admin:settings",
                "admin:blocklist",
                "admin:tokens",
                "admin:audit",
                "moderation"
            ]
        );
        assert!(!Permission::new(Area::Sites, Level::Write).area.is_admin());
    }

    #[test]
    fn a_child_lies_within_its_issuer_only_when_scopes_and_expiry_both_do() {
        let scopes = |list: &[&str]| Scopes::parse(list.iter().copied()).unwrap();
        let parent = scopes(&["sites:write", "tokens:write"]);
        // Scopes: a subset (a `write` covers the `read` of its area) is within, a scope the
        // parent lacks is not, and no scope at all always is.
        for (child, within) in [
            (scopes(&["sites:write"]), true),
            (scopes(&["sites:read", "tokens:read"]), true),
            (scopes(&["sites:write", "tokens:write"]), true),
            (Scopes::none(), true),
            (scopes(&["account:read"]), false),
            (scopes(&["sites:write", "account:read"]), false),
        ] {
            assert_eq!(
                within_issuer(&parent, Some(100), &child, Some(100)),
                within,
                "{child:?}"
            );
            assert_eq!(
                within_issuer(&parent, None, &child, None),
                within,
                "{child:?}"
            );
        }
        // Expiry: earlier or the same moment is within, later is not, and "never" is not
        // within a parent that ends; a parent that never ends bounds nothing.
        let same = scopes(&["sites:read"]);
        assert!(within_issuer(&parent, Some(100), &same, Some(99)));
        assert!(within_issuer(&parent, Some(100), &same, Some(100)));
        assert!(!within_issuer(&parent, Some(100), &same, Some(101)));
        assert!(!within_issuer(&parent, Some(100), &same, None));
        assert!(within_issuer(&parent, None, &same, Some(i64::MAX)));
        assert!(within_issuer(&parent, None, &same, None));
    }
}
