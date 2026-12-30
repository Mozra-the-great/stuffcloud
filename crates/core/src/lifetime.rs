//! How long a hosted site lives (SPEC 8.2, ADR 0056): what somebody can choose, the end that follows from it, and
//! the settings group `lifetimes`.
//!
//! Every time is in UTC milliseconds since 1970. A preset counts from the moment it is chosen for a site that is
//! published, or from the start of the publish for a new one.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::api_token::DAY_MS;
use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::session::HOUR_MS;

/// Default of [`Lifetimes::max_days`].
pub const DEFAULT_MAX_DAYS: u32 = 365;

/// Smallest accepted [`Lifetimes::max_days`]: the longest preset, so every preset is always possible.
pub const MIN_MAX_DAYS: u32 = 30;

/// Largest accepted [`Lifetimes::max_days`] (ten years).
pub const MAX_MAX_DAYS: u32 = 3650;

/// Default of [`Lifetimes::grace_days`].
pub const DEFAULT_GRACE_DAYS: u32 = 7;

/// Largest accepted [`Lifetimes::grace_days`].
pub const MAX_GRACE_DAYS: u32 = 90;

/// A lifetime with a name. `permanent` is for accounts only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Preset {
    /// One hour.
    #[serde(rename = "1h")]
    Hour,
    /// One day.
    #[serde(rename = "1d")]
    Day,
    /// Seven days.
    #[serde(rename = "7d")]
    Week,
    /// Thirty days.
    #[default]
    #[serde(rename = "30d")]
    Month,
    /// Without an end.
    #[serde(rename = "permanent")]
    Permanent,
}

impl Preset {
    /// All of them, the shortest first.
    pub const ALL: [Self; 5] = [
        Self::Hour,
        Self::Day,
        Self::Week,
        Self::Month,
        Self::Permanent,
    ];

    /// The name in documents.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hour => "1h",
            Self::Day => "1d",
            Self::Week => "7d",
            Self::Month => "30d",
            Self::Permanent => "permanent",
        }
    }

    /// How long it is; `None` without an end.
    #[must_use]
    pub const fn millis(self) -> Option<i64> {
        match self {
            Self::Hour => Some(HOUR_MS),
            Self::Day => Some(DAY_MS),
            Self::Week => Some(7 * DAY_MS),
            Self::Month => Some(30 * DAY_MS),
            Self::Permanent => None,
        }
    }
}

/// What somebody chooses for a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifetime {
    /// One with a name.
    Preset(Preset),
    /// Until this moment.
    Until(i64),
}

/// The end of a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// It has none.
    Never,
    /// From this moment on the site is over.
    At(i64),
}

impl End {
    /// As it is stored: `None` for no end.
    #[must_use]
    pub const fn millis(self) -> Option<i64> {
        match self {
            Self::Never => None,
            Self::At(at) => Some(at),
        }
    }
}

/// Why a lifetime is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifetimeError {
    /// Only the site of an account can be permanent.
    NeedsAccount,
    /// The end is now or was before.
    Passed,
    /// The end is later than the admin allows.
    TooLate(u32),
    /// The end is later than a site without an account may last, in days from when it was first published.
    TooLateWithoutAccount(u32),
}

impl fmt::Display for LifetimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeedsAccount => f.write_str("only the site of an account can be permanent"),
            Self::Passed => f.write_str("the end has to be in the future"),
            Self::TooLate(days) => write!(f, "the end can be at most {days} days from now"),
            Self::TooLateWithoutAccount(days) => write!(
                f,
                "a site without an account ends at most {days} days after it was first published"
            ),
        }
    }
}

impl std::error::Error for LifetimeError {}

/// Settings group `lifetimes`: how long sites live (SPEC 8.2). A group that was never written means the defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Lifetimes {
    /// The lifetime of a new site for which none is chosen (default `30d`). With `permanent`, a site without an
    /// account gets `30d`.
    pub default_lifetime: Preset,
    /// The latest end that can be chosen as a date, in days from then (30 to 3650, default 365). It says nothing
    /// about permanent sites, and changes no site that has an end already.
    #[cfg_attr(
        feature = "openapi",
        schema(example = 365, minimum = 30, maximum = 3650)
    )]
    pub max_days: u32,
    /// How many days a site that is over is kept, offline, before it is deleted for good (1 to 90, default 7). In
    /// this time its owner can extend it. A lower number also counts for sites that are over already.
    #[cfg_attr(feature = "openapi", schema(example = 7, minimum = 1, maximum = 90))]
    pub grace_days: u32,
}

