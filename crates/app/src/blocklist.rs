//! What no site may have (H-11, #55, ADR 0084): `/api/v1/admin/blocklist`, and what `stuffcloud-app blocklist ...` shares with it. The check of
//! what people publish is in `crate::content_check`.
//!
//! - Reading needs `admin:blocklist:read`, everything else `admin:blocklist:write`. Moderators have both without being an admin.
//! - **An entry is its own key**, so whoever names it in a path has to encode it: `path:*/wp-login.html` has a `/`.
//! - The entries of a site that was blocked are here like all others, and say which site it was. All of them go with one request, also when the
//!   site is deleted.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;
use stuffcloud_core::blocklist::{BlocklistEntry, BlocklistQuery, EntryKey, EntryKind};
use stuffcloud_core::body::canonical;
use stuffcloud_db::{
    BLOCKLIST_KIND, Database, DeleteOutcome, EntryWrite, Preconditions, PutOutcome, Stored,
    WriteContext,
};
use utoipa::ToSchema;

use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::reports::{bad_query, json};
use crate::resource::{
    Envelope, FieldChange, ResourceMeta, WriteChange, changes, not_found, parse_document,
    plain_meta, precondition_failed, preconditions, read_body, require_json, resource_query,
};
use crate::sites::{failed, site_id};
use crate::state::AppState;
use crate::token_api::{
    run, with_etag, write, write_context, write_context_with, written_response,
};

/// The list below `/api/v1`.
pub const BLOCKLIST_PATH: &str = "/admin/blocklist";
/// One entry below `/api/v1`.
pub const BLOCKLIST_ENTRY_PATH: &str = "/admin/blocklist/{entry}";
/// What the list has from one site; below `/api/v1`.
pub const BLOCKLIST_SITE_PATH: &str = "/admin/blocklist/sites/{site}";

/// An entry as `GET` returns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct BlocklistEntryDocument {
    /// The entry itself: `sha256:` and the hash of a file, `path:` and a pattern for the whole path of a file, or `text:` and a text that a file
    /// contains.
    #[schema(example = "path:*/wp-login.html")]
    pub entry: String,
    /// What the entry is about; absent for one that this version cannot read and that blocks nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<EntryKind>,
    /// The writable fields.
    #[serde(flatten)]
    pub body: BlocklistEntry,
    /// Read-only facts.
    pub meta: ResourceMeta,
}

/// How many entries of a kind there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct EntryCount {
    /// The kind.
    pub kind: EntryKind,
    /// How many there are.
    pub count: u32,
    /// How many there can be.
    pub most: u32,
}

/// `GET /api/v1/admin/blocklist`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct BlocklistPage {
    /// The entries, by id.
    pub entries: Vec<BlocklistEntryDocument>,
    /// The `after` of the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    /// How many there are of each kind, whatever the query asks for.
    pub counts: Vec<EntryCount>,
}

/// What a write of an entry did.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct BlocklistWritten {
    /// What happened.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// Every field that changed (or would change).
    pub diff: Vec<FieldChange>,
    /// The entry after the write; absent after a delete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<Envelope<BlocklistEntry>>,
}

/// The answer to the removal of all that the list has from a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct SiteContentAllowed {
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// How many entries went.
    pub removed: u64,
}

fn body(key: &str, stored: &Stored) -> Result<BlocklistEntry, Problem> {
    serde_json::from_str(&stored.body)
        .map_err(|error| Problem::unreadable(BLOCKLIST_KIND, key, &error))
}

fn document(key: String, stored: &Stored) -> Result<BlocklistEntryDocument, Problem> {
    Ok(BlocklistEntryDocument {
        kind: EntryKey::parse(&key).ok().map(|key| key.kind()),
        body: body(&key, stored)?,
        meta: plain_meta(stored)?,
        entry: key,
    })
}

/// A page of the list.
///
/// # Errors
///
/// 500.
pub(crate) fn list(db: &Database, query: &BlocklistQuery) -> Result<BlocklistPage, Problem> {
    let page = db.blocklist_page(query).map_err(failed)?;
    let counts = db.blocklist_counts().map_err(failed)?;
    Ok(BlocklistPage {
        entries: page
            .entries
            .into_iter()
            .map(|(key, stored)| document(key, &stored))
            .collect::<Result<_, _>>()?,
        next: page.next,
        counts: counts
            .into_iter()
            .map(|(kind, count, most)| EntryCount { kind, count, most })
            .collect(),
    })
}

