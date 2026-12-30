//! The files of a site through the API (H-05, ADR 0057): start a version, send and remove files, publish it.
//!
//! - **The storage decides last.** What the database has reserved for a file is a promise; the store counts what is really there
//!   while it writes and refuses the byte that is too many.
//! - **A request that goes away leaves nothing behind.** Starting, sending and publishing each run in a task of their own that
//!   does what the database has noted, whatever becomes of the request.
//! - **Nobody can take all threads.** Every call of the store that a request causes has a place
//!   ([`crate::hosting::UploadLimits`], [`crate::hosting::MAX_CALLS`]) and runs in such a task, which keeps the place until
//!   the store is done: a call that nobody waits for any more still has its thread.
//! - A file is sent as the body of a `PUT`, with its size in `Content-Length`. It has the time of
//!   [`crate::hosting::UploadLimits`]; the limit of other requests does not hold for it ([`crate::middleware::timeout`]).
//! - Names of files are in the answers to their owner, and in no log line and no metric.

use std::num::NonZeroUsize;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::header::CONTENT_LENGTH;
use axum::http::request::Parts;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use stuffcloud_core::content_type::{ContentRule, Delivery};
use stuffcloud_core::lifetime::Lifetime;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::settings::{BYTES_PER_ENTRY, Quotas};
use stuffcloud_core::site_request::{FileQuery, PublishRequest};
use stuffcloud_core::site_state::{Refusal, Version};
use stuffcloud_db::{
    Change, Database, Preconditions, Site, SiteStep, SiteTarget, SiteUsage, UploadRequest,
    UploadRoom, UsageChange, Whose, WriteContext,
};
use stuffcloud_storage::{DraftId, FilePage, LimitKind, SiteKey, StorageError, Tree};
use utoipa::ToSchema;

use crate::account_archive::is_published;
use crate::accounts::parse_body;
use crate::auth::Authentication;
use crate::hosting::{UploadLimits, difference, noted, site_limits, storage_problem};
use crate::incoming::{Broken, Incoming};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::publisher::{Held, Publisher, SiteRef};
use crate::resource::{WriteChange, preconditions};
use crate::site_work::carry_out;
use crate::sites::{
    SiteKeyPath, SiteWritten, UsageDocument, View, denied, failed, response, stepped, written,
};
use crate::state::AppState;
use crate::token_api::{run, write, write_context};

/// Starts a version; below `/api/v1`.
pub const VERSIONS_PATH: &str = "/sites/{domain}/{name}/versions";
/// One version below `/api/v1`.
pub const VERSION_PATH: &str = "/sites/{domain}/{name}/versions/{version}";
/// Publishes it; below `/api/v1`.
pub const PUBLISH_PATH: &str = "/sites/{domain}/{name}/versions/{version}/publish";
/// Its files below `/api/v1`.
pub const VERSION_FILES_PATH: &str = "/sites/{domain}/{name}/versions/{version}/files";
/// One of them below `/api/v1`.
pub const VERSION_FILE_PATH: &str = "/sites/{domain}/{name}/versions/{version}/files/{*path}";
/// The files that are published; below `/api/v1`.
pub const SITE_FILES_PATH: &str = "/sites/{domain}/{name}/files";

/// The key in the path of a version.
#[derive(Debug, Clone, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub struct VersionKey {
    /// The domain of the zone in lower case.
    #[param(example = "example.org")]
    pub domain: String,
    /// The name of the site in lower case.
    #[param(example = "garden")]
    pub name: String,
    /// The id of the version.
    #[param(example = "9f86d081884c7d659a2feaa0c55ad015")]
    pub version: String,
}

/// The key in the path of a file.
#[derive(Debug, Clone, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub struct FileKey {
    /// The domain of the zone in lower case.
    #[param(example = "example.org")]
    pub domain: String,
    /// The name of the site in lower case.
    #[param(example = "garden")]
    pub name: String,
    /// The id of the version.
    #[param(example = "9f86d081884c7d659a2feaa0c55ad015")]
    pub version: String,
    /// Where the file is in the site: directories and name, separated by `/`.
    #[param(example = "img/logo.svg")]
    pub path: String,
}

