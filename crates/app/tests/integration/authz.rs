//! Central authorisation (A-07, acceptance criteria of #37):
//!
//! - every operation of the OpenAPI document has a declared policy, and the routes of the
//!   application are exactly those operations;
//! - the matrix test: every caller (anonymous, each role with a session, a service account's
//!   session, tokens of each role with several scope sets) against every declared route gets the
//!   status the matrix says, including a token with admin scopes owned by a non-admin and a
//!   service account trying to log in interactively;
//! - the expectations below are written out by hand and independently of `stuffcloud-core`, so
//!   a mistake in the policy cannot hide behind itself;
//! - refusals are counted, audited without personal data and rate limited; a role change ends
//!   the sessions of the account.

use std::net::Ipv4Addr;

use axum::Router;
use axum::extract::Request;
use axum::http::{Method, Request as HttpRequest};
use axum::middleware::{Next, from_fn};
use serde_json::json;
use stuffcloud_app::access::{Declared, operations, verify};
use stuffcloud_app::auth::{ApiCaller, Authentication, EditCaller, KeyCaller, start_session};
use stuffcloud_app::hosting::Hosting;
use stuffcloud_app::request_body::Takes;
use stuffcloud_app::server::{declared_routes, endpoints};
use stuffcloud_app::state::Clock;
use stuffcloud_app::tokens::issued;
use stuffcloud_core::account::Login;
use stuffcloud_core::policy::{Hold, Requirement};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::subdomain::RANDOM_LEN;
use stuffcloud_core::token::Token;
use stuffcloud_core::zone::Domain;
use stuffcloud_db::{
    NewAccount, NewAnonymousSite, Registration, Session, SiteCreation, TokenLookup, User,
    WriteContext, token_hash,
};
use tower::ServiceExt;

use crate::anonymous_sites::zone_for_all;
use crate::common::{EPOCH, Policy, TestApp, bearer, csrf_headers};
use crate::hosted::put_zone;

const SETTINGS: &str = "/api/v1/settings/reserved-names";
const SIGNUP: &str = "/api/v1/settings/signup";

/// Who may use what, written out by hand: the permission, whether anonymous clients have it and
/// the lowest role that does.
const MATRIX: [(&str, bool, Role); 20] = [
    ("sites:read", false, Role::User),
    ("sites:write", true, Role::User),
    ("account:read", false, Role::User),
    ("account:write", false, Role::User),
    ("tokens:read", false, Role::User),
    ("tokens:write", false, Role::User),
    ("admin:zones:read", false, Role::Admin),
    ("admin:zones:write", false, Role::Admin),
    ("admin:users:read", false, Role::Admin),
    ("admin:users:write", false, Role::Admin),
    ("admin:settings:read", false, Role::Admin),
    ("admin:settings:write", false, Role::Admin),
    ("admin:blocklist:read", false, Role::Moderator),
    ("admin:blocklist:write", false, Role::Moderator),
    ("admin:tokens:read", false, Role::Admin),
    ("admin:tokens:write", false, Role::Admin),
    ("admin:audit:read", false, Role::Admin),
    ("admin:audit:write", false, Role::Admin),
    ("moderation:read", false, Role::Moderator),
    ("moderation:write", false, Role::Moderator),
];

/// A caller of the matrix test.
#[derive(Debug, Clone)]
enum Caller {
    Anonymous,
    /// A browser session of an account; `fresh`: its login or step-up is within five minutes.
    Session {
        role: Role,
        kind: UserKind,
        fresh: bool,
    },
    /// An API token: the owner and the scopes.
    Token {
        role: Role,
        kind: UserKind,
        scopes: &'static [&'static str],
    },
    /// Whoever has the edit link of a text.
    EditLink,
    /// Whoever has the key of a site without an account.
    SiteKey,
}

/// What the matrix says should happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expected {
    Allowed,
    Status(u16),
    /// 403 `step-up-required`: allowed by the matrix, but the session is not fresh.
    StepUp,
}

fn lowest_role(permission: &str) -> (bool, Role) {
    let (_, anonymous, role) = MATRIX
        .iter()
        .find(|(name, _, _)| *name == permission)
        .copied()
        .unwrap();
    (anonymous, role)
}

/// Whether the scope grants the permission: the same area, and `write` grants `read` too.
fn scope_grants(scope: &str, permission: &str) -> bool {
    let (scope_area, scope_level) = scope.rsplit_once(':').unwrap();
    let (area, level) = permission.rsplit_once(':').unwrap();
    scope_area == area && (scope_level == "write" || level == "read")
}

/// How fresh a session must be for a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fresh {
    /// Any session (or token) with the permission.
    Any,
    /// Any session or token with the permission; never an anonymous client.
    Account,
    /// A session that stepped up a short time ago; never a token.
    StepUp,
    /// A session that stepped up a short time ago, or a token with the permission (issuing
    /// tokens).
    Issue,
    /// The edit link of a text, whoever has it; never an account.
    EditLink,
    /// The key of a site, in the same way.
    SiteKey,
}

/// The requirement of a route in the words of the hand-written matrix.
fn need(requirement: Requirement) -> Option<(bool, Option<String>, Fresh)> {
    // (is a session route, permission, how fresh a session must be)
    match requirement {
        Requirement::Public => None,
        Requirement::Session => Some((true, None, Fresh::Any)),
        Requirement::Permit(permission) => Some((false, Some(permission.to_string()), Fresh::Any)),
        Requirement::Account(permission) => {
            Some((false, Some(permission.to_string()), Fresh::Account))
        }
        Requirement::StepUp(permission) => {
            Some((false, Some(permission.to_string()), Fresh::StepUp))
        }
        Requirement::Issue(permission) => Some((false, Some(permission.to_string()), Fresh::Issue)),
        Requirement::EditLink => Some((false, None, Fresh::EditLink)),
        Requirement::SiteKey => Some((false, None, Fresh::SiteKey)),
    }
}

fn expected(caller: &Caller, requirement: Requirement) -> Expected {
    let Some((session_route, permission, fresh_needed)) = need(requirement) else {
        return Expected::Allowed;
    };
    // A link opens the routes for links and nothing else, and nobody else opens them. So it is with a key.
    for (has_it, own) in [
        (matches!(caller, Caller::EditLink), Fresh::EditLink),
        (matches!(caller, Caller::SiteKey), Fresh::SiteKey),
    ] {
        if has_it != (fresh_needed == own) {
            return Expected::Status(401);
        }
        if has_it {
            return Expected::Allowed;
        }
    }
    if session_route {
        return match caller {
            Caller::Anonymous | Caller::EditLink | Caller::SiteKey => Expected::Status(401),
            Caller::Token { .. }
            | Caller::Session {
                kind: UserKind::Service,
                ..
            } => Expected::Status(403),
            // A route that only needs a session does not look at its age.
            Caller::Session {
                kind: UserKind::Person,
                ..
            } => Expected::Allowed,
        };
    }
    let permission = permission.unwrap();
    let (anonymous, lowest) = lowest_role(&permission);
    match caller {
        Caller::Anonymous if anonymous && fresh_needed != Fresh::Account => Expected::Allowed,
        Caller::Anonymous | Caller::EditLink | Caller::SiteKey => Expected::Status(401),
        Caller::Session {
            kind: UserKind::Service,
            ..
        } => Expected::Status(403),
        // A step-up route is for a browser session: never a token, whatever its scopes. The role
        // is checked before the age of the session, so a refusal never tells a stale session of
        // a role without the permission to step up.
        Caller::Session { role, fresh, .. } if *role >= lowest => {
            if matches!(fresh_needed, Fresh::StepUp | Fresh::Issue) && !fresh {
                Expected::StepUp
            } else {
                Expected::Allowed
            }
        }
        Caller::Session { .. } => Expected::Status(403),
        Caller::Token { .. } if fresh_needed == Fresh::StepUp => Expected::Status(403),
        Caller::Token { role, scopes, .. } => {
            if scopes.iter().any(|scope| scope_grants(scope, &permission)) && *role >= lowest {
                Expected::Allowed
            } else {
                Expected::Status(403)
            }
        }
    }
}

