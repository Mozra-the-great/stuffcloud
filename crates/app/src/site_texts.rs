//! Texts as sites (H-07, #51, ADR 0067): `GET` and `PUT /api/v1/sites/{domain}/{name}/text`, and the pages that the app writes again.
//!
//! - **One request is the whole version**: it checks the text, renders the page, stores it with the raw files and publishes that, through
//!   the same steps as every other version of a site. Until the last of them the site stays as it is, and a text that is refused leaves nothing.
//! - **The raw files are the text.** The database has only what they do not say, and the entity tag of the whole. A `GET` reads the files and
//!   compares; so does the pass that writes old pages again.
//! - **Rendering runs on the threads for blocking work**, a few at once, and whoever renders keeps that place until the page is stored: it can be
//!   eight times as large as its text.
//! - **What a client can keep in memory is bounded**: its body and its answer have places that others do not need for the store, and a client that is too
//!   slow with either is cut off. How many places there are, and how many a text takes, follows the sizes that the admin allows
//!   ([`crate::text_shares`]).
//! - **Whoever has the edit link of a text** (ADR 0069) reads and replaces its title and files at `/api/v1/edit-link/text`, by the same steps, with the
//!   rights and limits of the account of the site, and with places of its own. Pictures stay as the owner wants them, and no answer says
//!   anything about the site or the account that the text does not say.
//! - **Whoever has the key of a site without an account** (ADR 0085) reads and replaces its text at `/api/v1/anonymous-site/text`, by the same steps, with
//!   the limits and the pace of such sites. There is no edit link beside the key, no picture from elsewhere and no reading once.
//! - **A text that can be read once** (`once`, #53, ADR 0074) has its files in a directory with a random name, one for each version. What its owner reads here does not count.
//! - Titles, names and contents are in the answers to their owner, and in no log line and no metric.

use std::fmt;
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE, ETAG};
use axum::http::request::Parts;
use axum::http::{HeaderValue, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use hyper::body::Body as _;
use serde::de::{Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use stuffcloud_core::api_token::DAY_MS;
use stuffcloud_core::body::{MAX_FIELD_ERRORS, Writable};
use stuffcloud_core::etag::{Condition, EntityTag};
use stuffcloud_core::lean::parse_lean;
use stuffcloud_core::lifetime::Lifetime;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::read_once::{READ_ID_BYTES, ReadId};
use stuffcloud_core::scope::{Area, Level, Permission, Scopes};
use stuffcloud_core::settings::BYTES_PER_ENTRY;
use stuffcloud_core::site_request::TextQuery;
use stuffcloud_core::site_state::{Refusal, SiteState};
use stuffcloud_core::site_text::{PageForm, SavedText, TextFileRecord, TextRecord};
use stuffcloud_core::text_settings::TextSettings;
use stuffcloud_db::{
    Change, Database, NewText, Preconditions, Site, SiteHolder, SiteOwner, SiteStep, SiteUsage,
    TextStart, Whose, WriteContext, etag_for, moves_on,
};
use stuffcloud_storage::{DraftId, LimitKind, Limits, SiteKey, StorageBackend, StorageError, Tree};
use stuffcloud_text::limits::MAX_FILES;
use stuffcloud_text::{NewFile, Pictures, RENDERER, Text, TextLimits, raw_path_of};
use tokio::io::AsyncReadExt as _;
use utoipa::ToSchema;

use crate::account_archive::send_bytes;
use crate::account_data::body;
use crate::auth::{Authentication, EditCaller, edit_link_refused};
use crate::held_time::Holder;
use crate::hosting::{Hosting, PublishPlace, site_limits, storage_problem};
use crate::incoming::{Broken, Incoming};
use crate::middleware::within;
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::publisher::{Held, Publisher, SiteRef};
use crate::resource::{
    WriteChange, not_a_document, precondition_failed, preconditions, require_json, rfc3339,
    write_query,
};
use crate::site_files::to_the_end;
use crate::site_routes::SiteRoutes;
use crate::site_work::{BATCH, by_itself, carry_out, note_unreadable};
use crate::sites::{
    ReadState, SiteKeyPath, SiteWritten, UsageDocument, View, failed, read_of, stepped, written,
};
use crate::state::AppState;
use crate::text_reads::not_configured;
use crate::text_shares::{Room, Shares, body_bytes, size_of, stored_size, usual_settings};
use crate::token_api::{run, with_etag, write, write_context_with, written_response};

/// The text of a site, below `/api/v1`.
pub const SITE_TEXT_PATH: &str = "/sites/{domain}/{name}/text";

/// The text that an edit link opens, below `/api/v1`. It names no site, because the link says which it is.
pub const LINKED_TEXT_PATH: &str = "/edit-link/text";

/// The text of the site of a key, below `/api/v1`.
pub const ANONYMOUS_TEXT_PATH: &str = "/anonymous-site/text";

/// How often one looks whether another task is done with the site, and how long one waits in between: five seconds in all. Writing a page
/// again takes less.
const LOOKS: u32 = 100;
const BETWEEN_LOOKS: Duration = Duration::from_millis(50);

/// How often a text is read again that somebody replaced meanwhile.
const READS: u32 = 3;

/// How many pages one pass writes again.
const REWRITES: usize = 10;

/// How long after a failure the app tries to write a page again.
const RETRY_MS: i64 = DAY_MS;

/// After this time a rendering is taken for one that hangs, for each share of its text. The largest text takes less than a second.
const HANGS: Duration = Duration::from_secs(10);

/// The kind for the entity tag of a text.
const TEXT_KIND: &str = "site-text";

/// The page among the files of a text.
const PAGE: &str = "index.html";

/// One file of a text.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TextFileSpec {
    /// Its name, without a directory. It says the language when none is chosen.
    #[schema(example = "notes.md")]
    pub name: String,
    /// The id of its language, such as `rust`, `markdown` or `text`. `null` or absent: the name says it.
    #[serde(default)]
    #[schema(example = "markdown")]
    pub language: Option<String>,
    /// Its content.
    #[schema(example = "# Tomatoes")]
    pub content: String,
}

/// `PUT /api/v1/sites/{domain}/{name}/text`: the whole text.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TextSpec {
    /// The title of the page, 200 characters at most. Empty: the name of the first file.
    #[schema(example = "Tomatoes in May")]
    pub title: String,
    /// The files, in the order of the page. How many and how large they can be says the admin (`texts` in `GET /api/v1/hosting`): by default
    /// 50, each 1 000 000 bytes at most and 2 000 000 together. That does not count for files that are stored already.
    #[serde(deserialize_with = "few_files")]
    pub files: Vec<TextFileSpec>,
    /// Whether the page shows the pictures that Markdown names with an `https:` address, 500 at most and a link to each one
    /// after them. `false`: there is a link to each. **A picture is
    /// loaded from the server that it is on, and that server learns the network address of everybody who reads the page**, but neither
    /// the address of the page nor anything in it. When the admin allows no pictures, the choice is kept and the page has links
    /// (`meta.pictures_shown`).
    pub pictures: bool,
    /// `true`: **the text can be read once.** The site shows a page that asks first; the text is there for the first visitor who agrees, and gone for good after that.
    /// Whoever only looks at the address, as a program does that makes a preview, reads nothing. There are no raw files to load, the text has no edit link, and one that
    /// it has ends. With a password visitors give that first. Its owner can read it here without using it up.
    #[serde(default)]
    pub once: bool,
}

