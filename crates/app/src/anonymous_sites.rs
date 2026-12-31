//! Sites without an account (#54, ADR 0083): `GET /api/v1/anonymous-hosting`, `POST /api/v1/anonymous-sites`, and `/api/v1/anonymous-site` for
//! whoever has the key of one. How files get in is in [`crate::site_files`], for these sites as for all others.
//!
//! - **The key is shown once**, in the answer that makes the site. The database has its hash, and nobody can get another one. It goes into the
//!   header `Authorization` (`SiteKey <key>`), never into an address, so it is in no log, no history and no `Referer`.
//! - **What there is no route for cannot be done**: such a site is always internal, always has a drawn name and an end, and has no archive,
//!   password or edit link, and nobody can take it over. The database refuses the same once more.
//! - **Only from the local network** ([`crate::strangers`]), also with a key.
//! - **Whoever makes one counts as a stranger**, also with a session: the limits of accounts and those of strangers do not mix, and the site belongs
//!   to nobody.
//! - Taking such a site offline and deleting it have no pace, as for an account.

use std::fmt;

use axum::Json;
use axum::body::Body;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::request::Parts;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use stuffcloud_core::lifetime::Preset;
use stuffcloud_core::settings::BYTES_PER_ENTRY;
use stuffcloud_core::site_request::{LifetimeRequest, NewAnonymousSiteRequest, PublishRequest};
use stuffcloud_core::subdomain::RANDOM_LEN;
use stuffcloud_core::zone::Domain;
use stuffcloud_db::{
    ANONYMOUS_ACTOR, Change, Database, DbError, NewAnonymousSite, SiteCreation, SiteHolder,
    SiteStep, SiteTarget, TokenHash, Whose, WriteContext, token_hash,
};
use utoipa::ToSchema;

use crate::accounts::parse_body;
use crate::auth::{KeyCaller, new_token, site_key_refused};
use crate::hosting::site_limits;
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::publisher::{Publisher, SiteRef, key_caller};
use crate::resource::{WriteChange, preconditions, write_query};
use crate::site_files::{
    FileList, FileWritten, VersionFile, delete_file, drop_version, no_text, publish_version,
    put_file, start, version_files,
};
use crate::sites::{
    SiteDocument, SiteWritten, UsageDocument, View, app_host, draws, failed, response, stepped,
    too_many_anonymous, written,
};
use crate::state::AppState;
use crate::strangers::{admit_stranger, stranger_of};
use crate::token_api::{run, with_etag, write, write_context};

/// What can be hosted without an account, below `/api/v1`.
pub const ANONYMOUS_HOSTING_PATH: &str = "/anonymous-hosting";
/// Makes a site without an account; below `/api/v1`.
pub const ANONYMOUS_SITES_PATH: &str = "/anonymous-sites";
/// The site of a key; below `/api/v1`.
pub const ANONYMOUS_SITE_PATH: &str = "/anonymous-site";
/// Its end; below `/api/v1`.
pub const ANONYMOUS_LIFETIME_PATH: &str = "/anonymous-site/lifetime";
/// Takes it offline; below `/api/v1`.
pub const ANONYMOUS_TAKE_DOWN_PATH: &str = "/anonymous-site/take-down";
/// Puts it online again; below `/api/v1`.
pub const ANONYMOUS_PUT_UP_PATH: &str = "/anonymous-site/put-up";
/// Starts a version of it; below `/api/v1`.
pub const ANONYMOUS_VERSIONS_PATH: &str = "/anonymous-site/versions";
/// One version of it; below `/api/v1`.
pub const ANONYMOUS_VERSION_PATH: &str = "/anonymous-site/versions/{version}";
/// Publishes that; below `/api/v1`.
pub const ANONYMOUS_PUBLISH_PATH: &str = "/anonymous-site/versions/{version}/publish";
/// The files of a version; below `/api/v1`.
pub const ANONYMOUS_FILES_PATH: &str = "/anonymous-site/versions/{version}/files";
/// One of them; below `/api/v1`.
pub const ANONYMOUS_FILE_PATH: &str = "/anonymous-site/versions/{version}/files/{*path}";

