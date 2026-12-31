//! What no site may have (H-11, #55, ADR 0084): the entries of the blocklist, and the check of a file against them.
//!
//! - An entry is the hash of a file, a pattern for the path of a file, or a text that a file contains. **Its key is the entry itself**
//!   ([`EntryKey`]), in one form only, so nothing is listed twice.
//! - **Every check is linear in what somebody uploads.** A pattern knows `*` and nothing else, and its parts are found from left to right
//!   without a step back; a text is searched for as it is. There are no regular expressions.
//! - Paths and texts are compared without the case of ASCII letters.
//! - This does no I/O: [`Scan`] takes the content of a file in pieces.

use std::collections::HashSet;
use std::fmt;

use memchr::memmem::{Finder, find};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::body::{Rule, Writable};
use crate::content_type::ContentRule;
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::hidden_char::is_hidden_char;
use crate::list_query::{
    DEFAULT_PAGE, ListQueryError, PAGE_RULE, Parameter, find as known, page, read,
};
use crate::path::SafeRelPath;

/// The SHA-256 of the content of a file.
pub type Digest = [u8; 32];

/// The longest pattern and the longest text, in bytes.
pub const MAX_PATTERN_BYTES: usize = 200;

/// The fewest bytes of a pattern besides its `*`.
pub const MIN_PATH_BYTES: usize = 4;

/// The fewest bytes of a text.
pub const MIN_TEXT_BYTES: usize = 8;

/// The most `*` in a pattern.
pub const MAX_STARS: usize = 8;

/// The longest reason, in characters.
pub const MAX_REASON_CHARS: usize = 1_000;

/// The most hashes of one site that its block puts on the list.
pub const MAX_DIGESTS_PER_SITE: usize = 200;

/// What an entry is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    /// The content of a file, by its hash.
    Sha256,
    /// The path of a file.
    Path,
    /// A text that a file contains.
    Text,
}

impl EntryKind {
    /// All of them.
    pub const ALL: [Self; 3] = [Self::Sha256, Self::Path, Self::Text];

    /// What the key of such an entry begins with, before the colon.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Path => "path",
            Self::Text => "text",
        }
    }

    /// The largest number of entries of this kind that an admin can allow ([`crate::blocklist_limits`]). Every publish reads all of them and
    /// compares each file with them.
    #[must_use]
    pub const fn bound(self) -> u32 {
        match self {
            Self::Sha256 => 100_000,
            Self::Path => 1_000,
            Self::Text => 200,
        }
    }
}

/// Why a text is no key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    /// It does not begin with a kind.
    Kind,
    /// It is no hash.
    Hash,
    /// It is the hash of an empty file, which every site may have.
    Empty,
    /// It is too short or too long.
    Length(EntryKind),
    /// It has upper case letters, which would list the same twice.
    Case,
    /// It has characters that do not show, or a space at an end.
    Characters,
    /// It has too many `*`, or two in a row.
    Stars,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Kind => f.write_str("an entry begins with sha256:, path: or text:"),
            Self::Hash => f.write_str("a hash has 64 characters, 0 to 9 and a to f in lower case"),
            Self::Empty => {
                f.write_str("this is the hash of an empty file, which every site may have")
            }
            Self::Length(kind) => {
                let least = if *kind == EntryKind::Path {
                    MIN_PATH_BYTES
                } else {
                    MIN_TEXT_BYTES
                };
                write!(
                    f,
                    "a {} has {least} to {MAX_PATTERN_BYTES} bytes, * not counted at the lower end",
                    kind.as_str()
                )
            }
            Self::Case => f.write_str("write it in lower case; it is compared without the case"),
            Self::Characters => f.write_str(
                "it has characters that do not show, or a space at its beginning or end",
            ),
            Self::Stars => write!(
                f,
                "a path has at most {MAX_STARS} times *, and never two in a row"
            ),
        }
    }
}

impl std::error::Error for KeyError {}

