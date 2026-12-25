//! Feeds arbitrary bytes to the `PUT` body parser with the `reserved-names` settings group.
//! Fails on a panic, on an accepted document that breaks a rule, and on a field error whose
//! JSON Pointer does not point into the document. The answer is that of the tree of the same document (#532), but for a member that is
//! there twice, long names, and the number of values. The limits of one account and a login are parsed from the same bytes.
#![no_main]

use std::collections::HashSet;

use libfuzzer_sys::fuzz_target;
use serde_json::Value;
use stuffcloud_core::Subdomain;
use stuffcloud_core::account::LoginRequest;
use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::body::{
    Action, BodyError, MAX_FIELD_ERRORS, MAX_VALUES, Writable, canonical, parse_action,
    parse_writable, parse_writable_value,
};
use stuffcloud_core::field::{FieldError, FieldErrorCode};
use stuffcloud_core::lean::parse_lean;
use stuffcloud_core::settings::{MAX_RESERVED_NAMES, Quotas, ReservedNames};
use stuffcloud_core::subdomain::SubdomainError;

/// How many values a document has, itself included.
fn values(document: &Value) -> usize {
    1 + match document {
        Value::Array(list) => list.iter().map(values).sum(),
        Value::Object(members) => members.values().map(values).sum(),
        _ => 0,
    }
}

/// A name that is longer is cut in an answer.
const LONGEST_NAME: usize = 64;

fn has_long_name(document: &Value) -> bool {
    match document {
        Value::Array(list) => list.iter().any(has_long_name),
        Value::Object(members) => members
            .iter()
            .any(|(name, value)| name.len() > LONGEST_NAME || has_long_name(value)),
        _ => false,
    }
}

fn places(errors: &[FieldError]) -> Vec<(&str, FieldErrorCode)> {
    errors
        .iter()
        .map(|error| (error.pointer.as_str(), error.code))
        .collect()
}

/// The document of `data`, written again so that no member is there twice, read in both ways.
fn compare(document: &Value) {
    if values(document) > MAX_VALUES || has_long_name(document) {
        return;
    }
    let again = document.to_string();
    match (
        parse_writable::<ReservedNames>(again.as_bytes()),
        parse_writable_value::<ReservedNames>(document.clone()),
    ) {
        (Ok(read), Ok(same)) => assert_eq!(read, same),
        (Err(BodyError::Invalid(errors)), Err(same)) => {
            assert_eq!(places(&errors), places(&same));
            for error in &errors {
                let pointer = error.pointer.as_str();
                // Missing fields point at a member that is absent; everything else exists.
                if error.code == FieldErrorCode::MissingField {
                    assert_eq!(error.pointer.tokens().unwrap().len(), 1);
                } else {
                    assert!(
                        document.pointer(pointer).is_some(),
                        "{pointer:?} points nowhere"
                    );
                }
            }
        }
        (read, same) => panic!("{read:?} is not {same:?}"),
    }
}

fuzz_target!(|data: &[u8]| {
    if let Ok(login) = parse_action::<LoginRequest>(data) {
        assert_eq!(login.validate(), Vec::new());
        let document: Value = serde_json::from_slice(data).unwrap();
        assert_eq!(document["login"], login.login);
        assert_eq!(document["password"], login.password);
        assert_eq!(document.as_object().unwrap().len(), 2);
    }
    if let Ok(document) = serde_json::from_slice::<Value>(data) {
        compare(&document);
    }
    if let Ok(own) = parse_writable::<AccountLimits>(data) {
        // What applies is a group that an admin could have written, but for the zeros that only an account can have.
        let mut quotas = own.over(&Quotas::default());
        assert!(
            own.sites
                .is_none_or(|sites| sites == quotas.sites_per_account)
        );
        quotas.sites_per_account = quotas.sites_per_account.max(1);
        quotas.storage_megabytes = quotas.storage_megabytes.max(1);
        assert_eq!(quotas.validate(), Vec::new());
        let again: AccountLimits = parse_writable(canonical(&own).as_bytes()).unwrap();
        assert_eq!(again, own);
    }
    match parse_lean::<ReservedNames>(data) {
        // The other one knows a limit for the number of values, and this group one that is far lower.
        Ok(parsed) => assert_eq!(parse_writable::<ReservedNames>(data), Ok(parsed)),
        Err(BodyError::Malformed(_)) => {
            assert!(serde_json::from_slice::<Value>(data).is_err());
        }
        Err(BodyError::Invalid(errors)) => {
            assert!(!errors.is_empty() && errors.len() <= MAX_FIELD_ERRORS);
            // What the parser says itself; the rules of a resource have messages of their own.
            assert!(errors.iter().all(|error| {
                !matches!(
                    error.code,
                    FieldErrorCode::InvalidType | FieldErrorCode::UnknownField
                ) || error.detail.len() < 500
            }));
        }
    }
    match parse_writable::<ReservedNames>(data) {
        Ok(parsed) => {
            assert_eq!(parsed.validate(), Vec::new());
            assert!(parsed.names.len() <= MAX_RESERVED_NAMES);
            let mut seen = HashSet::new();
            for name in &parsed.names {
                // A built-in name is allowed: it says twice what holds anyway.
                match Subdomain::parse(name) {
                    Ok(parsed) => assert_eq!(parsed.as_str(), name),
                    Err(error) => assert_eq!(error, SubdomainError::Reserved),
                }
                assert!(seen.insert(name), "duplicate {name:?} accepted");
            }
            // The canonical form parses back to the same value.
            let again: ReservedNames = parse_writable(canonical(&parsed).as_bytes()).unwrap();
            assert_eq!(again, parsed);
        }
        Err(BodyError::Malformed(_)) => {
            assert!(serde_json::from_slice::<Value>(data).is_err());
        }
        Err(BodyError::Invalid(errors)) => {
            assert!(!errors.is_empty() && errors.len() <= MAX_FIELD_ERRORS);
            for error in &errors {
                let pointer = error.pointer.as_str();
                assert!(pointer.is_empty() || pointer.starts_with('/'));
                assert!(error.pointer.tokens().is_some());
            }
        }
    }
});