const SCOPE_SETS: [&[&str]; 6] = [
    &[],
    &["sites:write"],
    &["admin:settings:read"],
    &["admin:settings:write"],
    &["admin:settings:write", "sites:read", "moderation:write"],
    &[
        "sites:write",
        "account:write",
        "tokens:write",
        "admin:zones:write",
        "admin:users:write",
        "admin:settings:write",
        "admin:blocklist:write",
        "admin:tokens:write",
        "admin:audit:write",
        "moderation:write",
    ],
];

fn callers() -> Vec<(String, Caller)> {
    let mut all = vec![
        ("anonymous".to_owned(), Caller::Anonymous),
        ("edit link".to_owned(), Caller::EditLink),
        ("site key".to_owned(), Caller::SiteKey),
    ];
    for kind in UserKind::ALL {
        for role in Role::ALL {
            for fresh in [true, false] {
                let age = if fresh { "fresh" } else { "stale" };
                all.push((
                    format!("{kind:?} {role:?} {age} session"),
                    Caller::Session { role, kind, fresh },
                ));
            }
            for scopes in SCOPE_SETS {
                all.push((
                    format!("{kind:?} {role:?} token {scopes:?}"),
                    Caller::Token { role, kind, scopes },
                ));
            }
        }
    }
    all
}

fn user(id: i64, role: Role, kind: UserKind) -> User {
    User {
        id,
        login: format!("caller{id}"),
        kind,
        role,
        created_at: 0,
    }
}

/// The caller as `authenticate` would hand it over at `now`: a fresh session was created at
/// `now`, a stale one long before.
///
/// Only the guard looks at it: a route that writes looks the credential up again, so a caller that
/// is let through needs a real one ([`real_authentication`]).
fn authentication(caller: &Caller, id: i64, now: i64) -> Authentication {
    match caller {
        Caller::Anonymous => Authentication::Anonymous,
        Caller::Session { role, kind, fresh } => Authentication::Session(Session {
            id,
            user: user(id, *role, *kind),
            token_hash: [0; 32].into(),
            csrf_hash: [0; 32].into(),
            created_at: if *fresh { now } else { 0 },
            last_seen_at: 0,
            stepped_up_at: None,
            hold: Hold::None,
        }),
        Caller::Token { role, kind, scopes } => Authentication::Token(ApiCaller {
            owner: user(id, *role, *kind),
            scopes: Scopes::parse(scopes.iter().copied()).unwrap(),
            token_id: id,
            expires_at: None,
            token_hash: [0; 32].into(),
            owner_lacks_factor: false,
            awaits_provider: false,
        }),
        Caller::EditLink => Authentication::EditLink(EditCaller {
            site: 1,
            owner_id: id,
            token_hash: [0; 32].into(),
        }),
        Caller::SiteKey => Authentication::SiteKey(KeyCaller {
            site: 1,
            token_hash: [0; 32].into(),
            client: Hosting::default().stranger(Ipv4Addr::LOCALHOST.into()),
        }),
    }
}

/// [`authentication`] with an account and a new session or token in the database. A service account
/// has no session to create, and none of its writes is ever let through.
fn real_authentication(app: &TestApp, caller: &Caller, user: &User) -> Authentication {
    match caller {
        Caller::Session {
            kind: UserKind::Person,
            fresh,
            ..
        } => {
            let created_at = if *fresh { EPOCH } else { EPOCH - 30 * 60_000 };
            Authentication::Session(app.session_created_at(user.id, created_at).session)
        }
        Caller::Token { scopes, .. } => {
            let context = WriteContext {
                now: EPOCH,
                actor: None,
                dry_run: false,
            };
            let _ = app.db.revoke_all_tokens(user.id, &context).unwrap();
            let hash = issued(&app.token_for(user.id, "matrix", scopes, None)).hash;
            let TokenLookup::Active(token) = app.db.find_token(&hash, EPOCH).unwrap() else {
                panic!("the token was just made");
            };
            Authentication::Token(ApiCaller {
                owner: user.clone(),
                scopes: token.scopes,
                token_id: token.id,
                expires_at: None,
                token_hash: hash,
                owner_lacks_factor: token.owner_lacks_factor,
                awaits_provider: false,
            })
        }
        Caller::SiteKey => {
            let hash = token_hash(&Token::from_bytes([9; 32]));
            let site = app.db.find_site_key(&hash).unwrap().unwrap_or_else(|| {
                put_zone(app, "example.org", &zone_for_all());
                let mut draw = [0; RANDOM_LEN];
                getrandom::fill(&mut draw).unwrap();
                let new = NewAnonymousSite {
                    zone: &Domain::parse("example.org").unwrap(),
                    draws: &[draw],
                    app_host: "app.example.com",
                    token_hash: &hash,
                };
                let ctx = WriteContext {
                    now: EPOCH,
                    actor: None,
                    dry_run: false,
                };
                let made = app.db.create_anonymous_site(&new, &ctx).unwrap();
                let SiteCreation::Created { site, .. } = made else {
                    panic!("{made:?}");
                };
                site.id
            });
            Authentication::SiteKey(KeyCaller {
                site,
                token_hash: hash,
                client: app.state.hosting().stranger(Ipv4Addr::LOCALHOST.into()),
            })
        }
        other => authentication(other, user.id, EPOCH),
    }
}

/// The real routes, each behind its guard, without the cookie and CSRF middleware: a layer in
/// front of them puts the given caller into the request, as `authenticate` would.
pub(crate) fn router_for(app: &TestApp, authentication: Authentication) -> Router {
    let (routes, _declared) = endpoints(app.state.clone()).into_parts();
    routes
        .layer(from_fn(move |mut request: Request, next: Next| {
            let authentication = authentication.clone();
            async move {
                let _previous = request.extensions_mut().insert(authentication);
                next.run(request).await
            }
        }))
        .with_state(app.state.clone())
}

