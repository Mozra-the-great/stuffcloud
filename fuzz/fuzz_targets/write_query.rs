//! Feeds arbitrary bytes to the write query parser, to the one of a resource that can be managed as
//! code, to the one of "log out everywhere" and to the one of the copy of an account. Fails
//! on a panic and when a query that is not exactly one `dry_run=true|false` (or, for the others,
//! their own flags), plus empty pairs, is accepted.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::query::{
    ExportQuery, MAX_QUERY_LEN, ResourceQuery, SessionsQuery, WriteQuery,
};

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let pairs: Vec<&str> = input.split('&').filter(|pair| !pair.is_empty()).collect();
    match WriteQuery::parse(Some(input)) {
        Ok(query) => {
            assert!(input.len() <= MAX_QUERY_LEN);
            match pairs.as_slice() {
                [] => assert!(!query.dry_run),
                ["dry_run=true"] => assert!(query.dry_run),
                ["dry_run=false"] => assert!(!query.dry_run),
                other => panic!("accepted {other:?}"),
            }
        }
        Err(error) => {
            // The message is bounded: names and values are clipped.
            assert!(error.to_string().len() < 300);
        }
    }
    match ResourceQuery::parse(Some(input)) {
        Ok(query) => {
            assert!(input.len() <= MAX_QUERY_LEN);
            assert!(pairs.len() <= 2);
            for pair in &pairs {
                match *pair {
                    "dry_run=true" => assert!(query.dry_run),
                    "dry_run=false" => assert!(!query.dry_run),
                    "managed=true" => assert_eq!(query.managed, Some(true)),
                    "managed=false" => assert_eq!(query.managed, Some(false)),
                    other => panic!("accepted {other:?}"),
                }
            }
            if !pairs.iter().any(|pair| pair.starts_with("managed")) {
                assert_eq!(query.managed, None);
            }
        }
        Err(error) => assert!(error.to_string().len() < 300),
    }
    match SessionsQuery::parse(Some(input)) {
        Ok(query) => {
            assert!(input.len() <= MAX_QUERY_LEN);
            assert!(pairs.len() <= 2);
            for pair in &pairs {
                match *pair {
                    "revoke_tokens=true" => assert!(query.revoke_tokens),
                    "revoke_tokens=false" => assert!(!query.revoke_tokens),
                    "end_edit_links=true" => assert!(query.end_edit_links),
                    "end_edit_links=false" => assert!(!query.end_edit_links),
                    other => panic!("accepted {other:?}"),
                }
            }
            if pairs.is_empty() {
                assert_eq!(query, SessionsQuery::default());
            }
        }
        Err(error) => assert!(error.to_string().len() < 300),
    }
    match ExportQuery::parse(Some(input)) {
        Ok(query) => {
            assert!(input.len() <= MAX_QUERY_LEN);
            assert!(pairs.len() <= 2);
            for pair in &pairs {
                match *pair {
                    "dry_run=true" => assert!(query.dry_run),
                    "dry_run=false" => assert!(!query.dry_run),
                    "files=true" => assert!(query.files),
                    "files=false" => assert!(!query.files),
                    other => panic!("accepted {other:?}"),
                }
            }
            if !pairs.iter().any(|pair| pair.starts_with("files")) {
                assert!(!query.files);
            }
        }
        Err(error) => assert!(error.to_string().len() < 300),
    }
});
