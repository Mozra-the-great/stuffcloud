//! The sites that moderators took offline (H-11, #55, ADR 0082 and 0084): `/api/v1/admin/site-blocks`, and what `stuffcloud-app site-block ...`
//! shares with it.
//!
//! - **A block is a resource of its own with the id of the site as its key.** `PUT` blocks a site without any report, or changes what is said about
//!   its block; `DELETE` ends it. It has its own entity tag, and that of the site has nothing to do with it.
//! - **The owner reads the message and nothing else of it.** The note and what is noted about an appeal are for moderators.
//! - With `block_content` the content of the site is on the blocklist a moment later (`crate::content_check`), and off it when the block ends.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::request::Parts;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::body::Writable;
use stuffcloud_core::moderation::{BlockQuery, SiteBlock};
use stuffcloud_db::{
    BlockEnd, BlockWrite, Database, Preconditions, Site, WriteContext, block_etag,
};
use utoipa::ToSchema;

use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::reports::{AppealDocument, ReportedSite, bad_query, json};
use crate::resource::{
    FieldChange, WriteChange, diff, not_found, parse_document, precondition_failed, preconditions,
    read_body, require_json, rfc3339,
};
use crate::sites::{SITE, failed, site_id};
use crate::state::AppState;
use crate::token_api::{run, with_etag, write, write_context, written_response};

/// The blocked sites below `/api/v1`.
pub const SITE_BLOCKS_PATH: &str = "/admin/site-blocks";
/// The block of one site below `/api/v1`.
pub const SITE_BLOCK_PATH: &str = "/admin/site-blocks/{site}";

/// `GET /api/v1/admin/site-blocks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SiteBlockList {
    /// The blocked sites, by id. `GET /api/v1/admin/site-blocks/{site}` says what is noted about one.
    pub sites: Vec<ReportedSite>,
    /// The `after` of the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    /// The ids of blocked sites on this page that cannot be read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<i64>,
}

/// The answer to the end of a block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SiteBlockEnded {
    /// Whether this was a dry run (then it is still blocked).
    pub dry_run: bool,
    /// The site as it is now (or would be). It is online when its `state` is `published` and nothing else keeps it offline.
    pub site: ReportedSite,
}

/// The read-only facts of a block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SiteBlockMeta {
    /// The strong entity tag of the block, exactly as in the `ETag` header (with quotes).
    pub etag: String,
    /// Since when (RFC 3339, UTC).
    pub blocked_since: String,
    /// What the owner of the site says against it; absent: nothing yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appeal: Option<AppealDocument>,
    /// The site.
    pub site: ReportedSite,
}

/// The block of a site as `GET` returns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SiteBlockDocument {
    /// The writable fields.
    #[serde(flatten)]
    pub block: SiteBlock,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: SiteBlockMeta,
}

/// What a write of a block did.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SiteBlockWritten {
    /// What happened.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// Every field that changed (or would change).
    pub diff: Vec<FieldChange>,
    /// The block after the write.
    pub resource: SiteBlockDocument,
}

fn not_blocked(id: i64) -> Problem {
    Problem::with_detail(
        ProblemKind::NotFound,
        format!("there is no blocked {SITE} {id}"),
    )
}

/// The block of a site; `None`: it is not blocked.
fn document(site: &Site, owner: Option<String>) -> Result<Option<SiteBlockDocument>, Problem> {
    let (Some(blocked), Some(etag)) = (&site.blocked, block_etag(site)) else {
        return Ok(None);
    };
    Ok(Some(SiteBlockDocument {
        block: blocked.block.clone(),
        meta: SiteBlockMeta {
            etag: format!("\"{etag}\""),
            blocked_since: rfc3339(blocked.at)?,
            appeal: AppealDocument::of(site)?,
            site: ReportedSite::new(site, owner)?,
        },
    }))
}

/// The site in a path or an argument: its id, or its address, which always has a dot. A moderator who has seen a site knows only that.
///
/// # Errors
///
/// 404, 500.
pub(crate) fn site_of(db: &Database, text: &str) -> Result<i64, Problem> {
    if text.contains('.') {
        let host = text.to_ascii_lowercase();
        let found = db.site_by_address(&host).map_err(failed)?;
        return found.ok_or_else(|| not_found(SITE, text));
    }
    site_id(text)
}

/// The login name of the owner of a site.
fn owner_of(db: &Database, site: &Site) -> Result<Option<String>, Problem> {
    let user = site.owner_id.map(|id| db.user(id)).transpose();
    Ok(user.map_err(failed)?.flatten().map(|user| user.login))
}

/// A page of the blocked sites.
///
/// # Errors
///
/// 500.
pub(crate) fn blocks(db: &Database, query: &BlockQuery) -> Result<SiteBlockList, Problem> {
    let page = db.blocked_sites(query).map_err(failed)?;
    Ok(SiteBlockList {
        sites: page
            .sites
            .into_iter()
            .map(|(site, owner)| ReportedSite::new(&site, owner))
            .collect::<Result<_, _>>()?,
        next: page.next,
        unreadable: page.unreadable,
    })
}

/// The block of one site.
///
/// # Errors
///
/// 404 (also when it is not blocked), 500.
pub(crate) fn read(db: &Database, id: i64) -> Result<SiteBlockDocument, Problem> {
    let (site, owner) = db
        .site_for_moderators(id)
        .map_err(failed)?
        .ok_or_else(|| not_blocked(id))?;
    document(&site, owner)?.ok_or_else(|| not_blocked(id))
}