fn request_for(route: &Declared) -> HttpRequest<axum::body::Body> {
    let mut builder = HttpRequest::builder()
        .method(route.method.clone())
        .uri(route.path.as_str());
    let body = if route.method == Method::PUT {
        builder = builder.header("content-type", "application/json");
        axum::body::Body::from(json!({"names": ["intranet"]}).to_string())
    } else {
        axum::body::Body::empty()
    };
    builder.body(body).unwrap()
}

#[test]
fn every_operation_of_the_document_has_a_declared_policy() {
    let document = stuffcloud_app::openapi::document();
    let declared = declared_routes();
    assert_eq!(verify(&declared, &document), Ok(()));
    let documented = operations(&document);
    assert!(documented.len() >= 10, "{documented:?}");
    assert_eq!(declared.len(), documented.len());
    // Dropping the declaration of any one operation is caught, whichever it is.
    for index in 0..declared.len() {
        let mut fewer = declared.clone();
        let removed = fewer.remove(index);
        let error = verify(&fewer, &document).unwrap_err();
        assert_eq!(error.0.len(), 1, "{removed:?}");
        assert!(error.0[0].ends_with("declares no policy"), "{error}");
    }
}

/// Every declared route with the label of its requirement.
const REQUIREMENTS: [(&str, &str, &str); 196] = [
    ("/api/v1/hosting", "GET", "sites:read"),
    ("/api/v1/sites", "GET", "sites:read"),
    // The matrix gives `sites:write` to everyone for the sites of #54; these belong to an account.
    ("/api/v1/sites", "POST", "sites:write (account)"),
    ("/api/v1/sites/{domain}/{name}", "GET", "sites:read"),
    (
        "/api/v1/sites/{domain}/{name}",
        "PUT",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}",
        "DELETE",
        "sites:write (account)",
    ),
    ("/api/v1/sites/{domain}/{name}/files", "GET", "sites:read"),
    ("/api/v1/sites/{domain}/{name}/text", "GET", "sites:read"),
    (
        "/api/v1/sites/{domain}/{name}/text/to-files",
        "POST",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/text/edit-link",
        "POST",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/text/edit-link",
        "DELETE",
        "sites:write (account)",
    ),
    ("/api/v1/edit-link/text", "GET", "edit link"),
    ("/api/v1/edit-link/text", "PUT", "edit link"),
    // Whatever is possible with the key of a site without an account (ADR 0083).
    ("/api/v1/anonymous-site", "DELETE", "site key"),
    ("/api/v1/anonymous-site", "GET", "site key"),
    ("/api/v1/anonymous-site/lifetime", "PUT", "site key"),
    ("/api/v1/anonymous-site/put-up", "POST", "site key"),
    ("/api/v1/anonymous-site/take-down", "POST", "site key"),
    ("/api/v1/anonymous-site/versions", "POST", "site key"),
    (
        "/api/v1/anonymous-site/versions/{version}",
        "DELETE",
        "site key",
    ),
    (
        "/api/v1/anonymous-site/versions/{version}/files",
        "GET",
        "site key",
    ),
    (
        "/api/v1/anonymous-site/versions/{version}/files/{path}",
        "DELETE",
        "site key",
    ),
    (
        "/api/v1/anonymous-site/versions/{version}/files/{path}",
        "PUT",
        "site key",
    ),
    (
        "/api/v1/anonymous-site/versions/{version}/publish",
        "POST",
        "site key",
    ),
    ("/api/v1/anonymous-hosting", "GET", "sites:write"),
    ("/api/v1/anonymous-sites", "POST", "sites:write"),
    (
        "/api/v1/sites/{domain}/{name}/appeal",
        "POST",
        "sites:write (account)",
    ),
    (
        "/api/v1/settings/blocklist",
        "DELETE",
        "admin:settings:write",
    ),
    ("/api/v1/settings/blocklist", "GET", "admin:settings:read"),
    ("/api/v1/settings/blocklist", "PUT", "admin:settings:write"),
    (
        "/api/v1/settings/anonymous-sites",
        "DELETE",
        "admin:settings:write",
    ),
    (
        "/api/v1/settings/anonymous-sites",
        "GET",
        "admin:settings:read",
    ),
    (
        "/api/v1/settings/anonymous-sites",
        "PUT",
        "admin:settings:write",
    ),
    (
        "/api/v1/sites/{domain}/{name}/text",
        "PUT",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/lifetime",
        "PUT",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/password",
        "PUT",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/password",
        "DELETE",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/take-down",
        "POST",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/put-up",
        "POST",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/versions",
        "POST",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/archive",
        "POST",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/versions/{version}",
        "DELETE",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/versions/{version}/publish",
        "POST",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/versions/{version}/files",
        "GET",
        "sites:read",
    ),
    (
        "/api/v1/sites/{domain}/{name}/versions/{version}/files/{path}",
        "PUT",
        "sites:write (account)",
    ),
    (
        "/api/v1/sites/{domain}/{name}/versions/{version}/files/{path}",
        "DELETE",
        "sites:write (account)",
    ),
    ("/api/v1/admin/sites", "GET", "admin:zones:read"),
    ("/api/v1/admin/sites/{id}", "GET", "admin:zones:read"),
    ("/api/v1/admin/sites/{id}", "DELETE", "admin:zones:write"),
    (
        "/api/v1/admin/sites/{id}/take-down",
        "POST",
        "admin:zones:write",
    ),
    (
        "/api/v1/admin/pass-keys/replace",
        "POST",
        "admin:zones:write",
    ),
    (
        "/api/v1/admin/texts/presume-read",
        "POST",
        "admin:zones:write",
    ),
    (
        "/api/v1/admin/texts/confirm-unread",
        "POST",
        "admin:zones:write",
    ),
    // A copy of the account, and its end: never for a token (ADR 0045).
    ("/api/v1/account", "DELETE", "account:write (step-up)"),
    ("/api/v1/account/identities", "GET", "account:read"),
    ("/api/v1/account/identities", "POST", "session"),
    (
        "/api/v1/account/identities/options",
        "POST",
        "account:write (step-up)",
    ),
    (
        "/api/v1/account/identities/{id}",
        "DELETE",
        "account:write (step-up)",
    ),
    ("/api/v1/auth/oidc", "POST", "public"),
    ("/api/v1/auth/oidc/account", "POST", "public"),
    ("/api/v1/auth/oidc/options", "POST", "public"),
    ("/api/v1/auth/step-up/oidc", "POST", "session"),
    ("/api/v1/auth/step-up/oidc/options", "POST", "session"),
    (
        "/api/v1/settings/oidc",
        "DELETE",
        "admin:settings:write (step-up)",
    ),
    ("/api/v1/settings/oidc", "GET", "admin:settings:read"),
    (
        "/api/v1/settings/oidc",
        "PUT",
        "admin:settings:write (step-up)",
    ),
    ("/api/v1/account", "GET", "account:read"),
    ("/api/v1/account/limits", "GET", "account:read"),
    (
        "/api/v1/admin/users/{login}/limits",
        "GET",
        "admin:users:read",
    ),
    // A number and no right: a token may set it like every configuration (SF53).
    (
        "/api/v1/admin/users/{login}/limits",
        "PUT",
        "admin:users:write",
    ),
    ("/api/v1/admin/usage", "GET", "admin:users:read"),
    ("/api/v1/admin/usage/disk", "GET", "admin:users:read"),
    ("/api/v1/account/export", "POST", "account:write (step-up)"),
    (
        "/api/v1/account/password",
        "POST",
        "account:write (step-up)",
    ),
    (
        "/api/v1/account/recovery-codes",
        "POST",
        "account:write (step-up)",
    ),
    ("/api/v1/account/passkeys", "GET", "account:read"),
    ("/api/v1/account/passkeys", "POST", "session"),
    (
        "/api/v1/account/passkeys/options",
        "POST",
        "account:write (step-up)",
    ),
    ("/api/v1/account/passkeys/{id}", "GET", "account:read"),
    (
        "/api/v1/account/passkeys/{id}",
        "PUT",
        "account:write (step-up)",
    ),
    (
        "/api/v1/account/passkeys/{id}",
        "DELETE",
        "account:write (step-up)",
    ),
    ("/api/v1/account/second-factor", "GET", "account:read"),
    ("/api/v1/account/sign-in-changes", "GET", "account:read"),
    ("/api/v1/account/totp", "DELETE", "account:write (step-up)"),
    ("/api/v1/account/totp", "POST", "account:write (step-up)"),
    ("/api/v1/account/totp/confirm", "POST", "session"),
    ("/api/v1/admin/audit", "GET", "admin:audit:read"),
    ("/api/v1/admin/invitations", "GET", "admin:users:read"),
    ("/api/v1/admin/invitations", "POST", "admin:users:write"),
    (
        "/api/v1/admin/invitations/{id}",
        "DELETE",
        "admin:users:write",
    ),
    ("/api/v1/admin/users", "GET", "admin:users:read"),
    ("/api/v1/admin/users/{login}", "GET", "admin:users:read"),
    // Whoever makes an admin makes a lasting one: never a token (ADR 0033).
    (
        "/api/v1/admin/users/{login}",
        "DELETE",
        "admin:users:write (step-up)",
    ),
    (
        "/api/v1/admin/users/{login}",
        "PUT",
        "admin:users:write (step-up)",
    ),
    (
        "/api/v1/admin/users/{login}/password-reset",
        "POST",
        "admin:users:write (step-up)",
    ),
    ("/api/v1/admin/secrets", "GET", "admin:settings:read"),
    // It shows and redirects nothing, so a token may do it on a schedule (#152).
    (
        "/api/v1/admin/secrets/rewrap",
        "POST",
        "admin:settings:write",
    ),
    ("/api/v1/admin/service-accounts", "GET", "admin:users:read"),
    (
        "/api/v1/admin/service-accounts/{login}",
        "DELETE",
        "admin:users:write",
    ),
    (
        "/api/v1/admin/service-accounts/{login}",
        "GET",
        "admin:users:read",
    ),
    (
        "/api/v1/admin/service-accounts/{login}",
        "PUT",
        "admin:users:write (step-up for a session)",
    ),
    ("/api/v1/admin/tokens", "GET", "admin:tokens:read"),
    (
        "/api/v1/admin/users/{login}/tokens",
        "DELETE",
        "admin:tokens:write",
    ),
    (
        "/api/v1/admin/users/{login}/tokens",
        "GET",
        "admin:tokens:read",
    ),
    (
        "/api/v1/admin/users/{login}/tokens/{name}",
        "DELETE",
        "admin:tokens:write",
    ),
    (
        "/api/v1/admin/users/{login}/tokens/{name}",
        "GET",
        "admin:tokens:read",
    ),
    (
        "/api/v1/admin/users/{login}/tokens/{name}",
        "PUT",
        "admin:tokens:write (step-up for a session)",
    ),
    (
        "/api/v1/admin/users/{login}/tokens/{name}/rotate",
        "POST",
        "admin:tokens:write (step-up for a session)",
    ),
    ("/api/v1/settings/legal", "DELETE", "admin:settings:write"),
    ("/api/v1/settings/legal", "GET", "public"),
    ("/api/v1/settings/legal", "PUT", "admin:settings:write"),
    ("/api/v1/zones", "GET", "admin:zones:read"),
    ("/api/v1/zones/{domain}", "DELETE", "admin:zones:write"),
    ("/api/v1/zones/{domain}", "GET", "admin:zones:read"),
    ("/api/v1/zones/{domain}", "PUT", "admin:zones:write"),
    (
        "/api/v1/zones/{domain}/held-names",
        "GET",
        "admin:zones:read",
    ),
    (
        "/api/v1/zones/{domain}/held-names/{name}",
        "DELETE",
        "admin:zones:write",
    ),
    ("/api/v1/admin/reports", "GET", "moderation:read"),
    ("/api/v1/admin/reports/{id}", "GET", "moderation:read"),
    (
        "/api/v1/admin/reports/{id}/handle",
        "POST",
        "moderation:write",
    ),
    (
        "/api/v1/admin/reports/{id}/ban-owner",
        "POST",
        "moderation:write (step-up)",
    ),
    ("/api/v1/admin/site-blocks", "GET", "moderation:read"),
    ("/api/v1/admin/site-blocks/{site}", "GET", "moderation:read"),
    (
        "/api/v1/admin/site-blocks/{site}",
        "PUT",
        "moderation:write",
    ),
    ("/api/v1/admin/blocklist", "GET", "admin:blocklist:read"),
    (
        "/api/v1/admin/blocklist/{entry}",
        "DELETE",
        "admin:blocklist:write",
    ),
    (
        "/api/v1/admin/blocklist/{entry}",
        "GET",
        "admin:blocklist:read",
    ),
    (
        "/api/v1/admin/blocklist/{entry}",
        "PUT",
        "admin:blocklist:write",
    ),
    (
        "/api/v1/admin/blocklist/sites/{site}",
        "DELETE",
        "admin:blocklist:write",
    ),
    (
        "/api/v1/admin/site-blocks/{site}",
        "DELETE",
        "moderation:write",
    ),
    (
        "/api/v1/settings/lifetimes",
        "DELETE",
        "admin:settings:write",
    ),
    ("/api/v1/settings/lifetimes", "GET", "admin:settings:read"),
    ("/api/v1/settings/lifetimes", "PUT", "admin:settings:write"),
    ("/api/v1/settings/texts", "DELETE", "admin:settings:write"),
    ("/api/v1/settings/texts", "GET", "admin:settings:read"),
    ("/api/v1/settings/texts", "PUT", "admin:settings:write"),
    (
        "/api/v1/settings/archives",
        "DELETE",
        "admin:settings:write",
    ),
    ("/api/v1/settings/archives", "GET", "admin:settings:read"),
    ("/api/v1/settings/archives", "PUT", "admin:settings:write"),
    ("/api/v1/settings/quotas", "DELETE", "admin:settings:write"),
    ("/api/v1/settings/quotas", "GET", "admin:settings:read"),
    ("/api/v1/settings/quotas", "PUT", "admin:settings:write"),
    (
        "/api/v1/settings/provider-only",
        "GET",
        "admin:settings:read",
    ),
    // A token must not lengthen the time after which it waits itself (ADR 0081).
    (
        "/api/v1/settings/provider-only",
        "PUT",
        "admin:settings:write (step-up)",
    ),
    (
        "/api/v1/settings/provider-only",
        "DELETE",
        "admin:settings:write (step-up)",
    ),
    (
        "/api/v1/settings/second-factor",
        "GET",
        "admin:settings:read",
    ),
    (
        "/api/v1/settings/second-factor",
        "PUT",
        "admin:settings:write (step-up)",
    ),
    (
        "/api/v1/settings/second-factor",
        "DELETE",
        "admin:settings:write (step-up)",
    ),
    ("/api/v1/settings/tools", "DELETE", "admin:settings:write"),
    ("/api/v1/settings/tools", "GET", "public"),
    ("/api/v1/settings/tools", "PUT", "admin:settings:write"),
    ("/api/v1/settings/tokens", "DELETE", "admin:settings:write"),
    ("/api/v1/settings/tokens", "GET", "public"),
    ("/api/v1/settings/tokens", "PUT", "admin:settings:write"),
    ("/api/v1/tokens", "DELETE", "tokens:write"),
    ("/api/v1/tokens", "GET", "tokens:read"),
    ("/api/v1/tokens/{name}", "DELETE", "tokens:write"),
    ("/api/v1/tokens/{name}", "GET", "tokens:read"),
    (
        "/api/v1/tokens/{name}",
        "PUT",
        "tokens:write (step-up for a session)",
    ),
    (
        "/api/v1/tokens/{name}/rotate",
        "POST",
        "tokens:write (step-up for a session)",
    ),
    ("/api/v1/auth/login", "POST", "public"),
    ("/api/v1/auth/login/second-factor", "POST", "public"),
    ("/api/v1/auth/passkey", "POST", "public"),
    ("/api/v1/auth/passkey/options", "POST", "public"),
    ("/api/v1/auth/password-reset", "POST", "public"),
    ("/api/v1/auth/password-reset/request", "POST", "public"),
    ("/api/v1/auth/register", "POST", "public"),
    ("/api/v1/auth/session", "DELETE", "session"),
    ("/api/v1/auth/session", "GET", "public"),
    ("/api/v1/auth/sessions", "DELETE", "session"),
    // A list for the person, and nothing for a token: it says when somebody is there (ADR 0075).
    ("/api/v1/account/sessions", "GET", "session"),
    (
        "/api/v1/account/sessions/{id}",
        "DELETE",
        "account:write (step-up)",
    ),
    (
        "/api/v1/admin/users/{login}/sessions",
        "DELETE",
        "admin:users:write (step-up)",
    ),
    // Lifting the restriction opens ways into the account again (ADR 0081).
    (
        "/api/v1/admin/users/{login}/sign-in",
        "GET",
        "admin:users:read",
    ),
    (
        "/api/v1/admin/users/{login}/sign-in",
        "PUT",
        "admin:users:write (step-up)",
    ),
    // Whoever gives more time lets the password alone set up a factor again (ADR 0080).
    (
        "/api/v1/admin/users/{login}/second-factor/release",
        "POST",
        "admin:users:write (step-up)",
    ),
    ("/api/v1/auth/step-up", "POST", "session"),
    ("/api/v1/auth/step-up/passkey", "POST", "session"),
    ("/api/v1/auth/step-up/passkey/options", "POST", "session"),
    ("/api/v1/features", "GET", "public"),
    ("/api/v1/openapi.json", "GET", "public"),
    (
        "/api/v1/settings/appearance",
        "DELETE",
        "admin:settings:write",
    ),
    ("/api/v1/settings/appearance", "GET", "public"),
    ("/api/v1/settings/appearance", "PUT", "admin:settings:write"),
    (SETTINGS, "DELETE", "admin:settings:write"),
    (SETTINGS, "GET", "public"),
    (SETTINGS, "PUT", "admin:settings:write"),
    // Who may change where the reset mail goes, or open registration, is a session that just
    // proved the password: never a token (#320, ADR 0026).
    (
        "/api/v1/settings/signup",
        "DELETE",
        "admin:settings:write (step-up)",
    ),
    ("/api/v1/settings/signup", "GET", "public"),
    (
        "/api/v1/settings/signup",
        "PUT",
        "admin:settings:write (step-up)",
    ),
    (
        "/api/v1/settings/smtp",
        "DELETE",
        "admin:settings:write (step-up)",
    ),
    ("/api/v1/settings/smtp", "GET", "admin:settings:read"),
    (
        "/api/v1/settings/smtp",
        "PUT",
        "admin:settings:write (step-up)",
    ),
    ("/healthz", "GET", "public"),
    ("/metrics", "GET", "public"),
    ("/readyz", "GET", "public"),
];

