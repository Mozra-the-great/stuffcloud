//! Texts as sites (H-07, #51, ADR 0067): `GET` and `PUT /api/v1/sites/{domain}/{name}/text`, and the pages that the app writes again.
//!
//! - **One request is the whole version**: it checks the text, renders the page, stores it with the raw files and publishes that, through
//!   the same steps as every other version of a site. Until the last of them the site stays as it is, and a text that is refused leaves nothing.
//! - **The raw files are the text.** The database has only what they do not say, and the entity tag of the whole. A `GET` reads the files and
//!   compares; so does the pass that writes old pages again.
//! - **Rendering runs on the threads for blocking work**, [`crate::hosting::MAX_RENDERINGS`] at once, and whoever renders keeps that place until
//!   the page is stored: it can be eight times as large as its text.
//! - Titles, names and contents are in the answers to their owner, and in no log line and no metric.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::request::Parts;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use stuffcloud_core::api_token::DAY_MS;
use stuffcloud_core::body::{MAX_FIELD_ERRORS, Writable, canonical};
use stuffcloud_core::lifetime::Lifetime;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::settings::BYTES_PER_ENTRY;
use stuffcloud_core::site_request::TextQuery;
use stuffcloud_core::site_state::Refusal;
use stuffcloud_core::site_text::{TextFileRecord, TextRecord};
use stuffcloud_db::{
    Change, NewText, Preconditions, Site, SiteStep, SiteUsage, TextStart, Whose, WriteContext,
    etag_for, moves_on,
};
use stuffcloud_storage::{DraftId, LimitKind, Limits, SiteKey, StorageBackend, StorageError, Tree};
use stuffcloud_text::limits::{MAX_FILE_BYTES, MAX_TEXT_BYTES};
use stuffcloud_text::{NewFile, RENDERER, Text, raw_path_of};
use tokio::io::AsyncReadExt as _;
use utoipa::ToSchema;

use crate::hosting::{Hosting, PublishPlace, site_limits, storage_problem};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{parse_document, preconditions, read_body, require_json, rfc3339};
use crate::site_files::to_the_end;
use crate::site_work::{BATCH, by_itself, carry_out, note_unreadable};
use crate::sites::{Host, SiteKeyPath, SiteWritten, failed, find, stepped, written};
use crate::state::AppState;
use crate::token_api::{run, with_etag, write, write_context_with, written_response};

/// The text of a site, below `/api/v1`.
pub const SITE_TEXT_PATH: &str = "/sites/{domain}/{name}/text";

/// The largest body with a text. JSON writes a character in up to three times its bytes (`\u00e4`), except control characters, which no
/// text of that size has.
pub const MAX_TEXT_BODY_BYTES: usize = 3 * MAX_TEXT_BYTES + 256 * 1024;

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
    /// The files, in the order of the page: 1 to 50, each 1 000 000 bytes at most and 2 000 000 together.
    pub files: Vec<TextFileSpec>,
}

// The rules are those of `stuffcloud_text::Text::new`, which takes the content over instead of copying it.
impl Writable for TextSpec {
    const FIELDS: &'static [&'static str] = &["title", "files"];
}

/// The read-only facts of a text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TextMeta {
    /// Where its page is.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// Where each file is as it was sent, below the address and in the order of `files`. It is served as
    /// `text/plain; charset=utf-8`, whatever its name says.
    #[schema(example = json!(["raw/notes.md.txt"]))]
    pub raw: Vec<String>,
    /// The entity tag of the text, as in the `ETag` header.
    pub etag: String,
    /// When the server tried in vain to write the page again after an update (RFC 3339, UTC). Absent: nothing failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rewrite_failed_at: Option<String>,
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
    record: TextRecord,
    usage: SiteUsage,
}

