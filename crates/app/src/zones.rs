//! Zones as a resource (H-02, SPEC 5.2 and 10.3, ADR 0047): `/api/v1/zones` and `/api/v1/zones/{domain}`, and what
//! `stuffcloud-app zone ...` shares with them.
//!
//! - The conventions are those of every resource ([`crate::resource`]): the full document with `PUT`, `ETag` with
//!   `If-Match` / `If-None-Match`, `?dry_run=true`, `?managed=true|false`, RFC 9457 problems.
//! - The key is the domain in lower case. `meta` says what follows from it: the site base, and the names nobody can
//!   take because the app or another zone lives there.
//! - A write that would strand sites is refused with the list of them (`stranded-sites`), in a dry run too.
//! - Reading needs `admin:zones:read`, writing `admin:zones:write`. That refusal also answers a dry run, so whoever may
//!   write zones can learn the addresses of up to 100 sites at a time without any other permission.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use stuffcloud_core::field::{FieldError, FieldErrorCode, JsonPointer};
use stuffcloud_core::zone::{DerivedName, Domain, Zone, derived_names};
use stuffcloud_db::{
    Database, Preconditions, StoredZone, WriteContext, ZONE_KIND, ZoneDelete, ZoneWrite,
};
use utoipa::ToSchema;

use crate::held_names::HeldNameDocument;
use crate::hosting_loss::{SitesLosingDocument, SitesReturningDocument};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{
    FieldChange, ResourceMeta, WriteChange, actor_of, changes, not_found, parse_document,
    plain_meta, precondition_failed, preconditions, read_body, require_json, resource_query,
};
use crate::state::AppState;
use crate::stranded::stranded;
use crate::token_api::{run, with_etag, write, write_context, written_response};

/// The zones below `/api/v1`.
pub const ZONES_PATH: &str = "/zones";
/// One zone below `/api/v1`.
pub const ZONE_PATH: &str = "/zones/{domain}";

/// The key in the path of a zone.
#[derive(Debug, Clone, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub struct ZoneKey {
    /// The domain of the zone in lower case: at least two labels, `xn--` for other scripts.
    #[param(example = "example.org")]
    pub domain: String,
}

/// The read-only facts of a zone.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ZoneMeta {
    /// The key of the resource.
    #[schema(example = "example.org")]
    pub domain: String,
    /// What the names of its sites are directly below.
    #[schema(example = "web.example.org")]
    pub site_base: String,
    /// The names nobody can take here, because the app or the site base of another zone is there or below, or the app was there until a short time ago. They
    /// follow from the configuration and cannot be changed here.
    pub derived_names: Vec<DerivedName>,
    /// What every resource has.
    #[serde(flatten)]
    pub resource: ResourceMeta,
}

/// A zone as `GET` returns it: the writable shape plus `meta`.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ZoneDocument {
    /// The settings.
    #[serde(flatten)]
    pub zone: Zone,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: ZoneMeta,
}

/// `GET /api/v1/zones`.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ZoneList {
    /// Every zone, by domain.
    pub zones: Vec<ZoneDocument>,
}

/// The answer to a write of a zone.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ZoneWritten {
    /// What happened.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// Every field that changed (or would change).
    pub diff: Vec<FieldChange>,
    /// When the write gives the zone a site base that is, or lies below, the name of a site deleted a short time
    /// ago: that name. Nothing is refused, but whoever remembers the old site now reaches this zone. Absent: there
    /// is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_name: Option<HeldNameDocument>,
    /// The published sites whose owners may not host them any more after this change (or would not, in a dry run). They stay online
    /// until the times given here. Absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hosting_lost: Option<SitesLosingDocument>,
    /// The published sites whose owners may host them again: they stay online, or come back. Absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hosting_returned: Option<SitesReturningDocument>,
    /// The zone after the write; absent after a delete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<ZoneDocument>,
}

/// A write of a zone.
#[derive(Debug, Clone)]
pub(crate) struct ZoneRequest<'a> {
    /// The key as it was given.
    pub(crate) domain: &'a str,
    /// The host of the app address.
    pub(crate) app_host: &'a str,
    /// `If-Match` and `If-None-Match`.
    pub(crate) preconditions: &'a Preconditions,
    /// Time, actor and dry run.
    pub(crate) ctx: &'a WriteContext,
}

/// What the names of a zone depend on besides itself.
struct Around<'a> {
    app_host: &'a str,
    /// The other addresses of the app that are still held.
    former: Vec<String>,
    /// The zones of the instance, the zone in question among them or not.
    zones: Vec<StoredZone>,
}

impl<'a> Around<'a> {
    fn read(db: &Database, app_host: &'a str, now: i64) -> Result<Self, Problem> {
        let failed = |error| Problem::database(&error);
        Ok(Self {
            app_host,
            former: db.former_app_hosts(app_host, now).map_err(failed)?,
            zones: db.zones().map_err(failed)?,
        })
    }
}

