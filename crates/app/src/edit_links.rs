//! The edit link of a text for its owner (#51, ADR 0069): `POST` and `DELETE /api/v1/sites/{domain}/{name}/text/edit-link`, and the same on the
//! host (`stuffcloud-app site set-edit-link|remove-edit-link <id>`). What the link opens is in [`crate::site_texts`].
//!
//! - **The secret is shown once**, in the answer that makes it, and lies in the fragment of the link, which a browser sends to no server
//!   (ADR 0030). The database has its hash.
//! - **A text has one link or none.** Making one ends the one before.
//! - **Withdrawing has no pace**, because it must work at any time. For the same reason a client leaves `If-Match` out when it ends a link: whoever
//!   has the link can change the tag of the site at any time.

use std::fmt;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::token::Token;
use stuffcloud_db::{Database, Whose, WriteContext, token_hash};
use utoipa::ToSchema;

use crate::auth::new_token;
use crate::problem::{Problem, ProblemBody};
use crate::sites::{SiteKeyPath, SiteWritten, admit_change, change, change_anybodys, response};
use crate::state::AppState;
use crate::token_api::write_context;

/// The edit link of a text, below `/api/v1`.
pub const EDIT_LINK_PATH: &str = "/sites/{domain}/{name}/text/edit-link";

/// The link with this secret. The page of the app takes it out of the address before it shows anything.
#[must_use]
pub fn edit_link(app: &Origin, secret: &Token) -> String {
    format!("{app}/edit#text={}", secret.to_hex())
}

/// The answer that makes an edit link: the only one with its secret.
#[derive(Clone, PartialEq, Serialize, ToSchema)]
pub struct EditLinkWritten {
    /// The site after it. `meta.text.edit_link_since` says that there is a link.
    #[serde(flatten)]
    pub site: SiteWritten,
    /// The link. Whoever has it can read and change the title and the files of the text, without an account. It is not shown again.
    /// Absent in a dry run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// Leaves the link out.
impl fmt::Debug for EditLinkWritten {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditLinkWritten")
            .field("site", &self.site)
            .finish_non_exhaustive()
    }
}

impl EditLinkWritten {
    fn new(site: SiteWritten, app: &Origin, secret: &Token) -> Self {
        let link = (!site.dry_run).then(|| edit_link(app, secret));
        Self { site, link }
    }
}

async fn set_inner(
    state: &AppState,
    key: SiteKeyPath,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    admit_change(state, &parts)?;
    let ctx = write_context(state, &parts)?;
    let secret = new_token()?;
    let hash = token_hash(&secret);
    let written = change(state, key, &parts, ctx, move |db, target, host, ctx| {
        db.set_edit_link(target, &hash, host.whose(), ctx)
    })
    .await?;
    let status = if written.dry_run {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let written = EditLinkWritten::new(written, &state.auth().app_origin, &secret);
    Ok((status, Json(written)).into_response())
}

/// `POST /api/v1/sites/{domain}/{name}/text/edit-link`.
#[utoipa::path(
    post,
    path = "/api/v1/sites/{domain}/{name}/text/edit-link",
    tag = "sites",
    operation_id = "setEditLink",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag of the site matches. Every change through the link makes another one, so leave this out to end a link"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag of the site does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "A dry run", body = EditLinkWritten),
        (status = 201, description = "The text has this edit link. The one that it had before opens nothing any more", body = EditLinkWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site is not a text (conflict)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many changes to the sites of the account in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn set_edit_link(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    set_inner(&state, key, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/sites/{domain}/{name}/text/edit-link`.
#[utoipa::path(
    delete,
    path = "/api/v1/sites/{domain}/{name}/text/edit-link",
    tag = "sites",
    operation_id = "removeEditLink",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag of the site matches. Every change through the link makes another one, so leave this out to end a link"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag of the site does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "The link takes no change any more (or a dry run). What came through it before stays, and a version that is being published at this moment still appears: `resource.meta.version.state` is `publishing` then", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn remove_edit_link(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let ctx = match write_context(&state, &parts) {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    change(&state, key, &parts, ctx, |db, target, host, ctx| {
        db.remove_edit_link(target, host.whose(), ctx)
    })
    .await
    .map_or_else(IntoResponse::into_response, response)
}

/// Gives the text of anybody an edit link, on the host.
///
/// # Errors
///
/// 404, 409, 500.
pub(crate) fn host_set(
    db: &Database,
    id: i64,
    app: &Origin,
    ctx: &WriteContext,
) -> Result<EditLinkWritten, Problem> {
    let secret = new_token()?;
    let written = change_anybodys(db, id, ctx, |target| {
        db.set_edit_link(target, &token_hash(&secret), Whose::Everybody, ctx)
    })?;
    Ok(EditLinkWritten::new(written, app, &secret))
}

/// Withdraws the edit link of the text of anybody, on the host.
///
/// # Errors
///
/// 404, 500.
pub(crate) fn host_remove(
    db: &Database,
    id: i64,
    ctx: &WriteContext,
) -> Result<SiteWritten, Problem> {
    change_anybodys(db, id, ctx, |target| {
        db.remove_edit_link(target, Whose::Everybody, ctx)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::WriteChange;

    #[test]
    fn the_link_has_its_secret_in_the_fragment_and_no_debug_output_has_it() {
        let app = Origin::parse(b"https://app.example.com").unwrap();
        let secret = Token::from_bytes([0xab; 32]);
        let link = format!("https://app.example.com/edit#text={}", "ab".repeat(32));
        assert_eq!(edit_link(&app, &secret), link);
        let written = |dry_run| SiteWritten {
            result: WriteChange::Updated,
            dry_run,
            diff: Vec::new(),
            name_held_until: None,
            resource: None,
        };
        let made = EditLinkWritten::new(written(false), &app, &secret);
        assert_eq!(made.link.as_deref(), Some(link.as_str()));
        assert_eq!(
            format!("{made:?}"),
            format!("EditLinkWritten {{ site: {:?}, .. }}", written(false))
        );
        assert_eq!(
            EditLinkWritten::new(written(true), &app, &secret).link,
            None
        );
    }
}
