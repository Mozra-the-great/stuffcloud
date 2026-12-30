//! The HTTP side of the optional mailer (A-10, ADR 0015).
//!
//! - `GET /api/v1/features` (public): what this instance can do that depends on its set-up.
//!   `mail` says whether the settings group `smtp` exists and its password, if one is stored, can
//!   be opened with the secrets key (#152): a client reads it before it offers "forgot your
//!   password?", and says why when mail is off (an admin hands out reset links instead).
//!   `password_min_length` is the shortest new password the instance takes, so a form can say it
//!   beforehand, `passkeys` whether the app address can have passkeys (A-04), `oidc` the name of the login through
//!   the provider (A-06), and `retention` how long sessions and the audit log are kept, for the privacy page (A-12).
//!   It tells nothing about accounts.
//! - `POST /api/v1/auth/password-reset/request` (public): asks for a reset link by e-mail. The
//!   answer is `202` with no body for every login name or address, known or not, an admin
//!   account or an account without an address, so it tells nothing about which accounts exist;
//!   the work happens after the answer ([`crate::mail`]). Without mail it is `409
//!   mail-not-configured`, which does not depend on the account either. The client address is
//!   throttled for every request, and an account gets at most one token per
//!   [`crate::mail::RESET_COOLDOWN_MS`]. The mail goes only to the address stored for the account,
//!   never to one from the request. The link in it is redeemed with
//!   `POST /api/v1/auth/password-reset`.

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::account::Identifier;
use stuffcloud_core::mail::ResetMailRequest;
use stuffcloud_core::session::MINUTE_MS;
use utoipa::ToSchema;

use crate::accounts::{REASON_THROTTLED, client_of, parse_body};
use crate::auth::note_rejection;
use crate::mail::{QUEUE_FULL_WAIT_MS, Rejected, ResetJob, smtp_settings};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::single_sign_on::setup;
use crate::state::AppState;

/// Route of the features below `/api/v1`.
pub const FEATURES_PATH: &str = "/features";
/// Route of the request for a reset link by e-mail below `/api/v1`.
pub const RESET_REQUEST_PATH: &str = "/auth/password-reset/request";

/// What this instance can do that depends on how it is set up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Features {
    /// Whether the instance can send mail (the settings group `smtp` exists and a
    /// stored password can be opened): with it an account
    /// can ask for a password reset link itself, without it an admin issues the link.
    pub mail: bool,
    /// The shortest new password the instance takes, in characters (8 to 128, set by the
    /// operator with `STUFFCLOUD_PASSWORD_MIN_LENGTH`). The other rules of a new password show
    /// only in the answer to it.
    #[schema(minimum = 8, maximum = 128, example = 12)]
    pub password_min_length: usize,
    /// Whether passkeys work at the app address: not when it is an IP address, or `http` anywhere
    /// but on localhost.
    /// Always sent; optional in the schema because it came later (a client reads a missing one as
    /// no passkeys).
    #[schema(required = false)]
    pub passkeys: bool,
    /// How long the instance keeps what it stores about people; the privacy page says it (A-12).
    /// Always sent; optional in the schema because it came later.
    #[schema(required = false)]
    pub retention: Retention,
    /// What the button of the login through the OpenID provider says; missing when there is no such login
    /// (no settings group `oidc`, or its stored client secret cannot be opened).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "Single sign-on")]
    pub oidc: Option<String>,
}

/// The periods the operator sets in the deployment configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Retention {
    /// Days until a row of the audit log is removed (`STUFFCLOUD_AUDIT_RETENTION_DAYS`).
    #[schema(minimum = 90, maximum = 3650, example = 365)]
    pub audit_log_days: i64,
    /// Minutes without use after which a session ends (`STUFFCLOUD_SESSION_IDLE_MINUTES`).
    #[schema(example = 480)]
    pub session_idle_minutes: i64,
    /// Minutes after the login at which a session ends in any case
    /// (`STUFFCLOUD_SESSION_ABSOLUTE_HOURS`).
    #[schema(example = 10080)]
    pub session_max_minutes: i64,
}

/// Whether mail can be sent as far as the instance knows: the `smtp` settings exist, and a stored
/// password can be opened (#152).
async fn mail_works(state: &AppState) -> Result<bool, Problem> {
    Ok(smtp_settings(state)
        .await?
        .is_some_and(|setup| setup.blocked(state.vault()).is_none()))
}

