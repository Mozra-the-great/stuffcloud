//! A text as its sender wrote it, checked.

use std::collections::BTreeSet;
use std::fmt;

use stuffcloud_core::field::{FieldError, FieldErrorCode, JsonPointer};
use stuffcloud_core::path::{SafeRelPath, folded};
use stuffcloud_core::smtp::is_unsafe_char;

use crate::language::Language;
use crate::limits::{MAX_FILE_BYTES, MAX_FILES, MAX_NAME_BYTES, MAX_TEXT_BYTES, MAX_TITLE_CHARS};

/// One file as it was sent.
#[derive(Clone, PartialEq, Eq)]
pub struct NewFile {
    /// Its name, without a folder.
    pub name: String,
    /// The id of its language. `None` takes the one that the name says ([`Language::of_file`]).
    pub language: Option<String>,
    /// Its content.
    pub content: String,
}

/// Without a word of what somebody wrote: it could get into a log.
impl fmt::Debug for NewFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NewFile({} bytes)", self.content.len())
    }
}

/// One file of a [`Text`].
#[derive(Clone, PartialEq, Eq)]
pub struct TextFile {
    name: SafeRelPath,
    raw: SafeRelPath,
    language: &'static Language,
    content: String,
}

/// See [`NewFile`].
impl fmt::Debug for TextFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TextFile({}, {} bytes)",
            self.language.id,
            self.content.len()
        )
    }
}

impl TextFile {
    /// Its name.
    #[must_use]
    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    /// Where its content lies in the site: `raw/<name>.txt`. The ending makes it `text/plain; charset=utf-8` in the table of
    /// `docs/security/hosting.md`, whatever the name says, and no two names lead to one path.
    #[must_use]
    pub const fn raw_path(&self) -> &SafeRelPath {
        &self.raw
    }

    /// The language that was chosen or found.
    #[must_use]
    pub const fn language(&self) -> &'static Language {
        self.language
    }

    /// Its content, exactly as it was sent.
    #[must_use]
    pub fn content(&self) -> &str {
        &self.content
    }
}

/// One or more files with a title. Everything in it is within the limits of [`crate::limits`].
#[derive(Clone, PartialEq, Eq)]
pub struct Text {
    title: String,
    files: Vec<TextFile>,
}

/// See [`NewFile`].
impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Text").field(&self.files).finish()
    }
}

/// How large a text may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextLimits {
    /// How many files it may have.
    pub files: usize,
    /// How many bytes each of them.
    pub file_bytes: usize,
    /// How many bytes all of them together.
    pub text_bytes: usize,
}

impl TextLimits {
    /// The largest text that can be shown.
    pub const LARGEST: Self = Self {
        files: MAX_FILES,
        file_bytes: MAX_FILE_BYTES,
        text_bytes: MAX_TEXT_BYTES,
    };
}

fn invalid(pointer: JsonPointer, detail: impl Into<String>) -> FieldError {
    FieldError::new(pointer, FieldErrorCode::InvalidValue, detail)
}

/// A name and the path of the raw file.
fn named(name: &str) -> Result<(SafeRelPath, SafeRelPath), String> {
    let parsed = SafeRelPath::parse(name).map_err(|error| error.to_string())?;
    if parsed.components().count() > 1 {
        return Err("a file of a text has a name without folders".to_owned());
    }
    if parsed.as_str().len() > MAX_NAME_BYTES {
        return Err(format!("the name is longer than {MAX_NAME_BYTES} bytes"));
    }
    let raw =
        SafeRelPath::parse(&format!("raw/{parsed}.txt")).map_err(|error| error.to_string())?;
    Ok((parsed, raw))
}

/// [`TextFile::raw_path`] of the file with this name; `None`: no file of a text can have it.
#[must_use]
pub fn raw_path_of(name: &str) -> Option<SafeRelPath> {
    named(name).ok().map(|(_name, raw)| raw)
}