impl VersionKey {
    fn split(self) -> (SiteRef, String) {
        let Self {
            domain,
            name,
            version,
        } = self;
        (SiteRef::Named(SiteKeyPath { domain, name }), version)
    }
}

impl FileKey {
    fn split(self) -> (SiteRef, VersionFile) {
        let site = SiteRef::Named(SiteKeyPath {
            domain: self.domain,
            name: self.name,
        });
        let file = VersionFile {
            version: self.version,
            path: self.path,
        };
        (site, file)
    }
}

/// A file of a version of a site, as the path of a request names it.
#[derive(Debug, Clone)]
pub(crate) struct VersionFile {
    pub(crate) version: String,
    pub(crate) path: String,
}

impl VersionFile {
    /// The version, and the path when a site can have such a file.
    fn checked(self) -> Result<(String, SafeRelPath), Problem> {
        let path = SafeRelPath::parse(&self.path).map_err(|error| {
            Problem::with_detail(
                ProblemKind::BadRequest,
                format!("no file can have this name: {error}"),
            )
        })?;
        Ok((self.version, path))
    }
}

/// A path that is not text at all.
pub(crate) fn no_text() -> Problem {
    Problem::with_detail(
        ProblemKind::BadRequest,
        "no file can have this name: it is not valid UTF-8",
    )
}

/// One file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FileDocument {
    /// Where it is in the site.
    #[schema(example = "img/logo.svg")]
    pub path: String,
    /// Its size in bytes.
    pub size: u64,
}

/// A page of the files of a version or of a site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FileList {
    /// The files, by path in the order of the bytes.
    pub files: Vec<FileDocument>,
    /// The `after` of the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

impl From<FilePage> for FileList {
    fn from(page: FilePage) -> Self {
        let files: Vec<FileDocument> = page
            .files
            .into_iter()
            .map(|file| FileDocument {
                path: file.path.as_str().to_owned(),
                size: file.size,
            })
            .collect();
        let last = files.last().map(|file| file.path.clone());
        Self {
            next: last.filter(|_last| page.more),
            files,
        }
    }
}

impl FileList {
    /// No files.
    const NONE: Self = Self {
        files: Vec::new(),
        next: None,
    };
}

/// The answer to an upload or the removal of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FileWritten {
    /// `created`, `updated` (there was one of this name, with the same content or not) or `deleted`.
    pub result: WriteChange,
    /// The file.
    pub file: FileDocument,
    /// What the version uses right after it.
    pub usage: UsageDocument,
}

fn no_version() -> Problem {
    Problem::with_detail(ProblemKind::NotFound, "the site has no such version")
}

/// The site with this version, if it is the caller's.
fn find_version(db: &Database, publisher: &Publisher, version: &str) -> Result<Site, Problem> {
    let site = publisher.find(db)?;
    if site
        .version
        .as_ref()
        .is_some_and(|known| known.draft == version)
    {
        Ok(site)
    } else {
        Err(no_version())
    }
}

/// Whether its new version waits for files: 409 while it is being published or an archive is unpacked into it, and for a text.
fn free_to_change(site: &Site) -> Result<(), Problem> {
    let refusal = match &site.version {
        Some(_version) if site.has_whole_version() => Refusal::Text,
        Some(version) => match version.stage {
            Version::Publishing { .. } => Refusal::Publishing,
            Version::Filling => Refusal::Filling,
            Version::Draft => return Ok(()),
        },
        None => return Ok(()),
    };
    Err(Problem::with_detail(
        ProblemKind::Conflict,
        refusal.to_string(),
    ))
}

/// The id of a version that the database knows.
fn draft_id(version: &str) -> Result<DraftId, Problem> {
    DraftId::parse(version).map_err(|_no_id| no_version())
}

/// Runs `work` in a task of its own and waits for it. When the request goes away the task goes on.
pub(crate) async fn to_the_end<T: Send + 'static>(
    work: impl Future<Output = Result<T, Problem>> + Send + 'static,
) -> Result<T, Problem> {
    tokio::spawn(work)
        .await
        .map_err(|error| Problem::internal(&error))?
}