/// The key in the path of a file of the site.
#[derive(Debug, Clone, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub struct AnonymousFileKey {
    /// The id of the version.
    #[param(example = "9f86d081884c7d659a2feaa0c55ad015")]
    pub version: String,
    /// Where the file is in the site: directories and name, separated by `/`.
    #[param(example = "img/logo.svg")]
    pub path: String,
}

impl From<AnonymousFileKey> for (SiteRef, VersionFile) {
    fn from(AnonymousFileKey { version, path }: AnonymousFileKey) -> Self {
        (SiteRef::OfKey, VersionFile { version, path })
    }
}

/// `GET /api/v1/anonymous-hosting`: what somebody can do here without an account.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct AnonymousHostingDocument {
    /// Whether the caller can make a site without an account. `false`: this instance hosts nothing, no zone allows it, or the request does not
    /// come from the local network of the server.
    pub available: bool,
    /// The zones in which it is possible; none when it is not available.
    pub zones: Vec<AnonymousZoneDocument>,
    /// The lifetime of a site for which none is chosen. It is cut where it is longer than `max_days`.
    pub default_lifetime: Preset,
    /// How many days after it was first published a site ends at the latest.
    pub max_days: u32,
    /// What one version of a site can have at most.
    pub site_limits: UsageDocument,
    /// What a text can be (`PUT /api/v1/anonymous-site/text`), within `site_limits`.
    pub texts: AnonymousTextLimits,
    /// What a file or a directory counts on top of its content, also an empty one, for the limit of all these sites together.
    pub entry_bytes: u64,
}

/// What a text without an account can be. It never shows pictures from elsewhere, and everybody can read it as often as they like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct AnonymousTextLimits {
    /// How many files it can have.
    #[schema(example = 50)]
    pub files: u32,
    /// The bytes of one file.
    #[schema(example = 1_000_000)]
    pub file_bytes: u64,
    /// The bytes of all its files together.
    #[schema(example = 2_000_000)]
    pub bytes: u64,
}

/// A zone in which sites without an account can be made. They are always internal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AnonymousZoneDocument {
    /// The domain of the zone.
    #[schema(example = "example.org")]
    pub domain: String,
    /// What the names of its sites are directly below.
    #[schema(example = "example.org")]
    pub site_base: String,
}

/// The answer that makes a site without an account: the only one with its key.
#[derive(Clone, PartialEq, Serialize, ToSchema)]
pub struct AnonymousSiteWritten {
    /// The site.
    #[serde(flatten)]
    pub site: SiteWritten,
    /// The key, for the header `Authorization: SiteKey <key>`. Whoever has it can fill, publish, take down and delete this site. It is not shown
    /// again, and there is no other way to the site. Absent in a dry run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Leaves the key out.
impl fmt::Debug for AnonymousSiteWritten {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnonymousSiteWritten")
            .field("site", &self.site)
            .finish_non_exhaustive()
    }
}

async fn hosting_inner(state: &AppState, parts: &Parts) -> Result<Response, Problem> {
    let possible = state.hosting().is_configured() && stranger_of(state, parts).await?.is_some();
    let options = state.db(Database::anonymous_options).await?;
    state
        .hosting()
        .note_unreadable_zones(&options.unreadable_zones);
    let limits = site_limits(&options.settings.quotas());
    let zones: Vec<_> = options
        .zones
        .iter()
        .filter(|_zone| possible)
        .map(|zone| AnonymousZoneDocument {
            domain: zone.domain.to_string(),
            site_base: zone.site_base(),
        })
        .collect();
    Ok(Json(AnonymousHostingDocument {
        available: !zones.is_empty(),
        zones,
        default_lifetime: options.lifetimes.default_lifetime,
        max_days: options.settings.days(&options.lifetimes),
        site_limits: UsageDocument {
            bytes: limits.bytes,
            files: limits.files,
            folders: limits.folders,
        },
        texts: AnonymousTextLimits {
            files: options.texts.max_files,
            file_bytes: options.texts.file_bytes(),
            bytes: options.texts.text_bytes(),
        },
        entry_bytes: BYTES_PER_ENTRY,
    })
    .into_response())
}

