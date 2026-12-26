//! The settings group `texts` (#51, ADR 0068): how large a text can be, and whether its page may show pictures from elsewhere.
//!
//! Writing the page of a text costs time and memory of the server. The admin can ask for less than the defaults, and for more up to a
//! bound of the program. What the server keeps free for texts follows the setting (ADR 0067), so only an instance with larger texts needs more
//! memory.

use serde::{Deserialize, Serialize};

use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};

/// Default of [`TextSettings::max_files`].
pub const DEFAULT_FILES: u32 = 50;

/// Largest accepted [`TextSettings::max_files`].
pub const MOST_FILES: u32 = 200;

/// Default of [`TextSettings::file_kilobytes`].
pub const DEFAULT_FILE_KILOBYTES: u32 = 1000;

/// Largest accepted [`TextSettings::file_kilobytes`].
pub const MOST_FILE_KILOBYTES: u32 = 10_000;

/// Default of [`TextSettings::text_kilobytes`].
pub const DEFAULT_TEXT_KILOBYTES: u32 = 2000;

/// Largest accepted [`TextSettings::text_kilobytes`].
pub const MOST_TEXT_KILOBYTES: u32 = 10_000;

/// A kilobyte, as everywhere in the settings.
pub const KILOBYTE: u64 = 1000;

/// Settings group `texts`: what a text can be (SPEC 8.1). A group that was never written means the defaults.
///
/// The sizes count when a text is stored. One that is there already stays as it is, can be read, and its page is still written again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct TextSettings {
    /// How many files a text can have (1 to 200, default 50).
    #[cfg_attr(feature = "openapi", schema(example = 50, minimum = 1, maximum = 200))]
    pub max_files: u32,
    /// The size of one file in kilobytes of 1000 bytes (1 to 10000, default 1000).
    #[cfg_attr(
        feature = "openapi",
        schema(example = 1000, minimum = 1, maximum = 10000)
    )]
    pub file_kilobytes: u32,
    /// The size of all files of a text together, in the same kilobytes (1 to 10000, default 2000). When it is smaller than
    /// `file_kilobytes`, it counts for one file too. **More than the default needs more memory of the server**: up to 40 MB for
    /// each 1000 more (ADR 0067).
    #[cfg_attr(
        feature = "openapi",
        schema(example = 2000, minimum = 1, maximum = 10000)
    )]
    pub text_kilobytes: u32,
    /// Whether the owner of a text can have its pictures shown (default `true`; each text has a switch of its own, which is off at
    /// first). A picture is loaded from the server that the text names, so **that server learns the network address of every reader**.
    /// `false`: every page has links instead, also those with the switch on. The web server stops loading pictures at once, and the pages are
    /// written again bit by bit.
    pub pictures: bool,
}

impl Default for TextSettings {
    fn default() -> Self {
        Self {
            max_files: DEFAULT_FILES,
            file_kilobytes: DEFAULT_FILE_KILOBYTES,
            text_kilobytes: DEFAULT_TEXT_KILOBYTES,
            pictures: true,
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
        format!("{value}: {what} 1 to {most}"),
    )]
}

impl TextSettings {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "texts";

    /// The most bytes of one file.
    #[must_use]
    pub fn file_bytes(&self) -> u64 {
        u64::from(self.file_kilobytes).saturating_mul(KILOBYTE)
    }

    /// The most bytes of all files of a text.
    #[must_use]
    pub fn text_bytes(&self) -> u64 {
        u64::from(self.text_kilobytes).saturating_mul(KILOBYTE)
    }

    fn check_files(&self) -> Vec<FieldError> {
        within(
            "max_files",
            self.max_files,
            MOST_FILES,
            "the number of files of a text is",
        )
    }

    fn check_file(&self) -> Vec<FieldError> {
        within(
            "file_kilobytes",
            self.file_kilobytes,
            MOST_FILE_KILOBYTES,
            "the kilobytes of a file are",
        )
    }

    fn check_text(&self) -> Vec<FieldError> {
        within(
            "text_kilobytes",
            self.text_kilobytes,
            MOST_TEXT_KILOBYTES,
            "the kilobytes of a text are",
        )
    }
}

impl Writable for TextSettings {
    const FIELDS: &'static [&'static str] =
        &["max_files", "file_kilobytes", "text_kilobytes", "pictures"];
    const RULES: &'static [Rule<Self>] = &[Self::check_files, Self::check_file, Self::check_text];
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::body::{canonical, parse_writable_value};

    #[test]
    fn the_defaults_are_the_usual_text_with_pictures() {
        assert_eq!(
            canonical(&TextSettings::default()),
            r#"{"max_files":50,"file_kilobytes":1000,"text_kilobytes":2000,"pictures":true}"#
        );
        let settings = TextSettings {
            file_kilobytes: 3,
            text_kilobytes: 7,
            ..TextSettings::default()
        };
        assert_eq!((settings.file_bytes(), settings.text_bytes()), (3000, 7000));
    }

    #[test]
    fn every_size_has_its_bounds() {
        let parsed = |files: u32, file: u32, text: u32| {
            parse_writable_value::<TextSettings>(json!({
                "max_files": files, "file_kilobytes": file, "text_kilobytes": text, "pictures": false
            }))
            .map_err(|errors| {
                errors
                    .into_iter()
                    .map(|error| (error.pointer.to_string(), error.code, error.detail))
                    .collect::<Vec<_>>()
            })
        };
        for (files, file, text) in [(1, 1, 1), (50, 1000, 2000), (200, 10_000, 10_000)] {
            assert_eq!(
                parsed(files, file, text),
                Ok(TextSettings {
                    max_files: files,
                    file_kilobytes: file,
                    text_kilobytes: text,
                    pictures: false,
                })
            );
        }
        let error = |pointer: &str, detail: &str| {
            (
                pointer.to_owned(),
                FieldErrorCode::InvalidValue,
                detail.to_owned(),
            )
        };
        assert_eq!(
            parsed(0, 0, 0),
            Err(vec![
                error("/max_files", "0: the number of files of a text is 1 to 200"),
                error(
                    "/file_kilobytes",
                    "0: the kilobytes of a file are 1 to 10000"
                ),
                error(
                    "/text_kilobytes",
                    "0: the kilobytes of a text are 1 to 10000"
                ),
            ])
        );
        assert_eq!(
            parsed(201, 10_001, 10_001),
            Err(vec![
                error(
                    "/max_files",
                    "201: the number of files of a text is 1 to 200"
                ),
                error(
                    "/file_kilobytes",
                    "10001: the kilobytes of a file are 1 to 10000"
                ),
                error(
                    "/text_kilobytes",
                    "10001: the kilobytes of a text are 1 to 10000"
                ),
            ])
        );
    }
}