/// A changing request about files, which has neither a dry run nor an `ETag`: refused rather than ignored.
fn plain(parts: &Parts) -> Result<(), Problem> {
    let refused = |detail: &str| Err(Problem::with_detail(ProblemKind::BadRequest, detail));
    if crate::resource::write_query(parts)?.dry_run {
        return refused("a file has no dry run");
    }
    if preconditions(&parts.headers)? != Preconditions::default() {
        return refused("a file of a version has no ETag, so there is nothing to compare with");
    }
    Ok(())
}

/// The size an upload announces.
pub(crate) fn announced(parts: &Parts) -> Result<u64, Problem> {
    let Some(value) = parts.headers.get(CONTENT_LENGTH) else {
        return Err(Problem::with_detail(
            ProblemKind::LengthRequired,
            "an upload has to say its size in Content-Length",
        ));
    };
    value
        .to_str()
        .ok()
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| Problem::with_detail(ProblemKind::BadRequest, "Content-Length is no size"))
}

/// A file that somebody sends.
struct Upload {
    caller: Authentication,
    publisher: Publisher,
    site: i64,
    version: String,
    draft: DraftId,
    path: SafeRelPath,
    length: u64,
    body: Body,
    /// Given back when the task is over, not when the request is.
    _place: Held,
}

/// The answer to an upload whose body did not arrive.
pub(crate) fn broken(broken: Broken, limits: &UploadLimits) -> Problem {
    let refused = |detail: &str| Problem::with_detail(ProblemKind::BadRequest, detail);
    let slow = |detail: &str| Problem::with_detail(ProblemKind::Timeout, detail);
    match broken {
        Broken::Cut => refused("the file did not arrive whole"),
        Broken::TooLong => refused("the file is larger than Content-Length says"),
        Broken::Stalled => slow("nothing of the file arrived for a while"),
        Broken::TooSlow => slow("the file took too long"),
        Broken::Crawling => slow(&format!(
            "the file came too slowly: {} bytes a second are the least. With a slow connection send fewer files at once",
            limits.bytes_per_second
        )),
    }
}

/// The most that a file can add to its site: itself with this size, and all directories of its path.
fn needs(path: &SafeRelPath, length: u64) -> SiteUsage {
    let folders = path.as_str().matches('/').count();
    SiteUsage {
        bytes: length,
        files: 1,
        folders: u64::try_from(folders).unwrap_or(u64::MAX),
    }
}

/// Replaces the reservation of an upload by what the file did.
async fn settle(
    state: &AppState,
    version: &str,
    reserved: SiteUsage,
    change: UsageChange,
) -> Result<(), Problem> {
    let (version, now) = (version.to_owned(), state.now_millis());
    state
        .db(move |db| db.settle_upload(&version, &reserved, &change, now))
        .await
}

/// The limits that come with the room for a file, or why there is none.
fn reserved(room: UploadRoom, needs: SiteUsage, publisher: &Publisher) -> Result<Quotas, Problem> {
    match room {
        UploadRoom::Reserved(quotas) => Ok(quotas),
        UploadRoom::NotFound | UploadRoom::Refused(Refusal::NoVersion) => Err(no_version()),
        UploadRoom::Denied(denial) => Err(denied(denial)),
        UploadRoom::Refused(refusal) => Err(Problem::with_detail(
            ProblemKind::Conflict,
            refusal.to_string(),
        )),
        UploadRoom::StorageFull { most, used } => {
            let (needed, all) = (needs.storage(), publisher.all_sites());
            let how = publisher.how_to_make_room();
            Err(Problem::with_detail(
                ProblemKind::LimitReached,
                format!(
                    "{all} can take {most} bytes together, with the versions that are not published yet. They take {used}, and this file can take up to {needed} more: each file and each directory counts {BYTES_PER_ENTRY} bytes on top of its content. The version that is online counts until the new one replaces it, also when the new one is smaller. {how}"
                ),
            ))
        }
    }
}

