//! What is stored about a site that is a text (H-07, #51, ADR 0067). Its content is in its raw files; this is what they do not
//! say: the title, the order and the languages of the files, and which renderer wrote the page.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::read_once::ReadId;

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
    /// Whether its owner wants its pictures shown. A text of the time before pictures says nothing about it.
    #[serde(default)]
    pub pictures: bool,
    /// What it takes in memory: the bytes of all its files, or a third of their JSON when that is more. `None`: it was stored when no text could
    /// have more than 2 000 000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// It can be read once: which version of it this is. Its files lie in a directory with this name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub once: Option<ReadId>,
    /// The entity tag of the whole text, content included. So it also says whether the raw files are those of this record.
    pub etag: String,
}

/// Without a word of what somebody wrote: it could get into a log.
impl fmt::Debug for TextRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TextRecord({}, {} files)", self.etag, self.files.len())
    }
}

/// How a page was written. When this is not how it would be written now, the app writes it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageForm {
    /// The version of the renderer.
    pub renderer: u32,
    /// Whether the page loads pictures from elsewhere.
    #[serde(default)]
    pub pictures: bool,
}

/// The text of a version that is on its way in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextText {
    /// The text.
    pub record: TextRecord,
    /// How its page is written.
    #[serde(flatten)]
    pub page: PageForm,
    /// The app writes the page of the same text again; nobody has changed it.
    pub rewrite: bool,
    /// What somebody has settled about a text that can be read once since this version began.
    #[serde(default)]
    pub read: NextRead,
}

/// How a version stands that can be read once, before it is published.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextRead {
    /// Nobody can have read it.
    #[default]
    New,
    /// The database may be an older copy, in which this version was not published yet: it becomes [`ReadOnce::Unknown`].
    Unknown,
    /// It counts as read, and nothing of it is in the record any more.
    Read,
}

/// How a published text stands that can be read once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOnce {
    /// Nobody has read this version, as far as the database knows.
    Unread(ReadId),
    /// Nobody knows whether somebody has read it, because the database is not the one that was here last. Nobody gets it until the operator says.
    Unknown(ReadId),
    /// Its content is gone.
    Read {
        /// When somebody read it (Unix milliseconds).
        at: i64,
        /// Nobody knows whether somebody has: the operator let it count as read.
        presumed: bool,
    },
}

/// The text of a site as it is published.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedText {
    /// The text.
    pub record: TextRecord,
    /// How its page was written.
    pub page: PageForm,
    /// Whether the page shows its pictures now: it was written so, and the admin allows it.
    pub shows_pictures: bool,
    /// When the app tried in vain to write the page with the renderer it has now (Unix milliseconds). The page is the old one
    /// until it succeeds.
    pub rewrite_failed_at: Option<i64>,
    /// `None`: everybody who gets the site can read it, as often as they want.
    pub once: Option<ReadOnce>,
}

impl TextRecord {
    /// What is kept of a text that was read: that it could be read once. No title, no name of a file, and no tag that somebody could compare
    /// with that of a text they guess.
    #[must_use]
    pub fn read(id: ReadId, etag: String) -> Self {
        Self {
            title: String::new(),
            files: Vec::new(),
            pictures: false,
            size: Some(0),
            once: Some(id),
            etag,
        }
    }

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
            pictures: false,
            size: Some(12),
            once: None,
            etag: "abc".to_owned(),
        }
    }

    fn record_of_nothing() -> TextRecord {
        TextRecord::read(ReadId::from_bytes([0; 16]), "e".to_owned())
    }

    #[test]
    fn what_is_stored_can_be_read() {
        let record = record();
        assert_eq!(
            record.to_json(),
            r#"{"title":"Tomatoes","files":[{"name":"notes.md","language":null},{"name":"plan","language":"rust"}],"pictures":false,"size":12,"etag":"abc"}"#
        );
        assert_eq!(TextRecord::parse(&record.to_json()), Some(record.clone()));
        let next = NextText {
            record,
            page: PageForm {
                renderer: 7,
                pictures: true,
            },
            rewrite: true,
            read: NextRead::New,
        };
        assert!(
            next.to_json().ends_with(
                r#""etag":"abc"},"renderer":7,"pictures":true,"rewrite":true,"read":"new"}"#
            ),
            "{}",
            next.to_json()
        );
        assert_eq!(NextText::parse(&next.to_json()), Some(next.clone()));
        for (read, word) in [(NextRead::Unknown, "unknown"), (NextRead::Read, "read")] {
            let settled = NextText {
                read,
                ..next.clone()
            };
            let json = settled.to_json();
            assert!(
                json.ends_with(&format!(r#""rewrite":true,"read":"{word}"}}"#)),
                "{json}"
            );
            assert_eq!(NextText::parse(&json), Some(settled));
        }
        // As the first version with texts wrote it.
        let old = r#"{"record":{"title":"","files":[],"etag":"a"},"renderer":1,"rewrite":false}"#;
        let old = NextText::parse(old).unwrap();
        assert!(!old.record.pictures && !old.page.pictures);
        assert_eq!(old.record.size, None);
        assert_eq!(
            old.record.to_json(),
            r#"{"title":"","files":[],"pictures":false,"etag":"a"}"#
        );
        let once = TextRecord {
            once: Some(ReadId::from_bytes([0xab; 16])),
            ..record_of_nothing()
        };
        assert_eq!(
            once.to_json(),
            r#"{"title":"","files":[],"pictures":false,"size":0,"once":"abababababababababababababababab","etag":"e"}"#
        );
        assert_eq!(TextRecord::parse(&once.to_json()), Some(once.clone()));
        assert_eq!(
            TextRecord::parse(&once.to_json().replace("abab", "../a")),
            None
        );
        for wrong in ["", "{}", "[]", "null"] {
            assert_eq!(TextRecord::parse(wrong), None);
            assert_eq!(NextText::parse(wrong), None);
        }
        // Neither the title nor a name gets into a log.
        assert_eq!(
            format!("{next:?}"),
            "NextText { record: TextRecord(abc, 2 files), page: PageForm { renderer: 7, pictures: true }, rewrite: true, read: New }"
        );
    }
}