#[test]
fn the_requirements_of_the_routes_are_the_documented_ones() {
    let listed: Vec<(String, String, String)> = declared_routes()
        .into_iter()
        .map(|route| {
            (
                route.path,
                route.method.to_string(),
                route.requirement.label(),
            )
        })
        .collect();
    let expected = REQUIREMENTS;
    let mut listed = listed;
    listed.sort();
    let mut expected: Vec<(String, String, String)> = expected
        .iter()
        .map(|(path, method, requirement)| {
            (
                (*path).to_owned(),
                (*method).to_owned(),
                (*requirement).to_owned(),
            )
        })
        .collect();
    expected.sort();
    assert_eq!(listed, expected);
}

#[tokio::test]
async fn the_matrix_every_caller_against_every_route() {
    // A clock that stands still: a fresh session stays fresh through the thousands of requests.
    let app = TestApp::frozen(Policy::Production);
    let declared = declared_routes();
    let mut checked = 0;
    let mut refused = 0;
    for (index, (name, caller)) in callers().into_iter().enumerate() {
        let (role, kind) = match &caller {
            Caller::Anonymous | Caller::EditLink | Caller::SiteKey => {
                (Role::User, UserKind::Person)
            }
            Caller::Session { role, kind, .. } | Caller::Token { role, kind, .. } => (*role, *kind),
        };
        let create = |suffix: &str| {
            app.db
                .create_user(&format!("caller{index}{suffix}"), kind, role, None, EPOCH)
                .unwrap()
        };
        let mut user = create("");
        let mut router = router_for(&app, real_authentication(&app, &caller, &user));
        for route in &declared {
            // A write may end the credential it was sent with (a logout, a revocation).
            if route.method != Method::GET {
                if app.db.user(user.id).unwrap().is_none() {
                    // The caller deleted its own account.
                    user = create("-again");
                }
                router = router_for(&app, real_authentication(&app, &caller, &user));
            }
            let reply = router.clone().oneshot(request_for(route)).await.unwrap();
            let status = reply.status().as_u16();
            match expected(&caller, route.requirement) {
                Expected::Allowed => {
                    assert!(
                        status != 401 && status != 403,
                        "{name}: {} {} answered {status}",
                        route.method,
                        route.path
                    );
                }
                Expected::StepUp => {
                    assert_eq!(
                        status, 403,
                        "{name}: {} {} answered {status}",
                        route.method, route.path
                    );
                    let body = axum::body::to_bytes(reply.into_body(), usize::MAX)
                        .await
                        .unwrap();
                    let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
                    assert_eq!(
                        problem["type"],
                        format!("{}step-up-required", stuffcloud_app::problem::TYPE_BASE)
                    );
                    refused += 1;
                }
                Expected::Status(wanted) => {
                    assert_eq!(
                        status, wanted,
                        "{name}: {} {} answered {status}",
                        route.method, route.path
                    );
                    let body = axum::body::to_bytes(reply.into_body(), usize::MAX)
                        .await
                        .unwrap();
                    let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
                    let slug = if wanted == 401 {
                        "unauthenticated"
                    } else {
                        "forbidden"
                    };
                    assert_eq!(
                        problem["type"],
                        format!("{}{slug}", stuffcloud_app::problem::TYPE_BASE)
                    );
                    refused += 1;
                }
            }
            checked += 1;
        }
    }
    assert_eq!(checked, callers().len() * declared.len());
    assert_eq!(callers().len(), 51);
    assert!(refused > 100, "only {refused} refusals");
}

