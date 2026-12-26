//! Instance-wide settings groups (SPEC 10.2 and 10.3, ADR 0010 decisions 2 and 9).
//!
//! A settings group is a singleton resource addressed by its name. This module holds the
//! writable shapes and their rules; storage and the HTTP conventions live in `db` and `app`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::query::quoted;
use crate::subdomain::{Subdomain, SubdomainError};

/// Most names the instance-wide reserved list may hold.
pub const MAX_RESERVED_NAMES: usize = 1000;

/// Settings group `reserved-names`: site names nobody may claim in any zone, on top of the
/// names stuffcloud reserves itself ([`crate::subdomain::RESERVED`]) and those a zone
/// reserves (ADR 0009).
///
/// Each name must be a valid site name in canonical form (lowercase, see [`Subdomain`]); a
/// built-in one says twice what holds anyway, so a name that a later release builds in does not
/// make a stored list invalid (#457). A name may appear only once, and the list keeps the order it was written in, so a `GET` returns
/// exactly what the last `PUT` sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ReservedNames {
    /// The reserved site names.
    #[cfg_attr(feature = "openapi", schema(example = json!(["intranet", "wiki"])))]
    pub names: Vec<String>,
}

impl ReservedNames {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "reserved-names";

    /// The one rule: at most [`MAX_RESERVED_NAMES`] names, each a valid site name, none twice.
    fn check_names(&self) -> Vec<FieldError> {
        let field = JsonPointer::root().key("names");
        let mut errors = Vec::new();
        if self.names.len() > MAX_RESERVED_NAMES {
            errors.push(FieldError::new(
                field.clone(),
                FieldErrorCode::TooMany,
                format!(
                    "{} names given, at most {MAX_RESERVED_NAMES} are allowed",
                    self.names.len()
                ),
            ));
        }
        let mut first_seen: HashMap<&str, usize> = HashMap::new();
        for (index, name) in self.names.iter().enumerate() {
            if let Err(error) = Subdomain::parse(name)
                && error != SubdomainError::Reserved
            {
                errors.push(FieldError::new(
                    field.index(index),
                    FieldErrorCode::InvalidValue,
                    format!(
                        "{} is not a site name that can be reserved: {error}",
                        quoted(name)
                    ),
                ));
            } else if let Some(first) = first_seen.get(name.as_str()) {
                errors.push(FieldError::new(
                    field.index(index),
                    FieldErrorCode::Duplicate,
                    format!("{} is already listed at /names/{first}", quoted(name)),
                ));
            } else {
                let _ = first_seen.insert(name, index);
            }
        }
        errors
    }
}

impl Writable for ReservedNames {
    const FIELDS: &'static [&'static str] = &["names"];
    const RULES: &'static [Rule<Self>] = &[Self::check_names];
}

/// Who may create a local account (SPEC 6, ADR 0005 decision 5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum SignupMode {
    /// Anyone who can reach the app may register.
    Open,
    /// Only holders of an invitation from an admin may register (the default).
    #[default]
    InviteOnly,
    /// No local registration; accounts come from the identity provider (A-06). Admins still
    /// create local accounts (the break-glass admin), and existing ones keep working.
    OidcOnly,
}

impl SignupMode {
    /// The name in documents and messages.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::InviteOnly => "invite-only",
            Self::OidcOnly => "oidc-only",
        }
    }
}

/// Settings group `signup`. A group that was never written means the default mode,
/// `invite-only`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Signup {
    /// The sign-up mode.
    pub mode: SignupMode,
}

impl Signup {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "signup";
}

impl Writable for Signup {
    const FIELDS: &'static [&'static str] = &["mode"];
    // No rules: every value of the enum is valid, and serde refuses anything else.
}