/// The document of `zone`.
fn document(zone: StoredZone, around: &Around<'_>) -> Result<ZoneDocument, Problem> {
    let site_base = zone.site_base();
    // A dry run may show another base for this zone than the stored one, which then leads nowhere.
    let others: Vec<String> = around
        .zones
        .iter()
        .filter(|other| other.domain != zone.domain)
        .map(StoredZone::site_base)
        .collect();
    Ok(ZoneDocument {
        meta: ZoneMeta {
            derived_names: derived_names(
                &site_base,
                around.app_host,
                around.former.iter().map(String::as_str),
                others.iter().map(String::as_str),
            ),
            domain: zone.domain.to_string(),
            site_base,
            resource: plain_meta(&zone.stored)?,
        },
        zone: zone.zone,
    })
}

/// Every zone.
///
/// # Errors
///
/// 500.
pub(crate) fn list(db: &Database, app_host: &str, now: i64) -> Result<ZoneList, Problem> {
    let around = Around::read(db, app_host, now)?;
    Ok(ZoneList {
        zones: around
            .zones
            .iter()
            .map(|zone| document(zone.clone(), &around))
            .collect::<Result<_, _>>()?,
    })
}

/// The key of a zone that is to exist: what is no domain does not.
pub(crate) fn known(domain: &str) -> Result<Domain, Problem> {
    Domain::parse(domain).map_err(|_no_domain| not_found(ZONE_KIND, domain))
}

/// One zone.
///
/// # Errors
///
/// 404, 500.
pub(crate) fn read(
    db: &Database,
    domain: &str,
    app_host: &str,
    now: i64,
) -> Result<ZoneDocument, Problem> {
    let key = known(domain)?;
    let zone = db
        .zone(&key)
        .map_err(|error| Problem::database(&error))?
        .ok_or_else(|| not_found(ZONE_KIND, domain))?;
    document(zone, &Around::read(db, app_host, now)?)
}

/// 422 for the login names of the allow-list that no account has, at their places in the document.
fn unknown_accounts(zone: &Zone, unknown: &[String]) -> Problem {
    let field = JsonPointer::root().key("hosting_accounts");
    let errors = zone
        .hosting_accounts
        .iter()
        .flatten()
        .enumerate()
        .filter(|(_index, login)| unknown.contains(login))
        .map(|(index, login)| {
            FieldError::new(
                field.index(index),
                FieldErrorCode::InvalidValue,
                format!("no account has the login name {login:?}"),
            )
        })
        .collect();
    Problem::validation(errors)
}

/// Creates a zone or replaces its settings. `managed` sets or clears the mark "managed as code".
///
/// # Errors
///
/// 400 for a key that is no domain, 409 for a site base that another zone has or sites in the way, 412, 422, 500.
pub(crate) fn put(
    db: &Database,
    request: &ZoneRequest<'_>,
    zone: &Zone,
    managed: Option<bool>,
) -> Result<ZoneWritten, Problem> {
    let domain = Domain::parse(request.domain).map_err(|error| {
        Problem::with_detail(
            ProblemKind::BadRequest,
            format!("{:?} is not the domain of a zone: {error}", request.domain),
        )
    })?;
    zone.check_for(&domain)
        .map_err(|error| Problem::validation(vec![error]))?;
    let outcome = db
        .put_zone(&domain, zone, managed, request.preconditions, request.ctx)
        .map_err(|error| Problem::database(&error))?;
    let written = match outcome {
        ZoneWrite::Written(written) => *written,
        ZoneWrite::PreconditionFailed => return Err(precondition_failed()),
        ZoneWrite::BaseTaken(other) => {
            return Err(Problem::with_detail(
                ProblemKind::Conflict,
                format!("the zone {other:?} already has the same site base"),
            ));
        }
        ZoneWrite::UnknownAccounts(unknown) => return Err(unknown_accounts(zone, &unknown)),
        ZoneWrite::Stranded(found) => return Err(stranded(found)),
    };
    let zone = zone.clone().canonical();
    let after = serde_json::to_value(&zone).map_err(|error| Problem::internal(&error))?;
    let current = StoredZone {
        domain,
        zone,
        stored: written.current,
    };
    let diff = changes::<Zone>(
        written.previous.as_ref(),
        Some((&after, current.stored.managed)),
    );
    // Only when the site base is new: a later write of the zone has nothing to do with it.
    let held_name = if diff.iter().any(|change| change.pointer == "/sub_level") {
        db.held_name_at(&current.site_base(), request.ctx.now)
            .map_err(|error| Problem::database(&error))?
            .map(HeldNameDocument::new)
            .transpose()?
    } else {
        None
    };
    let around = Around::read(db, request.app_host, request.ctx.now)?;
    let hosting = written.hosting.unwrap_or_default();
    Ok(ZoneWritten {
        result: written.change.into(),
        dry_run: request.ctx.dry_run,
        diff,
        held_name,
        hosting_lost: SitesLosingDocument::new(&hosting)?,
        hosting_returned: SitesReturningDocument::new(&hosting),
        resource: Some(document(current, &around)?),
    })
}