/// What an account still reaches with a session while it lacks the second factor it needs (ADR 0077), written down
/// by hand: a route is on this list because somebody needs it to set one up, to log out or to leave. Whoever knows
/// only the password gets this far.
const OPEN_WHILE_SETTING_UP: [(&str, &str); 14] = [
    ("DELETE", "/api/v1/account"),
    ("DELETE", "/api/v1/auth/session"),
    ("DELETE", "/api/v1/auth/sessions"),
    ("GET", "/api/v1/account"),
    ("GET", "/api/v1/account/identities"),
    ("GET", "/api/v1/account/passkeys"),
    ("GET", "/api/v1/account/second-factor"),
    ("POST", "/api/v1/account/passkeys"),
    ("POST", "/api/v1/account/passkeys/options"),
    ("POST", "/api/v1/account/totp"),
    ("POST", "/api/v1/account/totp/confirm"),
    ("POST", "/api/v1/auth/step-up"),
    ("POST", "/api/v1/auth/step-up/oidc"),
    ("POST", "/api/v1/auth/step-up/oidc/options"),
];

/// What is left when the time for that is over (ADR 0080): to log out.
const OPEN_WHILE_LOCKED: [(&str, &str); 2] = [
    ("DELETE", "/api/v1/auth/session"),
    ("DELETE", "/api/v1/auth/sessions"),
];