/// What the season layer of the web UI shows (SPEC 12): the set of the day by the date rules
/// (`auto`), nothing (`off`), or one of the seventeen season and special-day sets of the design
/// kit kern, always. The set ids are kern's (`SEASON_SETS` of `@mozra-the-great/kern`, in its
/// calendar order); the web tests compare this list, through the OpenAPI document, with the
/// installed kern package, so a set kern adds or renames fails CI until it is added here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum SeasonChoice {
    /// The set of the day by the date rules, nothing on a day without one (the default).
    #[default]
    Auto,
    /// No season decoration at all.
    Off,
    /// Winter (Jan 3 to Feb 28, Dec 27 to 30).
    Winter,
    /// New Year (Dec 31 to Jan 2).
    NewYear,
    /// Valentine's Day.
    Valentine,
    /// Carnival.
    Carnival,
    /// Women's Day.
    WomensDay,
    /// Earth Day.
    EarthDay,
    /// Easter.
    Easter,
    /// Europe Day.
    EuropeDay,
    /// Pride month.
    Pride,
    /// Autumn.
    Autumn,
    /// German Unity Day.
    UnityDay,
    /// Harvest festival.
    Harvest,
    /// Halloween.
    Halloween,
    /// Nicholas Day.
    StNicholas,
    /// Human Rights Day.
    HumanRightsDay,
    /// Advent (the wreath on top of Christmas).
    Advent,
    /// Christmas.
    Christmas,
}

impl SeasonChoice {
    /// Every choice, in the order of the OpenAPI enum: `auto`, `off`, then the sets in kern's
    /// calendar order.
    pub const ALL: [Self; 19] = [
        Self::Auto,
        Self::Off,
        Self::Winter,
        Self::NewYear,
        Self::Valentine,
        Self::Carnival,
        Self::WomensDay,
        Self::EarthDay,
        Self::Easter,
        Self::EuropeDay,
        Self::Pride,
        Self::Autumn,
        Self::UnityDay,
        Self::Harvest,
        Self::Halloween,
        Self::StNicholas,
        Self::HumanRightsDay,
        Self::Advent,
        Self::Christmas,
    ];

    /// The name in documents and messages (kern's set id for a set).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Off => "off",
            Self::Winter => "winter",
            Self::NewYear => "newYear",
            Self::Valentine => "valentine",
            Self::Carnival => "carnival",
            Self::WomensDay => "womensDay",
            Self::EarthDay => "earthDay",
            Self::Easter => "easter",
            Self::EuropeDay => "europeDay",
            Self::Pride => "pride",
            Self::Autumn => "autumn",
            Self::UnityDay => "unityDay",
            Self::Harvest => "harvest",
            Self::Halloween => "halloween",
            Self::StNicholas => "stNicholas",
            Self::HumanRightsDay => "humanRightsDay",
            Self::Advent => "advent",
            Self::Christmas => "christmas",
        }
    }

    /// Whether this choice names one fixed set (not `auto` or `off`).
    #[must_use]
    pub const fn is_set(self) -> bool {
        !matches!(self, Self::Auto | Self::Off)
    }
}

/// Settings group `appearance`: how the web UI looks for every visitor. A group that was never
/// written means the defaults (`season`: `auto`). Its `GET` is public: the web UI reads it before
/// anyone logs in, and it holds nothing private.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Appearance {
    /// The season decoration: `auto`, `off` or one set. Visitors can still switch the
    /// decoration off for themselves in their browser.
    pub season: SeasonChoice,
}

impl Appearance {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "appearance";
}

impl Writable for Appearance {
    const FIELDS: &'static [&'static str] = &["season"];
    // No rules: every value of the enum is valid, and serde refuses anything else.
}

/// Default of [`TokenLimits::admin_max_days`].
pub const DEFAULT_ADMIN_TOKEN_DAYS: u32 = 90;

/// Largest accepted [`TokenLimits::admin_max_days`] (one year).
pub const MAX_ADMIN_TOKEN_DAYS: u32 = 365;

/// Settings group `tokens`: the limits of API tokens (A-08, SPEC 10.4). A group that was never
/// written means the defaults. Its `GET` is public: a client reads it to offer an expiry, and it
/// holds nothing private.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct TokenLimits {
    /// The longest a token with an admin scope (`admin:*`, `moderation:*`) may live, in days
    /// from its creation or its last change (1 to 365, default 90). Such a token always has an
    /// expiry.
    #[cfg_attr(feature = "openapi", schema(example = 90, minimum = 1, maximum = 365))]
    pub admin_max_days: u32,
}

impl Default for TokenLimits {
    fn default() -> Self {
        Self {
            admin_max_days: DEFAULT_ADMIN_TOKEN_DAYS,
        }
    }
}