/// The key of an entry, which is the entry itself: `sha256:<hash>`, `path:<pattern>` or `text:<text>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EntryKey {
    /// A file with this content.
    Sha256(Digest),
    /// Files whose whole path is this pattern. `*` stands for any number of any characters, also for `/`.
    Path(String),
    /// Files that contain this.
    Text(String),
}

/// The hash of nothing.
const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

const fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte.wrapping_sub(b'0')),
        b'a'..=b'f' => Some(byte.wrapping_sub(b'a').wrapping_add(10)),
        _ => None,
    }
}

fn digest(text: &str) -> Option<Digest> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    let mut bytes = [0; 32];
    if !rest.is_empty() || pairs.len() != bytes.len() {
        return None;
    }
    for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
        *byte = nibble(*high)?.wrapping_shl(4).wrapping_add(nibble(*low)?);
    }
    Some(bytes)
}

/// What holds for a pattern and for a text.
fn check(text: &str, kind: EntryKind) -> Result<(), KeyError> {
    if text.trim() != text || text.chars().any(is_hidden_char) {
        return Err(KeyError::Characters);
    }
    if text.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return Err(KeyError::Case);
    }
    let (counted, least) = if kind == EntryKind::Path {
        (
            text.bytes().filter(|byte| *byte != b'*').count(),
            MIN_PATH_BYTES,
        )
    } else {
        (text.len(), MIN_TEXT_BYTES)
    };
    if counted < least || text.len() > MAX_PATTERN_BYTES {
        return Err(KeyError::Length(kind));
    }
    Ok(())
}

impl EntryKey {
    /// Reads a key.
    ///
    /// # Errors
    ///
    /// [`KeyError`].
    pub fn parse(key: &str) -> Result<Self, KeyError> {
        let (kind, rest) = key.split_once(':').ok_or(KeyError::Kind)?;
        match kind {
            "sha256" if rest == EMPTY => Err(KeyError::Empty),
            "sha256" => digest(rest).map(Self::Sha256).ok_or(KeyError::Hash),
            "path" => {
                check(rest, EntryKind::Path)?;
                if rest.contains("**") || rest.matches('*').count() > MAX_STARS {
                    return Err(KeyError::Stars);
                }
                Ok(Self::Path(rest.to_owned()))
            }
            "text" => {
                check(rest, EntryKind::Text)?;
                Ok(Self::Text(rest.to_owned()))
            }
            _ => Err(KeyError::Kind),
        }
    }

    /// What it is about.
    #[must_use]
    pub const fn kind(&self) -> EntryKind {
        match self {
            Self::Sha256(_) => EntryKind::Sha256,
            Self::Path(_) => EntryKind::Path,
            Self::Text(_) => EntryKind::Text,
        }
    }
}

impl fmt::Display for EntryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.kind().as_str())?;
        match self {
            Self::Sha256(digest) => digest.iter().try_for_each(|byte| write!(f, "{byte:02x}")),
            Self::Path(text) | Self::Text(text) => f.write_str(text),
        }
    }
}

/// What a moderator says of an entry (`PUT /api/v1/admin/blocklist/{entry}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct BlocklistEntry {
    /// Why, for the other moderators. Whoever publishes something that is blocked does not see it.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "The login form of a phishing kit.")
    )]
    pub reason: String,
    /// The id of the site whose block put it here. The end of that block takes it away again. `null`: a moderator did by hand.
    #[cfg_attr(feature = "openapi", schema(required, example = json!(null)))]
    pub site: Option<i64>,
}

/// The sentence about a text of a moderator that is too long, empty where it must not be, or has characters that do not show.
pub(crate) fn wrong_words(text: &str, most: usize, required: bool) -> Option<String> {
    if required && text.trim().is_empty() {
        Some("say why, for the other moderators".to_owned())
    } else if text.chars().count() > most {
        Some(format!("this has at most {most} characters"))
    } else if text.chars().any(|c| c != '\n' && is_hidden_char(c)) {
        Some("this has no characters that do not show".to_owned())
    } else {
        None
    }
}