const fn open_while(hold: Hold) -> &'static [(&'static str, &'static str)] {
    match hold {
        Hold::Locked => &OPEN_WHILE_LOCKED,
        Hold::SettingUp | Hold::None => &OPEN_WHILE_SETTING_UP,
        // Only tokens are ever in it, and none of them passes.
        Hold::AwaitsProvider => &[],
    }
}

fn only_the_listed_routes_are_open(hold: Hold) {
    let mut open: Vec<(String, String)> = declared_routes()
        .into_iter()
        .filter(|route| route.open_to >= hold)
        .map(|route| (route.method.to_string(), route.path))
        .collect();
    open.sort();
    let listed: Vec<(String, String)> = open_while(hold)
        .iter()
        .map(|(method, path)| ((*method).to_owned(), (*path).to_owned()))
        .collect();
    assert_eq!(open, listed);
}

#[test]
fn the_routes_open_to_an_account_without_its_factor_are_the_listed_ones() {
    for hold in [Hold::SettingUp, Hold::Locked, Hold::AwaitsProvider] {
        only_the_listed_routes_are_open(hold);
    }
}

/// The matrix once more, for accounts without the second factor they need: every route that is not public and not on
/// the list answers `second-factor-setup-required`, where the account could otherwise go on.
#[tokio::test]
async fn the_matrix_of_an_account_without_the_factor_it_needs() {
    matrix_of(Hold::SettingUp).await;
}

/// And once more, for accounts whose time to set one up is over: nothing but logging out is left to a session from before.
#[tokio::test]
async fn the_matrix_of_an_account_that_is_locked_for_it() {
    matrix_of(Hold::Locked).await;
}

/// Every route against the tokens of a person who has to log in through the provider again (ADR 0081): the public ones pass, and every
/// other one that the token could otherwise use says what it waits for.
#[tokio::test]
async fn the_matrix_of_a_token_that_waits_for_the_provider() {
    let app = TestApp::frozen(Policy::Production);
    let declared = declared_routes();
    let (mut refused, mut open) = (0, 0);
    for (index, (name, caller)) in callers().into_iter().enumerate() {
        let Caller::Token {
            role,
            kind: UserKind::Person,
            ..
        } = &caller
        else {
            continue;
        };
        let login = format!("waits{index}");
        let user = app
            .db
            .create_user(&login, UserKind::Person, *role, None, EPOCH)
            .unwrap();
        let Authentication::Token(token) = real_authentication(&app, &caller, &user) else {
            panic!("no token");
        };
        let waiting = Authentication::Token(ApiCaller {
            awaits_provider: true,
            ..token
        });
        let router = router_for(&app, waiting);
        for route in &declared {
            let reply = router.clone().oneshot(request_for(route)).await.unwrap();
            let status = reply.status().as_u16();
            let what = format!("{name}: {} {} answered {status}", route.method, route.path);
            if route.requirement == Requirement::Public {
                assert!(status != 401 && status != 403, "{what}");
                open += 1;
                continue;
            }
            let (wanted, slug) = match expected(&caller, route.requirement) {
                Expected::Allowed | Expected::StepUp => {
                    refused += 1;
                    (403, "provider-login-required")
                }
                Expected::Status(401) => (401, "unauthenticated"),
                Expected::Status(_) => (403, "forbidden"),
            };
            assert_eq!(status, wanted, "{what}");
            let body = axum::body::to_bytes(reply.into_body(), usize::MAX)
                .await
                .unwrap();
            let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let wanted = format!("{}{slug}", stuffcloud_app::problem::TYPE_BASE);
            assert_eq!(problem["type"], wanted, "{what}");
        }
    }
    assert!(refused > 100 && open > 50, "{refused} refused, {open} open");
}

