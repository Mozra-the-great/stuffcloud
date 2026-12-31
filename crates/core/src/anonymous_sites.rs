//! The settings group `anonymous-sites` (#54, ADR 0083): what sites without an account may have, one by one and all together, and how
//! long they live.
//!
//! Whether there are any is not here: each zone says it (`anonymous_hosting`, off by default). What no setting changes is not here
//! either: such a site is internal, ends, has no JavaScript and no program files ([`crate::hosting`]).
//!
//! `networks` says which clients are in the local network, on top of those with a private address ([`crate::local_networks`]).
//!
//! The limits are apart from those of accounts (the group `quotas`), and there is one for all of these sites together: nobody has to log in
//! to make one, so a limit for each client alone would let many clients, or one with many addresses, fill the disk.

use serde::{Deserialize, Serialize};

use crate::api_token::DAY_MS;
use crate::body::{Rule, Writable};
use crate::client_ip::LocalAddresses;
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::lifetime::{End, Lifetime, LifetimeError, Lifetimes};
use crate::local_networks::{check, local_addresses};
use crate::settings::Quotas;

/// Default of [`AnonymousSites::site_megabytes`].
pub const DEFAULT_SITE_MEGABYTES: u32 = 10;

/// Largest accepted [`AnonymousSites::site_megabytes`].
pub const MOST_SITE_MEGABYTES: u32 = 1000;

/// Default of [`AnonymousSites::site_files`] and [`AnonymousSites::site_folders`].
pub const DEFAULT_SITE_ENTRIES: u32 = 100;

/// Largest accepted [`AnonymousSites::site_files`] and [`AnonymousSites::site_folders`].
pub const MOST_SITE_ENTRIES: u32 = 10_000;

/// Default of [`AnonymousSites::max_days`].
pub const DEFAULT_MAX_DAYS: u32 = 30;

/// Largest accepted [`AnonymousSites::max_days`]: the default for the sites of accounts.
pub const MOST_MAX_DAYS: u32 = 365;

/// Default of [`AnonymousSites::sites`].
pub const DEFAULT_SITES: u32 = 100;

/// Largest accepted [`AnonymousSites::sites`].
pub const MOST_SITES: u32 = 10_000;

/// Default of [`AnonymousSites::storage_megabytes`].
pub const DEFAULT_STORAGE_MEGABYTES: u32 = 1000;

/// Largest accepted [`AnonymousSites::storage_megabytes`].
pub const MOST_STORAGE_MEGABYTES: u32 = 1_000_000;

/// How long a site that nobody ever published is kept, counted from when it was made. Uploads do not make it longer: otherwise a site
/// that is never shown to anybody could stay for good.
pub const DRAFT_MS: i64 = DAY_MS;

/// Settings group `anonymous-sites`: the limits of the sites that somebody makes without an account (SPEC 5.3 and 6). A group that was
/// never written means the defaults.
///
/// A lower number takes no site away. It counts for the next site, the next upload and the next end that is chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AnonymousSites {
    /// The most megabytes (a million bytes each) of one version of such a site (1 to 1000, default 10).
    #[cfg_attr(feature = "openapi", schema(example = 10, minimum = 1, maximum = 1000))]
    pub site_megabytes: u32,
    /// The most files of one version of such a site (1 to 10000, default 100).
    #[cfg_attr(
        feature = "openapi",
        schema(example = 100, minimum = 1, maximum = 10_000)
    )]
    pub site_files: u32,
    /// The most directories of one version of such a site (1 to 10000, default 100).
    #[cfg_attr(
        feature = "openapi",
        schema(example = 100, minimum = 1, maximum = 10_000)
    )]
    pub site_folders: u32,
    /// How many days after it was first published such a site ends at the latest (1 to 365, default 30). A new end or a new version does
    /// not start the time again. It is never later than `max_days` of the group `lifetimes` allows.
    #[cfg_attr(feature = "openapi", schema(example = 30, minimum = 1, maximum = 365))]
    pub max_days: u32,
    /// How many such sites there may be on the whole server (1 to 10000, default 100), with those that are not published yet and those
    /// that are over and not deleted yet. A deleted one counts as long as its name is held or a report about it is open.
    #[cfg_attr(
        feature = "openapi",
        schema(example = 100, minimum = 1, maximum = 10_000)
    )]
    pub sites: u32,
    /// The most megabytes of all such sites together, with the versions that are being uploaded (1 to 1000000, default 1000). Each file
    /// and each directory counts 4096 bytes on top of its content.
    #[cfg_attr(
        feature = "openapi",
        schema(example = 1000, minimum = 1, maximum = 1_000_000)
    )]
    pub storage_megabytes: u32,
    /// The networks of the operator that count as local for hosting without an account, 16 at most (default none): blocks such as
    /// `2001:db8:12::/48`, for clients whose address does not say that they are here, as a global IPv6 address or one of `100.64.0.0/10`.
    /// Whoever has an address in one of them can host where a zone allows it. Private addresses count anyway. A block of public addresses is
    /// refused when it is wider than /16 (IPv4) or /48 (IPv6). It changes nothing else, and no proxy becomes a listed one.
    #[serde(default)]
    #[cfg_attr(
        feature = "openapi",
        schema(required, max_items = 16, example = json!(["2001:db8:12::/48"]))
    )]
    pub networks: Vec<String>,
}