/// [`wrong_words`] as the error of a field.
pub(crate) fn words(field: &str, text: &str, most: usize, required: bool) -> Vec<FieldError> {
    wrong_words(text, most, required)
        .map(|message| {
            FieldError::new(
                JsonPointer::root().key(field),
                FieldErrorCode::InvalidValue,
                message,
            )
        })
        .into_iter()
        .collect()
}

impl Writable for BlocklistEntry {
    const FIELDS: &'static [&'static str] = &["reason", "site"];
    const RULES: &'static [Rule<Self>] =
        &[|entry| words("reason", &entry.reason, MAX_REASON_CHARS, true)];
}

/// The query string of the list, by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlocklistQuery {
    /// Continue after the entry with this id, which need not be there any more.
    pub after: i64,
    /// Most of them to return, 1 to [`crate::list_query::MAX_PAGE`].
    pub limit: u16,
    /// Only entries of this kind.
    pub kind: Option<EntryKind>,
}

impl Default for BlocklistQuery {
    fn default() -> Self {
        Self {
            after: 0,
            limit: DEFAULT_PAGE,
            kind: None,
        }
    }
}

/// The parameters of the list; the command line takes the same as options.
pub const PARAMETERS: [Parameter; 3] = [
    Parameter::new("after", "the id a page continues after"),
    Parameter::new("kind", "sha256, path or text"),
    Parameter::new("limit", PAGE_RULE),
];

impl BlocklistQuery {
    /// Sets the parameter `name` to the decoded `value`, for the query string and for the options of the command line.
    ///
    /// # Errors
    ///
    /// [`ListQueryError::Unknown`] and [`ListQueryError::Invalid`].
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), ListQueryError> {
        let parameter = known(&PARAMETERS, name)?;
        let invalid = ListQueryError::Invalid(parameter);
        match parameter.name {
            "after" => self.after = crate::moderation::id(value).ok_or(invalid)?,
            "kind" => {
                let kind = EntryKind::ALL
                    .into_iter()
                    .find(|kind| kind.as_str() == value);
                self.kind = Some(kind.ok_or(invalid)?);
            }
            _ => self.limit = page(value).ok_or(invalid)?,
        }
        Ok(())
    }

    /// Parses the query string (`None`: the URL had no `?`).
    ///
    /// # Errors
    ///
    /// See [`ListQueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, ListQueryError> {
        let mut parsed = Self::default();
        read(query, &PARAMETERS, |name, value| parsed.set(name, value))?;
        Ok(parsed)
    }
}

/// Whether `text` is `pattern`, in which `*` stands for anything. The parts between are taken at their first place, which never has to be
/// taken back: a later one leaves less for the parts that follow.
fn matches(pattern: &str, text: &str) -> bool {
    let Some((first, rest)) = pattern.split_once('*') else {
        return pattern == text;
    };
    let (middle, last) = rest.rsplit_once('*').unwrap_or(("", rest));
    let Some(mut left) = text
        .strip_prefix(first)
        .and_then(|text| text.strip_suffix(last))
    else {
        return false;
    };
    for part in middle.split('*') {
        let Some(at) = find(left.as_bytes(), part.as_bytes()) else {
            return false;
        };
        left = left
            .get(at.saturating_add(part.len())..)
            .unwrap_or_default();
    }
    true
}

/// The entries, ready to compare files with.
#[derive(Debug, Clone, Default)]
pub struct Blocklist {
    digests: HashSet<Digest>,
    paths: Vec<String>,
    texts: Vec<Finder<'static>>,
    /// The longest text, in bytes.
    longest: usize,
}

impl Blocklist {
    /// With these entries.
    pub fn new(keys: impl IntoIterator<Item = EntryKey>) -> Self {
        let mut list = Self::default();
        for key in keys {
            match key {
                EntryKey::Sha256(digest) => {
                    let _new = list.digests.insert(digest);
                }
                EntryKey::Path(pattern) => list.paths.push(pattern),
                EntryKey::Text(text) => {
                    list.longest = list.longest.max(text.len());
                    list.texts.push(Finder::new(text.as_bytes()).into_owned());
                }
            }
        }
        list
    }

