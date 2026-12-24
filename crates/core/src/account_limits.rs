//! The limits of one account (SPEC 8.4, SF53, ADR 0053): what differs from the settings group
//! `quotas` ([`crate::settings::Quotas`]) for it. A field without a value follows the instance, also when
//! the group changes later. The next limits per account (size, files, storage) are further fields here.

use serde::{Deserialize, Serialize};

use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::settings::{MAX_SITES_PER_ACCOUNT, Quotas};

/// The own limits of an account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AccountLimits {
    /// How many names of sites the account may take up, as `sites_per_account` of the settings group
    /// `quotas` counts them (0 to 100000). `null`: as many as that group says. 0: the account makes no
    /// new site. A number below what it has takes nothing away.
    #[cfg_attr(feature = "openapi", schema(example = 250, maximum = 100_000))]
    pub sites: Option<u32>,
}

impl AccountLimits {
    /// How many names of sites the account may take up in an instance with these `quotas`.
    #[must_use]
    pub fn sites_in(&self, quotas: &Quotas) -> u32 {
        self.sites.unwrap_or(quotas.sites_per_account)
    }

    /// The one rule: at most [`MAX_SITES_PER_ACCOUNT`] sites.
    fn check_sites(&self) -> Vec<FieldError> {
        self.sites
            .filter(|sites| *sites > MAX_SITES_PER_ACCOUNT)
            .map(|sites| {
                FieldError::new(
                    JsonPointer::root().key("sites"),
                    FieldErrorCode::InvalidValue,
                    format!("{sites} sites: an account may have 0 to {MAX_SITES_PER_ACCOUNT}"),
                )
            })
            .into_iter()
            .collect()
    }
}

impl Writable for AccountLimits {
    const FIELDS: &'static [&'static str] = &["sites"];
    const RULES: &'static [Rule<Self>] = &[Self::check_sites];
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{BodyError, parse_writable};

    #[test]
    fn an_account_follows_the_instance_unless_it_has_a_value() {
        let quotas = Quotas {
            sites_per_account: 7,
            ..Quotas::default()
        };
        assert_eq!(AccountLimits::default().sites_in(&quotas), 7);
        for sites in [0, 3, 100_000] {
            let own = AccountLimits { sites: Some(sites) };
            assert_eq!(own.sites_in(&quotas), sites);
        }
    }

    #[test]
    fn a_limit_is_nothing_or_at_most_that_of_the_instance() {
        for text in [
            r#"{"sites": null}"#,
            r#"{"sites": 0}"#,
            r#"{"sites": 100000, "meta": {}}"#,
        ] {
            assert!(
                parse_writable::<AccountLimits>(text.as_bytes()).is_ok(),
                "{text}"
            );
        }
        let refused = |text: &str| match parse_writable::<AccountLimits>(text.as_bytes()) {
            Err(BodyError::Invalid(errors)) => errors,
            other => panic!("{other:?}"),
        };
        let errors = refused(r#"{"sites": 100001}"#);
        assert_eq!(errors.len(), 1);
        assert_eq!(
            errors[0].to_string(),
            "/sites: 100001 sites: an account may have 0 to 100000"
        );
        for text in ["{}", r#"{"sites": -1}"#, r#"{"sites": 1, "files": 2}"#] {
            assert_eq!(refused(text).len(), 1, "{text}");
        }
    }
}