async fn matrix_of(hold: Hold) {
    let app = TestApp::frozen(Policy::Production);
    app.sql(
        "INSERT INTO resources (kind, key, body, etag, created_at, updated_at)
         VALUES ('settings', 'second-factor', '{\"required_for\":\"everybody\"}', 'x', 0, 0)",
    );
    // Somebody could release the admins.
    let root = NewAccount {
        login: &Login::parse("root").unwrap(),
        email: None,
        role: Role::Admin,
        password_hash: "not a hash",
    };
    let _root = app.db.register(&root, None, EPOCH).unwrap();
    let declared = declared_routes();
    let (mut refused, mut open) = (0, 0);
    for (index, (name, caller)) in callers().into_iter().enumerate() {
        let (role, is_token) = match &caller {
            Caller::Session {
                role,
                kind: UserKind::Person,
                ..
            } => (*role, false),
            Caller::Token {
                role,
                kind: UserKind::Person,
                ..
            } => (*role, true),
            _ => continue,
        };
        let login = Login::parse(&format!("held{index}")).unwrap();
        let account = NewAccount {
            login: &login,
            email: None,
            role,
            password_hash: "not a hash",
        };
        let Registration::Created(created) = app.db.register(&account, None, EPOCH).unwrap() else {
            panic!("{login:?} exists");
        };
        for route in &declared {
            // Anew each time: a logout ends the session.
            app.sql("DELETE FROM factor_times");
            let mut authentication = real_authentication(&app, &caller, &created);
            if hold == Hold::Locked {
                crate::required_factor::use_up_the_time(&app, "root");
                if let Authentication::Session(session) = &mut authentication {
                    session.hold = Hold::Locked;
                }
            }
            let router = router_for(&app, authentication);
            let reply = router.oneshot(request_for(route)).await.unwrap();
            let status = reply.status().as_u16();
            let what = format!("{name}: {} {} answered {status}", route.method, route.path);
            let listed = open_while(hold).contains(&(route.method.as_str(), route.path.as_str()));
            let usual = expected(&caller, route.requirement);
            let passes = route.requirement == Requirement::Public || (listed && !is_token);
            let slug = match usual {
                Expected::Allowed if passes => {
                    assert!(status != 401 && status != 403, "{what}");
                    open += 1;
                    continue;
                }
                Expected::StepUp if passes => "step-up-required",
                Expected::Allowed | Expected::StepUp => {
                    refused += 1;
                    if hold == Hold::Locked && !is_token {
                        "second-factor-overdue"
                    } else {
                        "second-factor-setup-required"
                    }
                }
                Expected::Status(401) => "unauthenticated",
                Expected::Status(_) => "forbidden",
            };
            assert_eq!(
                status,
                if slug == "unauthenticated" { 401 } else { 403 },
                "{what}"
            );
            let body = axum::body::to_bytes(reply.into_body(), usize::MAX)
                .await
                .unwrap();
            let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let wanted = format!("{}{slug}", stuffcloud_app::problem::TYPE_BASE);
            assert_eq!(problem["type"], wanted, "{what}");
        }
    }
    assert!(refused > 500 && open > 50, "{refused} refused, {open} open");
}

#[tokio::test]
async fn a_token_with_admin_scopes_owned_by_a_non_admin_is_refused() {
    let app = TestApp::new(Policy::Production);
    let all_admin: &'static [&'static str] = &[
        "admin:zones:write",
        "admin:users:write",
        "admin:settings:write",
        "admin:blocklist:write",
        "admin:tokens:write",
        "admin:audit:write",
    ];
    for (id, role) in [(1, Role::User), (3, Role::Moderator)] {
        let caller = Caller::Token {
            role,
            kind: UserKind::Person,
            scopes: all_admin,
        };
        let router = router_for(&app, authentication(&caller, id, EPOCH));
        for method in [Method::PUT, Method::DELETE] {
            let route = Declared {
                method,
                path: SETTINGS.to_owned(),
                requirement: Requirement::Public,
                open_to: Hold::None,
                takes: Takes::Nothing,
            };
            let reply = router.clone().oneshot(request_for(&route)).await.unwrap();
            assert_eq!(reply.status().as_u16(), 403, "{role:?}");
        }
    }
    // The same token of an admin works.
    let caller = Caller::Token {
        role: Role::Admin,
        kind: UserKind::Person,
        scopes: all_admin,
    };
    let admin = app
        .db
        .create_user("admin", UserKind::Person, Role::Admin, None, EPOCH)
        .unwrap();
    let authentication = real_authentication(&app, &caller, &admin);
    let Authentication::Token(ApiCaller { token_id, .. }) = &authentication else {
        panic!("{authentication:?}");
    };
    let actor = format!("user:{}/token:{token_id}", admin.id);
    let router = router_for(&app, authentication);
    let put = Declared {
        method: Method::PUT,
        path: SETTINGS.to_owned(),
        requirement: Requirement::Public,
        open_to: Hold::None,
        takes: Takes::Nothing,
    };
    let reply = router.oneshot(request_for(&put)).await.unwrap();
    assert_eq!(reply.status().as_u16(), 201);
    // The refusals are attributed to the owner and to the token (#383), like the write of the admin's
    // token (#299). The tokens of `authentication` have the id of their owner.
    let log = app.db.audit_log().unwrap();
    let denied: Vec<(Option<&str>, &str)> = log
        .iter()
        .filter(|entry| entry.action == "access.denied")
        .map(|entry| (entry.actor.as_deref(), entry.key.as_str()))
        .collect();
    assert_eq!(
        denied,
        [
            (Some("user:1/token:1"), "write:insufficient_role"),
            (Some("user:3/token:3"), "write:insufficient_role")
        ]
    );
    let written = log
        .iter()
        .find(|entry| entry.action == "created" && entry.key == "reserved-names")
        .unwrap();
    assert_eq!(written.actor.as_deref(), Some(actor.as_str()));
}

#[tokio::test]
async fn without_the_authentication_middleware_everything_is_anonymous() {
    // The guards deny by default: a request that never passed `authenticate` is anonymous.
    let app = TestApp::new(Policy::Production);
    let (table, _declared) = endpoints(app.state.clone()).into_parts();
    let router = table.with_state(app.state.clone());
    let put = Declared {
        method: Method::PUT,
        path: SETTINGS.to_owned(),
        requirement: Requirement::Public,
        open_to: Hold::None,
        takes: Takes::Nothing,
    };
    let reply = router.clone().oneshot(request_for(&put)).await.unwrap();
    assert_eq!(reply.status().as_u16(), 401);
    let get = Declared {
        method: Method::GET,
        path: "/healthz".to_owned(),
        requirement: Requirement::Public,
        open_to: Hold::None,
        takes: Takes::Nothing,
    };
    let reply = router.oneshot(request_for(&get)).await.unwrap();
    assert_eq!(reply.status().as_u16(), 200);
}

#[tokio::test]
async fn a_service_account_cannot_log_in_interactively() {
    let app = TestApp::new(Policy::Production);
    let robot = app
        .db
        .create_user("robot", UserKind::Service, Role::Admin, None, 0)
        .unwrap();
    let parts = HttpRequest::builder().body(()).unwrap().into_parts().0;
    let refused = start_session(&app.state, &parts, robot.id)
        .await
        .unwrap_err();
    assert_eq!(
        refused.kind(),
        stuffcloud_app::problem::ProblemKind::Forbidden
    );
    assert_eq!(
        refused.body().detail.as_deref(),
        Some("service accounts have no interactive login; use an API token")
    );
    assert_eq!(app.db.session_count(robot.id).unwrap(), 0);
    let refusals: Vec<_> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "login.refused")
        .collect();
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].actor, Some(format!("user:{}", robot.id)));
    assert_eq!(refusals[0].kind, "user");
    assert_eq!(refusals[0].key, robot.id.to_string());
    assert_eq!(refusals[0].category, "security");
    assert!(!format!("{refusals:?}").contains("robot"));
    let metrics = app.get("/metrics").await.text();
    assert!(
        metrics.contains("stuffcloud_auth_rejections_total{reason=\"service_login\"} 1"),
        "{metrics}"
    );
    // An unknown account is an internal problem, not a refusal.
    let unknown = start_session(&app.state, &parts, 9999).await.unwrap_err();
    assert_eq!(
        unknown.kind(),
        stuffcloud_app::problem::ProblemKind::Internal
    );
}