impl Default for Lifetimes {
    fn default() -> Self {
        Self {
            default_lifetime: Preset::default(),
            max_days: DEFAULT_MAX_DAYS,
            grace_days: DEFAULT_GRACE_DAYS,
        }
    }
}

fn days_error(field: &str, detail: String) -> Vec<FieldError> {
    vec![FieldError::new(
        JsonPointer::root().key(field),
        FieldErrorCode::InvalidValue,
        detail,
    )]
}

impl Lifetimes {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "lifetimes";

    /// [`Lifetimes::grace_days`] in milliseconds.
    #[must_use]
    pub fn grace_ms(&self) -> i64 {
        i64::from(self.grace_days).saturating_mul(DAY_MS)
    }

    /// The lifetime of a site for which none is chosen; `permanent` says whether it may be permanent
    /// ([`crate::hosting::HostingGrant::permanent`]).
    #[must_use]
    pub fn default_for(&self, permanent: bool) -> Lifetime {
        Lifetime::Preset(match self.default_lifetime {
            Preset::Permanent if !permanent => Preset::Month,
            preset => preset,
        })
    }

    /// The end of a site whose lifetime is chosen at `now`; `permanent` as in [`Lifetimes::default_for`].
    ///
    /// # Errors
    ///
    /// Every [`LifetimeError`].
    pub fn end(&self, lifetime: Lifetime, permanent: bool, now: i64) -> Result<End, LifetimeError> {
        match lifetime {
            Lifetime::Preset(preset) => match preset.millis() {
                Some(length) => Ok(End::At(now.saturating_add(length))),
                None if permanent => Ok(End::Never),
                None => Err(LifetimeError::NeedsAccount),
            },
            Lifetime::Until(at) if at <= now => Err(LifetimeError::Passed),
            Lifetime::Until(at) => {
                let most = i64::from(self.max_days).saturating_mul(DAY_MS);
                if at.saturating_sub(now) > most {
                    Err(LifetimeError::TooLate(self.max_days))
                } else {
                    Ok(End::At(at))
                }
            }
        }
    }

    fn check_max(&self) -> Vec<FieldError> {
        if (MIN_MAX_DAYS..=MAX_MAX_DAYS).contains(&self.max_days) {
            Vec::new()
        } else {
            days_error(
                "max_days",
                format!(
                    "{} days: the latest end is {MIN_MAX_DAYS} to {MAX_MAX_DAYS} days away",
                    self.max_days
                ),
            )
        }
    }

    fn check_grace(&self) -> Vec<FieldError> {
        if (1..=MAX_GRACE_DAYS).contains(&self.grace_days) {
            Vec::new()
        } else {
            days_error(
                "grace_days",
                format!(
                    "{} days: a site that is over is kept for 1 to {MAX_GRACE_DAYS} days",
                    self.grace_days
                ),
            )
        }
    }
}