/// Reads the list of the files, and of those that are too many only one: enough to say so.
fn few_files<'de, D: Deserializer<'de>>(reader: D) -> Result<Vec<TextFileSpec>, D::Error> {
    struct Files;

    impl<'de> Visitor<'de> for Files {
        type Value = Vec<TextFileSpec>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a sequence")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Self::Value, A::Error> {
            let mut files = Vec::new();
            while files.len() <= MAX_FILES {
                let Some(file) = list.next_element()? else {
                    return Ok(files);
                };
                files.push(file);
            }
            while list.next_element::<IgnoredAny>()?.is_some() {}
            Ok(files)
        }
    }

    reader.deserialize_seq(Files)
}

/// Reads a text out of a body, in memory of about the length of the body.
///
/// # Errors
///
/// 400 for bytes that are not JSON, 422 with every invalid field otherwise.
pub fn parse_text(bytes: &[u8]) -> Result<TextSpec, Problem> {
    parse_lean(bytes).map_err(not_a_document)
}

// The rules are those of `stuffcloud_text::Text::new`, which takes the content over instead of copying it.
impl Writable for TextSpec {
    const FIELDS: &'static [&'static str] = &["title", "files", "pictures", "once"];
}

/// `PUT /api/v1/edit-link/text` and `PUT /api/v1/anonymous-site/text`: what whoever has the edit link of a text, or the key of a site without an
/// account, can change of it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkedTextSpec {
    /// The title of the page, 200 characters at most. Empty: the name of the first file.
    #[schema(example = "Tomatoes in May")]
    pub title: String,
    /// The files, in the order of the page, with the limits that every text on this server has.
    #[serde(deserialize_with = "few_files")]
    pub files: Vec<TextFileSpec>,
}

impl Writable for LinkedTextSpec {
    const FIELDS: &'static [&'static str] = &["title", "files"];
}

/// The read-only facts of a text for whoever has its edit link or the key of its site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LinkedTextMeta {
    /// Where its page is.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// The entity tag of the text, as in the `ETag` header. A `PUT` with an edit link has to send it as `If-Match`.
    pub etag: String,
    /// Whether the page shows the pictures that Markdown names. Each is loaded from the server that it is on, which learns the network address of
    /// every reader. Only the owner of the text switches that; without an account it is never so.
    pub pictures_shown: bool,
}

/// A text as `GET /api/v1/edit-link/text` and `GET /api/v1/anonymous-site/text` return it: the writable shape plus `meta`.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LinkedTextDocument {
    /// What can be changed.
    #[serde(flatten)]
    pub text: LinkedTextSpec,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: LinkedTextMeta,
}

impl From<TextDocument> for LinkedTextDocument {
    fn from(document: TextDocument) -> Self {
        let TextDocument { text, meta } = document;
        Self {
            text: LinkedTextSpec {
                title: text.title,
                files: text.files,
            },
            meta: LinkedTextMeta {
                address: meta.address,
                etag: meta.etag,
                pictures_shown: meta.pictures_shown,
            },
        }
    }
}

/// The answer to a `PUT` with an edit link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LinkedTextWritten {
    /// `updated`, or `unchanged` when the site showed this very text already.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// The entity tag of the text after it, as in the `ETag` header.
    pub etag: String,
}

/// Who is at a text, and at which.
#[derive(Debug, Clone)]
enum Editor {
    /// The account that the site belongs to, or whoever has the key of one without an account.
    Site(Publisher),
    /// Whoever has the edit link, with what a link can use of the rights of the owner.
    Link(EditCaller, Scopes),
}

impl Editor {
    fn link(link: EditCaller) -> Self {
        let scopes = Scopes::of([Permission::new(Area::Sites, Level::Write)]);
        Self::Link(link, scopes)
    }

    /// Whether what the caller has read is the text that is there, for whoever has a link: such a request is to cost next to nothing when it is
    /// not. The transaction that writes looks again, and only that one counts.
    fn up_to_date(
        &self,
        before: Option<&TextRecord>,
        wanted: &Preconditions,
    ) -> Result<(), Problem> {
        let tag = before.and_then(|text| EntityTag::strong(&text.etag).ok());
        match self {
            // The site became one with files while this waited, and the link went with the text.
            Self::Link(..) if before.is_none() => Err(self.unknown()),
            Self::Link(..) if !wanted.allow(tag.as_ref()) => Err(precondition_failed()),
            _ => Ok(()),
        }
    }

    /// Whose places it takes.
    const fn holder(&self) -> Holder {
        match self {
            Self::Site(publisher) => publisher.times(),
            Self::Link(link, _scopes) => Holder::Links(link.owner_id),
        }
    }

    /// Whose right to host there counts.
    fn owner(&self) -> SiteHolder<'_> {
        match self {
            Self::Site(publisher) => publisher.holder(),
            // Not a session: a service account has none, and its texts can have a link too.
            Self::Link(link, scopes) => SiteHolder::Account(SiteOwner::Token {
                user_id: link.owner_id,
                scopes,
            }),
        }
    }

    const fn whose(&self) -> Whose {
        match self {
            Self::Site(publisher) => publisher.whose(),
            Self::Link(link, _scopes) => Whose::Account(link.owner_id),
        }
    }

    /// A place for the store.
    fn begin_call(&self, hosting: &Hosting) -> Result<Held, Problem> {
        match self {
            Self::Site(publisher) => publisher.begin_call(hosting),
            Self::Link(..) => Ok(Held::Account {
                _place: hosting.begin_call(self.holder())?,
            }),
        }
    }

    /// Counted and never refused: a text can always be changed. Whoever has a link must not make the account wait (ADR 0057).
    fn count_entries(&self, state: &AppState, usage: &SiteUsage) {
        if let Self::Site(publisher) = self {
            publisher.count_entries(state, usage.files.saturating_add(usage.folders));
        }
    }

    /// The site after a step, or why there was none.
    fn stepped(&self, step: SiteStep) -> Result<(Change, Site), Problem> {
        match self {
            Self::Site(publisher) => publisher.stepped(step),
            Self::Link(..) => stepped(step, edit_link_refused),
        }
    }

    /// The answer when there is no room for it; nobody shows one to whoever has a link ([`for_link`]).
    fn no_room(&self, most: u64, used: u64, needed: u64) -> Problem {
        let (sites, advice) = match self {
            Self::Site(publisher) => (publisher.all_sites(), publisher.how_to_make_room()),
            Self::Link(..) => ("all sites of the owner", "Only the owner can make room"),
        };
        Problem::with_detail(
            ProblemKind::LimitReached,
            format!(
                "{sites} can take {most} bytes together, with the versions that are not published yet. They take {used}, and this text needs {needed}: its files, its page, and {BYTES_PER_ENTRY} bytes for each of them and for their directory. The text that is online counts until the new one replaces it. {advice}"
            ),
        )
    }

    /// The answer when the site is not there, or not for this caller.
    fn unknown(&self) -> Problem {
        match self {
            Self::Site(publisher) => publisher.unknown(),
            Self::Link(..) => edit_link_refused(),
        }
    }

    /// The site as it is at `now`, when a link has to open it still.
    fn find(&self, db: &Database, now: i64) -> Result<Site, Problem> {
        match self {
            Self::Site(publisher) => publisher.find(db),
            Self::Link(link, _scopes) => {
                let open = db.find_edit_link(&link.token_hash, now).map_err(failed)?;
                let id = open.ok_or_else(|| self.unknown())?.site;
                db.site_by_id(id, self.whose())
                    .map_err(failed)?
                    .ok_or_else(|| self.unknown())
            }
        }
    }

    /// The text out of a body. Whoever has a link does not say whether there are pictures, so it stays as `before` has it. Whoever has a key
    /// cannot either, so a text without an account never has any: the server that a picture is on would learn who reads it.
    fn parse(&self, body: &[u8], before: Option<&TextRecord>) -> Result<TextSpec, Problem> {
        match self {
            Self::Site(Publisher::Account(..)) => parse_text(body),
            Self::Site(Publisher::Key(_)) | Self::Link(..) => {
                let text: LinkedTextSpec = parse_lean(body).map_err(not_a_document)?;
                Ok(TextSpec {
                    title: text.title,
                    files: text.files,
                    pictures: before.is_some_and(|before| before.pictures),
                    // Such a text has no link, and no text without an account is one.
                    once: false,
                })
            }
        }
    }
}

