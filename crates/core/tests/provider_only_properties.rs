//! Properties of the time an account can be used after its last login through the provider, with clocks that are wrong (#526,
//! ADR 0081).

use proptest::prelude::*;
use stuffcloud_core::api_token::DAY_MS;
use stuffcloud_core::provider_only::{ProviderAccess, ProviderOnly};
use stuffcloud_core::session::CLOCK_TOLERANCE_MS;

/// Any time that leaves room for the days: at the end of the numbers there are, no end can come.
fn time() -> impl Strategy<Value = i64> {
    prop_oneof![Just(0), i64::MIN / 2..i64::MAX / 2, 0..100 * DAY_MS]
}

proptest! {
    /// Whatever the clocks showed: it lasts for the days that are set at most, and never for a login from the future.
    #[test]
    fn it_never_lasts_longer_than_the_days(
        login in time(), now in time(), access_days in 1_u16..=90, since in time()
    ) {
        let group = ProviderOnly { access_days, new_accounts: false };
        let access = ProviderAccess { since, vouched_at: Some(login), lasts: group.access_ms() };
        let age = now.saturating_sub(login);
        let usable = age >= CLOCK_TOLERANCE_MS.saturating_neg() && age < i64::from(access_days).saturating_mul(DAY_MS);
        prop_assert_eq!(!access.is_over(now), usable);
    }

    /// More days never take a login away that fewer days accept.
    #[test]
    fn more_days_never_mean_less(login in time(), now in time(), days in 1_u16..90) {
        let over = |access_days| {
            let group = ProviderOnly { access_days, new_accounts: false };
            ProviderAccess { since: 0, vouched_at: Some(login), lasts: group.access_ms() }.is_over(now)
        };
        prop_assert!(over(days) || !over(days.saturating_add(1)));
    }

    /// Once the time is over it stays over as long as the clock goes forward, also for a login from the future: whoever sees one
    /// forgets it. There is an end to show exactly when it is no such login.
    #[test]
    fn it_does_not_begin_again(login in time(), now in time(), step in 0..i64::MAX) {
        let mut access = ProviderAccess { since: 0, vouched_at: Some(login), lasts: DAY_MS };
        prop_assert_eq!(access.until(now).is_none(), access.is_ahead(now));
        let over = access.is_over(now);
        if access.is_ahead(now) {
            prop_assert!(over);
            access.vouched_at = None;
        }
        if over {
            prop_assert!(access.is_over(now.saturating_add(step)));
        }
    }
}