/// Deletes a zone without sites.
///
/// # Errors
///
/// 404, 409 for sites in the way, 412, 500.
pub(crate) fn delete(db: &Database, request: &ZoneRequest<'_>) -> Result<ZoneWritten, Problem> {
    let outcome = db
        .delete_zone(&known(request.domain)?, request.preconditions, request.ctx)
        .map_err(|error| Problem::database(&error))?;
    let previous = match outcome {
        ZoneDelete::Deleted(previous) => *previous,
        ZoneDelete::NotFound => return Err(not_found(ZONE_KIND, request.domain)),
        ZoneDelete::PreconditionFailed => return Err(precondition_failed()),
        ZoneDelete::Stranded(found) => return Err(stranded(found)),
    };
    Ok(ZoneWritten {
        result: WriteChange::Deleted,
        dry_run: request.ctx.dry_run,
        diff: changes::<Zone>(Some(&previous), None),
        held_name: None,
        hosting_lost: None,
        hosting_returned: None,
        resource: None,
    })
}

/// The host of the app address.
fn app_host(state: &AppState) -> String {
    state.auth().app_origin.host().to_owned()
}

fn response(written: ZoneWritten) -> Response {
    let etag = written
        .resource
        .as_ref()
        .map(|zone| zone.meta.resource.etag.clone());
    written_response(written.result, written.dry_run, etag, written)
}

/// `GET /api/v1/zones`.
#[utoipa::path(
    get,
    path = "/api/v1/zones",
    tag = "zones",
    operation_id = "listZones",
    responses(
        (status = 200, description = "Every zone, by domain", body = ZoneList),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_zones(State(state): State<AppState>) -> Response {
    let (host, now) = (app_host(&state), state.now_millis());
    match run(&state, move |db| list(db, &host, now)).await {
        Ok(zones) => axum::Json(zones).into_response(),
        Err(problem) => problem.into_response(),
    }
}

/// `GET /api/v1/zones/{domain}`.
#[utoipa::path(
    get,
    path = "/api/v1/zones/{domain}",
    tag = "zones",
    operation_id = "getZone",
    params(ZoneKey),
    responses(
        (status = 200, description = "The zone", body = ZoneDocument),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such zone", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_zone(State(state): State<AppState>, Path(key): Path<ZoneKey>) -> Response {
    let (host, now) = (app_host(&state), state.now_millis());
    match run(&state, move |db| read(db, &key.domain, &host, now)).await {
        Ok(zone) => {
            let etag = zone.meta.resource.etag.clone();
            with_etag(StatusCode::OK, zone, &etag)
        }
        Err(problem) => problem.into_response(),
    }
}

async fn put_inner(
    state: &AppState,
    domain: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let query = resource_query(&parts)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    let bytes = read_body(&parts, body).await?;
    let zone: Zone = parse_document(&bytes)?;
    let ctx = WriteContext {
        now: state.now_millis(),
        actor: actor_of(&parts),
        dry_run: query.dry_run,
    };
    let host = app_host(state);
    let written = write(state, &parts, move |db| {
        let request = ZoneRequest {
            domain: &domain,
            app_host: &host,
            preconditions: &preconditions,
            ctx: &ctx,
        };
        put(db, &request, &zone, query.managed)
    })
    .await?;
    Ok(response(written))
}

/// `PUT /api/v1/zones/{domain}`.
#[utoipa::path(
    put,
    path = "/api/v1/zones/{domain}",
    tag = "zones",
    operation_id = "putZone",
    params(
        ZoneKey,
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing. When sites are in the way, the answer names up to 100 of them, as for the real write"),
        ("managed" = Option<bool>, Query, description = "Set or clear the mark \"managed as code\"; absent: keep it"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = Zone, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = ZoneWritten),
        (status = 201, description = "Created", body = ZoneWritten),
        (status = 400, description = "Malformed body, header or query, or the key is not a domain", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "Another zone has the same site base (conflict), or sites are in the way of the change (stranded-sites, with the list of them)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, also a login name in `hosting_accounts` that no account has", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_zone(
    State(state): State<AppState>,
    Path(key): Path<ZoneKey>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, key.domain, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn delete_inner(
    state: &AppState,
    domain: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let host = app_host(state);
    let written = write(state, &parts, move |db| {
        let request = ZoneRequest {
            domain: &domain,
            app_host: &host,
            preconditions: &preconditions,
            ctx: &ctx,
        };
        delete(db, &request)
    })
    .await?;
    Ok(response(written))
}

/// `DELETE /api/v1/zones/{domain}`.
#[utoipa::path(
    delete,
    path = "/api/v1/zones/{domain}",
    tag = "zones",
    operation_id = "deleteZone",
    params(
        ZoneKey,
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Delete only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run). Names of deleted sites stay held for their last owners", body = ZoneWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such zone", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The zone has sites (stranded-sites, with the list of them); switch it off instead, or delete them first", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_zone(
    State(state): State<AppState>,
    Path(key): Path<ZoneKey>,
    request: Request<Body>,
) -> Response {
    delete_inner(&state, key.domain, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