impl TokenLimits {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "tokens";

    /// [`TokenLimits::admin_max_days`] in milliseconds.
    #[must_use]
    pub fn admin_max_ms(&self) -> i64 {
        i64::from(self.admin_max_days).saturating_mul(crate::api_token::DAY_MS)
    }

    /// The one rule: 1 to [`MAX_ADMIN_TOKEN_DAYS`] days.
    fn check_days(&self) -> Vec<FieldError> {
        if (1..=MAX_ADMIN_TOKEN_DAYS).contains(&self.admin_max_days) {
            Vec::new()
        } else {
            vec![FieldError::new(
                JsonPointer::root().key("admin_max_days"),
                FieldErrorCode::InvalidValue,
                format!(
                    "{} days: a token with an admin scope lives 1 to {MAX_ADMIN_TOKEN_DAYS} days",
                    self.admin_max_days
                ),
            )]
        }
    }
}

/// Default of [`Quotas::sites_per_account`] (SPEC 8.4).
pub const DEFAULT_SITES_PER_ACCOUNT: u32 = 100;

/// Largest accepted [`Quotas::sites_per_account`].
pub const MAX_SITES_PER_ACCOUNT: u32 = 100_000;

/// Default of [`Quotas::site_megabytes`] (SPEC 8.4).
pub const DEFAULT_SITE_MEGABYTES: u32 = 200;

/// Largest accepted [`Quotas::site_megabytes`]: 100 GB.
pub const MAX_SITE_MEGABYTES: u32 = 100_000;

/// Default of [`Quotas::site_files`] (SPEC 8.4).
pub const DEFAULT_SITE_FILES: u32 = 5_000;

/// Default of [`Quotas::site_folders`].
pub const DEFAULT_SITE_FOLDERS: u32 = 5_000;

/// Largest accepted [`Quotas::site_files`] and [`Quotas::site_folders`]: the names of a version are kept in memory while
/// it is uploaded.
pub const MAX_SITE_ENTRIES: u32 = 100_000;

/// Default of [`Quotas::storage_megabytes`] (SPEC 8.4): 5 GB.
pub const DEFAULT_STORAGE_MEGABYTES: u32 = 5_000;

/// Largest accepted [`Quotas::storage_megabytes`]: 100 TB.
pub const MAX_STORAGE_MEGABYTES: u32 = 100_000_000;

/// The bytes of a megabyte: a million, as on the label of a disk.
const MEGABYTE: u64 = 1_000_000;

/// Settings group `quotas`: how much an account may have (SPEC 8.4). A group that was never written
/// means the defaults. So does a field that a stored group does not have, because an older version wrote it; whoever writes the
/// group gives all of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Quotas {
    /// How many names of sites an account may take up, in all zones together (1 to 100000, default
    /// 100): its sites, and the names that are still held for it after it deleted a site. A lower
    /// number takes nothing away; it only refuses new sites.
    #[cfg_attr(
        feature = "openapi",
        schema(example = 100, minimum = 1, maximum = 100_000)
    )]
    pub sites_per_account: u32,
    /// The most megabytes (a million bytes each) one version of a site may have (1 to 100000, default 200). A lower number
    /// takes no published site away, and stops the next upload and the next publish.
    #[serde(default = "default_site_megabytes")]
    #[cfg_attr(
        feature = "openapi",
        schema(required, example = 200, minimum = 1, maximum = 100_000)
    )]
    pub site_megabytes: u32,
    /// The most files of one version of a site (1 to 100000, default 5000).
    #[serde(default = "default_site_files")]
    #[cfg_attr(
        feature = "openapi",
        schema(required, example = 5000, minimum = 1, maximum = 100_000)
    )]
    pub site_files: u32,
    /// The most directories of one version of a site (1 to 100000, default 5000). They take space on the disk that the sizes of the
    /// files do not show.
    #[serde(default = "default_site_folders")]
    #[cfg_attr(
        feature = "openapi",
        schema(required, example = 5000, minimum = 1, maximum = 100_000)
    )]
    pub site_folders: u32,
    /// The most megabytes of all sites of an account together, with the versions that are being uploaded (1 to
    /// 100000000, default 5000). Each file and each directory counts 4096 bytes on top of its content, because an empty one
    /// takes space on the disk too. A lower number only refuses the next upload.
    #[serde(default = "default_storage_megabytes")]
    #[cfg_attr(
        feature = "openapi",
        schema(required, example = 5000, minimum = 1, maximum = 100_000_000)
    )]
    pub storage_megabytes: u32,
}

