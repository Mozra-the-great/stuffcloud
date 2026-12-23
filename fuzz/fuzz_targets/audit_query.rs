//! Feeds arbitrary bytes to the query parser of the audit log. Fails on a panic, when an accepted
//! query is outside the bounds, and when an accepted query, written out again with every byte
//! escaped, does not read as the same query.
#![no_main]

use std::fmt::Write as _;

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::api_token::format_timestamp;
use stuffcloud_core::audit::{AuditActor, AuditQuery, MAX_FILTER_LEN, NO_ACTOR};
use stuffcloud_core::list_query::MAX_PAGE;
use stuffcloud_core::query::MAX_QUERY_LEN;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let query = match AuditQuery::parse(Some(input)) {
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
    let actor = query.actor.as_ref().map(|actor| match actor {
        AuditActor::Nobody => NO_ACTOR,
        AuditActor::Named(name) => {
            assert_ne!(name, NO_ACTOR);
            name.as_str()
        }
    });
    for (name, value) in [
        ("actor", actor),
        ("action", query.action.as_deref()),
        ("kind", query.kind.as_deref()),
        ("key", query.key.as_deref()),
        ("category", query.category.map(|category| category.as_str())),
    ] {
        let Some(value) = value else { continue };
        assert!((1..=MAX_FILTER_LEN).contains(&value.len()));
        assert!(!value.chars().any(char::is_control));
        write!(again, "&{name}=").expect("writing to a string");
        for byte in value.bytes() {
            write!(again, "%{byte:02X}").expect("writing to a string");
        }
    }
    for (name, millis) in [("from", query.from), ("until", query.until)] {
        if let Some(millis) = millis {
            let time = format_timestamp(millis).expect("an accepted time can be written");
            write!(again, "&{name}={time}").expect("writing to a string");
        }
    }
    if let Some(id) = query.after {
        assert!(id >= 0);
        write!(again, "&after={id}").expect("writing to a string");
    }
    if again.len() <= MAX_QUERY_LEN {
        assert_eq!(AuditQuery::parse(Some(&again)).as_ref(), Ok(&query));
    }
});
