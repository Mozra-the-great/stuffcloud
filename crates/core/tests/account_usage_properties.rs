//! Properties of the query of the usage of all accounts (ADR 0062).

use proptest::prelude::*;
use stuffcloud_core::account::Login;
use stuffcloud_core::account_usage::{UsageCursor, UsageQuery};

proptest! {
    /// Where a page ended is read back as it was written, whatever hyphens and dots the login name has.
    #[test]
    fn a_cursor_reads_as_it_was_written(
        storage in 0..=i64::MAX,
        login in "[a-z0-9][a-z0-9._-]{1,30}[a-z0-9]",
        limit in 1..=200_u16,
    ) {
        let after = UsageCursor { storage, login: Login::parse(&login).unwrap() };
        let query = UsageQuery { after: Some(after.clone()), limit };
        prop_assert_eq!(UsageQuery::parse(Some(&format!("limit={limit}&after={after}"))), Ok(query));
    }

    /// Whatever is accepted is written the same way again: no page has two names.
    #[test]
    fn a_cursor_has_one_spelling(text in "[-+0-9a-zA-Z._ ]{0,40}") {
        let mut query = UsageQuery::default();
        if query.set("after", &text).is_ok() {
            prop_assert_eq!(query.after.unwrap().to_string(), text);
        } else {
            prop_assert_eq!(query, UsageQuery::default());
        }
    }
}