/// Reserves room, stores the file, and replaces the reservation by what the store counted.
async fn store(state: AppState, upload: Upload) -> Result<FileWritten, Problem> {
    let hosting = Arc::clone(state.hosting());
    let files = hosting.files()?;
    let (site, length, now) = (upload.site, upload.length, state.now_millis());
    let (publisher, version) = (upload.publisher.clone(), upload.version.clone());
    let needs = needs(&upload.path, length);
    let room = state
        .db_as(&upload.caller, move |db| {
            let request = UploadRequest {
                site,
                draft: &version,
                filling: false,
                needs,
                now,
            };
            db.reserve_upload(&request, publisher.holder())
        })
        .await?;
    let quotas = reserved(room, needs, &upload.publisher)?;
    let limits = site_limits(&quotas);
    // A file that fits into no site must not take the room of others while it arrives.
    if length > limits.bytes {
        settle(&state, &upload.version, needs, UsageChange::default()).await?;
        return Err(storage_problem(
            &StorageError::Limit(LimitKind::Bytes),
            &limits,
        ));
    }
    let _room = match hosting.begin_room(needs).await {
        Ok(room) => room,
        Err(problem) => {
            settle(&state, &upload.version, needs, UsageChange::default()).await?;
            return Err(problem);
        }
    };
    let mut incoming = Incoming::new(upload.body, length, hosting.upload_limits());
    let stored = files
        .put(&upload.draft, &upload.path, limits, &mut incoming)
        .await;
    let change = match &stored {
        Ok(stored) => Some(difference(stored.change)),
        // Nobody knows whether the file is there. It counts until the version is published or dropped, or the app starts again.
        Err(StorageError::Io { .. }) => None,
        Err(_nothing_changed) => Some(UsageChange::default()),
    };
    // The file was counted when it was announced; now the directories that were made for it.
    let folders = match &stored {
        Ok(stored) => {
            let change = stored.change;
            change.after.folders.saturating_sub(change.before.folders)
        }
        // Nobody knows how many of them were there before the disk failed or was full.
        Err(StorageError::Io { .. } | StorageError::Full) => needs.folders,
        Err(_nothing_changed) => 0,
    };
    upload.publisher.count_entries(&state, folders);
    if let Some(change) = change {
        settle(&state, &upload.version, needs, change).await?;
    }
    let stored = stored.map_err(|error| {
        if let (StorageError::Source(_), Some(reason)) = (&error, incoming.broken()) {
            return broken(reason, &hosting.upload_limits());
        }
        if storage_problem(&error, &limits).kind() == ProblemKind::StorageUnavailable {
            hosting.note_failure("storing a file", &error);
        }
        storage_problem(&error, &limits)
    })?;
    let (before, after) = (stored.change.before, stored.change.after);
    Ok(FileWritten {
        result: if after.files > before.files {
            WriteChange::Created
        } else {
            WriteChange::Updated
        },
        file: FileDocument {
            path: upload.path.as_str().to_owned(),
            size: stored.size,
        },
        usage: noted(after).into(),
    })
}

pub(crate) async fn put_file(
    state: &AppState,
    (site, file): (SiteRef, VersionFile),
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let publisher = site.publisher(&parts)?;
    publisher.admit_file(state)?;
    plain(&parts)?;
    let (version, path) = file.checked()?;
    if ContentRule::of(&path).delivery(publisher.class()) == Delivery::Refuse {
        return Err(Problem::with_detail(
            ProblemKind::BadRequest,
            "no site can have a file of this type (docs/security/hosting.md, section 7)",
        ));
    }
    let length = announced(&parts)?;
    let _files = state.hosting().files()?;
    let draft = draft_id(&version)?;
    let (reader, wanted) = (publisher.clone(), version.clone());
    let site = run(state, move |db| find_version(db, &reader, &wanted)).await?;
    let upload = Upload {
        _place: publisher.begin_upload(state.hosting())?,
        caller: Authentication::of(&parts),
        publisher,
        site: site.id,
        version,
        draft,
        path,
        length,
        body,
    };
    let written = to_the_end(store(state.clone(), upload)).await?;
    let status = if written.result == WriteChange::Created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, axum::Json(written)).into_response())
}

