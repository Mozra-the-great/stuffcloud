//! The limits of one account (SPEC 8.4, SF53, ADR 0053 and 0061): what differs from the settings group
//! `quotas` ([`crate::settings::Quotas`]) for it. A field without a value follows the instance, also when
//! the group changes later.

use serde::{Deserialize, Serialize};

use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::settings::{
    MAX_SITE_ENTRIES, MAX_SITE_MEGABYTES, MAX_SITES_PER_ACCOUNT, MAX_STORAGE_MEGABYTES, Quotas,
};

/// The own limits of an account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AccountLimits {
    /// How many names of sites the account may take up, as `sites_per_account` of the settings group
    /// `quotas` counts them (0 to 100000). `null`: as many as that group says. 0: the account makes no
    /// new site. A number below what it has takes nothing away.
    #[cfg_attr(feature = "openapi", schema(example = 250, maximum = 100_000))]
    pub sites: Option<u32>,
    /// The most megabytes (a million bytes each) of all its sites together, as `storage_megabytes` of the group counts
    /// them (0 to 100000000). `null`: as the group says. 0: the account sends no more files. A number below what it uses
    /// takes nothing away.
    #[cfg_attr(feature = "openapi", schema(example = 20_000, maximum = 100_000_000))]
    pub storage_megabytes: Option<u32>,
    /// The most megabytes one version of a site may have (1 to 100000). `null`: as the group says.
    #[cfg_attr(
        feature = "openapi",
        schema(example = 500, minimum = 1, maximum = 100_000)
    )]
    pub site_megabytes: Option<u32>,
    /// The most files of one version of a site (1 to 100000). `null`: as the group says.
    #[cfg_attr(
        feature = "openapi",
        schema(example = 20_000, minimum = 1, maximum = 100_000)
    )]
    pub site_files: Option<u32>,
    /// The most directories of one version of a site (1 to 100000). `null`: as the group says.
    #[cfg_attr(
        feature = "openapi",
        schema(example = 20_000, minimum = 1, maximum = 100_000)
    )]
    pub site_folders: Option<u32>,
}

impl AccountLimits {
    /// What the account may have in an instance with these `quotas`. The numbers of an account can be 0 where those of the
    /// group cannot.
    #[must_use]
    pub fn over(&self, quotas: &Quotas) -> Quotas {
        Quotas {
            sites_per_account: self.sites.unwrap_or(quotas.sites_per_account),
            site_megabytes: self.site_megabytes.unwrap_or(quotas.site_megabytes),
            site_files: self.site_files.unwrap_or(quotas.site_files),
            site_folders: self.site_folders.unwrap_or(quotas.site_folders),
            storage_megabytes: self.storage_megabytes.unwrap_or(quotas.storage_megabytes),
        }
    }

    /// Each number within its range. 0 is one where it means "nothing new"; a site without room for a file would be of no
    /// use, and the number of sites says that better.
    fn check(&self) -> Vec<FieldError> {
        [
            (
                "sites",
                self.sites,
                0..=MAX_SITES_PER_ACCOUNT,
                "sites: an account may have",
            ),
            (
                "storage_megabytes",
                self.storage_megabytes,
                0..=MAX_STORAGE_MEGABYTES,
                "megabytes: the sites of an account may have",
            ),
            (
                "site_megabytes",
                self.site_megabytes,
                1..=MAX_SITE_MEGABYTES,
                "megabytes: a site may have",
            ),
            (
                "site_files",
                self.site_files,
                1..=MAX_SITE_ENTRIES,
                "files: a site may have",
            ),
            (
                "site_folders",
                self.site_folders,
                1..=MAX_SITE_ENTRIES,
                "directories: a site may have",
            ),
        ]
        .into_iter()
        .filter_map(|(field, number, range, what)| {
            let number = number.filter(|number| !range.contains(number))?;
            Some(FieldError::new(
                JsonPointer::root().key(field),
                FieldErrorCode::InvalidValue,
                format!("{number} {what} {} to {}", range.start(), range.end()),
            ))
        })
        .collect()
    }
}