#[tokio::test]
async fn refusals_are_counted_and_audited_once_a_minute_without_personal_data() {
    let app = TestApp::new(Policy::Production);
    let body = json!({"names": ["intranet"]});
    let alice = app.login("alice.secret", Role::User);
    let bob = app.login("bob.secret", Role::Moderator);
    for _ in 0..5 {
        app.call(Method::PUT, SETTINGS, &alice.write_headers(), Some(&body))
            .await
            .assert_problem(403, "forbidden");
    }
    app.call(Method::DELETE, SETTINGS, &alice.write_headers(), None)
        .await
        .assert_problem(403, "forbidden");
    app.call(Method::PUT, SETTINGS, &bob.write_headers(), Some(&body))
        .await
        .assert_problem(403, "forbidden");
    // Anonymous clients are counted but never audited: they could fill the log at will.
    for _ in 0..3 {
        app.call(Method::PUT, SETTINGS, &csrf_headers(), Some(&body))
            .await
            .assert_problem(401, "unauthenticated");
    }
    let denied: Vec<_> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "access.denied")
        .collect();
    // One row per account and rule within the minute: alice's six refusals are one row.
    assert_eq!(denied.len(), 2, "{denied:?}");
    assert_eq!(
        denied[0].actor,
        Some(format!("user:{}", alice.session.user.id))
    );
    assert_eq!(
        denied[1].actor,
        Some(format!("user:{}", bob.session.user.id))
    );
    for entry in &denied {
        assert_eq!(entry.kind, "admin:settings");
        assert_eq!(entry.key, "write:insufficient_role");
        assert_eq!(entry.category, "security");
        let text = format!("{entry:?}");
        assert!(!text.contains("secret") && !text.contains("alice") && !text.contains("bob"));
    }
    let metrics = app.get("/metrics").await.text();
    assert!(
        metrics.contains("stuffcloud_auth_rejections_total{reason=\"insufficient_role\"} 7"),
        "{metrics}"
    );
    assert!(
        metrics.contains("stuffcloud_auth_rejections_total{reason=\"unauthenticated\"} 3"),
        "{metrics}"
    );
    // Nothing was written by a refused request.
    app.get(SETTINGS).await.assert_problem(404, "not-found");
}

#[tokio::test]
async fn a_role_change_ends_the_sessions_and_the_new_role_applies() {
    let app = TestApp::new(Policy::Production);
    let body = json!({"names": ["intranet"]});
    let admin = app.login("admin", Role::Admin);
    let second = app.session_for(admin.session.user.id);
    assert_eq!(
        app.call(Method::PUT, SETTINGS, &admin.write_headers(), Some(&body))
            .await
            .status
            .as_u16(),
        201
    );
    let id = admin.session.user.id;
    let now = app.clock.now_millis();
    let change = app
        .db
        .set_role(id, Role::User, Some(&format!("user:{id}")), now)
        .unwrap();
    assert_eq!(change.previous, Role::Admin);
    assert_eq!(change.ended_sessions, 2);
    // Both old sessions are gone: the request is anonymous now. A token that names no session is
    // not cleared (a browser deletes by name, so the clear could hit a newer cookie, #308); it
    // authenticates nothing.
    for browser in [&admin, &second] {
        let reply = app
            .call(Method::PUT, SETTINGS, &browser.write_headers(), Some(&body))
            .await;
        reply.assert_problem(401, "unauthenticated");
        assert_eq!(reply.set_cookies(), Vec::<String>::new());
    }
    // A new login carries the new role: no longer allowed to write.
    let again = app.session_for(id);
    app.call(Method::PUT, SETTINGS, &again.write_headers(), Some(&body))
        .await
        .assert_problem(403, "forbidden");
    let actions = app.audit_actions();
    assert!(
        actions.contains(&"user.role_changed".to_owned()),
        "{actions:?}"
    );
    assert!(
        actions.contains(&"session.ended_by_role_change".to_owned()),
        "{actions:?}"
    );
}

/// #320: a token cannot open registration (a lasting account from a token) or change the
/// sign-up mode at all; a browser session that just proved the password can (ADR 0026). The
/// settings groups that make nobody an account stay open to a token with the scope.
#[tokio::test]
async fn a_token_cannot_open_registration() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("admin", Role::Admin);
    let leaked = app.token_for(
        admin.session.user.id,
        "ops",
        &["admin:settings:write"],
        None,
    );
    let token = [bearer(&leaked)];
    let open = json!({"mode": "open"});
    app.call(Method::PUT, SIGNUP, &token, Some(&open))
        .await
        .assert_problem(403, "forbidden");
    app.call(Method::DELETE, SIGNUP, &token, None)
        .await
        .assert_problem(403, "forbidden");
    app.get(SIGNUP).await.assert_problem(404, "not-found");
    // The admin's session is fresh at login.
    let opened = app
        .call(Method::PUT, SIGNUP, &admin.write_headers(), Some(&open))
        .await;
    assert_eq!(opened.status.as_u16(), 201, "{}", opened.text());
    // Six minutes on it steps up first, and the mode stays.
    app.clock.advance(6 * 60_000);
    app.call(Method::DELETE, SIGNUP, &admin.write_headers(), None)
        .await
        .assert_problem(403, "step-up-required");
    assert_eq!(app.get(SIGNUP).await.json()["mode"], "open");
    // The same token still writes a group that makes nobody an account.
    let names = app
        .call(
            Method::PUT,
            SETTINGS,
            &token,
            Some(&json!({"names": ["intranet"]})),
        )
        .await;
    assert_eq!(names.status.as_u16(), 201, "{}", names.text());
}

#[test]
fn routes_are_registered_only_through_the_declaring_table() {
    // `server.rs` is the only place with routes; it must not use the router's own methods,
    // which would add a route without a declared policy.
    let source = include_str!("../../src/server.rs");
    for needle in [
        concat!(".rou", "te("),
        concat!(".ne", "st("),
        concat!(".mer", "ge("),
        concat!(".rou", "te_service("),
    ] {
        assert!(!source.contains(needle), "server.rs uses {needle}");
    }
    assert!(source.contains("Endpoints"));
}

#[test]
fn the_permissions_document_is_current() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/api/permissions.md");
    let committed = std::fs::read_to_string(path).unwrap();
    let generated = stuffcloud_app::cli::permissions_document();
    assert_eq!(
        committed, generated,
        "docs/api/permissions.md is stale: run `cargo run -q -p stuffcloud-app -- permissions > docs/api/permissions.md`"
    );
}
