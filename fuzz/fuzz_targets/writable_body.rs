//! Feeds arbitrary bytes to the `PUT` body parser with the `reserved-names` settings group.
//! Fails on a panic, on an accepted document that breaks a rule, and on a field error whose
//! JSON Pointer does not point into the document. The parser for large bodies may accept nothing else. The limits of one account are parsed from the same bytes.
#![no_main]

use std::collections::HashSet;

use libfuzzer_sys::fuzz_target;
use serde_json::Value;
use stuffcloud_core::Subdomain;
use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::body::{BodyError, MAX_FIELD_ERRORS, Writable, canonical, parse_writable};
use stuffcloud_core::field::FieldErrorCode;
use stuffcloud_core::lean::parse_lean;
use stuffcloud_core::settings::{MAX_RESERVED_NAMES, Quotas, ReservedNames};
use stuffcloud_core::subdomain::SubdomainError;

fuzz_target!(|data: &[u8]| {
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
        // The other one knows a limit for the depth of `meta`.
        Ok(parsed) => match parse_writable::<ReservedNames>(data) {
            Ok(same) => assert_eq!(parsed, same),
            Err(error) => assert!(matches!(error, BodyError::Malformed(_)), "{error}"),
        },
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
            let document: Value = serde_json::from_slice(data).unwrap();
            for error in &errors {
                let pointer = error.pointer.as_str();
                assert!(pointer.is_empty() || pointer.starts_with('/'));
                let tokens = error.pointer.tokens().unwrap();
                // Missing fields point at a member that is absent; everything else exists.
                if error.code != stuffcloud_core::field::FieldErrorCode::MissingField {
                    assert!(
                        document.pointer(pointer).is_some(),
                        "{pointer:?} points nowhere"
                    );
                } else {
                    assert_eq!(tokens.len(), 1);
                }
            }
        }
    }
});