const fn default_site_megabytes() -> u32 {
    DEFAULT_SITE_MEGABYTES
}

const fn default_site_files() -> u32 {
    DEFAULT_SITE_FILES
}

const fn default_site_folders() -> u32 {
    DEFAULT_SITE_FOLDERS
}

const fn default_storage_megabytes() -> u32 {
    DEFAULT_STORAGE_MEGABYTES
}

impl Default for Quotas {
    fn default() -> Self {
        Self {
            sites_per_account: DEFAULT_SITES_PER_ACCOUNT,
            site_megabytes: DEFAULT_SITE_MEGABYTES,
            site_files: DEFAULT_SITE_FILES,
            site_folders: DEFAULT_SITE_FOLDERS,
            storage_megabytes: DEFAULT_STORAGE_MEGABYTES,
        }
    }
}

/// What each file and each directory of a site counts on top of its content, in the storage of an account: the block that
/// most file systems use for its name, its attributes and its last bytes.
pub const BYTES_PER_ENTRY: u64 = 4096;

/// What files with `bytes` of content in `files` files and `folders` directories count in the storage of an account
/// ([`Quotas::storage_megabytes`]).
#[must_use]
pub const fn storage_of(bytes: u64, files: u64, folders: u64) -> u64 {
    files
        .saturating_add(folders)
        .saturating_mul(BYTES_PER_ENTRY)
        .saturating_add(bytes)
}

impl Quotas {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "quotas";

    /// [`Quotas::site_megabytes`] in bytes.
    #[must_use]
    pub fn site_bytes(&self) -> u64 {
        u64::from(self.site_megabytes).saturating_mul(MEGABYTE)
    }

    /// [`Quotas::storage_megabytes`] in bytes.
    #[must_use]
    pub fn storage_bytes(&self) -> u64 {
        u64::from(self.storage_megabytes).saturating_mul(MEGABYTE)
    }

    /// The numbers for uploads, each from 1 to its own largest.
    fn check_uploads(&self) -> Vec<FieldError> {
        [
            (
                "site_megabytes",
                self.site_megabytes,
                MAX_SITE_MEGABYTES,
                "megabytes: a site may have",
            ),
            (
                "site_files",
                self.site_files,
                MAX_SITE_ENTRIES,
                "files: a site may have",
            ),
            (
                "site_folders",
                self.site_folders,
                MAX_SITE_ENTRIES,
                "directories: a site may have",
            ),
            (
                "storage_megabytes",
                self.storage_megabytes,
                MAX_STORAGE_MEGABYTES,
                "megabytes: the sites of an account may have",
            ),
        ]
        .into_iter()
        .filter(|(_field, number, most, _what)| !(1..=*most).contains(number))
        .map(|(field, number, most, what)| {
            FieldError::new(
                JsonPointer::root().key(field),
                FieldErrorCode::InvalidValue,
                format!("{number} {what} 1 to {most}"),
            )
        })
        .collect()
    }

    /// 1 to [`MAX_SITES_PER_ACCOUNT`] sites.
    fn check_sites(&self) -> Vec<FieldError> {
        if (1..=MAX_SITES_PER_ACCOUNT).contains(&self.sites_per_account) {
            Vec::new()
        } else {
            vec![FieldError::new(
                JsonPointer::root().key("sites_per_account"),
                FieldErrorCode::InvalidValue,
                format!(
                    "{} sites: an account may have 1 to {MAX_SITES_PER_ACCOUNT}",
                    self.sites_per_account
                ),
            )]
        }
    }
}

impl Writable for Quotas {
    const FIELDS: &'static [&'static str] = &[
        "sites_per_account",
        "site_megabytes",
        "site_files",
        "site_folders",
        "storage_megabytes",
    ];
    const RULES: &'static [Rule<Self>] = &[Self::check_sites, Self::check_uploads];
}

