//! Who needs a second factor (#514, ADR 0077): the settings group `second-factor`.
//!
//! The group says of whom the instance asks one. Whether an account has one is known to the database, and what an account
//! without one may still do is decided in [`crate::policy::admit`]. How long it has to set one up is counted in
//! [`crate::factor_deadline`] (#566, ADR 0080).

use serde::{Deserialize, Serialize};

use crate::api_token::DAY_MS;
use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::session::Role;

/// How many days an account has to set one up when nobody changed that.
pub const DEFAULT_DEADLINE_DAYS: u16 = 30;

/// The fewest: the time counts in steps of up to an hour, and people need a day on which they look at their mail.
pub const MIN_DEADLINE_DAYS: u16 = 1;

/// The most: a year. Whoever wants no end asks nobody.
pub const MAX_DEADLINE_DAYS: u16 = 365;

/// Whose accounts need a second factor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum RequiredFor {
    /// Nobody has to have one; everybody may (the default).
    #[default]
    Nobody,
    /// Persons with the role `admin`.
    Administrators,
    /// Every person.
    Everybody,
}

impl RequiredFor {
    /// Every value, in the order of the `OpenAPI` enum.
    pub const ALL: [Self; 3] = [Self::Nobody, Self::Administrators, Self::Everybody];

    /// The name in documents and messages.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nobody => "nobody",
            Self::Administrators => "administrators",
            Self::Everybody => "everybody",
        }
    }

    /// Whether a person with this role needs one.
    #[must_use]
    pub fn applies_to(self, role: Role) -> bool {
        match self {
            Self::Nobody => false,
            Self::Administrators => role == Role::Admin,
            Self::Everybody => true,
        }
    }
}

/// Settings group `second-factor`: who needs a second factor. A group that was never written means `nobody`.
///
/// It is about persons whose password alone would log in. Service accounts have no password, and somebody who can log in
/// only through the sign-in provider is left to the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct RequiredFactor {
    /// Whose accounts need one. Such an account that has none can only set one up, log out and delete itself.
    pub required_for: RequiredFor,
    /// How many days such an account has to set one up (1 to 365, default 30). Then it is locked until an admin
    /// releases it. Only days on which the server runs count. A longer time counts for every account that is not locked yet, a
    /// shorter one only for those whose time begins later.
    // Not in documents from before #566.
    #[serde(default = "default_deadline_days")]
    #[cfg_attr(
        feature = "openapi",
        schema(required, example = 30, minimum = 1, maximum = 365)
    )]
    pub deadline_days: u16,
}

const fn default_deadline_days() -> u16 {
    DEFAULT_DEADLINE_DAYS
}

impl Default for RequiredFactor {
    fn default() -> Self {
        Self {
            required_for: RequiredFor::default(),
            deadline_days: DEFAULT_DEADLINE_DAYS,
        }
    }
}

impl RequiredFactor {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "second-factor";

    /// The time in milliseconds.
    #[must_use]
    pub fn deadline_ms(&self) -> i64 {
        i64::from(self.deadline_days).saturating_mul(DAY_MS)
    }

    fn check_deadline(self) -> Vec<FieldError> {
        if (MIN_DEADLINE_DAYS..=MAX_DEADLINE_DAYS).contains(&self.deadline_days) {
            return Vec::new();
        }
        vec![FieldError::new(
            JsonPointer::root().key("deadline_days"),
            FieldErrorCode::InvalidValue,
            format!(
                "{} days: an account has {MIN_DEADLINE_DAYS} to {MAX_DEADLINE_DAYS} days to set up a second factor",
                self.deadline_days
            ),
        )]
    }
}

impl Writable for RequiredFactor {
    const FIELDS: &'static [&'static str] = &["required_for", "deadline_days"];
    const RULES: &'static [Rule<Self>] = &[|group| group.check_deadline()];
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{canonical, parse_writable};

    #[test]
    fn who_needs_one() {
        let of = |rule: RequiredFor| {
            [Role::User, Role::Moderator, Role::Admin].map(|role| rule.applies_to(role))
        };
        assert_eq!(of(RequiredFor::Nobody), [false; 3]);
        assert_eq!(of(RequiredFor::Administrators), [false, false, true]);
        assert_eq!(of(RequiredFor::Everybody), [true; 3]);
    }

    #[test]
    fn nobody_is_the_default() {
        assert_eq!(RequiredFactor::GROUP, "second-factor");
        assert_eq!(RequiredFactor::default().required_for, RequiredFor::Nobody);
        assert_eq!(RequiredFactor::default().deadline_days, 30);
        assert_eq!(RequiredFactor::default().deadline_ms(), 2_592_000_000);
    }

    /// A document from before the deadline is read, but no longer written.
    #[test]
    fn a_document_without_the_days_means_thirty() {
        let old = r#"{"required_for":"everybody"}"#;
        let read: RequiredFactor = serde_json::from_str(old).unwrap();
        assert_eq!(read.deadline_days, 30);
        assert!(parse_writable::<RequiredFactor>(old.as_bytes()).is_err());
    }

    #[test]
    fn the_days_have_bounds() {
        for (days, valid) in [(0, false), (1, true), (365, true), (366, false)] {
            let text = format!(r#"{{"required_for":"everybody","deadline_days":{days}}}"#);
            match parse_writable::<RequiredFactor>(text.as_bytes()) {
                Ok(group) => assert!(valid && group.deadline_days == days, "{days}"),
                Err(error) => {
                    assert!(!valid, "{days}");
                    assert_eq!(
                        error.to_string(),
                        format!(
                            "the document has invalid fields: /deadline_days: {days} days: an account has 1 to 365 days to set up a second factor;"
                        )
                    );
                }
            }
        }
    }

    #[test]
    fn the_names_are_those_of_the_document() {
        let names = RequiredFor::ALL.map(RequiredFor::as_str);
        assert_eq!(names, ["nobody", "administrators", "everybody"]);
        for required_for in RequiredFor::ALL {
            let group = RequiredFactor {
                required_for,
                deadline_days: 30,
            };
            let text = canonical(&group);
            assert_eq!(
                text,
                format!(
                    "{{\"required_for\":\"{}\",\"deadline_days\":30}}",
                    required_for.as_str()
                )
            );
            assert_eq!(
                parse_writable::<RequiredFactor>(text.as_bytes()).unwrap(),
                group
            );
        }
    }

    #[test]
    fn anything_else_is_refused() {
        for text in [
            "{}",
            r#"{"required_for":"admins","deadline_days":30}"#,
            r#"{"required_for":"Everybody","deadline_days":30}"#,
            r#"{"required_for":null,"deadline_days":30}"#,
            r#"{"required_for":["everybody"],"deadline_days":30}"#,
            r#"{"required_for":"nobody","deadline_days":30,"since":1}"#,
            r#"{"required_for":"nobody","deadline_days":null}"#,
            r#"{"required_for":"nobody","deadline_days":-1}"#,
            r#"{"required_for":"nobody","deadline_days":1.5}"#,
        ] {
            assert!(
                parse_writable::<RequiredFactor>(text.as_bytes()).is_err(),
                "{text}"
            );
        }
    }
}