async fn features_inner(state: &AppState) -> Result<Response, Problem> {
    let mail = mail_works(state).await?;
    let timeouts = state.auth().timeouts;
    let oidc = setup(state)
        .await?
        .filter(|setup| setup.blocked(state.vault()).is_none())
        .map(|setup| setup.oidc.name);
    let password_min_length = state.accounts().passwords().policy().min_chars();
    Ok(Json(Features {
        mail,
        password_min_length,
        passkeys: state.passkeys().rp_id().is_some(),
        retention: Retention {
            audit_log_days: state.audit_retention_days(),
            session_idle_minutes: timeouts.idle_ms / MINUTE_MS,
            session_max_minutes: timeouts.absolute_ms / MINUTE_MS,
        },
        oidc,
    })
    .into_response())
}

/// `GET /api/v1/features`.
#[utoipa::path(
    get,
    path = "/api/v1/features",
    tag = "operations",
    operation_id = "getFeatures",
    responses(
        (status = 200, description = "What this instance can do", body = Features),
    ),
)]
pub async fn get_features(State(state): State<AppState>) -> Response {
    features_inner(&state)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn request_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let form: ResetMailRequest = parse_body(&parts, body).await?;
    if !mail_works(state).await? {
        return Err(Problem::with_detail(
            ProblemKind::MailNotConfigured,
            "this instance sends no mail: ask an administrator for a reset link",
        ));
    }
    if let Some(wait) = state
        .accounts()
        .throttles()
        .reset_request_attempt(client_of(state, &parts).bucket, state.now_millis())
    {
        note_rejection(state, REASON_THROTTLED, parts.method.as_str());
        return Err(Problem::too_many_requests(wait));
    }
    // Text that is neither a login name nor an address names no account: answered like any
    // other request, so the answer says nothing about the rules for names.
    if let Some(identifier) = Identifier::from_input(&form.login) {
        let job = ResetJob {
            identifier,
            language: form.language(),
        };
        state
            .mailer()
            .submit(job)
            .map_err(|rejected| match rejected {
                Rejected::Full => Problem::mail_busy(QUEUE_FULL_WAIT_MS),
                Rejected::Unavailable => Problem::internal(&"the mailer is not running"),
            })?;
    }
    Ok(StatusCode::ACCEPTED.into_response())
}

/// `POST /api/v1/auth/password-reset/request`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/password-reset/request",
    tag = "auth",
    operation_id = "requestPasswordReset",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = ResetMailRequest, description = "The login name or e-mail address, and the language of the mail"),
    responses(
        (status = 202, description = "Accepted: if the account exists, has an e-mail address, does not log in through the sign-in provider only, is not an admin and was not one (unless the operator allowed links for it again) and was not sent a link in the last 5 minutes, a mail with a reset link is on its way (the answer is the same for every account)"),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance sends no mail (mail-not-configured); ask an administrator for a link", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields (empty or too long)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests from this client, or too many mails waiting; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next request is taken"))),
    ),
)]
pub async fn request_password_reset(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    request_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use stuffcloud_core::account::PasswordPolicy;
    use stuffcloud_core::client_ip::ProxyList;

    use super::*;
    use crate::accounts::Accounts;
    use crate::password::{Argon2Settings, Blocklist, Passwords};

    /// The minimum is the configured one, not the default, at both ends of its range.
    #[tokio::test]
    async fn the_features_name_the_configured_minimum_length() {
        for min_chars in [8, 128] {
            let passwords = Passwords::new(
                Argon2Settings::CHEAPEST,
                PasswordPolicy::new(min_chars).unwrap(),
                Blocklist::default(),
                2,
            )
            .unwrap();
            let state = crate::state::tests::state_with_accounts(Accounts::new(
                passwords,
                ProxyList::default(),
            ))
            .with_audit_retention(100);
            let response = get_features(State(state)).await;
            assert_eq!(response.status(), StatusCode::OK);
            let body = axum::body::to_bytes(response.into_body(), 1024)
                .await
                .unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                serde_json::json!({
                    "mail": false,
                    "password_min_length": min_chars,
                    "passkeys": true,
                    "retention": {
                        "audit_log_days": 100,
                        "session_idle_minutes": 480,
                        "session_max_minutes": 10_080,
                    },
                })
            );
        }
    }
}
