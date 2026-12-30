//! Accounts that log in through the sign-in provider only (#526, ADR 0081): what an admin sets for one account, the settings group
//! `provider-only`, and for how long such an account can be used after its last login through the provider.
//!
//! The provider tells the app nothing between two logins, so whoever is locked there would go on here with what was opened before. An
//! account that belongs to the provider alone can therefore be used only for some days after the provider last vouched for it:
//! sessions and API tokens both, whatever their own ends are.
//!
//! It is counted by the time of day, not by the time the app runs (unlike [`crate::factor_deadline`]): somebody who left has to be out
//! after the days that were promised, also when the server was off in between. A wrong clock can only cost a login. A login that lies in
//! the future ([`ProviderAccess::is_ahead`]) counts as none, and whoever sees one forgets it for good: it would count after all when its
//! time comes. The next login through the provider sets everything right.

use serde::{Deserialize, Serialize};

use crate::api_token::DAY_MS;
use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::session::starts_ahead;

/// How many days an account can be used after a login through the provider when nobody changed that: as long as a session lasts by
/// default, so people who use the web pages notice nothing.
pub const DEFAULT_ACCESS_DAYS: u16 = 7;

/// The fewest days: with less, a provider that is down for an evening would lock everybody out.
pub const MIN_ACCESS_DAYS: u16 = 1;

/// The most days: whoever is locked at the provider must not go on here for longer than that.
pub const MAX_ACCESS_DAYS: u16 = 90;

/// Settings group `provider-only`: accounts that log in through the sign-in provider only. Which accounts those are is set for each
/// one (`PUT /api/v1/admin/users/{login}/sign-in`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ProviderOnly {
    /// For how many days after its last login through the provider such an account can be used (1 to 90, default 7): its sessions end
    /// then, and its API tokens wait for the next login. It counts at once for every such account.
    #[cfg_attr(feature = "openapi", schema(example = 7, minimum = 1, maximum = 90))]
    pub access_days: u16,
    /// Whether an account that a first login through the provider makes can log in through the provider only from the start. It changes
    /// no account that is there.
    pub new_accounts: bool,
}

impl Default for ProviderOnly {
    fn default() -> Self {
        Self {
            access_days: DEFAULT_ACCESS_DAYS,
            new_accounts: false,
        }
    }
}

impl ProviderOnly {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "provider-only";

    /// The days in milliseconds.
    #[must_use]
    pub fn access_ms(&self) -> i64 {
        i64::from(self.access_days).saturating_mul(DAY_MS)
    }

    fn check_days(self) -> Vec<FieldError> {
        if (MIN_ACCESS_DAYS..=MAX_ACCESS_DAYS).contains(&self.access_days) {
            return Vec::new();
        }
        vec![FieldError::new(
            JsonPointer::root().key("access_days"),
            FieldErrorCode::InvalidValue,
            format!(
                "{} days: an account can be used for {MIN_ACCESS_DAYS} to {MAX_ACCESS_DAYS} days after a login through the provider",
                self.access_days
            ),
        )]
    }
}

impl Writable for ProviderOnly {
    const FIELDS: &'static [&'static str] = &["access_days", "new_accounts"];
    const RULES: &'static [Rule<Self>] = &[|group| group.check_days()];
}

/// How a person logs in (`PUT /api/v1/admin/users/{login}/sign-in`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AccountSignIn {
    /// Whether the account can log in through the sign-in provider only. `true` removes its password, passkeys, authenticator app,
    /// recovery codes and reset link for good, and none of them can be set up while it holds. `false` gives nothing of it back.
    pub provider_only: bool,
}

impl Writable for AccountSignIn {
    const FIELDS: &'static [&'static str] = &["provider_only"];
}

/// What is known of an account that logs in through the provider only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderAccess {
    /// Since when it does (Unix milliseconds).
    pub since: i64,
    /// When the provider last said who the person is (Unix milliseconds); `None`: not since that is written down.
    pub vouched_at: Option<i64>,
    /// How long that counts (milliseconds).
    pub lasts: i64,
}

impl ProviderAccess {
    /// Whether the login lies in the future at `now` ([`starts_ahead`]): the clock was wrong then, or it is now.
    #[must_use]
    pub fn is_ahead(&self, now: i64) -> bool {
        self.vouched_at.is_some_and(|at| starts_ahead(at, now))
    }

