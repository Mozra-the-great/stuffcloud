//! The password of a site (H-04, #53, ADR 0063): `PUT` and `DELETE /api/v1/sites/{domain}/{name}/password` for its owner,
//! `POST /api/v1/admin/pass-keys/replace` for an admin, and the same on the host (`stuffcloud-app site ...`).
//!
//! - **Write-only.** No answer has the password or its hash; a site says only whether it has one.
//! - **Everything cheap comes before the hash**: the pace of the account, whether this instance can ask for passwords, whether the site
//!   is there and as the caller has seen it, and the rule. Whether the password is easy to guess is asked last. That and the hash run
//!   in the queue of the logins, one for all sites at a time ([`crate::password::Passwords::hash_for_site`]).
//! - **Every `PUT` is a new password**, also with the same text: whoever is in has to give it again.
//! - The answer comes when `edge` and the web server know it ([`crate::edge_file`]).

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::Request;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::account::PasswordProblem;
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::field::JsonPointer;
use stuffcloud_core::site_pass::{PasswordVersion, VERSION_BYTES};
use stuffcloud_core::site_request::{
    SitePasswordRequest, site_password_errors, site_password_names_site,
};
use stuffcloud_db::{Database, Site, SitePassword, Whose, WriteContext};
use utoipa::ToSchema;

use crate::accounts::{action_of, parse_body};
use crate::auth::Authentication;
use crate::password::{PasswordOf, Passwords};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{precondition_failed, preconditions};
use crate::sites::{
    Host, SiteKeyPath, SiteWritten, act, admit_change, anybodys, change_anybodys, failed, find,
};
use crate::state::AppState;
use crate::token_api::{run, write, write_context};

/// The password of a site below `/api/v1`.
pub const SITE_PASSWORD_PATH: &str = "/sites/{domain}/{name}/password";
/// Makes new keys; below `/api/v1`.
pub const PASS_KEYS_REPLACE_PATH: &str = "/admin/pass-keys/replace";

/// 409: this instance cannot ask for passwords.
pub(crate) fn not_configured() -> Problem {
    Problem::with_detail(
        ProblemKind::SitePasswordsNotConfigured,
        "this instance cannot ask for the password of a site: its operator has not set STUFFCLOUD_EDGE_DIR",
    )
}

fn check_rule(password: &str, passwords: &Passwords) -> Result<(), Problem> {
    let errors = site_password_errors(password, passwords.breached(password));
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Problem::validation(errors))
    }
}

/// Refuses the name and the address of the site.
fn check_names(password: &str, site: &Site) -> Result<(), Problem> {
    site_password_names_site(password, &site.name, &site.address)
        .map_or(Ok(()), |error| Err(Problem::validation(vec![error])))
}

/// 422 for one that somebody guesses who knows the instance, the site or its owner.
fn easy() -> Problem {
    let pointer = JsonPointer::root().key("password");
    Problem::validation(vec![PasswordProblem::Easy.field_error(&pointer)])
}

/// A password that was never used before.
fn new_password(hash: String) -> Result<SitePassword, Problem> {
    let mut version = [0; VERSION_BYTES];
    getrandom::fill(&mut version).map_err(|error| Problem::internal(&error))?;
    Ok(SitePassword {
        hash,
        version: PasswordVersion(version),
    })
}

async fn set_inner(
    state: &AppState,
    key: SiteKeyPath,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    admit_change(state, &parts)?;
    let ctx = write_context(state, &parts)?;
    let request: SitePasswordRequest = parse_body(&parts, body).await?;
    let passwords = state.accounts().passwords();
    check_rule(&request.password, passwords)?;
    if !state.site_routes().can_protect() {
        return Err(not_configured());
    }
    let whose = Host::of(&parts)?.whose();
    let caller = Authentication::of(&parts);
    let login = caller.user().map_or("", |user| user.login.as_str());
    let (wanted, conditions) = (key.clone(), preconditions(&parts.headers)?);
    let site = run(state, move |db| {
        let site = find(db, &wanted, whose)?;
        if conditions.allow(EntityTag::strong(&site.etag()).ok().as_ref()) {
            Ok(site)
        } else {
            Err(precondition_failed())
        }
    })
    .await?;
    check_names(&request.password, &site)?;
    let names = [site.name.as_str(), site.address.as_str(), login];
    if passwords
        .easy(&request.password, &names, PasswordOf::Site)
        .await?
    {
        return Err(easy());
    }
    // A dry run writes nothing, so nothing has to be hashed.
    let hash = if ctx.dry_run {
        String::new()
    } else {
        passwords.hash_for_site(&request.password).await?
    };
    let password = new_password(hash)?;
    act(state, key, &parts, ctx, move |db, target, host, ctx| {
        db.set_site_password(target, &password, host.whose(), ctx)
    })
    .await
}