impl Writable for AccountLimits {
    const FIELDS: &'static [&'static str] = &[
        "sites",
        "storage_megabytes",
        "site_megabytes",
        "site_files",
        "site_folders",
    ];
    const RULES: &'static [Rule<Self>] = &[Self::check];
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::body::{BodyError, parse_writable};

    /// The document with these fields; the others are `null`.
    fn document(fields: &Value) -> Vec<u8> {
        let mut whole = json!({"sites": null, "storage_megabytes": null, "site_megabytes": null, "site_files": null, "site_folders": null});
        for (name, value) in fields.as_object().unwrap() {
            whole[name] = value.clone();
        }
        whole.to_string().into_bytes()
    }

    fn refused(text: &[u8]) -> Vec<String> {
        match parse_writable::<AccountLimits>(text) {
            Err(BodyError::Invalid(errors)) => errors.iter().map(ToString::to_string).collect(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_account_follows_the_instance_in_each_number_it_has_no_value_for() {
        let quotas = Quotas {
            sites_per_account: 1,
            site_megabytes: 2,
            site_files: 3,
            site_folders: 4,
            storage_megabytes: 5,
        };
        assert_eq!(AccountLimits::default().over(&quotas), quotas);
        let of = |fields: Value| {
            let own: AccountLimits = parse_writable(&document(&fields)).unwrap();
            own.over(&quotas)
        };
        for (field, expected) in [
            (
                "sites",
                Quotas {
                    sites_per_account: 77,
                    ..quotas.clone()
                },
            ),
            (
                "site_megabytes",
                Quotas {
                    site_megabytes: 77,
                    ..quotas.clone()
                },
            ),
            (
                "site_files",
                Quotas {
                    site_files: 77,
                    ..quotas.clone()
                },
            ),
            (
                "site_folders",
                Quotas {
                    site_folders: 77,
                    ..quotas.clone()
                },
            ),
            (
                "storage_megabytes",
                Quotas {
                    storage_megabytes: 77,
                    ..quotas.clone()
                },
            ),
        ] {
            assert_eq!(of(json!({ field: 77 })), expected, "{field}");
        }
        let nothing_new = of(json!({"sites": 0, "storage_megabytes": 0}));
        assert_eq!(nothing_new.sites_per_account, 0);
        assert_eq!(nothing_new.storage_bytes(), 0);
    }

    #[test]
    fn each_number_has_its_range() {
        for (field, least, most, what) in [
            ("sites", 0_u32, 100_000_u32, "sites: an account may have"),
            (
                "storage_megabytes",
                0,
                100_000_000,
                "megabytes: the sites of an account may have",
            ),
            ("site_megabytes", 1, 100_000, "megabytes: a site may have"),
            ("site_files", 1, 100_000, "files: a site may have"),
            ("site_folders", 1, 100_000, "directories: a site may have"),
        ] {
            for good in [json!(null), json!(least), json!(most)] {
                let text = document(&json!({ field: good }));
                assert!(parse_writable::<AccountLimits>(&text).is_ok(), "{field}");
            }
            let mut bad = vec![most + 1, u32::MAX];
            if least > 0 {
                bad.push(least - 1);
            }
            for number in bad {
                assert_eq!(
                    refused(&document(&json!({ field: number }))),
                    [format!("/{field}: {number} {what} {least} to {most}")]
                );
            }
            assert_eq!(refused(&document(&json!({ field: -1 }))).len(), 1);
        }
    }

    /// A client that leaves a field out would take a limit away without knowing it.
    #[test]
    fn a_document_has_every_field() {
        assert_eq!(refused(b"{}").len(), 5);
        assert_eq!(refused(br#"{"sites": 5}"#).len(), 4);
        assert_eq!(refused(&document(&json!({"files": 2}))).len(), 1);
        assert!(parse_writable::<AccountLimits>(&document(&json!({"meta": {}}))).is_ok());
    }
}