/// One entry.
///
/// # Errors
///
/// 404, 500.
pub(crate) fn read(db: &Database, key: &str) -> Result<BlocklistEntryDocument, Problem> {
    let stored = db.get(BLOCKLIST_KIND, key).map_err(failed)?;
    let stored = stored.ok_or_else(|| not_found(BLOCKLIST_KIND, key))?;
    document(key.to_owned(), &stored)
}

/// Creates or replaces an entry.
///
/// # Errors
///
/// 400 for what is no entry, 409 when there are too many, 412, 500.
pub(crate) fn put(
    db: &Database,
    key: &str,
    entry: &BlocklistEntry,
    managed: Option<bool>,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<BlocklistWritten, Problem> {
    let parsed = EntryKey::parse(key).map_err(|error| {
        Problem::with_detail(
            ProblemKind::BadRequest,
            format!("{key:?} is no entry of the blocklist: {error}"),
        )
    })?;
    let outcome = match db
        .put_blocklist_entry(&parsed, entry, managed, preconditions, ctx)
        .map_err(failed)?
    {
        EntryWrite::Stored(outcome) => *outcome,
        EntryWrite::Full(most) => {
            return Err(Problem::with_detail(
                ProblemKind::LimitReached,
                format!(
                    "the blocklist can have {most} entries of the kind {:?}, and there is no room for one more; remove some first",
                    parsed.kind().as_str()
                ),
            ));
        }
    };
    let written = match outcome {
        PutOutcome::Written(written) => written,
        PutOutcome::PreconditionFailed { .. } => return Err(precondition_failed()),
        // The other outcomes are about settings and secrets.
        _ => {
            return Err(Problem::internal(&"an entry of the blocklist was refused"));
        }
    };
    let after: Value =
        serde_json::from_str(&canonical(entry)).map_err(|error| Problem::internal(&error))?;
    Ok(BlocklistWritten {
        result: written.change.into(),
        dry_run: ctx.dry_run,
        diff: changes::<BlocklistEntry>(
            written.previous.as_ref(),
            Some((&after, written.current.managed)),
        ),
        resource: Some(Envelope {
            body: entry.clone(),
            meta: plain_meta(&written.current)?,
        }),
    })
}

/// Removes an entry.
///
/// # Errors
///
/// 404, 412, 500.
pub(crate) fn delete(
    db: &Database,
    key: &str,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<BlocklistWritten, Problem> {
    let previous = match db
        .delete(BLOCKLIST_KIND, key, preconditions, ctx)
        .map_err(failed)?
    {
        DeleteOutcome::Deleted { previous, .. } => previous,
        DeleteOutcome::NotFound => return Err(not_found(BLOCKLIST_KIND, key)),
        DeleteOutcome::PreconditionFailed { .. } => return Err(precondition_failed()),
    };
    Ok(BlocklistWritten {
        result: WriteChange::Deleted,
        dry_run: ctx.dry_run,
        diff: changes::<BlocklistEntry>(Some(&previous), None),
        resource: None,
    })
}

/// Removes all that the list has from one site.
///
/// # Errors
///
/// 500.
pub(crate) fn allow_site(
    db: &Database,
    site: i64,
    ctx: &WriteContext,
) -> Result<SiteContentAllowed, Problem> {
    let removed = db.allow_site_content(site, ctx).map_err(failed)?;
    Ok(SiteContentAllowed {
        dry_run: ctx.dry_run,
        removed: u64::try_from(removed).unwrap_or(u64::MAX),
    })
}

/// `GET /api/v1/admin/blocklist`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/blocklist",
    tag = "moderation",
    operation_id = "listBlocklist",
    params(
        ("kind" = Option<String>, Query, description = "`sha256`, `path` or `text`: only entries of this kind"),
        ("limit" = Option<u16>, Query, description = "Entries on the page, 1 to 200 (default 50)"),
        ("after" = Option<i64>, Query, description = "Continue after this entry (`next` of the page before)"),
    ),
    responses(
        (status = 200, description = "A page of what no site may have", body = BlocklistPage),
        (status = 400, description = "Invalid query (an unknown or repeated parameter, a value that is not allowed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:blocklist:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_blocklist(State(state): State<AppState>, request: Request<Body>) -> Response {
    let query = match BlocklistQuery::parse(request.uri().query()) {
        Ok(query) => query,
        Err(error) => return bad_query(error).into_response(),
    };
    json(run(&state, move |db| list(db, &query)).await)
}

/// `GET /api/v1/admin/blocklist/{entry}`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/blocklist/{entry}",
    tag = "moderation",
    operation_id = "getBlocklistEntry",
    params(("entry" = String, Path, description = "The entry, percent-encoded: `sha256:<hash>`, `path:<pattern>` or `text:<text>`")),
    responses(
        (status = 200, description = "The entry", body = BlocklistEntryDocument, headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:blocklist:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such entry", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_blocklist_entry(
    State(state): State<AppState>,
    Path(entry): Path<String>,
) -> Response {
    match run(&state, move |db| read(db, &entry)).await {
        Ok(document) => {
            let etag = document.meta.etag.clone();
            with_etag(StatusCode::OK, document, &etag)
        }
        Err(problem) => problem.into_response(),
    }
}

async fn put_inner(
    state: &AppState,
    key: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let query = resource_query(&parts)?;
    let ctx = write_context_with(state, &parts, query.dry_run)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    let entry: BlocklistEntry = parse_document(&read_body(&parts, body).await?)?;
    let written = write(state, &parts, move |db| {
        put(db, &key, &entry, query.managed, &preconditions, &ctx)
    })
    .await?;
    let etag = written
        .resource
        .as_ref()
        .map(|resource| resource.meta.etag.clone());
    Ok(written_response(
        written.result,
        written.dry_run,
        etag,
        written,
    ))
}

/// `PUT /api/v1/admin/blocklist/{entry}`.
#[utoipa::path(
    put,
    path = "/api/v1/admin/blocklist/{entry}",
    tag = "moderation",
    operation_id = "putBlocklistEntry",
    params(
        ("entry" = String, Path, description = "The entry, percent-encoded: `sha256:<hash>` (of the content of a file), `path:<pattern>` (the whole path of a file; `*` stands for anything, also for `/`) or `text:<text>` (a text that a file contains). In lower case: paths and texts are compared without the case of ASCII letters"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set or clear the mark \"managed as code\"; without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = BlocklistEntry, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = BlocklistWritten),
        (status = 201, description = "Created. Nothing with such a file is published from now on; what is online stays online", body = BlocklistWritten),
        (status = 400, description = "Malformed body, header or query, or this is no entry", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:blocklist:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The list has as many entries of this kind as it can have (limit-reached)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_blocklist_entry(
    State(state): State<AppState>,
    Path(entry): Path<String>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, entry, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn delete_inner(
    state: &AppState,
    key: String,
    request: Request<Body>,
) -> Result<BlocklistWritten, Problem> {
    let (parts, _body) = request.into_parts();
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    write(state, &parts, move |db| {
        delete(db, &key, &preconditions, &ctx)
    })
    .await
}

/// `DELETE /api/v1/admin/blocklist/{entry}`.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/blocklist/{entry}",
    tag = "moderation",
    operation_id = "deleteBlocklistEntry",
    params(
        ("entry" = String, Path, description = "The entry, percent-encoded"),
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Delete only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Gone (or a dry run). What was refused because of it can be published again", body = BlocklistWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:blocklist:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such entry", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_blocklist_entry(
    State(state): State<AppState>,
    Path(entry): Path<String>,
    request: Request<Body>,
) -> Response {
    json(delete_inner(&state, entry, request).await)
}

async fn allow_inner(
    state: &AppState,
    site: &str,
    request: Request<Body>,
) -> Result<SiteContentAllowed, Problem> {
    let (parts, _body) = request.into_parts();
    let ctx = write_context(state, &parts)?;
    let site = site_id(site)?;
    write(state, &parts, move |db| allow_site(db, site, &ctx)).await
}

/// `DELETE /api/v1/admin/blocklist/sites/{site}`.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/blocklist/sites/{site}",
    tag = "moderation",
    operation_id = "allowSiteContent",
    params(
        ("site" = String, Path, description = "The id of the site, which may be deleted"),
        ("dry_run" = Option<bool>, Query, description = "Count only, change nothing"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Every entry whose `site` is this one is gone (or a dry run), also when there was none. A block of the site itself stays", body = SiteContentAllowed),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:blocklist:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "This is no id of a site", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn allow_site_content(
    State(state): State<AppState>,
    Path(site): Path<String>,
    request: Request<Body>,
) -> Response {
    json(allow_inner(&state, &site, request).await)
}