impl Writable for Lifetimes {
    const FIELDS: &'static [&'static str] = &["default_lifetime", "max_days", "grace_days"];
    const RULES: &'static [Rule<Self>] = &[Self::check_max, Self::check_grace];
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::body::{BodyError, parse_writable};

    const NOW: i64 = 1_800_000_000_000;
    const DAY: i64 = 86_400_000;

    #[test]
    fn a_preset_ends_after_its_time() {
        let limits = Lifetimes::default();
        for (preset, name, length) in [
            (Preset::Hour, "1h", 3_600_000),
            (Preset::Day, "1d", DAY),
            (Preset::Week, "7d", 7 * DAY),
            (Preset::Month, "30d", 30 * DAY),
        ] {
            assert_eq!(preset.as_str(), name);
            assert_eq!(serde_json::to_value(preset).unwrap(), json!(name));
            for permanent in [false, true] {
                assert_eq!(
                    limits.end(Lifetime::Preset(preset), permanent, NOW),
                    Ok(End::At(NOW + length))
                );
            }
        }
        assert_eq!(Preset::Permanent.as_str(), "permanent");
        assert_eq!(
            serde_json::to_value(Preset::Permanent).unwrap(),
            json!("permanent")
        );
        assert_eq!(Preset::ALL.len(), 5);
        assert!(Preset::ALL.is_sorted_by_key(|preset| preset.millis().unwrap_or(i64::MAX)));
    }

    #[test]
    fn only_an_account_has_permanent_sites() {
        let limits = Lifetimes::default();
        let ask = |permanent| limits.end(Lifetime::Preset(Preset::Permanent), permanent, NOW);
        assert_eq!(ask(true), Ok(End::Never));
        assert_eq!(ask(false), Err(LifetimeError::NeedsAccount));
        assert_eq!(End::Never.millis(), None);
        assert_eq!(End::At(5).millis(), Some(5));
        for (default_lifetime, without_account) in [
            (Preset::Permanent, Preset::Month),
            (Preset::Hour, Preset::Hour),
        ] {
            let limits = Lifetimes {
                default_lifetime,
                ..Lifetimes::default()
            };
            assert_eq!(limits.default_for(true), Lifetime::Preset(default_lifetime));
            assert_eq!(limits.default_for(false), Lifetime::Preset(without_account));
        }
    }

    #[test]
    fn a_date_is_in_the_future_and_not_too_far_away() {
        let limits = Lifetimes {
            max_days: 40,
            ..Lifetimes::default()
        };
        let ask = |at| limits.end(Lifetime::Until(at), false, NOW);
        assert_eq!(ask(NOW - 1), Err(LifetimeError::Passed));
        assert_eq!(ask(NOW), Err(LifetimeError::Passed));
        assert_eq!(ask(NOW + 1), Ok(End::At(NOW + 1)));
        assert_eq!(ask(NOW + 40 * DAY), Ok(End::At(NOW + 40 * DAY)));
        assert_eq!(ask(NOW + 40 * DAY + 1), Err(LifetimeError::TooLate(40)));
        assert_eq!(ask(i64::MAX), Err(LifetimeError::TooLate(40)));
        assert_eq!(ask(i64::MIN), Err(LifetimeError::Passed));
        for (error, text) in [
            (
                LifetimeError::NeedsAccount,
                "only the site of an account can be permanent",
            ),
            (LifetimeError::Passed, "the end has to be in the future"),
            (
                LifetimeError::TooLate(40),
                "the end can be at most 40 days from now",
            ),
            (
                LifetimeError::TooLateWithoutAccount(7),
                "a site without an account ends at most 7 days after it was first published",
            ),
        ] {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn the_settings_group() {
        assert_eq!(Lifetimes::GROUP, "lifetimes");
        let standard = Lifetimes::default();
        assert_eq!(
            serde_json::to_value(&standard).unwrap(),
            json!({"default_lifetime": "30d", "max_days": 365, "grace_days": 7})
        );
        assert_eq!(standard.grace_ms(), 7 * DAY);
        let of = |max_days, grace_days| {
            Lifetimes {
                max_days,
                grace_days,
                ..Lifetimes::default()
            }
            .validate()
        };
        for (max_days, grace_days) in [(30, 1), (365, 7), (3650, 90)] {
            assert_eq!(of(max_days, grace_days), []);
        }
        let error = |field, detail: &str| {
            FieldError::new(
                JsonPointer::root().key(field),
                FieldErrorCode::InvalidValue,
                detail,
            )
        };
        assert_eq!(
            of(29, 0),
            [
                error(
                    "max_days",
                    "29 days: the latest end is 30 to 3650 days away"
                ),
                error(
                    "grace_days",
                    "0 days: a site that is over is kept for 1 to 90 days"
                ),
            ]
        );
        assert_eq!(of(3651, 91).len(), 2);
        for text in [
            "{}",
            r#"{"default_lifetime": "2d", "max_days": 30, "grace_days": 1}"#,
            r#"{"default_lifetime": "1d", "max_days": 30}"#,
        ] {
            assert!(
                matches!(
                    parse_writable::<Lifetimes>(text.as_bytes()),
                    Err(BodyError::Invalid(_))
                ),
                "{text}"
            );
        }
    }
}