/// What whoever has an edit link is told instead of `problem`: nothing of the account, its other sites or what it may do.
fn for_link(problem: Problem) -> Problem {
    let ask = |kind, reason: &str| {
        Problem::with_detail(
            kind,
            format!("{reason}. Whoever gave you the edit link can change that"),
        )
    };
    match problem.kind() {
        ProblemKind::LimitReached => ask(
            ProblemKind::LimitReached,
            "the site of the text has no room for this much",
        ),
        ProblemKind::Forbidden => ask(
            ProblemKind::Forbidden,
            "the text cannot be changed at the moment",
        ),
        // The account was disabled, or the site deleted, while the request ran.
        ProblemKind::InvalidCredentials | ProblemKind::NotFound => edit_link_refused(),
        _ => problem,
    }
}

/// The read-only facts of a text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TextMeta {
    /// Where its page is.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// Where each file is as it was sent, below the address and in the order of `files`. It is served as
    /// `text/plain; charset=utf-8`, whatever its name says. Empty for a text that can be read once.
    #[schema(example = json!(["raw/notes.md.txt"]))]
    pub raw: Vec<String>,
    /// The entity tag of the text, as in the `ETag` header.
    pub etag: String,
    /// Whether the page shows its pictures now. Not when the admin allows none, and for a moment after a change of that also while the
    /// page is still to be written again.
    pub pictures_shown: bool,
    /// When the server tried in vain to write the page again after an update (RFC 3339, UTC); for a moment also while it tries. Absent: nothing
    /// failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rewrite_failed_at: Option<String>,
    /// When somebody read it (RFC 3339, UTC), if it could be read once; the title and the files are gone since then. Nobody is told who. Absent: nobody has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_at: Option<String>,
    /// How it stands with the reading, for a text that can be read once. Absent for one that everybody can read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_state: Option<ReadState>,
}

/// A text as `GET` returns it: the writable shape plus `meta`.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TextDocument {
    /// What its owner wrote.
    #[serde(flatten)]
    pub text: TextSpec,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: TextMeta,
}

/// A text that can be stored.
struct Rendered {
    text: Text,
    page: String,
    form: PageForm,
    record: TextRecord,
    usage: SiteUsage,
}

pub(crate) fn length(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

/// What the entity tag of a text is made from. Without pictures it is what it was before there was a choice, because the raw files
/// of every text are compared with its tag.
#[derive(Serialize)]
struct Tagged<'a> {
    title: &'a str,
    files: &'a [TextFileSpec],
    #[serde(skip_serializing_if = "Option::is_none")]
    pictures: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    once: Option<bool>,
}

/// The entity tag of a text of the site `site`; `pictures` and `once`: whether it shows pictures, and can be read once.
fn tag(site: i64, title: &str, files: &[TextFileSpec], (pictures, once): (bool, bool)) -> String {
    let tagged = Tagged {
        title,
        files,
        pictures: pictures.then_some(true),
        once: once.then_some(true),
    };
    // Nothing of it can fail to become JSON. Should it, no text would be the one of an empty document.
    let document = serde_json::to_string(&tagged).unwrap_or_default();
    etag_for(TEXT_KIND, &site.to_string(), &document)
}

/// What the admin allows, for a text that somebody sends.
struct Allowed {
    settings: TextSettings,
    /// The text that the site has.
    before: Option<TextRecord>,
}

impl Allowed {
    /// How large the text may be. Files that the site has already may stay whatever the admin says now, so that somebody can still correct
    /// the title of such a text, or switch its pictures off.
    fn limits(&self, site: i64, files: &[TextFileSpec]) -> TextLimits {
        let bytes = |bytes: u64| usize::try_from(bytes).unwrap_or(usize::MAX);
        let limits = TextLimits {
            files: usize::try_from(self.settings.max_files).unwrap_or(usize::MAX),
            file_bytes: bytes(self.settings.file_bytes()),
            text_bytes: bytes(self.settings.text_bytes()),
        };
        let is_there = limits != TextLimits::LARGEST
            && self.before.as_ref().is_some_and(|before| {
                let kind = (before.pictures, before.once.is_some());
                tag(site, &before.title, files, kind) == before.etag
            });
        if is_there {
            TextLimits::LARGEST
        } else {
            limits
        }
    }
}

/// A version that nobody can guess, and that no text had before.
fn new_read_id() -> Result<ReadId, Problem> {
    let mut bytes = [0; READ_ID_BYTES];
    getrandom::fill(&mut bytes).map_err(|error| Problem::internal(&error))?;
    Ok(ReadId::from_bytes(bytes))
}

/// Checks a text and renders its page. `spec.once` belongs to `once`, which says which version it is.
fn render(
    site: i64,
    mut spec: TextSpec,
    once: Option<ReadId>,
    limits: TextLimits,
    pictures_allowed: bool,
) -> Result<Rendered, Problem> {
    // As the page has it, so a `GET` shows what was stored.
    spec.title = spec.title.trim().to_owned();
    let form = PageForm {
        renderer: RENDERER,
        pictures: spec.pictures && pictures_allowed,
    };
    let raw = spec.files.iter().fold(0, |sum: u64, file| {
        sum.saturating_add(length(file.content.len()))
    });
    let record = TextRecord {
        title: spec.title.clone(),
        files: spec
            .files
            .iter()
            .map(|file| TextFileRecord {
                name: file.name.clone(),
                language: file.language.clone(),
            })
            .collect(),
        pictures: spec.pictures,
        size: Some(size_of(spec.files.iter().map(|file| file.content.as_str()))),
        once,
        etag: tag(
            site,
            &spec.title,
            &spec.files,
            (spec.pictures, once.is_some()),
        ),
    };
    let files = spec
        .files
        .into_iter()
        .map(|file| NewFile {
            name: file.name,
            language: file.language,
            content: file.content,
        })
        .collect();
    let text = Text::within(limits, &spec.title, files).map_err(|mut errors| {
        errors.truncate(MAX_FIELD_ERRORS);
        Problem::validation(errors)
    })?;
    let page = text.page(if form.pictures {
        Pictures::Shown
    } else {
        Pictures::AsLinks
    });
    let usage = SiteUsage {
        bytes: raw.saturating_add(length(page.len())),
        files: length(text.files().len()).saturating_add(1),
        // That of the raw files, and that of the version.
        folders: if once.is_some() { 2 } else { 1 },
    };
    Ok(Rendered {
        text,
        page,
        form,
        record,
        usage,
    })
}