/// `PUT /api/v1/sites/{domain}/{name}/versions/{version}/files/{path}`.
#[utoipa::path(
    put,
    path = "/api/v1/sites/{domain}/{name}/versions/{version}/files/{path}",
    tag = "sites",
    operation_id = "putSiteFile",
    params(
        FileKey,
        ("Content-Length" = u64, Header, description = "The size of the file; nothing is taken without it"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "The file as it is. Its type follows from its name, whatever Content-Type says"),
    responses(
        (status = 200, description = "The file replaced one of the same name", body = FileWritten),
        (status = 201, description = "The file is new", body = FileWritten),
        (status = 400, description = "No file can have this name or this type, or the file did not arrive as announced; also for dry_run=true, If-Match and If-None-Match, which files do not have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site, or it has no such version", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site or the account would have too much (limit-reached; a file that is replaced counts until the new one is there), the name collides with one that is there, or the version is being published or an archive is being unpacked into it (conflict), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 411, description = "No Content-Length", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many uploads at once, of the account or in all, or too many files in a short time, where directories and what came out of archives count too; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used or has no room to spare (storage-unavailable), or the file came too slowly (timeout)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_site_file(
    State(state): State<AppState>,
    key: Result<Path<FileKey>, PathRejection>,
    request: Request<Body>,
) -> Response {
    let written = match key {
        Ok(Path(key)) => put_file(&state, key.split(), request).await,
        Err(_rejected) => Err(no_text()),
    };
    written.unwrap_or_else(IntoResponse::into_response)
}

pub(crate) async fn delete_file(
    state: &AppState,
    (site, file): (SiteRef, VersionFile),
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let publisher = site.publisher(&parts)?;
    publisher.admit_file(state)?;
    plain(&parts)?;
    let (version, path) = file.checked()?;
    let _files = state.hosting().files()?;
    let draft = draft_id(&version)?;
    let (reader, wanted) = (publisher.clone(), version.clone());
    // As a write: the session, token or key has to be there still.
    let site = write(state, &parts, move |db| {
        db.check_caller().map_err(failed)?;
        find_version(db, &reader, &wanted)
    })
    .await?;
    free_to_change(&site)?;
    let place = publisher.begin_call(state.hosting())?;
    let state = state.clone();
    let written = to_the_end(async move {
        let _place = place;
        let hosting = Arc::clone(state.hosting());
        let changed = hosting
            .files()?
            .delete(&draft, &path)
            .await
            .map_err(|error| {
                hosting.note_failure("deleting a file", &error);
                storage_problem(&error, &stuffcloud_storage::Limits::NONE)
            })?;
        let change = difference(changed);
        settle(&state, &version, SiteUsage::default(), change).await?;
        if change == UsageChange::default() {
            return Err(Problem::with_detail(
                ProblemKind::NotFound,
                "the version has no such file",
            ));
        }
        Ok(FileWritten {
            result: WriteChange::Deleted,
            file: FileDocument {
                path: path.as_str().to_owned(),
                size: changed.before.bytes.saturating_sub(changed.after.bytes),
            },
            usage: noted(changed.after).into(),
        })
    })
    .await?;
    Ok(axum::Json(written).into_response())
}

/// `DELETE /api/v1/sites/{domain}/{name}/versions/{version}/files/{path}`.
#[utoipa::path(
    delete,
    path = "/api/v1/sites/{domain}/{name}/versions/{version}/files/{path}",
    tag = "sites",
    operation_id = "deleteSiteFile",
    params(
        FileKey,
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Removed", body = FileWritten),
        (status = 400, description = "No file can have this name; also for dry_run=true, If-Match and If-None-Match, which files do not have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site, it has no such version, or that has no such file", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The version is being published or an archive is being unpacked into it (conflict), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, of the account or in all, or too many files in a short time, where directories and what came out of archives count too; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_site_file(
    State(state): State<AppState>,
    key: Result<Path<FileKey>, PathRejection>,
    request: Request<Body>,
) -> Response {
    let written = match key {
        Ok(Path(key)) => delete_file(&state, key.split(), request).await,
        Err(_rejected) => Err(no_text()),
    };
    written.unwrap_or_else(IntoResponse::into_response)
}

/// The query of a list of files.
fn file_query(parts: &Parts) -> Result<FileQuery, Problem> {
    FileQuery::parse(parts.uri.query())
        .map_err(|error| Problem::with_detail(ProblemKind::BadRequest, error.to_string()))
}

async fn list_tree(
    state: &AppState,
    place: Held,
    tree: Tree,
    query: FileQuery,
) -> Result<Response, Problem> {
    let hosting = Arc::clone(state.hosting());
    let page = to_the_end(async move {
        let _place = place;
        let limit = NonZeroUsize::new(query.limit.into()).unwrap_or(NonZeroUsize::MIN);
        let page = hosting
            .files()?
            .page(&tree, query.after.as_deref(), limit)
            .await;
        match page {
            Ok(page) => Ok(page.into()),
            // Deleted meanwhile, or somebody took the files away.
            Err(StorageError::SiteNotFound) => Ok(FileList::NONE),
            Err(error) => {
                hosting.note_failure("listing files", &error);
                Err(storage_problem(&error, &stuffcloud_storage::Limits::NONE))
            }
        }
    })
    .await?;
    Ok(axum::Json(page).into_response())
}

pub(crate) async fn version_files(
    state: &AppState,
    (site, version): (SiteRef, String),
    parts: &Parts,
) -> Result<Response, Problem> {
    let publisher = site.publisher(parts)?;
    let draft = draft_id(&version)?;
    let query = file_query(parts)?;
    let reader = publisher.clone();
    let _site = run(state, move |db| find_version(db, &reader, &version)).await?;
    let place = publisher.begin_call(state.hosting())?;
    list_tree(state, place, Tree::Draft(draft), query).await
}

/// `GET /api/v1/sites/{domain}/{name}/versions/{version}/files`.
#[utoipa::path(
    get,
    path = "/api/v1/sites/{domain}/{name}/versions/{version}/files",
    tag = "sites",
    operation_id = "listVersionFiles",
    params(
        VersionKey,
        ("after" = Option<String>, Query, description = "Continue after the file with this path (`next` of the page before)"),
        ("limit" = Option<u16>, Query, description = "Files per page, 1 to 200; default 50"),
    ),
    responses(
        (status = 200, description = "A page of the files of the version, by path", body = FileList),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site, or it has no such version", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The version is gone from the storage, as while it is being published (conflict), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, of the account or in all; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_version_files(
    State(state): State<AppState>,
    Path(key): Path<VersionKey>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    version_files(&state, key.split(), &parts)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

pub(crate) async fn site_files(
    state: &AppState,
    site: SiteRef,
    parts: &Parts,
) -> Result<Response, Problem> {
    let publisher = site.publisher(parts)?;
    let query = file_query(parts)?;
    let reader = publisher.clone();
    let site = run(state, move |db| reader.find(db)).await?;
    let _files = state.hosting().files()?;
    // What the store has under the name of a site that was never published is not of this site: maybe an older copy of the
    // database was brought back, and somebody else has the name now.
    // Those of a text that was read are gone, or about to be.
    if !is_published(&site) {
        return Ok(axum::Json(FileList::NONE).into_response());
    }
    let stored =
        SiteKey::new(site.site_base(), &site.name).map_err(|error| Problem::internal(&error))?;
    let place = publisher.begin_call(state.hosting())?;
    list_tree(state, place, Tree::Site(stored), query).await
}

/// `GET /api/v1/sites/{domain}/{name}/files`.
#[utoipa::path(
    get,
    path = "/api/v1/sites/{domain}/{name}/files",
    tag = "sites",
    operation_id = "listSiteFiles",
    params(
        SiteKeyPath,
        ("after" = Option<String>, Query, description = "Continue after the file with this path (`next` of the page before)"),
        ("limit" = Option<u16>, Query, description = "Files per page, 1 to 200; default 50"),
    ),
    responses(
        (status = 200, description = "A page of the files of the published version, by path; none while there is no such version", body = FileList),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, of the account or in all; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_site_files(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    site_files(&state, SiteRef::Named(key), &parts)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// Makes the draft that the database has noted. The version may have been dropped meanwhile, or the site deleted, and the
/// store keeper may have been there before the draft was: so whoever makes it looks again and takes it away.
async fn make_draft(state: &AppState, site: i64, draft: &DraftId) -> Result<(), Problem> {
    let files = state.hosting().files()?;
    let version = draft.as_str().to_owned();
    if let Err(error) = files.create(draft).await {
        state.hosting().note_failure("starting a version", &error);
        let ctx = WriteContext {
            now: state.now_millis(),
            actor: None,
            dry_run: false,
        };
        let _dropped = state
            .db(move |db| db.drop_version(site, &version, Whose::Everybody, &ctx))
            .await?;
        state.hosting().wake();
        return Err(storage_problem(&error, &stuffcloud_storage::Limits::NONE));
    }
    let now = state
        .db(move |db| db.site_by_id(site, Whose::Everybody))
        .await?;
    let still_there = now
        .and_then(|site| site.version)
        .is_some_and(|version| version.draft == draft.as_str());
    if still_there {
        return Ok(());
    }
    if let Err(error) = files.discard(draft).await {
        state.hosting().note_failure("dropping a version", &error);
    }
    Err(no_version())
}

pub(crate) async fn start(
    state: &AppState,
    site: SiteRef,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let publisher = site.publisher(&parts)?;
    publisher.admit_write(state)?;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let _files = state.hosting().files()?;
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|error| Problem::internal(&error))?;
    let draft = DraftId::from_bytes(bytes);
    let place = publisher.begin_call(state.hosting())?;
    let state = state.clone();
    let started = to_the_end(async move {
        let _place = place;
        // Its directory.
        let folder = SiteUsage {
            folders: 1,
            ..SiteUsage::default()
        };
        let _room = state.hosting().begin_room(folder).await?;
        let version = draft.as_str().to_owned();
        let (site, started) = write(&state, &parts, move |db| {
            let before = publisher.find(db)?;
            let target = SiteTarget {
                id: before.id,
                preconditions: Some(&preconditions),
            };
            let step = db
                .start_version(target, &version, publisher.holder(), &ctx)
                .map_err(failed)?;
            let (change, site) = stepped(step, || publisher.unknown())?;
            let answer = written(change.into(), Some(&before), Some(&site), View::Own, &ctx)?;
            Ok((site.id, answer))
        })
        .await?;
        if !started.dry_run {
            make_draft(&state, site, &draft).await?;
        }
        Ok(started)
    })
    .await?;
    let status = if started.dry_run {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let mut answer = response(started);
    *answer.status_mut() = status;
    Ok(answer)
}

/// `POST /api/v1/sites/{domain}/{name}/versions`.
#[utoipa::path(
    post,
    path = "/api/v1/sites/{domain}/{name}/versions",
    tag = "sites",
    operation_id = "startSiteVersion",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing. The id of the version in the answer is an example"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "A dry run", body = SiteWritten),
        (status = 201, description = "The site has a new, empty version: `meta.version.id`. What is published stays as it is until the version is", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host there any more, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site has a new version already (conflict), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, of the account or in all, or too many changes to the sites of the account in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used, or has no room to spare", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn start_site_version(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    start(&state, SiteRef::Named(key), request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

pub(crate) async fn drop_version(
    state: &AppState,
    (site, version): (SiteRef, String),
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let publisher = site.publisher(&parts)?;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let answer = write(state, &parts, move |db| {
        let before = find_version(db, &publisher, &version)?;
        let target = SiteTarget {
            id: before.id,
            preconditions: Some(&preconditions),
        };
        let step = db
            .drop_version(target, &version, publisher.whose(), &ctx)
            .map_err(failed)?;
        let (change, site) = stepped(step, || publisher.unknown())?;
        written(change.into(), Some(&before), Some(&site), View::Own, &ctx)
    })
    .await?;
    if !answer.dry_run {
        state.hosting().wake();
    }
    Ok(response(answer))
}

/// `DELETE /api/v1/sites/{domain}/{name}/versions/{version}`.
#[utoipa::path(
    delete,
    path = "/api/v1/sites/{domain}/{name}/versions/{version}",
    tag = "sites",
    operation_id = "dropSiteVersion",
    params(
        VersionKey,
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "The version and its files are gone (or a dry run). What is published stays", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site, or it has no such version", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The version is being published (conflict)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn drop_site_version(
    State(state): State<AppState>,
    Path(key): Path<VersionKey>,
    request: Request<Body>,
) -> Response {
    drop_version(&state, key.split(), request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// A publish that somebody asks for.
struct Publish {
    parts: Parts,
    publisher: Publisher,
    version: String,
    draft: DraftId,
    preconditions: Preconditions,
    lifetime: Option<Lifetime>,
    ctx: WriteContext,
}

/// Begins the publish in the database. Without a chosen lifetime a site that needs an end gets the default one.
fn begin(db: &Database, wanted: &Publish) -> Result<(Site, Change, Site), Problem> {
    let before = find_version(db, &wanted.publisher, &wanted.version)?;
    let target = SiteTarget {
        id: before.id,
        preconditions: Some(&wanted.preconditions),
    };
    let (holder, ctx) = (wanted.publisher.holder(), &wanted.ctx);
    let begin = |lifetime| {
        db.begin_publish(target, &wanted.version, lifetime, holder, ctx)
            .map_err(failed)
    };
    let mut step = begin(wanted.lifetime)?;
    if wanted.lifetime.is_none() && step == SiteStep::Refused(Refusal::NeedsEnd) {
        let default = db.lifetimes().map_err(failed)?.default_lifetime;
        step = begin(Some(Lifetime::Preset(default)))?;
    }
    let (change, site) = stepped(step, || wanted.publisher.unknown())?;
    Ok((before, change, site))
}

/// The whole publish, in the task that goes on when the request goes away.
async fn publish(state: AppState, wanted: Publish) -> Result<SiteWritten, Problem> {
    let hosting = Arc::clone(state.hosting());
    let files = hosting.files()?;
    let (reader, version) = (wanted.publisher.clone(), wanted.version.clone());
    let site = run(&state, move |db| find_version(db, &reader, &version)).await?;
    if site
        .version
        .as_ref()
        .is_some_and(|version| version.stage == Version::Filling)
    {
        free_to_change(&site)?;
    }
    let Some(_place) = hosting.begin_publish(site.id) else {
        return Err(Problem::with_detail(
            ProblemKind::Conflict,
            Refusal::Publishing.to_string(),
        ));
    };
    // From the moment the database has begun, a draft that is not in the store counts as published. So it has to be there.
    let usage = match files.usage(&Tree::Draft(wanted.draft.clone())).await {
        Ok(usage) => usage,
        Err(error) => {
            hosting.note_failure("publishing a site", &error);
            return Err(storage_problem(&error, &stuffcloud_storage::Limits::NONE));
        }
    };
    if usage.files == 0 {
        return Err(Problem::with_detail(
            ProblemKind::Conflict,
            "the version has no files",
        ));
    }
    let (ctx, version, publisher) = (
        wanted.ctx.clone(),
        wanted.version.clone(),
        wanted.publisher.clone(),
    );
    let parts = wanted.parts.clone();
    let (before, change, begun) = write(&state, &parts, move |db| begin(db, &wanted)).await?;
    if ctx.dry_run {
        return written(change.into(), Some(&before), Some(&begun), View::Own, &ctx);
    }
    let step = carry_out(&state, files, &begun, &version).await?;
    let (change, site) = stepped(step, || publisher.unknown())?;
    written(change.into(), Some(&before), Some(&site), View::Own, &ctx)
}

pub(crate) async fn publish_version(
    state: &AppState,
    (site, version): (SiteRef, String),
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let publisher = site.publisher(&parts)?;
    publisher.admit_write(state)?;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let request: PublishRequest = parse_body(&parts, body).await?;
    let wanted = Publish {
        draft: draft_id(&version)?,
        lifetime: request.chosen(),
        parts,
        publisher,
        version,
        preconditions,
        ctx,
    };
    let place = wanted.publisher.begin_call(state.hosting())?;
    let state = state.clone();
    let online = to_the_end(async move {
        let _place = place;
        publish(state, wanted).await
    });
    Ok(response(online.await?))
}

/// `POST /api/v1/sites/{domain}/{name}/versions/{version}/publish`.
#[utoipa::path(
    post,
    path = "/api/v1/sites/{domain}/{name}/versions/{version}/publish",
    tag = "sites",
    operation_id = "publishSiteVersion",
    params(
        VersionKey,
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = PublishRequest, description = "The lifetime, or `{}`"),
    responses(
        (status = 200, description = "Online, in one step instead of what was there (or a dry run)", body = SiteWritten),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host such a site there any more, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site, or it has no such version", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The version has no files, is being published or an archive is being unpacked into it (conflict), it has more than a site can have now (limit-reached), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "No such lifetime, or one the site cannot have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, of the account or in all, or too many changes to the sites of the account in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites failed. When `meta.version.state` of the site is `publishing`, the server repeats the publish until it is done", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn publish_site_version(
    State(state): State<AppState>,
    Path(key): Path<VersionKey>,
    request: Request<Body>,
) -> Response {
    publish_version(&state, key.split(), request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