impl Writable for TokenLimits {
    const FIELDS: &'static [&'static str] = &["admin_max_days"];
    const RULES: &'static [Rule<Self>] = &[Self::check_days];
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::body::{BodyError, parse_writable};

    fn names(list: &[&str]) -> ReservedNames {
        ReservedNames {
            names: list.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    #[test]
    fn an_empty_file_counts_a_block() {
        assert_eq!(storage_of(0, 0, 0), 0);
        assert_eq!(storage_of(0, 1, 0), 4096);
        assert_eq!(storage_of(0, 0, 1), 4096);
        assert_eq!(storage_of(7, 2, 3), 20_487);
        assert_eq!(storage_of(1, u64::MAX, 1), u64::MAX);
        assert_eq!(storage_of(u64::MAX, 1, 0), u64::MAX);
    }

    #[test]
    fn valid_lists() {
        assert_eq!(names(&[]).validate(), Vec::new());
        assert_eq!(names(&["intranet", "wiki", "a-b"]).validate(), Vec::new());
        // A later release may build in a name that an admin listed (#457).
        for name in crate::subdomain::RESERVED {
            assert_eq!(names(&["intranet", name]).validate(), Vec::new(), "{name}");
        }
        let full: Vec<String> = (0..MAX_RESERVED_NAMES)
            .map(|i| format!("n{i:04}"))
            .collect();
        assert_eq!(ReservedNames { names: full }.validate(), Vec::new());
    }

    #[test]
    fn too_many_names() {
        let list: Vec<String> = (0..=MAX_RESERVED_NAMES)
            .map(|i| format!("n{i:04}"))
            .collect();
        assert_eq!(
            ReservedNames { names: list }.validate(),
            vec![FieldError::new(
                JsonPointer::root().key("names"),
                FieldErrorCode::TooMany,
                "1001 names given, at most 1000 are allowed"
            )]
        );
    }

    #[test]
    fn every_invalid_and_duplicate_name_is_reported() {
        let errors =
            names(&["intranet", "Auth", "ab", "intranet", "wpad", "x_y", "wpad"]).validate();
        let summary: Vec<(&str, FieldErrorCode)> = errors
            .iter()
            .map(|e| (e.pointer.as_str(), e.code))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("/names/1", FieldErrorCode::InvalidValue),
                ("/names/2", FieldErrorCode::InvalidValue),
                ("/names/3", FieldErrorCode::Duplicate),
                ("/names/5", FieldErrorCode::InvalidValue),
                ("/names/6", FieldErrorCode::Duplicate),
            ]
        );
        assert_eq!(
            errors[0].detail,
            "\"Auth\" is not a site name that can be reserved: subdomain has a character other than a-z, 0-9 or '-' at byte 0"
        );
        assert_eq!(
            errors[2].detail,
            "\"intranet\" is already listed at /names/0"
        );
        assert_eq!(errors[4].detail, "\"wpad\" is already listed at /names/4");
    }

    #[test]
    fn parses_through_the_writable_conventions() {
        let parsed: ReservedNames =
            parse_writable(br#"{"names":["intranet"],"meta":{"etag":"x"}}"#).unwrap();
        assert_eq!(parsed, names(&["intranet"]));
        match parse_writable::<ReservedNames>(
            json!({"names": ["ok1", "--"], "extra": true})
                .to_string()
                .as_bytes(),
        ) {
            Err(BodyError::Invalid(errors)) => {
                let pointers: Vec<&str> = errors.iter().map(|e| e.pointer.as_str()).collect();
                assert_eq!(pointers, vec!["/extra", "/names/1"]);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn signup_modes() {
        assert_eq!(Signup::default().mode, SignupMode::InviteOnly);
        assert_eq!(Signup::GROUP, "signup");
        for (mode, name) in [
            (SignupMode::Open, "open"),
            (SignupMode::InviteOnly, "invite-only"),
            (SignupMode::OidcOnly, "oidc-only"),
        ] {
            assert_eq!(mode.as_str(), name);
            let parsed: Signup =
                parse_writable(json!({ "mode": name }).to_string().as_bytes()).unwrap();
            assert_eq!(parsed.mode, mode);
            assert_eq!(parsed.validate(), Vec::new());
            assert_eq!(
                serde_json::to_value(parsed).unwrap(),
                json!({ "mode": name })
            );
        }
        match parse_writable::<Signup>(br#"{"mode":"closed"}"#) {
            Err(BodyError::Invalid(errors)) => {
                assert_eq!(errors.len(), 1);
                assert_eq!(errors[0].pointer.as_str(), "/mode");
                assert_eq!(errors[0].code, FieldErrorCode::InvalidType);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn serialises_in_the_written_order() {
        let value = serde_json::to_value(names(&["zeta", "alpha"])).unwrap();
        assert_eq!(value, json!({"names": ["zeta", "alpha"]}));
        assert_eq!(ReservedNames::GROUP, "reserved-names");
    }

    #[test]
    fn season_choices() {
        assert_eq!(Appearance::default().season, SeasonChoice::Auto);
        assert_eq!(Appearance::GROUP, "appearance");
        let names: Vec<&str> = SeasonChoice::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "auto",
                "off",
                "winter",
                "newYear",
                "valentine",
                "carnival",
                "womensDay",
                "earthDay",
                "easter",
                "europeDay",
                "pride",
                "autumn",
                "unityDay",
                "harvest",
                "halloween",
                "stNicholas",
                "humanRightsDay",
                "advent",
                "christmas",
            ]
        );
        for choice in SeasonChoice::ALL {
            let name = choice.as_str();
            assert_eq!(choice.is_set(), name != "auto" && name != "off", "{name}");
            let parsed: Appearance =
                parse_writable(json!({ "season": name }).to_string().as_bytes()).unwrap();
            assert_eq!(parsed.season, choice);
            assert_eq!(parsed.validate(), Vec::new());
            assert_eq!(
                serde_json::to_value(parsed).unwrap(),
                json!({ "season": name })
            );
        }
    }

    #[test]
    fn unknown_season_sets_are_refused() {
        for bad in [
            json!("spring"),
            json!("summer"),
            json!("Christmas"),
            json!("new-year"),
            json!("new_year"),
            json!(""),
            json!(null),
            json!(3),
            json!(["auto"]),
        ] {
            match parse_writable::<Appearance>(json!({ "season": bad }).to_string().as_bytes()) {
                Err(BodyError::Invalid(errors)) => {
                    assert_eq!(errors.len(), 1, "{bad}");
                    assert_eq!(errors[0].pointer.as_str(), "/season", "{bad}");
                    assert_eq!(errors[0].code, FieldErrorCode::InvalidType, "{bad}");
                }
                other => panic!("{bad}: {other:?}"),
            }
        }
        match parse_writable::<Appearance>(br#"{"season":"auto","theme":"light"}"#) {
            Err(BodyError::Invalid(errors)) => {
                assert_eq!(errors.len(), 1);
                assert_eq!(errors[0].pointer.as_str(), "/theme");
                assert_eq!(errors[0].code, FieldErrorCode::UnknownField);
            }
            other => panic!("{other:?}"),
        }
        match parse_writable::<Appearance>(b"{}") {
            Err(BodyError::Invalid(errors)) => {
                assert_eq!(errors.len(), 1);
                assert_eq!(errors[0].pointer.as_str(), "/season");
                assert_eq!(errors[0].code, FieldErrorCode::MissingField);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn quotas() {
        assert_eq!(Quotas::GROUP, "quotas");
        assert_eq!(Quotas::default().sites_per_account, 100);
        let of = |sites_per_account| {
            Quotas {
                sites_per_account,
                ..Quotas::default()
            }
            .validate()
        };
        for good in [1, 100, 100_000] {
            assert_eq!(of(good), [], "{good}");
        }
        for bad in [0, 100_001, u32::MAX] {
            assert_eq!(
                of(bad),
                [FieldError::new(
                    JsonPointer::root().key("sites_per_account"),
                    FieldErrorCode::InvalidValue,
                    format!("{bad} sites: an account may have 1 to 100000")
                )]
            );
        }
        let whole =
            br#"{"sites_per_account": 5, "site_megabytes": 6, "site_files": 7, "site_folders": 8,
                         "storage_megabytes": 9, "meta": {}}"#;
        let parsed: Quotas = parse_writable(whole).unwrap();
        assert_eq!(
            parsed,
            Quotas {
                sites_per_account: 5,
                site_megabytes: 6,
                site_files: 7,
                site_folders: 8,
                storage_megabytes: 9,
            }
        );
        assert_eq!(parsed.site_bytes(), 6_000_000);
        assert_eq!(parsed.storage_bytes(), 9_000_000);
        assert!(matches!(
            parse_writable::<Quotas>(b"{}"),
            Err(BodyError::Invalid(_))
        ));
    }

    #[test]
    fn the_limits_of_uploads() {
        let defaults = Quotas::default();
        assert_eq!(defaults.site_bytes(), 200_000_000);
        assert_eq!((defaults.site_files, defaults.site_folders), (5_000, 5_000));
        assert_eq!(defaults.storage_bytes(), 5_000_000_000);
        let of = |field: usize, number: u32| {
            let mut quotas = Quotas::default();
            *[
                &mut quotas.site_megabytes,
                &mut quotas.site_files,
                &mut quotas.site_folders,
                &mut quotas.storage_megabytes,
            ][field] = number;
            quotas.validate()
        };
        for (index, field, most, what) in [
            (0, "site_megabytes", 100_000, "megabytes: a site may have"),
            (1, "site_files", 100_000, "files: a site may have"),
            (2, "site_folders", 100_000, "directories: a site may have"),
            (
                3,
                "storage_megabytes",
                100_000_000,
                "megabytes: the sites of an account may have",
            ),
        ] {
            for good in [1, most] {
                assert_eq!(of(index, good), [], "{field} {good}");
            }
            for bad in [0, most + 1] {
                assert_eq!(
                    of(index, bad),
                    [FieldError::new(
                        JsonPointer::root().key(field),
                        FieldErrorCode::InvalidValue,
                        format!("{bad} {what} 1 to {most}")
                    )]
                );
            }
        }
    }

    /// A group from before the limits of uploads is read with their defaults. Whoever writes gives all fields.
    #[test]
    fn quotas_of_an_older_version_are_read() {
        let old = r#"{"sites_per_account":5}"#;
        assert_eq!(
            serde_json::from_str::<Quotas>(old).unwrap(),
            Quotas {
                sites_per_account: 5,
                ..Quotas::default()
            }
        );
        match parse_writable::<Quotas>(old.as_bytes()) {
            Err(BodyError::Invalid(errors)) => {
                let missing: Vec<&str> = errors.iter().map(|e| e.pointer.as_str()).collect();
                assert_eq!(
                    missing,
                    [
                        "/site_megabytes",
                        "/site_files",
                        "/site_folders",
                        "/storage_megabytes"
                    ]
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn token_limits() {
        assert_eq!(TokenLimits::GROUP, "tokens");
        assert_eq!(TokenLimits::default().admin_max_days, 90);
        assert_eq!(
            TokenLimits::default().admin_max_ms(),
            90 * crate::api_token::DAY_MS
        );
        for good in [1, 90, 365] {
            assert!(
                TokenLimits {
                    admin_max_days: good
                }
                .validate()
                .is_empty(),
                "{good}"
            );
        }
        for bad in [0, 366, u32::MAX] {
            assert_eq!(
                TokenLimits {
                    admin_max_days: bad
                }
                .validate(),
                vec![FieldError::new(
                    JsonPointer::root().key("admin_max_days"),
                    FieldErrorCode::InvalidValue,
                    format!("{bad} days: a token with an admin scope lives 1 to 365 days")
                )],
                "{bad}"
            );
        }
        assert_eq!(
            TokenLimits {
                admin_max_days: u32::MAX
            }
            .admin_max_ms(),
            i64::from(u32::MAX) * crate::api_token::DAY_MS
        );
        let parsed: TokenLimits = parse_writable(br#"{"admin_max_days": 30, "meta": {}}"#).unwrap();
        assert_eq!(parsed.admin_max_days, 30);
        assert!(matches!(
            parse_writable::<TokenLimits>(br#"{"admin_max_days": -1}"#),
            Err(BodyError::Invalid(_))
        ));
    }
}
