//! Feeds arbitrary bytes to the query parser of the account list. Fails on a panic, when an accepted
//! query is outside the bounds or holds a control character or an uppercase letter in its search,
//! when a parameter was accepted twice or unknown, and when an accepted query, written out again
//! with every byte escaped, does not read as the same query.
#![no_main]

use std::fmt::Write as _;

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::admin_account::{AccountQuery, MAX_AFTER_LEN, MAX_SEARCH_LEN};
use stuffcloud_core::list_query::MAX_PAGE;
use stuffcloud_core::query::MAX_QUERY_LEN;

fn escaped(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        write!(out, "%{byte:02X}").expect("writing to a string");
        out
    })
}

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let query = match AccountQuery::parse(Some(input)) {
        Ok(query) => query,
        Err(error) => {
            // The message is bounded: names are clipped and values are not echoed.
            assert!(error.to_string().len() < 300);
            return;
        }
    };
    assert!(input.len() <= MAX_QUERY_LEN);
    let mut names: Vec<&str> = input
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split('=').next().unwrap_or_default())
        .collect();
    let given = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), given);
    assert!(
        names
            .iter()
            .all(|name| ["search", "role", "state", "after", "limit"].contains(name))
    );
    assert!((1..=MAX_PAGE).contains(&query.limit));
    let mut again = format!("limit={}", query.limit);
    if let Some(search) = &query.search {
        assert!(!search.is_empty() && search.len() <= MAX_SEARCH_LEN);
        assert_eq!(search.trim(), search);
        assert!(
            !search
                .chars()
                .any(|c| c.is_control() || c.is_ascii_uppercase())
        );
        again.push_str(&format!("&search={}", escaped(search)));
    }
    if let Some(after) = &query.after {
        assert!(after.len() <= MAX_AFTER_LEN && !after.chars().any(char::is_control));
        again.push_str(&format!("&after={}", escaped(after)));
    }
    if let Some(role) = query.role {
        again.push_str(&format!("&role={}", role.as_str()));
    }
    if let Some(state) = query.state {
        again.push_str(&format!("&state={}", state.as_str()));
    }
    if again.len() <= MAX_QUERY_LEN {
        assert_eq!(AccountQuery::parse(Some(&again)).as_ref(), Ok(&query));
    }
});