/// Works on a thread for blocking work.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Problem::internal(&error))?
}

/// Waits for a rendering. Nobody can stop a thread, so one that hangs keeps its place until the app starts again; the operator has to know.
async fn watched<T>(site: i64, hangs: Duration, work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    if let Ok(done) = tokio::time::timeout(hangs, &mut work).await {
        return done;
    }
    tracing::error!(target: "stuffcloud::hosting", site, seconds = hangs.as_secs(), "the page of a text takes far too long; when more of them hang, no text can be stored until the app starts again");
    work.await
}

/// Reads the body of a request with a text, `most` bytes at most.
async fn receive(body: Body, most: u64, hosting: &Hosting) -> Result<Vec<u8>, Problem> {
    let slow = |detail| Problem::with_detail(ProblemKind::Timeout, detail);
    let mut incoming = Incoming::up_to(body, most, hosting.upload_limits());
    let mut bytes = Vec::new();
    match incoming.read_to_end(&mut bytes).await {
        Ok(_length) => Ok(bytes),
        Err(_broken) => Err(match incoming.broken() {
            Some(Broken::TooLong) => Problem::with_detail(
                ProblemKind::PayloadTooLarge,
                format!("the body is larger than {most} bytes"),
            ),
            Some(Broken::Stalled) => slow("nothing of the text arrived for a while"),
            Some(Broken::TooSlow | Broken::Crawling) => slow("the text came too slowly"),
            Some(Broken::Cut) | None => {
                Problem::with_detail(ProblemKind::BadRequest, "the text did not arrive whole")
            }
        }),
    }
}

/// The site for this task alone, so that two versions of it are not made at once.
pub(crate) async fn alone(hosting: &Arc<Hosting>, site: i64) -> Result<PublishPlace, Problem> {
    for _look in 0..LOOKS {
        if let Some(place) = hosting.begin_publish(site) {
            return Ok(place);
        }
        tokio::time::sleep(BETWEEN_LOOKS).await;
    }
    Err(Problem::with_detail(
        ProblemKind::Conflict,
        Refusal::Publishing.to_string(),
    ))
}

pub(crate) fn new_draft() -> Result<DraftId, Problem> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|error| Problem::internal(&error))?;
    Ok(DraftId::from_bytes(bytes))
}

/// Where a file of a text is that everybody has at `path`. One that can be read once has all of them in the directory of its version, which no
/// visitor gets to: the web server opens the page there only when `edge` says so.
fn placed(path: &SafeRelPath, once: Option<ReadId>) -> Result<SafeRelPath, StorageError> {
    let Some(id) = once else {
        return Ok(path.clone());
    };
    SafeRelPath::parse(&format!("{}/{}", id.name(), path.as_str())).map_err(|error| {
        StorageError::Io {
            action: "placing a file of a text",
            source: std::io::Error::other(error.to_string()),
        }
    })
}

/// Makes the draft and puts all files of a text into it.
async fn fill(
    files: &dyn StorageBackend,
    draft: &DraftId,
    rendered: &Rendered,
    limits: Limits,
) -> Result<(), StorageError> {
    files.create(draft).await?;
    let once = rendered.record.once;
    for file in rendered.text.files() {
        let mut content = file.content().as_bytes();
        let path = placed(file.raw_path(), once)?;
        let _stored = files.put(draft, &path, limits, &mut content).await?;
    }
    if let Ok(path) = SafeRelPath::parse(PAGE) {
        let path = placed(&path, once)?;
        let mut page = rendered.page.as_bytes();
        let _stored = files.put(draft, &path, limits, &mut page).await?;
    }
    Ok(())
}

/// Takes a version away that did not come to its publish. One that is being published stays: the store keeper finishes it.
pub(crate) async fn abandon(
    state: &AppState,
    files: &dyn StorageBackend,
    site: i64,
    draft: &DraftId,
) {
    let (version, now) = (draft.as_str().to_owned(), state.now_millis());
    let step = state
        .db(move |db| db.drop_version(site, &version, Whose::Everybody, &by_itself(now)))
        .await;
    match step {
        Ok(SiteStep::Done(..)) => state.hosting().wake(),
        // The site was deleted, or somebody dropped the version, maybe before its draft was made.
        Ok(SiteStep::NotFound | SiteStep::Refused(Refusal::NoVersion)) => {
            if let Err(error) = files.discard(draft).await {
                state.hosting().note_failure("dropping a text", &error);
            }
        }
        _ => {}
    }
}

/// A text that somebody sends.
struct Wanted {
    parts: Parts,
    editor: Editor,
    preconditions: Preconditions,
    lifetime: Option<Lifetime>,
    replaces_files: bool,
    ctx: WriteContext,
}

/// The answer to a `PUT` of a text by the owner of its site.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TextWritten {
    /// The site after it.
    #[serde(flatten)]
    pub site: SiteWritten,
    /// With `replace_files=true`: what the files of the site used that the text takes the place of. They are gone (or would be, in a dry run). Absent:
    /// the site had none of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaced_files: Option<UsageDocument>,
    /// Whether the edit link of the text ended with this (or would, in a dry run), because the text can be read once now.
    pub edit_link_ended: bool,
}

/// The first of the limits of a site that `usage` exceeds.
pub(crate) fn exceeded(usage: &SiteUsage, limits: &Limits) -> Option<LimitKind> {
    [
        (LimitKind::Bytes, usage.bytes, limits.bytes),
        (LimitKind::Files, usage.files, limits.files),
        (LimitKind::Folders, usage.folders, limits.folders),
    ]
    .into_iter()
    .find(|(_kind, used, most)| used > most)
    .map(|(kind, _used, _most)| kind)
}

/// What the admin allows now, and what the site has.
async fn allowed(state: &AppState, site: i64, whose: Whose) -> Result<Allowed, Problem> {
    run(state, move |db| {
        let before = db.site_by_id(site, whose).map_err(failed)?;
        Ok(Allowed {
            settings: db.text_settings().map_err(failed)?,
            before: before.and_then(|site| Some(site.text?.record)),
        })
    })
    .await
}

/// Reads the text out of a body, checks it by what is `allowed`, and renders its page.
async fn checked(
    site: i64,
    (editor, body): (Editor, Vec<u8>),
    allowed: Allowed,
    shares: Shares,
) -> Result<Rendered, Problem> {
    let work = blocking(move || {
        let spec = editor.parse(&body, allowed.before.as_ref())?;
        let limits = allowed.limits(site, &spec.files);
        let once = spec.once.then(new_read_id).transpose()?;
        render(site, spec, once, limits, allowed.settings.pictures)
    });
    watched(site, HANGS.saturating_mul(shares.times()), work).await
}

/// Refuses a text that can be read once on an instance where nobody could read it.
fn readable(state: &AppState, rendered: Rendered) -> Result<Rendered, Problem> {
    if rendered.record.once.is_some() && !state.site_routes().can_read_once() {
        return Err(not_configured());
    }
    Ok(rendered)
}

/// The site before its text is replaced. Somebody may have read that a moment ago: once it is gone, nobody could tell its owner.
fn replaced(
    db: &Database,
    routes: &SiteRoutes,
    editor: &Editor,
    site: i64,
) -> Result<Site, Problem> {
    routes.take_reads(db);
    db.site_by_id(site, editor.whose())
        .map_err(failed)?
        .ok_or_else(|| editor.unknown())
}

