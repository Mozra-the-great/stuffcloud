//! The settings group `archives` (#52, ADR 0065): what the archives that become sites may take of the server.
//!
//! Each number has a fixed upper bound, chosen from what one archive costs. What a site can have is not here: the sizes and numbers of the
//! group `quotas` count for what comes out of an archive, whatever this group says.

use serde::{Deserialize, Serialize};

use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};

/// Default of [`ArchiveSettings::ratio`].
pub const DEFAULT_RATIO: u32 = 100;

/// Smallest accepted [`ArchiveSettings::ratio`]. Pages and scripts reach nearly as much, so less would refuse ordinary sites.
pub const LEAST_RATIO: u32 = 20;

/// Largest accepted [`ArchiveSettings::ratio`]. DEFLATE ends at 1032, so more would be no limit.
pub const MOST_RATIO: u32 = 1000;

/// Default of [`ArchiveSettings::at_once`].
pub const DEFAULT_AT_ONCE: u32 = 8;

/// Largest accepted [`ArchiveSettings::at_once`]: half of the uploads that the server takes at once, so single files still have places.
pub const MOST_AT_ONCE: u32 = 16;

/// Default of [`ArchiveSettings::at_once_per_account`].
pub const DEFAULT_AT_ONCE_PER_ACCOUNT: u32 = 1;

/// Largest accepted [`ArchiveSettings::at_once_per_account`]: an account has no more uploads at once, and an archive is one of them.
pub const MOST_AT_ONCE_PER_ACCOUNT: u32 = 4;

/// Settings group `archives`: what an archive may take while it becomes a site (SPEC 8.1). A group that was never written means the defaults.
///
/// It is read when a request with an archive starts. One that is being unpacked goes on as it began.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ArchiveSettings {
    /// How many times its own size may come out of an archive (20 to 1000, default 100), after the first 16 MB, which are free. A higher
    /// number lets somebody fill the storage of an account with less traffic. What a site and an account can have stays the limit.
    #[cfg_attr(
        feature = "openapi",
        schema(example = 100, minimum = 20, maximum = 1000)
    )]
    pub ratio: u32,
    /// How many archives are unpacked at once (1 to 16, default 8). Not more than the server has processor cores: each can keep one busy for
    /// most of a minute.
    #[cfg_attr(feature = "openapi", schema(example = 8, minimum = 1, maximum = 16))]
    pub at_once: u32,
    /// How many of them for one account (1 to 4, default 1), never more than `at_once`.
    #[cfg_attr(feature = "openapi", schema(example = 1, minimum = 1, maximum = 4))]
    pub at_once_per_account: u32,
}

impl Default for ArchiveSettings {
    fn default() -> Self {
        Self {
            ratio: DEFAULT_RATIO,
            at_once: DEFAULT_AT_ONCE,
            at_once_per_account: DEFAULT_AT_ONCE_PER_ACCOUNT,
        }
    }
}

fn wrong(field: &str, detail: String) -> Vec<FieldError> {
    vec![FieldError::new(
        JsonPointer::root().key(field),
        FieldErrorCode::InvalidValue,
        detail,
    )]
}

fn within(field: &str, value: u32, (least, most): (u32, u32), what: &str) -> Vec<FieldError> {
    if (least..=most).contains(&value) {
        return Vec::new();
    }
    wrong(field, format!("{value}: {what} {least} to {most}"))
}

impl ArchiveSettings {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "archives";

    fn check_ratio(&self) -> Vec<FieldError> {
        within(
            "ratio",
            self.ratio,
            (LEAST_RATIO, MOST_RATIO),
            "the most that may come out of an archive, in times of its size, is",
        )
    }

    fn check_at_once(&self) -> Vec<FieldError> {
        within(
            "at_once",
            self.at_once,
            (1, MOST_AT_ONCE),
            "the number of archives at once is",
        )
    }

    fn check_per_account(&self) -> Vec<FieldError> {
        let own = self.at_once_per_account;
        let bounds = within(
            "at_once_per_account",
            own,
            (1, MOST_AT_ONCE_PER_ACCOUNT),
            "the number of archives of one account at once is",
        );
        // A total that is wrong itself has its own error.
        if bounds.is_empty() && self.at_once > 0 && own > self.at_once {
            return wrong(
                "at_once_per_account",
                format!(
                    "{own}: one account cannot have more archives at once than all together, which is {}",
                    self.at_once
                ),
            );
        }
        bounds
    }
}

impl Writable for ArchiveSettings {
    const FIELDS: &'static [&'static str] = &["ratio", "at_once", "at_once_per_account"];
    const RULES: &'static [Rule<Self>] = &[
        Self::check_ratio,
        Self::check_at_once,
        Self::check_per_account,
    ];
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::body::{canonical, parse_writable_value};

    type Errors = Vec<(String, FieldErrorCode, String)>;

    fn parsed(ratio: u32, all: u32, own: u32) -> Result<ArchiveSettings, Errors> {
        let document = json!({"ratio": ratio, "at_once": all, "at_once_per_account": own});
        parse_writable_value::<ArchiveSettings>(document).map_err(|errors| {
            errors
                .into_iter()
                .map(|error| (error.pointer.to_string(), error.code, error.detail))
                .collect()
        })
    }

    #[test]
    fn the_defaults_are_those_of_the_first_version() {
        let settings = ArchiveSettings::default();
        assert_eq!(
            canonical(&settings),
            r#"{"ratio":100,"at_once":8,"at_once_per_account":1}"#
        );
        assert_eq!(parsed(100, 8, 1), Ok(settings));
    }

    #[test]
    fn every_number_has_its_bounds() {
        for (ratio, all, own) in [(20, 1, 1), (1000, 16, 4), (20, 4, 4)] {
            assert_eq!(
                parsed(ratio, all, own),
                Ok(ArchiveSettings {
                    ratio,
                    at_once: all,
                    at_once_per_account: own,
                })
            );
        }
        let error = |pointer: &str, detail: &str| {
            let code = FieldErrorCode::InvalidValue;
            (pointer.to_owned(), code, detail.to_owned())
        };
        assert_eq!(
            parsed(19, 0, 0),
            Err(vec![
                error(
                    "/ratio",
                    "19: the most that may come out of an archive, in times of its size, is 20 to 1000"
                ),
                error("/at_once", "0: the number of archives at once is 1 to 16"),
                error(
                    "/at_once_per_account",
                    "0: the number of archives of one account at once is 1 to 4"
                ),
            ])
        );
        assert_eq!(
            parsed(1001, 17, 5),
            Err(vec![
                error(
                    "/ratio",
                    "1001: the most that may come out of an archive, in times of its size, is 20 to 1000"
                ),
                error("/at_once", "17: the number of archives at once is 1 to 16"),
                error(
                    "/at_once_per_account",
                    "5: the number of archives of one account at once is 1 to 4"
                ),
            ])
        );
    }

    #[test]
    fn one_account_has_never_more_than_all() {
        let detail =
            "3: one account cannot have more archives at once than all together, which is 2";
        assert_eq!(
            parsed(100, 2, 3),
            Err(vec![(
                "/at_once_per_account".to_owned(),
                FieldErrorCode::InvalidValue,
                detail.to_owned()
            )])
        );
        assert!(parsed(100, 3, 3).is_ok());
        // The total is what is wrong here, and nothing is said twice.
        assert_eq!(parsed(100, 0, 1).map_err(|errors| errors.len()), Err(1));
    }
}