/// `GET /api/v1/anonymous-hosting`.
#[utoipa::path(
    get,
    path = "/api/v1/anonymous-hosting",
    tag = "anonymous sites",
    operation_id = "getAnonymousHosting",
    responses(
        (status = 200, description = "Whether and where somebody can host without an account, and what such a site can be", body = AnonymousHostingDocument),
        (status = 403, description = "The API token lacks the permission sites:write", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_anonymous_hosting(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    hosting_inner(&state, &parts)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// A site that somebody wants to have.
struct Wanted {
    zone: Domain,
    draws: Vec<[u8; RANDOM_LEN]>,
    app_host: String,
    token_hash: TokenHash,
}

fn create(db: &Database, wanted: &Wanted, ctx: &WriteContext) -> Result<SiteWritten, Problem> {
    let site = NewAnonymousSite {
        zone: &wanted.zone,
        draws: &wanted.draws,
        app_host: &wanted.app_host,
        token_hash: &wanted.token_hash,
    };
    match db.create_anonymous_site(&site, ctx).map_err(failed)? {
        SiteCreation::Created { site, .. } => {
            written(WriteChange::Created, None, Some(&site), View::Own, ctx)
        }
        // One answer, so nobody without an account learns which zones there are.
        SiteCreation::UnknownZone | SiteCreation::Refused(_) => Err(Problem::with_detail(
            ProblemKind::Forbidden,
            "there is no zone of this name in which sites can be made without an account (GET /api/v1/anonymous-hosting lists them)",
        )),
        SiteCreation::TooManyAnonymous(most) => Err(too_many_anonymous(most)),
        // The rest is about chosen names and the sites of accounts, or no draw was free.
        other => Err(Problem::internal(&format!(
            "a site without an account cannot end like this: {other:?}"
        ))),
    }
}

async fn create_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let dry_run = write_query(&parts)?.dry_run;
    let request: NewAnonymousSiteRequest = parse_body(&parts, body).await?;
    let zone = Domain::parse(&request.zone).map_err(|error| Problem::internal(&error))?;
    let stranger = admit_stranger(state, &parts).await?;
    let _files = state.hosting().files()?;
    let ctx = WriteContext {
        now: state.now_millis(),
        actor: Some(ANONYMOUS_ACTOR.to_owned()),
        dry_run,
    };
    state
        .hosting()
        .strangers()
        .admit_creation(stranger, ctx.now)?;
    let secret = new_token()?;
    let wanted = Wanted {
        zone,
        draws: draws()?,
        app_host: app_host(state),
        token_hash: token_hash(&secret),
    };
    // With the plain handle: a session that came along makes no difference.
    let site = run(state, move |db| create(db, &wanted, &ctx)).await?;
    let (status, key) = if dry_run {
        (StatusCode::OK, None)
    } else {
        (StatusCode::CREATED, Some(secret.to_hex()))
    };
    Ok((status, Json(AnonymousSiteWritten { site, key })).into_response())
}

/// `POST /api/v1/anonymous-sites`.
#[utoipa::path(
    post,
    path = "/api/v1/anonymous-sites",
    tag = "anonymous sites",
    operation_id = "createAnonymousSite",
    params(
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing. The name in the answer is an example, and there is no key"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required without an API token)"),
    ),
    request_body(content = NewAnonymousSiteRequest, description = "The zone. The server draws the name, and the site is internal"),
    responses(
        (status = 200, description = "A dry run", body = AnonymousSiteWritten),
        (status = 201, description = "There is a site without content, and `key` is the only way to it. It is deleted after a day when it was not published", body = AnonymousSiteWritten),
        (status = 400, description = "Malformed body or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The zone takes no sites without an account or does not exist, the request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "There are as many sites without an account as there may be (limit-reached), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "No zone can have this domain", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many sites were made without an account from this line or network in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn create_anonymous_site(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    create_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/anonymous-site`.
#[utoipa::path(
    get,
    path = "/api/v1/anonymous-site",
    tag = "anonymous sites",
    operation_id = "getAnonymousSite",
    params(
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
    ),
    responses(
        (status = 200, description = "The site of the key", body = SiteDocument),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The request does not come from the local network", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_anonymous_site(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    let read = match key_caller(&parts).map(Publisher::Key) {
        Ok(publisher) => {
            run(&state, move |db| {
                SiteDocument::new(&publisher.find(db)?, View::Own)
            })
            .await
        }
        Err(problem) => Err(problem),
    };
    match read {
        Ok(site) => {
            let etag = site.meta.resource.etag.clone();
            with_etag(StatusCode::OK, site, &etag)
        }
        Err(problem) => problem.into_response(),
    }
}

/// Lets `step` happen to the site of the key.
async fn act(
    state: &AppState,
    parts: &Parts,
    ctx: WriteContext,
    step: impl FnOnce(&Database, SiteTarget<'_>, KeyCaller, &WriteContext) -> Result<SiteStep, DbError>
    + Send
    + 'static,
) -> Result<Response, Problem> {
    let key = key_caller(parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let written = write(state, parts, move |db| {
        let before = Publisher::Key(key).find(db)?;
        let target = SiteTarget {
            id: before.id,
            preconditions: Some(&preconditions),
        };
        let done = step(db, target, key, &ctx).map_err(failed)?;
        let (change, site) = stepped(done, site_key_refused)?;
        let after = (change != Change::Deleted).then_some(&site);
        written(change.into(), Some(&before), after, View::Own, &ctx)
    })
    .await?;
    if written.result == WriteChange::Deleted && !written.dry_run {
        state.hosting().wake();
    }
    Ok(response(written))
}

/// `DELETE /api/v1/anonymous-site`.
#[utoipa::path(
    delete,
    path = "/api/v1/anonymous-site",
    tag = "anonymous sites",
    operation_id = "deleteAnonymousSite",
    params(
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "The site, its files and its key are gone (or a dry run)", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_anonymous_site(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let ctx = match write_context(&state, &parts) {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    act(&state, &parts, ctx, |db, target, key, ctx| {
        db.delete_site(target, Whose::Keyed(key.site), ctx)
    })
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

/// Counts a change that has a pace.
fn admit_change(state: &AppState, parts: &Parts) -> Result<(), Problem> {
    Publisher::Key(key_caller(parts)?).admit_write(state)
}

async fn lifetime_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    admit_change(state, &parts)?;
    let ctx = write_context(state, &parts)?;
    let request: LifetimeRequest = parse_body(&parts, body).await?;
    let lifetime = request
        .chosen()
        .ok_or_else(|| Problem::internal(&"a checked lifetime is none"))?;
    act(state, &parts, ctx, move |db, target, key, ctx| {
        db.set_lifetime(target, lifetime, SiteHolder::Key(key.site), ctx)
    })
    .await
}

/// `PUT /api/v1/anonymous-site/lifetime`.
#[utoipa::path(
    put,
    path = "/api/v1/anonymous-site/lifetime",
    tag = "anonymous sites",
    operation_id = "setAnonymousSiteLifetime",
    params(
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("dry_run" = Option<bool>, Query, description = "Report the new end, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = LifetimeRequest, description = "The new end, counted from now: earlier or later than the old one, and never later than `max_days` after the site was first published"),
    responses(
        (status = 200, description = "The site ends then (or a dry run). One that was over is online again", body = SiteWritten),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The zone takes no sites without an account any more, the request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site was never published, or a moderator took it down (conflict)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "No such lifetime, or one that a site without an account cannot have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many changes from this line or network in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn set_anonymous_site_lifetime(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    lifetime_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `POST /api/v1/anonymous-site/take-down`.
#[utoipa::path(
    post,
    path = "/api/v1/anonymous-site/take-down",
    tag = "anonymous sites",
    operation_id = "takeAnonymousSiteDown",
    params(
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "Offline, with its files (or a dry run)", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site was never published (conflict)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn take_anonymous_site_down(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let ctx = match write_context(&state, &parts) {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    act(&state, &parts, ctx, |db, target, key, ctx| {
        db.take_site_down(target, Whose::Keyed(key.site), ctx)
    })
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

/// `POST /api/v1/anonymous-site/put-up`.
#[utoipa::path(
    post,
    path = "/api/v1/anonymous-site/put-up",
    tag = "anonymous sites",
    operation_id = "putAnonymousSiteUp",
    params(
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "Online again until its end (or a dry run)", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The zone takes no sites without an account any more, the request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site was never published, its time is over, or a moderator took it down (conflict)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many changes from this line or network in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_anonymous_site_up(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let admitted = admit_change(&state, &parts).and_then(|()| write_context(&state, &parts));
    let ctx = match admitted {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    act(&state, &parts, ctx, |db, target, key, ctx| {
        db.put_site_up(target, SiteHolder::Key(key.site), ctx)
    })
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

/// `POST /api/v1/anonymous-site/versions`.
#[utoipa::path(
    post,
    path = "/api/v1/anonymous-site/versions",
    tag = "anonymous sites",
    operation_id = "startAnonymousSiteVersion",
    params(
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing. The id of the version in the answer is an example"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "A dry run", body = SiteWritten),
        (status = 201, description = "The site has a new, empty version: `meta.version.id`. What is published stays as it is until the version is", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The zone takes no sites without an account any more, the request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site has a new version already or a moderator took it down (conflict), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, or too many changes from this line or network in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used, or has no room to spare", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn start_anonymous_site_version(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    start(&state, SiteRef::OfKey, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/anonymous-site/versions/{version}`.
#[utoipa::path(
    delete,
    path = "/api/v1/anonymous-site/versions/{version}",
    tag = "anonymous sites",
    operation_id = "dropAnonymousSiteVersion",
    params(
        ("version" = String, Path, description = "The id of the version"),
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "The version and its files are gone (or a dry run). What is published stays", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The site has no such version", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The version is being published (conflict)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn drop_anonymous_site_version(
    State(state): State<AppState>,
    Path(version): Path<String>,
    request: Request<Body>,
) -> Response {
    drop_version(&state, (SiteRef::OfKey, version), request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `POST /api/v1/anonymous-site/versions/{version}/publish`.
#[utoipa::path(
    post,
    path = "/api/v1/anonymous-site/versions/{version}/publish",
    tag = "anonymous sites",
    operation_id = "publishAnonymousSiteVersion",
    params(
        ("version" = String, Path, description = "The id of the version"),
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = PublishRequest, description = "The lifetime, or `{}`"),
    responses(
        (status = 200, description = "Online in the local network, in one step instead of what was there (or a dry run)", body = SiteWritten),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The zone takes no sites without an account any more, the request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The site has no such version", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The version has no files or is being published, or a moderator took the site down (conflict), it has more than a site can have now (limit-reached), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "No such lifetime, or one that a site without an account cannot have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, or too many changes from this line or network in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites failed. When `meta.version.state` of the site is `publishing`, the server repeats the publish until it is done", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn publish_anonymous_site_version(
    State(state): State<AppState>,
    Path(version): Path<String>,
    request: Request<Body>,
) -> Response {
    publish_version(&state, (SiteRef::OfKey, version), request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/anonymous-site/versions/{version}/files`.
#[utoipa::path(
    get,
    path = "/api/v1/anonymous-site/versions/{version}/files",
    tag = "anonymous sites",
    operation_id = "listAnonymousVersionFiles",
    params(
        ("version" = String, Path, description = "The id of the version"),
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("after" = Option<String>, Query, description = "Continue after the file with this path (`next` of the page before)"),
        ("limit" = Option<u16>, Query, description = "Files per page, 1 to 200; default 50"),
    ),
    responses(
        (status = 200, description = "A page of the files of the version, by path", body = FileList),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The request does not come from the local network", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The site has no such version", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The version is gone from the storage, as while it is being published (conflict), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_anonymous_version_files(
    State(state): State<AppState>,
    Path(version): Path<String>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    version_files(&state, (SiteRef::OfKey, version), &parts)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/anonymous-site/versions/{version}/files/{path}`.
#[utoipa::path(
    put,
    path = "/api/v1/anonymous-site/versions/{version}/files/{path}",
    tag = "anonymous sites",
    operation_id = "putAnonymousSiteFile",
    params(
        AnonymousFileKey,
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("Content-Length" = u64, Header, description = "The size of the file; nothing is taken without it"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "The file as it is. Its type follows from its name, whatever Content-Type says"),
    responses(
        (status = 200, description = "The file replaced one of the same name", body = FileWritten),
        (status = 201, description = "The file is new", body = FileWritten),
        (status = 400, description = "No file can have this name or this type, or the file did not arrive as announced; also for dry_run=true, If-Match and If-None-Match, which files do not have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The zone takes no sites without an account any more, the request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The site has no such version", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site, or all sites without an account together, would have too much (limit-reached; a file that is replaced counts until the new one is there), the name collides with one that is there or the version is being published (conflict), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 411, description = "No Content-Length", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many uploads at once, or too many files from this line or network in a short time, where directories count too; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used or has no room to spare (storage-unavailable), or the file came too slowly (timeout)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_anonymous_site_file(
    State(state): State<AppState>,
    key: Result<Path<AnonymousFileKey>, PathRejection>,
    request: Request<Body>,
) -> Response {
    let written = match key {
        Ok(Path(key)) => put_file(&state, key.into(), request).await,
        Err(_rejected) => Err(no_text()),
    };
    written.unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/anonymous-site/versions/{version}/files/{path}`.
#[utoipa::path(
    delete,
    path = "/api/v1/anonymous-site/versions/{version}/files/{path}",
    tag = "anonymous sites",
    operation_id = "deleteAnonymousSiteFile",
    params(
        AnonymousFileKey,
        ("Authorization" = String, Header, description = "`SiteKey`, a space, and the key of the site"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "Removed", body = FileWritten),
        (status = 400, description = "No file can have this name; also for dry_run=true, If-Match and If-None-Match, which files do not have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The key opens no site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The request does not come from the local network, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The site has no such version, or that has no such file", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The version is being published (conflict), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, or too many files from this line or network in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_anonymous_site_file(
    State(state): State<AppState>,
    key: Result<Path<AnonymousFileKey>, PathRejection>,
    request: Request<Body>,
) -> Response {
    let written = match key {
        Ok(Path(key)) => delete_file(&state, key.into(), request).await,
        Err(_rejected) => Err(no_text()),
    };
    written.unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever prints the answer that makes a site does not print its key.
    #[test]
    fn the_key_is_not_in_the_debug_output() {
        let written = AnonymousSiteWritten {
            site: SiteWritten {
                result: WriteChange::Created,
                dry_run: false,
                diff: Vec::new(),
                name_held_until: Some("2026-12-30T00:00:00Z".to_owned()),
                resource: None,
            },
            key: Some("the-key-itself".to_owned()),
        };
        let text = format!("{written:?}");
        assert!(text.starts_with("AnonymousSiteWritten { site: SiteWritten { result: Created"));
        assert!(text.ends_with(", .. }"), "{text}");
        assert!(!text.contains("the-key-itself"));
    }
}