impl Text {
    /// Checks a text that may be as large as a text can be.
    ///
    /// # Errors
    ///
    /// As [`Text::within`].
    pub fn new(title: &str, files: Vec<NewFile>) -> Result<Self, Vec<FieldError>> {
        Self::within(TextLimits::LARGEST, title, files)
    }

    /// Checks a text, which may be as large as `limits` say and never larger than [`TextLimits::LARGEST`].
    ///
    /// # Errors
    ///
    /// Every field that breaks a rule, with its place in a document `{"title", "files": [{"name", "language", "content"}]}`.
    pub fn within(
        limits: TextLimits,
        title: &str,
        files: Vec<NewFile>,
    ) -> Result<Self, Vec<FieldError>> {
        let most = TextLimits {
            files: limits.files.min(MAX_FILES),
            file_bytes: limits.file_bytes.min(MAX_FILE_BYTES),
            text_bytes: limits.text_bytes.min(MAX_TEXT_BYTES),
        };
        let mut errors = Vec::new();
        let title = title.trim();
        if title.chars().count() > MAX_TITLE_CHARS {
            errors.push(invalid(
                JsonPointer::root().key("title"),
                format!("the title is longer than {MAX_TITLE_CHARS} characters"),
            ));
        } else if title.chars().any(is_unsafe_char) {
            errors.push(invalid(
                JsonPointer::root().key("title"),
                "the title has a control or an invisible character",
            ));
        }
        let list = JsonPointer::root().key("files");
        if files.is_empty() {
            errors.push(invalid(list, "a text has at least one file"));
            return Err(errors);
        }
        if files.len() > most.files {
            errors.push(FieldError::new(
                list,
                FieldErrorCode::TooMany,
                format!("a text has at most {} files", most.files),
            ));
            return Err(errors);
        }
        let bytes = files
            .iter()
            .fold(0_usize, |sum, file| sum.saturating_add(file.content.len()));
        if bytes > most.text_bytes {
            errors.push(invalid(
                list.clone(),
                format!(
                    "the files have {bytes} bytes together, a text has at most {}",
                    most.text_bytes
                ),
            ));
        }
        let mut names = BTreeSet::new();
        let mut checked = Vec::with_capacity(files.len());
        for (index, file) in files.into_iter().enumerate() {
            let at = list.index(index);
            if file.content.len() > most.file_bytes {
                errors.push(invalid(
                    at.key("content"),
                    format!(
                        "the file has {} bytes, one has at most {}",
                        file.content.len(),
                        most.file_bytes
                    ),
                ));
            }
            let language = match file.language.as_deref() {
                None => Some(Language::of_file(&file.name, &file.content)),
                Some(id) => Language::of_id(id),
            };
            if language.is_none() {
                errors.push(invalid(at.key("language"), "there is no such language"));
            }
            match named(&file.name) {
                Err(detail) => errors.push(invalid(at.key("name"), detail)),
                Ok((name, _)) if !names.insert(folded(name.as_str())) => {
                    errors.push(FieldError::new(
                        at.key("name"),
                        FieldErrorCode::Duplicate,
                        "another file has this name, or one that some file systems take for it",
                    ));
                }
                Ok((name, raw)) => checked.extend(language.map(|language| TextFile {
                    name,
                    raw,
                    language,
                    content: file.content,
                })),
            }
        }
        if errors.is_empty() {
            Ok(Self {
                title: title.to_owned(),
                files: checked,
            })
        } else {
            Err(errors)
        }
    }

    /// The title as it was sent, without spaces around it. It can be empty.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The files, in the order of the sender. There is at least one.
    #[must_use]
    pub fn files(&self) -> &[TextFile] {
        &self.files
    }

    /// What the page is called: the title, or the name of the first file.
    #[must_use]
    pub fn heading(&self) -> &str {
        match self.files.first() {
            Some(file) if self.title.is_empty() => file.name(),
            _ => &self.title,
        }
    }
}
