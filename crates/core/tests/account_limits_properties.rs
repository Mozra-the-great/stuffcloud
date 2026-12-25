//! Properties of the limits of one account (ADR 0061).

use proptest::option;
use proptest::prelude::*;
use serde_json::{Value, json};
use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::body::{BodyError, canonical, parse_writable};
use stuffcloud_core::settings::Quotas;

/// The fields, each with its smallest and its largest number.
const RANGES: [(&str, u32, u32); 5] = [
    ("sites", 0, 100_000),
    ("storage_megabytes", 0, 100_000_000),
    ("site_megabytes", 1, 100_000),
    ("site_files", 1, 100_000),
    ("site_folders", 1, 100_000),
];

/// Any number, and often one next to a limit.
fn number() -> impl Strategy<Value = Option<u32>> {
    option::of(prop_oneof![
        any::<u32>(),
        0..3_u32,
        99_999..100_002_u32,
        99_999_999..100_000_002_u32
    ])
}

fn quotas() -> impl Strategy<Value = Quotas> {
    any::<[u32; 5]>().prop_map(|[sites, storage, megabytes, files, folders]| Quotas {
        sites_per_account: sites,
        storage_megabytes: storage,
        site_megabytes: megabytes,
        site_files: files,
        site_folders: folders,
    })
}

fn numbers(quotas: &Quotas) -> [u32; 5] {
    [
        quotas.sites_per_account,
        quotas.storage_megabytes,
        quotas.site_megabytes,
        quotas.site_files,
        quotas.site_folders,
    ]
}

proptest! {
    /// A document is accepted exactly when each number is in its range, and each one outside is named.
    #[test]
    fn each_number_has_its_range(own in proptest::array::uniform5(number())) {
        let mut document = json!({});
        for ((name, ..), number) in RANGES.iter().zip(own) {
            document[name] = json!(number);
        }
        let outside: Vec<String> = RANGES
            .iter()
            .zip(own)
            .filter(|((_, min, max), number)| number.is_some_and(|n| n < *min || n > *max))
            .map(|((name, ..), _)| format!("/{name}"))
            .collect();
        match parse_writable::<AccountLimits>(document.to_string().as_bytes()) {
            Ok(parsed) => {
                prop_assert!(outside.is_empty(), "{outside:?}");
                let written: Value = serde_json::from_str(&canonical(&parsed)).unwrap();
                prop_assert_eq!(written, document);
            }
            Err(BodyError::Invalid(errors)) => {
                let named: Vec<&str> = errors.iter().map(|error| error.pointer.as_str()).collect();
                prop_assert_eq!(named, outside);
            }
            Err(other) => prop_assert!(false, "{other:?}"),
        }
    }

    /// The own number applies where there is one, and the number of the instance everywhere else.
    #[test]
    fn an_own_number_wins(own in proptest::array::uniform5(option::of(any::<u32>())), quotas in quotas()) {
        let [sites, storage_megabytes, site_megabytes, site_files, site_folders] = own;
        let limits = AccountLimits { sites, storage_megabytes, site_megabytes, site_files, site_folders };
        let applied = numbers(&limits.over(&quotas));
        for ((applied, own), instance) in applied.into_iter().zip(own).zip(numbers(&quotas)) {
            prop_assert_eq!(applied, own.unwrap_or(instance));
        }
    }
}
