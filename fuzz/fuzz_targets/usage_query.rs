//! Feeds arbitrary bytes to the query parser of the usage of all accounts. Fails on a panic, when an accepted query is
//! outside the bounds, and when an accepted query, written out again, does not read as the same one.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::account::Login;
use stuffcloud_core::account_usage::UsageQuery;
use stuffcloud_core::list_query::MAX_PAGE;
use stuffcloud_core::query::MAX_QUERY_LEN;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let query = match UsageQuery::parse(Some(input)) {
        Ok(query) => query,
        Err(error) => {
            // The message is bounded: names are clipped and values are not echoed.
            assert!(error.to_string().len() < 300);
            return;
        }
    };
    assert!(input.len() <= MAX_QUERY_LEN);
    assert!((1..=MAX_PAGE).contains(&query.limit));
    let mut again = format!("limit={}", query.limit);
    if let Some(after) = &query.after {
        assert!(after.storage >= 0);
        assert_eq!(
            Login::parse(after.login.as_str()).as_ref(),
            Ok(&after.login)
        );
        again.push_str(&format!("&after={after}"));
    }
    assert_eq!(UsageQuery::parse(Some(&again)), Ok(query));
});