/// The whole of a `PUT`, in the task that goes on when the request goes away. With the entity tag of the text after it.
async fn replace(
    state: AppState,
    site: i64,
    wanted: Wanted,
    body: Vec<u8>,
) -> Result<(TextWritten, String), Problem> {
    let hosting = Arc::clone(state.hosting());
    let files = hosting.files()?;
    let _alone = if wanted.ctx.dry_run {
        None
    } else {
        Some(alone(&hosting, site).await?)
    };
    // The room and the check are about the same settings, so no text is larger than what is reserved for it. The setting may have changed since the
    // body began. How large the text is nobody knows before it is read, but no larger than its body.
    let allowed = allowed(&state, site, wanted.editor.whose()).await?;
    // Somebody else may have been first while this one waited.
    wanted
        .editor
        .up_to_date(allowed.before.as_ref(), &wanted.preconditions)?;
    let room = Room::of(&allowed.settings, allowed.before.as_ref());
    let shares = Shares::of_text(length(body.len())).min(room.largest());
    let _rendering = hosting.begin_rendering(room, shares).await?;
    let rendered = checked(site, (wanted.editor.clone(), body), allowed, shares).await?;
    let rendered = Arc::new(readable(&state, rendered)?);
    let etag = format!("\"{}\"", rendered.record.etag);
    let (editor, lifetime, ctx) = (wanted.editor, wanted.lifetime, wanted.ctx);
    let draft = new_draft()?;
    let (before, start, limits) = {
        let (editor, ctx) = (editor.clone(), ctx.clone());
        let (rendered, version) = (Arc::clone(&rendered), draft.as_str().to_owned());
        let (preconditions, routes) = (wanted.preconditions, Arc::clone(state.site_routes()));
        write(&state, &wanted.parts, move |db| {
            let before = replaced(db, &routes, &editor, site)?;
            let limits = site_limits(&db.quotas_for(editor.owner().user_id()).map_err(failed)?);
            if let Some(kind) = exceeded(&rendered.usage, &limits) {
                return Err(storage_problem(&StorageError::Limit(kind), &limits));
            }
            let new = NewText {
                site,
                preconditions: &preconditions,
                draft: &version,
                record: &rendered.record,
                page: rendered.form,
                usage: rendered.usage,
                lifetime,
                replaces_files: wanted.replaces_files,
            };
            let start = db.start_text(&new, editor.owner(), &ctx).map_err(failed)?;
            Ok((before, start, limits))
        })
        .await?
    };
    let answer = |change: Change, after: &Site| {
        Ok::<_, Problem>(TextWritten {
            site: written(change.into(), Some(&before), Some(after), View::Own, &ctx)?,
            replaced_files: (before.text.is_none() && before.state != SiteState::Draft)
                .then(|| before.usage.into()),
            edit_link_ended: before.edit_link_at.is_some() && after.edit_link_at.is_none(),
        })
    };
    let change = match start {
        TextStart::Unchanged(site) => return Ok((answer(Change::Unchanged, &site)?, etag)),
        TextStart::Started(change, site) if ctx.dry_run => {
            return Ok((answer(change, &site)?, etag));
        }
        TextStart::Started(change, _site) => change,
        TextStart::Stopped(step) => {
            let (change, site) = editor.stepped(step)?;
            return Ok((answer(change, &site)?, etag));
        }
        TextStart::StorageFull { most, used } => {
            return Err(editor.no_room(most, used, rendered.usage.storage()));
        }
    };
    let publish = async {
        let _room = hosting.begin_room(rendered.usage).await?;
        editor.count_entries(&state, &rendered.usage);
        fill(files, &draft, &rendered, limits)
            .await
            .map_err(|error| {
                hosting.note_failure("storing a text", &error);
                storage_problem(&error, &limits)
            })?;
        let (version, by, who) = (draft.as_str().to_owned(), ctx.clone(), editor.clone());
        let step = write(&state, &wanted.parts, move |db| {
            db.begin_text(site, &version, lifetime, who.owner(), &by)
                .map_err(failed)
        })
        .await?;
        let (_change, begun) = editor.stepped(step)?;
        let step = carry_out(&state, files, &begun, draft.as_str()).await?;
        editor.stepped(step)
    };
    match publish.await {
        Ok((_change, site)) => Ok((answer(change, &site)?, etag)),
        Err(problem) => {
            abandon(&state, files, site, &draft).await;
            Err(problem)
        }
    }
}

/// The site, and how much memory there is for texts now, with room for the one that it has.
async fn found(state: &AppState, editor: &Editor) -> Result<(Site, Room), Problem> {
    let (editor, now) = (editor.clone(), state.now_millis());
    let routes = Arc::clone(state.site_routes());
    run(state, move |db| {
        // Somebody may have read it a moment ago.
        routes.take_reads(db);
        let site = editor.find(db, now)?;
        let room = Room::read(db, &site).map_err(failed)?;
        Ok((site, room))
    })
    .await
}

/// Receives a text and lets the site have it. With its entity tag after it.
async fn put_inner(
    state: &AppState,
    wanted: Wanted,
    body: Body,
) -> Result<(TextWritten, String), Problem> {
    let hosting = state.hosting();
    let _files = hosting.files()?;
    let editor = wanted.editor.clone();
    let holder = editor.holder();
    let (site, room) = found(state, &wanted.editor).await?;
    let before = site.text.as_ref().map(|text| &text.record);
    wanted.editor.up_to_date(before, &wanted.preconditions)?;
    let most = body_bytes(room.bytes());
    // Whoever does not say how much comes gets a place for the most.
    let shares = Shares::of_body(
        body.size_hint()
            .exact()
            .map_or(most, |bytes| bytes.min(most)),
    );
    let body_place = hosting.begin_text_body(holder, room, shares)?;
    // A larger body has more time, so a line that is fast enough for the usual one is fast enough for this one too.
    let limit = state.limits().request_timeout;
    let work = async {
        // It ends with the body, also when that does not arrive.
        let sending = hosting.begin_sending(holder, room, shares);
        let body = receive(body, most, hosting).await?;
        drop(sending);
        // Only now: whoever sends slowly keeps nobody from the store.
        let place = editor.begin_call(hosting)?;
        let state = state.clone();
        to_the_end(async move {
            let _places = (place, body_place);
            replace(state, site.id, wanted, body).await
        })
        .await
    };
    within(limit.saturating_mul(shares.times()), work).await?
}

async fn put_own(
    state: &AppState,
    site: SiteRef,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let publisher = site.publisher(&parts)?;
    publisher.admit_write(state)?;
    let query = parts.uri.query();
    let query = match publisher {
        Publisher::Account(..) => TextQuery::parse(query),
        Publisher::Key(_) => TextQuery::parse_anonymous(query),
    };
    let query =
        query.map_err(|error| Problem::with_detail(ProblemKind::BadRequest, error.to_string()))?;
    let ctx = write_context_with(state, &parts, query.dry_run)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    let wanted = Wanted {
        parts,
        editor: Editor::Site(publisher),
        preconditions,
        lifetime: query.lifetime,
        replaces_files: query.replace_files,
        ctx,
    };
    let (written, etag) = put_inner(state, wanted, body).await?;
    Ok(written_response(
        written.site.result,
        written.site.dry_run,
        Some(etag),
        written,
    ))
}

/// The link of a request. The guard lets only requests with one in.
fn link_of(parts: &Parts) -> Result<EditCaller, Problem> {
    match Authentication::of(parts) {
        Authentication::EditLink(link) => Ok(link),
        _ => Err(edit_link_refused()),
    }
}