impl Default for AnonymousSites {
    fn default() -> Self {
        Self {
            site_megabytes: DEFAULT_SITE_MEGABYTES,
            site_files: DEFAULT_SITE_ENTRIES,
            site_folders: DEFAULT_SITE_ENTRIES,
            max_days: DEFAULT_MAX_DAYS,
            sites: DEFAULT_SITES,
            storage_megabytes: DEFAULT_STORAGE_MEGABYTES,
            networks: Vec::new(),
        }
    }
}

fn within(field: &str, value: u32, most: u32, what: &str) -> Vec<FieldError> {
    if (1..=most).contains(&value) {
        return Vec::new();
    }
    vec![FieldError::new(
        JsonPointer::root().key(field),
        FieldErrorCode::InvalidValue,
        format!("{value} {what} 1 to {most}"),
    )]
}

impl AnonymousSites {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "anonymous-sites";

    /// The same as limits of uploads: all sites without an account count together, as those of one account do.
    #[must_use]
    pub const fn quotas(&self) -> Quotas {
        Quotas {
            sites_per_account: self.sites,
            site_megabytes: self.site_megabytes,
            site_files: self.site_files,
            site_folders: self.site_folders,
            storage_megabytes: self.storage_megabytes,
        }
    }

    /// After how many days such a site ends at the latest: [`AnonymousSites::max_days`], and never more than an account can choose.
    #[must_use]
    pub fn days(&self, lifetimes: &Lifetimes) -> u32 {
        self.max_days.min(lifetimes.max_days)
    }

    /// The end of a site without an account, chosen at `now` (`None`: nothing is chosen, so the default of the server, cut where it is too
    /// long). The latest one counts from when the site was first published, so that no number of new ends keeps a site for good.
    ///
    /// # Errors
    ///
    /// Every [`LifetimeError`] but [`LifetimeError::TooLate`], which is about accounts.
    pub fn end(
        &self,
        lifetimes: &Lifetimes,
        lifetime: Option<Lifetime>,
        first_published_at: Option<i64>,
        now: i64,
    ) -> Result<End, LifetimeError> {
        let days = self.days(lifetimes);
        let latest = first_published_at
            .unwrap_or(now)
            .saturating_add(i64::from(days).saturating_mul(DAY_MS));
        let at = match lifetime {
            None => match lifetimes.default_for(false) {
                Lifetime::Preset(preset) => preset
                    .millis()
                    .map_or(latest, |length| now.saturating_add(length)),
                Lifetime::Until(at) => at,
            }
            .min(latest),
            Some(Lifetime::Preset(preset)) => {
                now.saturating_add(preset.millis().ok_or(LifetimeError::NeedsAccount)?)
            }
            Some(Lifetime::Until(at)) if at <= now => return Err(LifetimeError::Passed),
            Some(Lifetime::Until(at)) => at,
        };
        // The second is a default on the last day of a site that has had all of its time.
        if at > latest || at <= now {
            return Err(LifetimeError::TooLateWithoutAccount(days));
        }
        Ok(End::At(at))
    }

    /// How long such a site is kept after its end: a day, and never longer than the site of an account. Nobody gets a message about it.
    #[must_use]
    pub fn grace_ms(lifetimes: &Lifetimes) -> i64 {
        lifetimes.grace_ms().min(DAY_MS)
    }

    /// Which addresses are in the local network, for whoever wants to host without an account.
    #[must_use]
    pub fn local_addresses(&self) -> LocalAddresses {
        local_addresses(&self.networks)
    }

    fn check_networks(&self) -> Vec<FieldError> {
        check(&JsonPointer::root().key("networks"), &self.networks)
    }

    fn check_site(&self) -> Vec<FieldError> {
        [
            within(
                "site_megabytes",
                self.site_megabytes,
                MOST_SITE_MEGABYTES,
                "megabytes: a site without an account may have",
            ),
            within(
                "site_files",
                self.site_files,
                MOST_SITE_ENTRIES,
                "files: a site without an account may have",
            ),
            within(
                "site_folders",
                self.site_folders,
                MOST_SITE_ENTRIES,
                "directories: a site without an account may have",
            ),
            within(
                "max_days",
                self.max_days,
                MOST_MAX_DAYS,
                "days: a site without an account may last",
            ),
        ]
        .concat()
    }

