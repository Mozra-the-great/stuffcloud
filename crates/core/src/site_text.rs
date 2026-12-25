//! What is stored about a site that is a text (H-07, #51, ADR 0067). Its content is in its raw files; this is what they do not
//! say: the title, the order and the languages of the files, and which renderer wrote the page.

use std::fmt;

use serde::{Deserialize, Serialize};

/// One file of a [`TextRecord`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextFileRecord {
    /// Its name. The raw file is `raw/<name>.txt`.
    pub name: String,
    /// The language that somebody chose; `None`: the name says it.
    pub language: Option<String>,
}

/// A text without its content.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRecord {
    /// The title; it can be empty.
    pub title: String,
    /// The files, in the order of their sender.
    pub files: Vec<TextFileRecord>,
    /// The entity tag of the whole text, content included. So it also says whether the raw files are those of this record.
    pub etag: String,
}

/// Without a word of what somebody wrote: it could get into a log.
impl fmt::Debug for TextRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TextRecord({}, {} files)", self.etag, self.files.len())
    }
}

/// The text of a version that is on its way in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextText {
    /// The text.
    pub record: TextRecord,
    /// The version of the renderer that wrote its page.
    pub renderer: u32,
    /// The app writes the page of the same text again; nobody has changed it.
    pub rewrite: bool,
}

/// The text of a site as it is published.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedText {
    /// The text.
    pub record: TextRecord,
    /// The version of the renderer that wrote its page.
    pub renderer: u32,
    /// When the app tried in vain to write the page with the renderer it has now (Unix milliseconds). The page is the old one
    /// until it succeeds.
    pub rewrite_failed_at: Option<i64>,
}

impl TextRecord {
    /// As it is stored.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads what [`TextRecord::to_json`] wrote; `None`: it is something else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

impl NextText {
    /// As it is stored.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads what [`NextText::to_json`] wrote; `None`: it is something else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> TextRecord {
        TextRecord {
            title: "Tomatoes".to_owned(),
            files: vec![
                TextFileRecord {
                    name: "notes.md".to_owned(),
                    language: None,
                },
                TextFileRecord {
                    name: "plan".to_owned(),
                    language: Some("rust".to_owned()),
                },
            ],
            etag: "abc".to_owned(),
        }
    }

    #[test]
    fn what_is_stored_can_be_read() {
        let record = record();
        assert_eq!(
            record.to_json(),
            r#"{"title":"Tomatoes","files":[{"name":"notes.md","language":null},{"name":"plan","language":"rust"}],"etag":"abc"}"#
        );
        assert_eq!(TextRecord::parse(&record.to_json()), Some(record.clone()));
        let next = NextText {
            record,
            renderer: 7,
            rewrite: true,
        };
        assert_eq!(NextText::parse(&next.to_json()), Some(next.clone()));
        for wrong in ["", "{}", "[]", "null"] {
            assert_eq!(TextRecord::parse(wrong), None);
            assert_eq!(NextText::parse(wrong), None);
        }
        // Neither the title nor a name gets into a log.
        assert_eq!(
            format!("{next:?}"),
            "NextText { record: TextRecord(abc, 2 files), renderer: 7, rewrite: true }"
        );
    }
}