    /// Until when the account can be used without another login through the provider (Unix milliseconds); `None`: it has to log in
    /// there first. A login in the future counts as none: it would last longer by the whole error.
    #[must_use]
    pub fn until(&self, now: i64) -> Option<i64> {
        self.vouched_at
            .filter(|at| !starts_ahead(*at, now))
            .map(|at| at.saturating_add(self.lasts))
    }

    /// Whether its sessions are over and its API tokens wait at `now`.
    #[must_use]
    pub fn is_over(&self, now: i64) -> bool {
        self.until(now).is_none_or(|until| now >= until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{canonical, parse_writable};

    #[test]
    fn the_defaults() {
        assert_eq!(ProviderOnly::GROUP, "provider-only");
        let group = ProviderOnly::default();
        assert_eq!((group.access_days, group.new_accounts), (7, false));
        assert_eq!(group.access_ms(), 604_800_000);
        assert_eq!(
            canonical(&group),
            r#"{"access_days":7,"new_accounts":false}"#
        );
    }

    #[test]
    fn the_days_have_bounds() {
        for (days, valid) in [(0, false), (1, true), (90, true), (91, false)] {
            let text = format!(r#"{{"access_days":{days},"new_accounts":true}}"#);
            match parse_writable::<ProviderOnly>(text.as_bytes()) {
                Ok(group) => {
                    assert!(valid && group.access_days == days, "{days}");
                    assert!(group.new_accounts);
                    assert_eq!(canonical(&group), text);
                }
                Err(error) => {
                    assert!(!valid, "{days}");
                    assert_eq!(
                        error.to_string(),
                        format!(
                            "the document has invalid fields: /access_days: {days} days: an account can be used for 1 to 90 days after a login through the provider;"
                        )
                    );
                }
            }
        }
    }

    #[test]
    fn every_field_is_needed_and_no_other_is_known() {
        for text in [
            "{}",
            r#"{"access_days":7}"#,
            r#"{"new_accounts":true}"#,
            r#"{"access_days":7,"new_accounts":null}"#,
            r#"{"access_days":-1,"new_accounts":true}"#,
            r#"{"access_days":1.5,"new_accounts":true}"#,
            r#"{"access_days":7,"new_accounts":true,"since":1}"#,
        ] {
            assert!(
                parse_writable::<ProviderOnly>(text.as_bytes()).is_err(),
                "{text}"
            );
        }
        for (text, valid) in [
            (r#"{"provider_only":true}"#, Some(true)),
            (r#"{"provider_only":false}"#, Some(false)),
            ("{}", None),
            (r#"{"provider_only":null}"#, None),
            (r#"{"provider_only":"yes"}"#, None),
            (r#"{"provider_only":true,"password":true}"#, None),
        ] {
            let read = parse_writable::<AccountSignIn>(text.as_bytes()).ok();
            assert_eq!(read.map(|spec| spec.provider_only), valid, "{text}");
        }
        assert_eq!(
            canonical(&AccountSignIn {
                provider_only: true
            }),
            r#"{"provider_only":true}"#
        );
    }

    const LOGIN: i64 = 1_000_000_000;

    fn access(vouched_at: Option<i64>) -> ProviderAccess {
        ProviderAccess {
            since: 5,
            vouched_at,
            lasts: DAY_MS,
        }
    }

    #[test]
    fn it_lasts_from_the_login_to_the_millisecond_of_its_end() {
        let access = access(Some(LOGIN));
        for now in [LOGIN - 60_000, LOGIN, LOGIN + DAY_MS, i64::MAX] {
            assert_eq!(access.until(now), Some(LOGIN + DAY_MS), "{now}");
            assert!(!access.is_ahead(now), "{now}");
        }
        assert!(!access.is_over(LOGIN));
        assert!(!access.is_over(LOGIN + DAY_MS - 1));
        assert!(access.is_over(LOGIN + DAY_MS));
        assert!(access.is_over(i64::MAX));
    }

    #[test]
    fn a_login_from_a_clock_that_was_ahead_counts_as_none() {
        let access = access(Some(LOGIN));
        // The clock may differ by a minute, as everywhere.
        assert!(!access.is_over(LOGIN - 60_000));
        for now in [LOGIN - 60_001, i64::MIN] {
            assert!(access.is_over(now) && access.is_ahead(now), "{now}");
            assert_eq!(access.until(now), None, "{now}");
        }
    }

    #[test]
    fn without_a_login_there_is_nothing_to_last() {
        let access = access(None);
        for now in [i64::MIN, 0, LOGIN, i64::MAX] {
            assert_eq!(access.until(now), None, "{now}");
            assert!(access.is_over(now) && !access.is_ahead(now), "{now}");
        }
    }
}