    fn check_all(&self) -> Vec<FieldError> {
        [
            within(
                "sites",
                self.sites,
                MOST_SITES,
                "sites: without an account there may be",
            ),
            within(
                "storage_megabytes",
                self.storage_megabytes,
                MOST_STORAGE_MEGABYTES,
                "megabytes: all sites without an account may have",
            ),
        ]
        .concat()
    }
}

impl Writable for AnonymousSites {
    const FIELDS: &'static [&'static str] = &[
        "site_megabytes",
        "site_files",
        "site_folders",
        "max_days",
        "sites",
        "storage_megabytes",
        "networks",
    ];
    const RULES: &'static [Rule<Self>] = &[Self::check_site, Self::check_all, Self::check_networks];
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::body::{canonical, parse_writable_value};
    use crate::lifetime::Preset;

    const NOW: i64 = 1_800_000_000_000;

    fn parsed(numbers: [u32; 6]) -> Result<AnonymousSites, Vec<(String, String)>> {
        let [megabytes, files, folders, days, sites, storage] = numbers;
        parse_writable_value::<AnonymousSites>(json!({
            "site_megabytes": megabytes, "site_files": files, "site_folders": folders, "max_days": days, "sites": sites,
            "storage_megabytes": storage, "networks": [],
        }))
        .map_err(|errors| {
            errors
                .into_iter()
                .map(|error| {
                    assert_eq!(error.code, FieldErrorCode::InvalidValue);
                    (error.pointer.to_string(), error.detail)
                })
                .collect()
        })
    }

    #[test]
    fn the_defaults() {
        assert_eq!(AnonymousSites::GROUP, "anonymous-sites");
        let standard = AnonymousSites::default();
        assert_eq!(
            canonical(&standard),
            concat!(
                r#"{"site_megabytes":10,"site_files":100,"site_folders":100,"max_days":30,"#,
                r#""sites":100,"storage_megabytes":1000,"networks":[]}"#
            )
        );
        assert_eq!(parsed([10, 100, 100, 30, 100, 1000]), Ok(standard));
        assert_eq!(DRAFT_MS, 86_400_000);
    }

    #[test]
    fn every_number_has_its_bounds() {
        assert!(parsed([1; 6]).is_ok());
        assert!(parsed([1000, 10_000, 10_000, 365, 10_000, 1_000_000]).is_ok());
        let errors = |numbers: [u32; 6]| {
            let texts = [
                (
                    "/site_megabytes",
                    "megabytes: a site without an account may have 1 to 1000",
                ),
                (
                    "/site_files",
                    "files: a site without an account may have 1 to 10000",
                ),
                (
                    "/site_folders",
                    "directories: a site without an account may have 1 to 10000",
                ),
                (
                    "/max_days",
                    "days: a site without an account may last 1 to 365",
                ),
                (
                    "/sites",
                    "sites: without an account there may be 1 to 10000",
                ),
                (
                    "/storage_megabytes",
                    "megabytes: all sites without an account may have 1 to 1000000",
                ),
            ];
            Err(texts
                .into_iter()
                .zip(numbers)
                .map(|((pointer, text), number)| (pointer.to_owned(), format!("{number} {text}")))
                .collect())
        };
        for numbers in [[0; 6], [1001, 10_001, 10_001, 366, 10_001, 1_000_001]] {
            assert_eq!(parsed(numbers), errors(numbers));
        }
    }

    /// A row of the time before there were networks has none; whoever writes the group says them.
    #[test]
    fn the_networks_are_part_of_the_group() {
        let with = |networks: serde_json::Value| {
            let mut document = serde_json::to_value(AnonymousSites::default()).unwrap();
            document["networks"] = networks;
            parse_writable_value::<AnonymousSites>(document)
        };
        let settings = with(json!(["2001:db8:12::/48", "100.64.0.0/10"])).unwrap();
        assert_eq!(settings.networks, ["2001:db8:12::/48", "100.64.0.0/10"]);
        assert_eq!(
            settings.local_addresses(),
            local_addresses(&settings.networks)
        );
        assert_ne!(settings.local_addresses(), LocalAddresses::default());
        let errors = with(json!(["100.64.0.0/10", "::/0"])).unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].pointer.to_string(), "/networks/1");
        let old = canonical(&AnonymousSites::default()).replace(",\"networks\":[]", "");
        assert_eq!(
            crate::body::parse_stored::<AnonymousSites>(&old),
            Some(AnonymousSites::default())
        );
        let errors = crate::body::parse_writable::<AnonymousSites>(old.as_bytes());
        assert!(
            errors
                .unwrap_err()
                .to_string()
                .contains("missing field \"networks\"")
        );
    }

    #[test]
    fn they_are_the_limits_of_uploads() {
        let settings = parsed([1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(
            settings.quotas(),
            Quotas {
                sites_per_account: 5,
                site_megabytes: 1,
                site_files: 2,
                site_folders: 3,
                storage_megabytes: 6,
            }
        );
    }

    fn lifetimes(default_lifetime: Preset, max_days: u32) -> Lifetimes {
        Lifetimes {
            default_lifetime,
            max_days,
            ..Lifetimes::default()
        }
    }

    fn with_days(max_days: u32) -> AnonymousSites {
        AnonymousSites {
            max_days,
            ..AnonymousSites::default()
        }
    }

    #[test]
    fn a_new_site_ends_in_time() {
        let usual = Lifetimes::default();
        let ask = |lifetime| with_days(7).end(&usual, Some(lifetime), None, NOW);
        assert_eq!(
            ask(Lifetime::Preset(Preset::Hour)),
            Ok(End::At(NOW + 3_600_000))
        );
        assert_eq!(
            ask(Lifetime::Preset(Preset::Week)),
            Ok(End::At(NOW + 7 * DAY_MS))
        );
        let late = Err(LifetimeError::TooLateWithoutAccount(7));
        assert_eq!(ask(Lifetime::Preset(Preset::Month)), late);
        assert_eq!(
            ask(Lifetime::Preset(Preset::Permanent)),
            Err(LifetimeError::NeedsAccount)
        );
        assert_eq!(ask(Lifetime::Until(NOW)), Err(LifetimeError::Passed));
        assert_eq!(ask(Lifetime::Until(NOW + 1)), Ok(End::At(NOW + 1)));
        let most = NOW + 7 * DAY_MS;
        assert_eq!(ask(Lifetime::Until(most)), Ok(End::At(most)));
        assert_eq!(ask(Lifetime::Until(most + 1)), late);
        assert_eq!(ask(Lifetime::Until(i64::MAX)), late);
    }

    #[test]
    fn the_latest_end_counts_from_the_first_publish() {
        let usual = Lifetimes::default();
        let first = NOW - 3 * DAY_MS;
        let ask = |lifetime| with_days(7).end(&usual, Some(lifetime), Some(first), NOW);
        let most = NOW + 4 * DAY_MS;
        assert_eq!(ask(Lifetime::Until(most)), Ok(End::At(most)));
        for lifetime in [Lifetime::Until(most + 1), Lifetime::Preset(Preset::Week)] {
            assert_eq!(ask(lifetime), Err(LifetimeError::TooLateWithoutAccount(7)));
        }
    }

    #[test]
    fn a_default_is_cut_and_not_refused() {
        let ask =
            |default, days, first| with_days(days).end(&lifetimes(default, 365), None, first, NOW);
        assert_eq!(ask(Preset::Day, 7, None), Ok(End::At(NOW + DAY_MS)));
        assert_eq!(ask(Preset::Month, 7, None), Ok(End::At(NOW + 7 * DAY_MS)));
        // `permanent` as the default of the server means 30 days here.
        assert_eq!(
            ask(Preset::Permanent, 60, None),
            Ok(End::At(NOW + 30 * DAY_MS))
        );
        // One millisecond is left of its time, and then none.
        let first = NOW - 7 * DAY_MS;
        assert_eq!(ask(Preset::Day, 7, Some(first + 1)), Ok(End::At(NOW + 1)));
        assert_eq!(
            ask(Preset::Day, 7, Some(first)),
            Err(LifetimeError::TooLateWithoutAccount(7))
        );
    }

    #[test]
    fn it_is_never_longer_than_for_an_account() {
        assert_eq!(with_days(60).days(&lifetimes(Preset::Day, 30)), 30);
        assert_eq!(with_days(20).days(&lifetimes(Preset::Day, 30)), 20);
        let most = NOW + 30 * DAY_MS;
        let ask = |at| {
            with_days(60).end(
                &lifetimes(Preset::Day, 30),
                Some(Lifetime::Until(at)),
                None,
                NOW,
            )
        };
        assert_eq!(ask(most), Ok(End::At(most)));
        assert_eq!(ask(most + 1), Err(LifetimeError::TooLateWithoutAccount(30)));
    }

    #[test]
    fn it_is_kept_for_a_day_after_its_end() {
        for grace_days in [1, 7, 90] {
            let lifetimes = Lifetimes {
                grace_days,
                ..Lifetimes::default()
            };
            assert_eq!(AnonymousSites::grace_ms(&lifetimes), DAY_MS);
        }
    }
}