    /// Whether nothing is blocked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && !self.reads_files()
    }

    /// Whether the content of files matters.
    #[must_use]
    pub fn reads_files(&self) -> bool {
        !(self.digests.is_empty() && self.texts.is_empty())
    }

    /// Whether no file may have this path.
    #[must_use]
    pub fn blocks_path(&self, path: &SafeRelPath) -> bool {
        let path = path.as_ref().to_ascii_lowercase();
        self.paths.iter().any(|pattern| matches(pattern, &path))
    }

    /// Whether no file may have this content.
    #[must_use]
    pub fn blocks_digest(&self, digest: &Digest) -> bool {
        self.digests.contains(digest)
    }
}

/// Reads the content of one file.
#[derive(Debug)]
pub struct Scan<'a> {
    list: &'a Blocklist,
    hash: Sha256,
    /// The end of what was read, in lower case: a text can begin in it.
    end: Vec<u8>,
    found: bool,
}

impl<'a> Scan<'a> {
    /// Begins with a file. With an empty list it only computes the hash.
    #[must_use]
    pub fn new(list: &'a Blocklist) -> Self {
        Self {
            list,
            hash: Sha256::new(),
            end: Vec::new(),
            found: false,
        }
    }

    /// Takes the next piece.
    pub fn read(&mut self, piece: &[u8]) {
        self.hash.update(piece);
        if self.list.texts.is_empty() || self.found {
            return;
        }
        self.end.extend(piece.iter().map(u8::to_ascii_lowercase));
        self.found = self
            .list
            .texts
            .iter()
            .any(|text| text.find(&self.end).is_some());
        let keep = self.list.longest.saturating_sub(1);
        let _read = self.end.drain(..self.end.len().saturating_sub(keep));
    }

    /// Whether what was read so far contains a blocked text.
    #[must_use]
    pub const fn found_text(&self) -> bool {
        self.found
    }

    /// The hash of the file.
    #[must_use]
    pub fn finish(self) -> Digest {
        self.hash.finalize().into()
    }
}

/// Whether a file is what a site is about: a page, a document, an archive or a program. Styles, scripts, fonts, pictures and texts such as a licence are often the
/// same in sites that have nothing to do with each other.
fn is_its_own(path: &SafeRelPath) -> bool {
    let rule = ContentRule::of(path);
    !rule.extensions.is_empty()
        && [
            "text/html",
            "application/xhtml",
            "application/pdf",
            "application/zip",
            "application/gzip",
            "application/octet-stream",
        ]
        .iter()
        .any(|kind| rule.content_type.starts_with(kind))
}

/// The files of a blocked site whose hashes go on the list, at most [`MAX_DIGESTS_PER_SITE`], those closest to the front page first: its pages,
/// documents, archives and programs. When it has none, all its files. Of a text, whose page the app has written, the files that somebody
/// wrote. Never an empty file.
#[must_use]
pub fn files_to_block(files: Vec<(SafeRelPath, u64)>, is_text: bool) -> Vec<SafeRelPath> {
    let mut files: Vec<SafeRelPath> = files
        .into_iter()
        .filter(|(_path, size)| *size > 0)
        .map(|(path, _size)| path)
        .collect();
    let is_page = |path: &SafeRelPath| ContentRule::of(path).content_type.starts_with("text/html");
    if is_text {
        files.retain(|path| !is_page(path));
    } else if files.iter().any(is_its_own) {
        files.retain(is_its_own);
    }
    files.sort_by_cached_key(|path| (path.as_ref().matches('/').count(), path.as_ref().to_owned()));
    files.truncate(MAX_DIGESTS_PER_SITE);
    files
}

#[cfg(test)]
#[path = "blocklist_tests.rs"]
mod tests;