async fn put_linked(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let link = link_of(&parts)?;
    state
        .hosting()
        .admit_link_write(link.owner_id, state.now_millis())?;
    let ctx = write_context_with(state, &parts, write_query(&parts)?.dry_run)?;
    let preconditions = preconditions(&parts.headers)?;
    // Several people may be at the text, and nobody asked the owner.
    if !matches!(preconditions.if_match, Some(Condition::Tags(_))) {
        return Err(Problem::with_detail(
            ProblemKind::PreconditionRequired,
            "send the etag of the text that you have changed as If-Match, so that nobody undoes the change of somebody else without knowing",
        ));
    }
    require_json(&parts.headers)?;
    let wanted = Wanted {
        parts,
        editor: Editor::link(link),
        preconditions,
        lifetime: None,
        replaces_files: false,
        ctx,
    };
    let (written, etag) = put_inner(state, wanted, body).await?;
    let written = LinkedTextWritten {
        result: written.site.result,
        dry_run: written.site.dry_run,
        etag,
    };
    Ok(with_etag(StatusCode::OK, &written, &written.etag))
}

/// `PUT /api/v1/sites/{domain}/{name}/text`.
#[utoipa::path(
    put,
    path = "/api/v1/sites/{domain}/{name}/text",
    tag = "sites",
    operation_id = "putSiteText",
    params(
        SiteKeyPath,
        ("lifetime" = Option<String>, Query, description = "The end of the site from now on: `1h`, `1d`, `7d`, `30d`, `permanent`, or a time (RFC 3339, UTC). Without it the site keeps its end; one that was never published, or is over, gets the default of the instance", example = "30d"),
        ("replace_files" = Option<bool>, Query, description = "`true`: a site that has files of its own becomes a text, and its files are gone for good. Without it such a site refuses a text"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag of the text matches; that of the site is another one. Only with `replace_files=true`, and while the site has files of its own, it is the ETag of the site"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: only if the site has no text yet"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = TextSpec, description = "The full writable shape; a `meta` member is ignored. The body may be larger than that of other requests"),
    responses(
        (status = 200, description = "The site shows this text, or did already (or a dry run). A site that was taken offline stays offline", body = TextWritten, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 201, description = "The site had no text and shows this one now", body = TextWritten, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host such a site there any more, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site; it is made first, with PUT /api/v1/sites/{domain}/{name} or POST /api/v1/sites", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site has files of its own and `replace_files` is not true, has a new version or is being published (conflict), the site or the account would have too much (limit-reached), this instance has no texts that can be read once (read-once-not-configured), or it hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, or a lifetime the site cannot have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests with a text or for files at once, of the account or in all, or too many changes to the sites of the account in a short time, or it sent its texts too slowly; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites failed or has no room to spare (storage-unavailable), or the text came too slowly (timeout). When `meta.version.state` of the site is `publishing`, the server repeats the publish until it is done", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_site_text(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    put_own(&state, SiteRef::Named(key), request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/edit-link/text`.
#[utoipa::path(
    put,
    path = "/api/v1/edit-link/text",
    tag = "edit-link",
    operation_id = "putLinkedText",
    params(
        ("Authorization" = String, Header, description = "`EditLink`, a space, and the secret of the edit link: the 64 characters after `#text=`"),
        ("If-Match" = String, Header, description = "The ETag of the text that was changed. `*` is refused"),
        ("dry_run" = Option<bool>, Query, description = "Validate, change nothing"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = LinkedTextSpec, description = "The title and all files; a `meta` member is ignored. The body may be larger than that of other requests"),
    responses(
        (status = 200, description = "The site shows this text, or did already (or a dry run). Its end, its name, who may see it, and whether it shows pictures stay as they are", body = LinkedTextWritten, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The link opens no text: it is wrong, was withdrawn or replaced, or the text is not online. The answer does not say which", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The owner of the text may not host it there any more (forbidden), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The text is being published (conflict), there is no room for it (limit-reached), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "Somebody has changed the text meanwhile", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
        (status = 428, description = "No If-Match with an entity tag", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests or changes through the edit links of the same account, or too many texts at once; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites failed or has no room to spare (storage-unavailable), or the text came too slowly (timeout)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_linked_text(State(state): State<AppState>, request: Request<Body>) -> Response {
    put_linked(&state, request)
        .await
        .map_err(for_link)
        .unwrap_or_else(IntoResponse::into_response)
}

/// Reads a raw file; `None`: it is not there, or it is none that the text can have, with more than `most` bytes for example.
async fn read_raw(
    files: &dyn StorageBackend,
    tree: &Tree,
    (name, once): (&str, Option<ReadId>),
    most: u64,
) -> Result<Option<String>, StorageError> {
    let Some(path) = raw_path_of(name) else {
        return Ok(None);
    };
    let path = placed(&path, once)?;
    let object = match files.get(tree, &path).await {
        Ok(object) => object,
        Err(StorageError::FileNotFound | StorageError::SiteNotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    if object.size > most {
        return Ok(None);
    }
    let mut content = Vec::new();
    // Never more than that, whatever was announced.
    let read = object.reader.take(most).read_to_end(&mut content).await;
    let _length = read.map_err(|source| StorageError::Io {
        action: "reading a text",
        source,
    })?;
    Ok(String::from_utf8(content).ok())
}

/// The text `record` of a site, from its raw files. `None`: they are not those of the record, because somebody replaced the text in this
/// moment, or changed the files outside the app.
pub(crate) async fn read_text(
    files: &dyn StorageBackend,
    site: &Site,
    record: &TextRecord,
) -> Result<Option<TextSpec>, Problem> {
    let place =
        SiteKey::new(site.site_base(), &site.name).map_err(|error| Problem::internal(&error))?;
    let tree = Tree::Site(place);
    let mut spec = TextSpec {
        title: record.title.clone(),
        files: Vec::with_capacity(record.files.len()),
        pictures: record.pictures,
        once: record.once.is_some(),
    };
    // Never more than there is room for, whatever somebody did to the files.
    let mut left = stored_size(record);
    for file in &record.files {
        let content = read_raw(files, &tree, (&file.name, record.once), left)
            .await
            .map_err(|error| storage_problem(&error, &Limits::NONE))?;
        let Some(content) = content else {
            return Ok(None);
        };
        left = left.saturating_sub(length(content.len()));
        spec.files.push(TextFileSpec {
            name: file.name.clone(),
            language: file.language.clone(),
            content,
        });
    }
    let (id, etag) = (site.id, record.etag.clone());
    blocking(move || {
        let found = tag(id, &spec.title, &spec.files, (spec.pictures, spec.once));
        Ok((found == etag).then_some(spec))
    })
    .await
}

/// The text of a site as its owner gets it, read in the place of `shares`. `None`: it is another text meanwhile, which needs
/// more.
async fn read(
    state: AppState,
    editor: &Editor,
    shares: Shares,
) -> Result<Option<TextDocument>, Problem> {
    let hosting = Arc::clone(state.hosting());
    let files = hosting.files()?;
    for _read in 0..READS {
        let (site, _room) = found(&state, editor).await?;
        let saved = saved(&site)?;
        if needs(saved) > shares {
            return Ok(None);
        }
        let (read_at, read_state) = read_of(saved)?;
        let text = if read_at.is_some() {
            // There is nothing to read any more, and nobody replaces it.
            Some(TextSpec {
                title: String::new(),
                files: Vec::new(),
                pictures: false,
                once: true,
            })
        } else {
            read_text(files, &site, &saved.record).await?
        };
        if let Some(text) = text {
            let raw = text
                .files
                .iter()
                .filter(|_file| !text.once)
                .filter_map(|file| raw_path_of(&file.name));
            return Ok(Some(TextDocument {
                meta: TextMeta {
                    address: site.address.clone(),
                    raw: raw.map(|path| path.as_str().to_owned()).collect(),
                    etag: format!("\"{}\"", saved.record.etag),
                    pictures_shown: saved.shows_pictures,
                    rewrite_failed_at: saved.rewrite_failed_at.map(rfc3339).transpose()?,
                    read_at,
                    read_state,
                },
                text,
            }));
        }
    }
    Err(restless())
}

/// The answer when a text could not be read, however often.
pub(crate) fn restless() -> Problem {
    Problem::with_detail(
        ProblemKind::StorageUnavailable,
        "the files of the site are not those of its text: it is being replaced all the time, or somebody changed them outside the app",
    )
}

/// The text that a site shows.
pub(crate) fn saved(site: &Site) -> Result<&SavedText, Problem> {
    site.text
        .as_ref()
        .ok_or_else(|| Problem::with_detail(ProblemKind::NotFound, "the site is not a text"))
}

/// What an answer with this text takes.
pub(crate) fn needs(saved: &SavedText) -> Shares {
    Shares::of_text(stored_size(&saved.record))
}

async fn get_inner(state: &AppState, editor: &Editor) -> Result<Response, Problem> {
    let _files = state.hosting().files()?;
    for _read in 0..READS {
        let (site, room) = found(state, editor).await?;
        let shares = needs(saved(&site)?);
        if let Some(response) = answer(state, editor, (room, shares)).await? {
            return Ok(response);
        }
    }
    Err(restless())
}

/// The answer to a `GET`, in `shares` of `room`. `None`: the text needs more by now.
async fn answer(
    state: &AppState,
    editor: &Editor,
    (room, shares): (Room, Shares),
) -> Result<Option<Response>, Problem> {
    let answers = &state.hosting().text_answers;
    let answer_place = answers.begin(editor.holder(), room, shares).await?;
    let place = editor.begin_call(state.hosting())?;
    let patience = answers.limits.patience;
    let (state, editor) = (state.clone(), editor.clone());
    // The place of the answer goes along: a request that goes away leaves this running.
    let made = to_the_end(async move {
        let _place = place;
        let Some(text) = read(state, &editor, shares).await? else {
            return Ok(None);
        };
        let etag = text.meta.etag.clone();
        let bytes = blocking(move || {
            match editor {
                Editor::Site(Publisher::Account(..)) => serde_json::to_vec(&text),
                Editor::Site(Publisher::Key(_)) | Editor::Link(..) => {
                    serde_json::to_vec(&LinkedTextDocument::from(text))
                }
            }
            .map_err(|error| Problem::internal(&error))
        })
        .await?;
        Ok(Some((etag, bytes, answer_place)))
    })
    .await?;
    let Some((etag, bytes, answer_place)) = made else {
        return Ok(None);
    };
    let length = bytes.len();
    let mut response =
        body(|client| send_bytes(bytes, answer_place, patience, client)).into_response();
    let headers = response.headers_mut();
    let _none = headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    // So a client knows when it did not get all of it.
    let _none = headers.insert(CONTENT_LENGTH, HeaderValue::from(length));
    if let Ok(etag) = HeaderValue::from_str(&etag) {
        let _none = headers.insert(ETAG, etag);
    }
    Ok(Some(response))
}

/// `GET /api/v1/sites/{domain}/{name}/text`.
#[utoipa::path(
    get,
    path = "/api/v1/sites/{domain}/{name}/text",
    tag = "sites",
    operation_id = "getSiteText",
    params(SiteKeyPath),
    responses(
        (status = 200, description = "The text with all its files, also while the site is offline. That does not count as reading one that can be read once; after somebody read it, it has no title and no files, and `meta.read_at`. A client that takes it too slowly is cut off", body = TextDocument, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site, or it is not a text", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files or answers with a text at once, of the account or in all, or the account took its answers too slowly or read too many in a short time; see Retry-After. A place is free again when the client has taken its answer", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used, or the files are not those of the text", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_site_text(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    get_own(&state, SiteRef::Named(key), request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn get_own(
    state: &AppState,
    site: SiteRef,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    get_inner(state, &Editor::Site(site.publisher(&parts)?)).await
}

/// `GET /api/v1/anonymous-site/text`.
#[utoipa::path(
    get,
    path = "/api/v1/anonymous-site/text",
    tag = "anonymous sites",
    operation_id = "getAnonymousSiteText",
    params(
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
    ),
    responses(
        (status = 200, description = "The text with all its files, also while the site is offline. A client that takes it too slowly is cut off", body = LinkedTextDocument, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The request does not come from the local network", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The site is not a text", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many answers with a text at once, of this line, of clients without an account or in all, or too slow ones; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used, or the files are not those of the text", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_anonymous_site_text(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    get_own(&state, SiteRef::OfKey, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/anonymous-site/text`.
#[utoipa::path(
    put,
    path = "/api/v1/anonymous-site/text",
    tag = "anonymous sites",
    operation_id = "putAnonymousSiteText",
    params(
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("lifetime" = Option<String>, Query, description = "The end of the site from now on: `1h`, `1d`, `7d`, `30d`, or a time (RFC 3339, UTC), never later than `max_days` after the site was first published. Without it the site keeps its end; one that was never published, or is over, gets the default of the instance", example = "7d"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag of the text matches; that of the site is another one"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: only if the site has no text yet"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = LinkedTextSpec, description = "The title and all files; a `meta` member is ignored. The page has a link where Markdown names a picture. The body may be larger than that of other requests"),
    responses(
        (status = 200, description = "The site shows this text, or did already (or a dry run). A site that was taken offline stays offline", body = TextWritten, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 201, description = "The site had no text and shows this one now", body = TextWritten, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The zone takes no sites without an account any more, the request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site has files of its own, has a new version or is being published (conflict), the site or all sites without an account would have too much (limit-reached), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, or a lifetime that a site without an account cannot have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many changes from this line or network in a short time, too many requests with a text at once, or the texts came too slowly; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites failed or has no room to spare (storage-unavailable), or the text came too slowly (timeout)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_anonymous_site_text(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    put_own(&state, SiteRef::OfKey, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/edit-link/text`.
#[utoipa::path(
    get,
    path = "/api/v1/edit-link/text",
    tag = "edit-link",
    operation_id = "getLinkedText",
    params(
        ("Authorization" = String, Header, description = "`EditLink`, a space, and the secret of the edit link: the 64 characters after `#text=`"),
    ),
    responses(
        (status = 200, description = "The text that the link opens. A client that takes it too slowly is cut off", body = LinkedTextDocument, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 401, description = "The link opens no text: it is wrong, was withdrawn or replaced, or the text is not online. The answer does not say which", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests through the edit links of the same account, too slow ones, or too many texts at once; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used, or the files are not those of the text", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_linked_text(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    match link_of(&parts) {
        Ok(link) => get_inner(&state, &Editor::link(link)).await,
        Err(problem) => Err(problem),
    }
    .map_err(for_link)
    .unwrap_or_else(IntoResponse::into_response)
}

/// What became of a page that should be written again.
#[derive(Debug, PartialEq, Eq)]
enum Rewrite {
    Done,
    /// Somebody was faster: the text is another one, or the site is gone or over.
    Overtaken,
    /// Others render. A smaller text may still have its turn.
    Busy,
    /// The disk has no room to spare. That is nothing about this text, and there is none for the others either.
    NoRoom,
}

/// Writes the page of one text again, in the form `form`. The caller has the site for itself.
async fn rewrite(
    state: &AppState,
    files: &dyn StorageBackend,
    site: &Site,
    settings: &TextSettings,
    (record, form): (&TextRecord, PageForm),
) -> Result<Rewrite, Problem> {
    let hosting = state.hosting();
    let shares = Shares::of_text(stored_size(record));
    // Never waited for: the store keeper has more to do than this.
    let Some(_rendering) = hosting.try_rendering(Room::of(settings, Some(record)), shares) else {
        return Ok(Rewrite::Busy);
    };
    // Before the work: a text that ends the whole process must not do it again at the next start.
    let (id, tried, now) = (site.id, record.clone(), state.now_millis());
    let there = state
        .db(move |db| db.note_rewrite(id, (&tried, form), Some(now)))
        .await?;
    if !there {
        return Ok(Rewrite::Overtaken);
    }
    let Some(spec) = read_text(files, site, record).await? else {
        return Err(Problem::with_detail(
            ProblemKind::StorageUnavailable,
            "the raw files are not those of the text",
        ));
    };
    let once = record.once;
    // What an admin allows now is a rule for new texts.
    let work = blocking(move || render(id, spec, once, TextLimits::LARGEST, form.pictures));
    let rendered = watched(id, HANGS.saturating_mul(shares.times()), work).await?;
    let Ok(_room) = hosting.begin_room(rendered.usage).await else {
        return Ok(Rewrite::NoRoom);
    };
    let (draft, now) = (new_draft()?, state.now_millis());
    let (version, record, usage) = (draft.as_str().to_owned(), record.clone(), rendered.usage);
    let started = state
        .db(move |db| db.start_rewrite(id, &version, (&record, form), &usage, now))
        .await?;
    if !matches!(started, SiteStep::Done(..)) {
        return Ok(Rewrite::Overtaken);
    }
    let publish = async {
        fill(files, &draft, &rendered, Limits::NONE)
            .await
            .map_err(|error| {
                hosting.note_failure("writing the page of a text again", &error);
                storage_problem(&error, &Limits::NONE)
            })?;
        let (version, now) = (draft.as_str().to_owned(), state.now_millis());
        let begun = state
            .db(move |db| db.begin_rewrite(id, &version, now))
            .await?;
        let SiteStep::Done(_change, begun) = begun else {
            return Ok(false);
        };
        let step = carry_out(state, files, &begun, draft.as_str()).await?;
        Ok(matches!(step, SiteStep::Done(..)))
    };
    let outcome: Result<bool, Problem> = publish.await;
    if matches!(outcome, Ok(true)) {
        return Ok(Rewrite::Done);
    }
    abandon(state, files, id, &draft).await;
    outcome.map(|_overtaken| Rewrite::Overtaken)
}

/// Drops the versions of texts, and of those that become files, that no task is at any more. Whoever makes one has its site for itself until the version is published or
/// dropped ([`Hosting::begin_publish`]), so one of a site that is free was left behind, because the database failed when it should go.
///
/// # Errors
///
/// What the database says. The next pass goes on.
pub(crate) async fn drop_lost_texts(state: &AppState) -> Result<(), Problem> {
    let mut after = 0;
    loop {
        let batch = state
            .db(move |db| db.sites_with_drafts(after, BATCH))
            .await?;
        let Some(last) = batch.last().filter(|last| moves_on(after, *last)) else {
            return Ok(());
        };
        after = last;
        for site in batch.sites {
            let whole = site.has_whole_version();
            let Some(version) = site.version.filter(|_version| whole) else {
                continue;
            };
            let Some(_alone) = state.hosting().begin_publish(site.id) else {
                continue;
            };
            let now = state.now_millis();
            // One that is being published is refused here, and finished by the pass for that.
            let _said = state
                .db(move |db| {
                    db.drop_version(site.id, &version.draft, Whose::Everybody, &by_itself(now))
                })
                .await?;
        }
    }
}

/// Writes the pages of a few texts again that another renderer wrote, or that show pictures and should not, or the other way round. A page that cannot be written stays the old one, which the
/// document of its site and the log say, and is tried again a day later.
///
/// # Errors
///
/// What the database says. The next pass goes on.
pub(crate) async fn rewrite_texts(
    state: &AppState,
    files: &dyn StorageBackend,
) -> Result<(), Problem> {
    let (mut after, mut tried, mut done) = (0, 0_usize, 0_usize);
    let (allowed, settings) = state
        .db(|db| Ok((db.pictures_allowed()?, usual_settings(db)?)))
        .await?;
    'pass: loop {
        let tried_since = state.now_millis().saturating_sub(RETRY_MS);
        let batch = state
            .db(move |db| db.texts_to_rewrite(RENDERER, tried_since, after, BATCH))
            .await?;
        let Some(last) = batch.last().filter(|last| moves_on(after, *last)) else {
            break;
        };
        after = last;
        note_unreadable("writing pages again", &batch.unreadable);
        for site in batch.sites {
            if tried >= REWRITES {
                break 'pass;
            }
            let id = site.id;
            let Some(_alone) = state.hosting().begin_publish(id) else {
                continue;
            };
            // As it is now: until this moment somebody could replace or delete it.
            let now_there = state
                .db(move |db| db.site_by_id(id, Whose::Everybody))
                .await;
            let Ok(Some(site)) = now_there else {
                continue;
            };
            let Some(saved) = &site.text else {
                continue;
            };
            let (record, before) = (saved.record.clone(), saved.rewrite_failed_at);
            let form = PageForm {
                renderer: RENDERER,
                pictures: record.pictures && allowed,
            };
            let outcome = rewrite(state, files, &site, &settings, (&record, form)).await;
            // It did not even begin, so there is nothing to note.
            if matches!(outcome, Ok(Rewrite::Busy)) {
                continue;
            }
            // Without a failure it is as it was before the try, which had noted itself: an older failure is still one.
            let failed_at = if outcome.is_err() {
                Some(state.now_millis())
            } else {
                before
            };
            let noted = state
                .db(move |db| db.note_rewrite(id, (&record, form), failed_at))
                .await?;
            match outcome {
                Ok(Rewrite::Done) => done = done.saturating_add(1),
                // Nothing was written, so it is none of the ten.
                Ok(Rewrite::Overtaken | Rewrite::Busy) => continue,
                Ok(Rewrite::NoRoom) => break 'pass,
                // Not when the text is gone meanwhile: then there was nothing to write.
                Err(problem) if noted => {
                    tracing::error!(target: "stuffcloud::hosting", site = id, reason = problem.kind().slug(), "the page of a text could not be written again, so it is still the old one; the next try is a day later");
                }
                Err(_gone) => {}
            }
            tried = tried.saturating_add(1);
        }
    }
    if done > 0 {
        tracing::info!(target: "stuffcloud::hosting", pages = done, "pages of texts written again, for this version of the app or because pictures were allowed or forbidden");
    }
    Ok(())
}

#[cfg(test)]
#[path = "site_texts_tests.rs"]
mod tests;