fn length(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

/// The entity tag of a text of the site `site`.
fn tag(site: i64, spec: &TextSpec) -> String {
    etag_for(TEXT_KIND, &site.to_string(), &canonical(spec))
}

/// Checks a text and renders its page.
fn render(site: i64, mut spec: TextSpec) -> Result<Rendered, Problem> {
    // As the page has it, so a `GET` shows what was stored.
    spec.title = spec.title.trim().to_owned();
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
        etag: tag(site, &spec),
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
    let text = Text::new(&spec.title, files).map_err(|mut errors| {
        errors.truncate(MAX_FIELD_ERRORS);
        Problem::validation(errors)
    })?;
    let page = text.page();
    let raw = text.files().iter().fold(0, |sum: u64, file| {
        sum.saturating_add(length(file.content().len()))
    });
    let usage = SiteUsage {
        bytes: raw.saturating_add(length(page.len())),
        files: length(text.files().len()).saturating_add(1),
        folders: 1,
    };
    Ok(Rendered {
        text,
        page,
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

/// The site for this task alone, so that two versions of it are not made at once.
async fn alone(hosting: &Arc<Hosting>, site: i64) -> Result<PublishPlace, Problem> {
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

fn new_draft() -> Result<DraftId, Problem> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|error| Problem::internal(&error))?;
    Ok(DraftId::from_bytes(bytes))
}

/// Makes the draft and puts all files of a text into it.
async fn fill(
    files: &dyn StorageBackend,
    draft: &DraftId,
    rendered: &Rendered,
    limits: Limits,
) -> Result<(), StorageError> {
    files.create(draft).await?;
    for file in rendered.text.files() {
        let mut content = file.content().as_bytes();
        let _stored = files
            .put(draft, file.raw_path(), limits, &mut content)
            .await?;
    }
    if let Ok(path) = SafeRelPath::parse(PAGE) {
        let mut page = rendered.page.as_bytes();
        let _stored = files.put(draft, &path, limits, &mut page).await?;
    }
    Ok(())
}

/// Takes a version away that did not come to its publish. One that is being published stays: the store keeper finishes it.
async fn abandon(state: &AppState, files: &dyn StorageBackend, site: i64, draft: &DraftId) {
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
    host: Host,
    key: SiteKeyPath,
    preconditions: Preconditions,
    lifetime: Option<Lifetime>,
    ctx: WriteContext,
    body: Vec<u8>,
}

/// The first of the limits of a site that `usage` exceeds.
fn exceeded(usage: &SiteUsage, limits: &Limits) -> Option<LimitKind> {
    [
        (LimitKind::Bytes, usage.bytes, limits.bytes),
        (LimitKind::Files, usage.files, limits.files),
        (LimitKind::Folders, usage.folders, limits.folders),
    ]
    .into_iter()
    .find(|(_kind, used, most)| used > most)
    .map(|(kind, _used, _most)| kind)
}

fn no_room(most: u64, used: u64, needed: u64) -> Problem {
    Problem::with_detail(
        ProblemKind::LimitReached,
        format!(
            "all sites of this account can take {most} bytes together, with the versions that are not published yet. They take {used}, and this text needs {needed}: its files, its page, and {BYTES_PER_ENTRY} bytes for each of them and for their directory. The text that is online counts until the new one replaces it. To make room, drop a version that is not published, or delete a site"
        ),
    )
}

/// The whole of a `PUT`, in the task that goes on when the request goes away. With the entity tag of the text after it.
async fn replace(
    state: AppState,
    site: i64,
    wanted: Wanted,
) -> Result<(SiteWritten, String), Problem> {
    let hosting = Arc::clone(state.hosting());
    let files = hosting.files()?;
    let _alone = if wanted.ctx.dry_run {
        None
    } else {
        Some(alone(&hosting, site).await?)
    };
    let _rendering = hosting.begin_rendering().await?;
    let body = wanted.body;
    let rendered = Arc::new(blocking(move || render(site, parse_document(&body)?)).await?);
    let etag = format!("\"{}\"", rendered.record.etag);
    let (host, lifetime, ctx, key) = (wanted.host, wanted.lifetime, wanted.ctx, wanted.key);
    let draft = new_draft()?;
    let (before, start, limits) = {
        let (host, ctx, key) = (host.clone(), ctx.clone(), key.clone());
        let (rendered, version) = (Arc::clone(&rendered), draft.as_str().to_owned());
        let preconditions = wanted.preconditions;
        write(&state, &wanted.parts, move |db| {
            let before = db
                .site_by_id(site, host.whose())
                .map_err(failed)?
                .ok_or_else(|| key.unknown())?;
            let limits = site_limits(&db.quotas_for(Some(host.user_id())).map_err(failed)?);
            if let Some(kind) = exceeded(&rendered.usage, &limits) {
                return Err(storage_problem(&StorageError::Limit(kind), &limits));
            }
            let new = NewText {
                site,
                preconditions: &preconditions,
                draft: &version,
                record: &rendered.record,
                renderer: RENDERER,
                usage: rendered.usage,
                lifetime,
            };
            let start = db.start_text(&new, &host.owner(), &ctx).map_err(failed)?;
            Ok((before, start, limits))
        })
        .await?
    };
    let answer = |change: Change, after: &Site| {
        written(change.into(), Some(&before), Some(after), None, &ctx)
    };
    let change = match start {
        TextStart::Unchanged(site) => return Ok((answer(Change::Unchanged, &site)?, etag)),
        TextStart::Started(change, site) if ctx.dry_run => {
            return Ok((answer(change, &site)?, etag));
        }
        TextStart::Started(change, _site) => change,
        TextStart::Stopped(step) => {
            let (change, site) = stepped(step, || key.unknown())?;
            return Ok((answer(change, &site)?, etag));
        }
        TextStart::StorageFull { most, used } => {
            return Err(no_room(most, used, rendered.usage.storage()));
        }
    };
    let publish = async {
        let _room = hosting.begin_room(rendered.usage).await?;
        fill(files, &draft, &rendered, limits)
            .await
            .map_err(|error| {
                let problem = storage_problem(&error, &limits);
                if problem.kind() == ProblemKind::StorageUnavailable {
                    hosting.note_failure("storing a text", &error);
                }
                problem
            })?;
        let (version, by) = (draft.as_str().to_owned(), ctx.clone());
        let step = write(&state, &wanted.parts, move |db| {
            db.begin_text(site, &version, lifetime, &host.owner(), &by)
                .map_err(failed)
        })
        .await?;
        let (_change, begun) = stepped(step, || key.unknown())?;
        let step = carry_out(&state, files, &begun, draft.as_str()).await?;
        stepped(step, || key.unknown())
    };
    match publish.await {
        Ok((_change, site)) => Ok((answer(change, &site)?, etag)),
        Err(problem) => {
            abandon(&state, files, site, &draft).await;
            Err(problem)
        }
    }
}

async fn put_inner(
    state: &AppState,
    key: SiteKeyPath,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let host = Host::of(&parts)?;
    state
        .hosting()
        .admit_write(host.user_id(), state.now_millis())?;
    let query = TextQuery::parse(parts.uri.query())
        .map_err(|error| Problem::with_detail(ProblemKind::BadRequest, error.to_string()))?;
    let ctx = write_context_with(state, &parts, query.dry_run)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    let _files = state.hosting().files()?;
    let (reader, wanted) = (host.clone(), key.clone());
    let site = run(state, move |db| find(db, &wanted, reader.whose())).await?;
    let place = state.hosting().begin_call(host.user_id())?;
    let wanted = Wanted {
        body: read_body(body, MAX_TEXT_BODY_BYTES).await?,
        parts,
        host,
        key,
        preconditions,
        lifetime: query.lifetime,
        ctx,
    };
    let state = state.clone();
    let (written, etag) = to_the_end(async move {
        let _place = place;
        replace(state, site.id, wanted).await
    })
    .await?;
    Ok(written_response(
        written.result,
        written.dry_run,
        Some(etag),
        written,
    ))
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
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag of the text matches; that of the site is another one"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: only if the site has no text yet"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = TextSpec, description = "The full writable shape; a `meta` member is ignored. The body may be larger than that of other requests"),
    responses(
        (status = 200, description = "The site shows this text, or did already (or a dry run). A site that was taken offline stays offline", body = SiteWritten, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 201, description = "The site had no text and shows this one now", body = SiteWritten, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host such a site there any more, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site; it is made first, with PUT /api/v1/sites/{domain}/{name} or POST /api/v1/sites", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site has files of its own, has a new version or is being published (conflict), the site or the account would have too much (limit-reached), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, or a lifetime the site cannot have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, of the account or in all, or too many changes to the sites of the account in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites failed or has no room to spare. When `meta.version.state` of the site is `publishing`, the server repeats the publish until it is done", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_site_text(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, key, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// Reads a raw file; `None`: it is not there, or it is none that a text can have.
async fn read_raw(
    files: &dyn StorageBackend,
    tree: &Tree,
    name: &str,
) -> Result<Option<String>, StorageError> {
    let Some(path) = raw_path_of(name) else {
        return Ok(None);
    };
    let object = match files.get(tree, &path).await {
        Ok(object) => object,
        Err(StorageError::FileNotFound | StorageError::SiteNotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let most = length(MAX_FILE_BYTES);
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
async fn read_text(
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
    };
    for file in &record.files {
        let content = read_raw(files, &tree, &file.name)
            .await
            .map_err(|error| storage_problem(&error, &Limits::NONE))?;
        let Some(content) = content else {
            return Ok(None);
        };
        spec.files.push(TextFileSpec {
            name: file.name.clone(),
            language: file.language.clone(),
            content,
        });
    }
    let (id, etag) = (site.id, record.etag.clone());
    blocking(move || Ok((tag(id, &spec) == etag).then_some(spec))).await
}

/// The text of a site as its owner gets it.
async fn read(state: AppState, key: SiteKeyPath, host: Host) -> Result<TextDocument, Problem> {
    let hosting = Arc::clone(state.hosting());
    let files = hosting.files()?;
    for _read in 0..READS {
        let (host, wanted) = (host.clone(), key.clone());
        let site = run(&state, move |db| find(db, &wanted, host.whose())).await?;
        let Some(saved) = &site.text else {
            return Err(Problem::with_detail(
                ProblemKind::NotFound,
                "the site is not a text",
            ));
        };
        if let Some(text) = read_text(files, &site, &saved.record).await? {
            let raw = text.files.iter().filter_map(|file| raw_path_of(&file.name));
            return Ok(TextDocument {
                meta: TextMeta {
                    address: site.address.clone(),
                    raw: raw.map(|path| path.as_str().to_owned()).collect(),
                    etag: format!("\"{}\"", saved.record.etag),
                    rewrite_failed_at: saved.rewrite_failed_at.map(rfc3339).transpose()?,
                },
                text,
            });
        }
    }
    Err(Problem::with_detail(
        ProblemKind::StorageUnavailable,
        "the files of the site are not those of its text: it is being replaced all the time, or somebody changed them outside the app",
    ))
}

async fn get_inner(state: &AppState, key: SiteKeyPath, parts: &Parts) -> Result<Response, Problem> {
    let host = Host::of(parts)?;
    let place = state.hosting().begin_call(host.user_id())?;
    let state = state.clone();
    let text = to_the_end(async move {
        let _place = place;
        read(state, key, host).await
    })
    .await?;
    let etag = text.meta.etag.clone();
    Ok(with_etag(StatusCode::OK, text, &etag))
}

/// `GET /api/v1/sites/{domain}/{name}/text`.
#[utoipa::path(
    get,
    path = "/api/v1/sites/{domain}/{name}/text",
    tag = "sites",
    operation_id = "getSiteText",
    params(SiteKeyPath),
    responses(
        (status = 200, description = "The text with all its files, also while the site is offline", body = TextDocument, headers(("ETag" = String, description = "The entity tag of the text"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site, or it is not a text", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, of the account or in all; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used, or the files are not those of the text", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_site_text(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    get_inner(&state, key, &parts)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// What became of a page that should be written again.
#[derive(Debug, PartialEq, Eq)]
enum Rewrite {
    Done,
    /// Somebody was faster: the text is another one, or the site is gone or over.
    Overtaken,
    /// The disk has no room to spare. That is nothing about this text.
    NoRoom,
}

/// Writes the page of one text again. The caller has the site for itself.
async fn rewrite(
    state: &AppState,
    files: &dyn StorageBackend,
    site: &Site,
    record: &TextRecord,
) -> Result<Rewrite, Problem> {
    let hosting = state.hosting();
    let _rendering = hosting.begin_rendering().await?;
    let Some(spec) = read_text(files, site, record).await? else {
        return Err(Problem::with_detail(
            ProblemKind::StorageUnavailable,
            "the raw files are not those of the text",
        ));
    };
    let id = site.id;
    let rendered = blocking(move || render(id, spec)).await?;
    let Ok(_room) = hosting.begin_room(rendered.usage).await else {
        return Ok(Rewrite::NoRoom);
    };
    let (draft, now) = (new_draft()?, state.now_millis());
    let (version, record, usage) = (draft.as_str().to_owned(), record.clone(), rendered.usage);
    let started = state
        .db(move |db| db.start_rewrite(id, &version, (&record, RENDERER), &usage, now))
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

/// Writes the pages of a few texts again that another renderer wrote. A page that cannot be written stays the old one, which the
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
            let Some(record) = site.text.as_ref().map(|text| text.record.clone()) else {
                continue;
            };
            let Some(_alone) = state.hosting().begin_publish(site.id) else {
                continue;
            };
            tried = tried.saturating_add(1);
            match rewrite(state, files, &site, &record).await {
                Ok(Rewrite::Done) => done = done.saturating_add(1),
                Ok(Rewrite::Overtaken) => {}
                Ok(Rewrite::NoRoom) => break 'pass,
                Err(problem) => {
                    let (id, now) = (site.id, state.now_millis());
                    tracing::error!(target: "stuffcloud::hosting", site = id, reason = problem.kind().slug(), "the page of a text could not be written again, so it is still the one of an older version of the app; the next try is a day later");
                    state.db(move |db| db.note_failed_rewrite(id, now)).await?;
                }
            }
        }
    }
    if done > 0 {
        tracing::info!(target: "stuffcloud::hosting", pages = done, "pages of texts written again by the renderer of this version");
    }
    Ok(())
}