/// `PUT /api/v1/sites/{domain}/{name}/password`.
#[utoipa::path(
    put,
    path = "/api/v1/sites/{domain}/{name}/password",
    tag = "sites",
    operation_id = "setSitePassword",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag of the site matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag of the site does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = SitePasswordRequest, description = "The password, the first one or another. It is never returned"),
    responses(
        (status = 200, description = "From now on every visitor has to give this password (or a dry run). Whoever was in with the last one has to give the new one, also when it is the same", body = SiteWritten),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance cannot ask for passwords (site-passwords-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "The password is too short, too long, or easy to guess, such as the name of the site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many changes to the sites of the account in a short time, or too many passwords at this moment; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The password is saved, but the site may still be served as it was (still-served)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn set_site_password(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    set_inner(&state, key, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/sites/{domain}/{name}/password`.
#[utoipa::path(
    delete,
    path = "/api/v1/sites/{domain}/{name}/password",
    tag = "sites",
    operation_id = "removeSitePassword",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag of the site matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag of the site does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "The site has no password: whoever can reach it gets it (or a dry run)", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host there any more, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many changes to the sites of the account in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn remove_site_password(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let admitted = admit_change(&state, &parts).and_then(|()| write_context(&state, &parts));
    let ctx = match admitted {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    act(&state, key, &parts, ctx, |db, target, host, ctx| {
        db.remove_site_password(target, Some(&host.owner()), ctx)
    })
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

/// The answer to `POST /api/v1/admin/pass-keys/replace`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct PassKeysReplaced {
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
}

/// Makes new keys, so nobody who gave the password of a site is let in with that any more.
///
/// # Errors
///
/// 500.
pub(crate) fn replace_keys(db: &Database, ctx: &WriteContext) -> Result<PassKeysReplaced, Problem> {
    db.replace_pass_keys(ctx).map_err(failed)?;
    Ok(PassKeysReplaced {
        dry_run: ctx.dry_run,
    })
}

/// `POST /api/v1/admin/pass-keys/replace`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/pass-keys/replace",
    tag = "sites",
    operation_id = "replacePassKeys",
    params(
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "The keys that let visitors of sites with a password in are new, so everybody has to give the password again (or a dry run). For after a restore of the whole server, or when somebody may have read the old ones", body = PassKeysReplaced),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance cannot ask for passwords (site-passwords-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The old keys may still count (still-served)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn replace_pass_keys(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    let ctx = match write_context(&state, &parts) {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    if !state.site_routes().can_protect() {
        return not_configured().into_response();
    }
    write(&state, &parts, move |db| replace_keys(db, &ctx))
        .await
        .map_or_else(IntoResponse::into_response, |done| {
            Json(done).into_response()
        })
}

/// What the operator does on the host about the passwords of sites.
#[derive(Debug)]
pub(crate) enum HostStep<'a> {
    /// Gives the site with this id the password of a document, as in the body of the `PUT`.
    Set(i64, &'a [u8], &'a Passwords),
    /// Takes the one of the site with this id away.
    Remove(i64),
}

/// Changes the password of a site of anybody.
///
/// # Errors
///
/// 400, 404, 422, 500.
pub(crate) fn host_step(
    db: &Database,
    step: &HostStep<'_>,
    ctx: &WriteContext,
) -> Result<SiteWritten, Problem> {
    match *step {
        HostStep::Set(id, document, passwords) => {
            let request: SitePasswordRequest = action_of(document)?;
            check_rule(&request.password, passwords)?;
            // One that cannot be read is refused below.
            if let Some((site, owner)) = anybodys(db, id)? {
                check_names(&request.password, &site)?;
                let owner = owner.unwrap_or_default();
                let names = [site.name.as_str(), site.address.as_str(), &owner];
                if passwords.easy_now(&request.password, &names) {
                    return Err(easy());
                }
            }
            let hash = passwords
                .hash_now(&request.password)
                .map_err(|error| Problem::internal(&error))?;
            let password = new_password(hash)?;
            change_anybodys(db, id, ctx, |target| {
                db.set_site_password(target, &password, Whose::Everybody, ctx)
            })
        }
        HostStep::Remove(id) => change_anybodys(db, id, ctx, |target| {
            db.remove_site_password(target, None, ctx)
        }),
    }
}
