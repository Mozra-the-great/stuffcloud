//! Who needs a second factor (#514, ADR 0077): the settings group `second-factor`.
//!
//! The group says of whom the instance asks one. Whether an account has one is known to the database, and what an account
//! without one may still do is decided in [`crate::policy::admit`].

use serde::{Deserialize, Serialize};

use crate::body::Writable;
use crate::session::Role;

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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct RequiredFactor {
    /// Whose accounts need one. Such an account that has none can only set one up, log out and delete itself.
    pub required_for: RequiredFor,
}

impl RequiredFactor {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "second-factor";
}

impl Writable for RequiredFactor {
    const FIELDS: &'static [&'static str] = &["required_for"];
    // No rules: every value of the enum is valid, and serde refuses anything else.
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
    }

    #[test]
    fn the_names_are_those_of_the_document() {
        let names = RequiredFor::ALL.map(RequiredFor::as_str);
        assert_eq!(names, ["nobody", "administrators", "everybody"]);
        for required_for in RequiredFor::ALL {
            let group = RequiredFactor { required_for };
            let text = canonical(&group);
            assert_eq!(
                text,
                format!("{{\"required_for\":\"{}\"}}", required_for.as_str())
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
            r#"{"required_for":"admins"}"#,
            r#"{"required_for":"Everybody"}"#,
            r#"{"required_for":null}"#,
            r#"{"required_for":["everybody"]}"#,
            r#"{"required_for":"nobody","since":1}"#,
        ] {
            assert!(
                parse_writable::<RequiredFactor>(text.as_bytes()).is_err(),
                "{text}"
            );
        }
    }
}