/// Blocks a site, or changes what is said about its block.
///
/// # Errors
///
/// 404, 412, 500.
pub(crate) fn put(
    db: &Database,
    id: i64,
    block: &SiteBlock,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<SiteBlockWritten, Problem> {
    let (change, previous, site) = match db
        .put_site_block(id, block, preconditions, ctx)
        .map_err(failed)?
    {
        BlockWrite::Written {
            change,
            previous,
            site,
        } => (change, previous, site),
        BlockWrite::NotFound => return Err(not_found(SITE, &id.to_string())),
        BlockWrite::PreconditionFailed => return Err(precondition_failed()),
    };
    let value =
        |block: &SiteBlock| serde_json::to_value(block).map_err(|error| Problem::internal(&error));
    let before = previous.as_ref().map(value).transpose()?;
    let owner = owner_of(db, &site)?;
    Ok(SiteBlockWritten {
        result: change.into(),
        dry_run: ctx.dry_run,
        diff: diff(SiteBlock::FIELDS, before.as_ref(), Some(&value(block)?)),
        resource: document(&site, owner)?.ok_or_else(|| not_blocked(id))?,
    })
}

/// Ends the block of a site.
///
/// # Errors
///
/// 404 (also when it is not blocked), 412, 500.
pub(crate) fn end_block(
    db: &Database,
    id: i64,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<SiteBlockEnded, Problem> {
    let site = match db
        .remove_site_block(id, preconditions, ctx)
        .map_err(failed)?
    {
        BlockEnd::Ended(site) => site,
        BlockEnd::NotFound => return Err(not_blocked(id)),
        BlockEnd::PreconditionFailed => return Err(precondition_failed()),
    };
    let owner = owner_of(db, &site)?;
    Ok(SiteBlockEnded {
        dry_run: ctx.dry_run,
        site: ReportedSite::new(&site, owner)?,
    })
}

/// `GET /api/v1/admin/site-blocks`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/site-blocks",
    tag = "moderation",
    operation_id = "listSiteBlocks",
    params(
        ("appealed" = Option<bool>, Query, description = "`true`: only those whose owner has sent an appeal; `false`: only the others"),
        ("limit" = Option<u16>, Query, description = "Sites on the page, 1 to 200 (default 50)"),
        ("after" = Option<i64>, Query, description = "Continue after this site (`next` of the page before)"),
    ),
    responses(
        (status = 200, description = "A page of the sites that a moderator took down", body = SiteBlockList),
        (status = 400, description = "Invalid query (an unknown or repeated parameter, a value that is not allowed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission moderation:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_site_blocks(State(state): State<AppState>, request: Request<Body>) -> Response {
    let query = match BlockQuery::parse(request.uri().query()) {
        Ok(query) => query,
        Err(error) => return bad_query(error).into_response(),
    };
    json(run(&state, move |db| blocks(db, &query)).await)
}

/// `GET /api/v1/admin/site-blocks/{site}`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/site-blocks/{site}",
    tag = "moderation",
    operation_id = "getSiteBlock",
    params(("site" = String, Path, description = "The id of the site, or its address")),
    responses(
        (status = 200, description = "What is said about the block", body = SiteBlockDocument, headers(("ETag" = String, description = "Strong entity tag of the block"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission moderation:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such site, or it is not blocked", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_site_block(State(state): State<AppState>, Path(site): Path<String>) -> Response {
    match run(&state, move |db| read(db, site_of(db, &site)?)).await {
        Ok(block) => {
            let etag = block.meta.etag.clone();
            with_etag(StatusCode::OK, block, &etag)
        }
        Err(problem) => problem.into_response(),
    }
}

async fn put_inner(
    state: &AppState,
    id: &str,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let id = id.to_owned();
    require_json(&parts.headers)?;
    let block: SiteBlock = parse_document(&read_body(&parts, body).await?)?;
    let written = write(state, &parts, move |db| {
        put(db, site_of(db, &id)?, &block, &preconditions, &ctx)
    })
    .await?;
    if !written.dry_run {
        // Its files have to be read for the blocklist.
        state.hosting().wake();
    }
    let etag = written.resource.meta.etag.clone();
    Ok(written_response(
        written.result,
        written.dry_run,
        Some(etag),
        written,
    ))
}

/// `PUT /api/v1/admin/site-blocks/{site}`.
#[utoipa::path(
    put,
    path = "/api/v1/admin/site-blocks/{site}",
    tag = "moderation",
    operation_id = "putSiteBlock",
    params(
        ("site" = String, Path, description = "The id of the site, or its address"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag of the block matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: only if the site is not blocked yet"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = SiteBlock, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = SiteBlockWritten, headers(("ETag" = String, description = "Strong entity tag of the block"))),
        (status = 201, description = "The site is blocked now: it is offline until a moderator ends that, whatever its owner does", body = SiteBlockWritten),
        (status = 400, description = "Malformed header, query or body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission moderation:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "The body is too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "The body is no JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The site is blocked, but the web server may still serve it (still-served)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_site_block(
    State(state): State<AppState>,
    Path(site): Path<String>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, &site, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn end_block_inner(
    state: &AppState,
    id: &str,
    parts: &Parts,
) -> Result<SiteBlockEnded, Problem> {
    let ctx = write_context(state, parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let id = id.to_owned();
    write(state, parts, move |db| {
        end_block(db, site_of(db, &id)?, &preconditions, &ctx)
    })
    .await
}

/// `DELETE /api/v1/admin/site-blocks/{site}`.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/site-blocks/{site}",
    tag = "moderation",
    operation_id = "endSiteBlock",
    params(
        ("site" = String, Path, description = "The id of the site, or its address"),
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag of the block matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag of the block does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Not blocked any more (or a dry run), and its content is off the blocklist. It is online again when its state is `published` and nothing else keeps it offline", body = SiteBlockEnded),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission moderation:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such site, or it is not blocked", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn end_site_block(
    State(state): State<AppState>,
    Path(site): Path<String>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    json(end_block_inner(&state, &site, &parts).await)
}
