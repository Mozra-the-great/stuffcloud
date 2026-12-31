//! What every route takes as its body (#532): the largest document there can be still fits, one byte more than the limit does not, and
//! the `OpenAPI` document says so.

use std::fmt::Write as _;

use axum::body::Body;
use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_app::access::Declared;
use stuffcloud_app::config::Limits;
use stuffcloud_app::request_body::{SMALL, Takes};
use stuffcloud_app::server::declared_routes;
use stuffcloud_core::account::{
    InvitationRequest, LoginRequest, PasswordChangeRequest, PasswordResetRequest, RegisterRequest,
};
use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::admin_account::AdminAccountSpec;
use stuffcloud_core::anonymous_sites::AnonymousSites;
use stuffcloud_core::api_token::{ServiceAccountSpec, TokenSpec};
use stuffcloud_core::archive_settings::ArchiveSettings;
use stuffcloud_core::blocklist::BlocklistEntry;
use stuffcloud_core::blocklist_limits::BlocklistLimits;
use stuffcloud_core::body::{Action, MAX_VALUES, Writable, parse_action, parse_writable};
use stuffcloud_core::legal::{Legal, MAX_ADDITIONS_CHARS, MAX_IMPRINT_CHARS};
use stuffcloud_core::lifetime::Lifetimes;
use stuffcloud_core::mail::ResetMailRequest;
use stuffcloud_core::moderation::{AppealRequest, BanOwnerRequest, HandleReportRequest, SiteBlock};
use stuffcloud_core::oidc::Oidc;
use stuffcloud_core::oidc_login::{ProviderAccountRequest, ProviderAnswer};
use stuffcloud_core::passkey::{
    PasskeyAssertionRequest, PasskeyLoginOptionsRequest, PasskeyRegistrationRequest, PasskeySpec,
};
use stuffcloud_core::policy::Requirement;
use stuffcloud_core::provider_only::{AccountSignIn, ProviderOnly};
use stuffcloud_core::required_factor::RequiredFactor;
use stuffcloud_core::scope::Permission;
use stuffcloud_core::second_factor::{SecondFactorLoginRequest, StepUpRequest, TotpConfirmRequest};
use stuffcloud_core::settings::{Appearance, Quotas, ReservedNames, Signup, TokenLimits};
use stuffcloud_core::site_request::{
    LifetimeRequest, NewAnonymousSiteRequest, NewSiteRequest, PublishRequest, SitePasswordRequest,
    SiteSpec, ToFilesRequest,
};
use stuffcloud_core::smtp::Smtp;
use stuffcloud_core::text_settings::TextSettings;
use stuffcloud_core::tool_switches::{TOOL_IDS, ToolSwitches};
use stuffcloud_core::zone::Zone;

use crate::anonymous_sites::{Visitor, zone_for_all};
use crate::common::{Policy, TestApp, csrf_headers};
use crate::hosted::{GARDEN, Hosted, Piece, Script, put_zone};

/// The largest document of a route, and what is wrong with one.
struct Largest {
    document: Value,
    problem: fn(&[u8]) -> Option<String>,
}

/// The request document of an action.
fn action<T: Action>(document: Value) -> Largest {
    Largest {
        document,
        problem: |body| parse_action::<T>(body).err().map(|error| error.to_string()),
    }
}

/// The document of a resource, with a `meta` that is as large as one of a `GET`.
fn resource<T: Writable>(document: Value) -> Largest {
    let time = "2026-12-25T12:00:00.123Z";
    let meta = json!({
        "id": i64::MAX, "etag": format!("\"{}\"", "0".repeat(32)), "created_at": time, "updated_at": time, "managed": true,
        "secrets": {"password": {"state": "stored", "set_at": time, "key_id": "k".repeat(32)}},
    });
    with_meta::<T>(document, meta)
}

fn with_meta<T: Writable>(mut document: Value, meta: Value) -> Largest {
    document["meta"] = meta;
    Largest {
        document,
        problem: |body| {
            parse_writable::<T>(body)
                .err()
                .map(|error| error.to_string())
        },
    }
}

/// `count` different texts of `length` letters.
fn names(count: usize, length: usize) -> Vec<String> {
    (0..count)
        .map(|number| format!("n{number:0>width$}", width = length - 1))
        .collect()
}

/// A domain with this length.
fn domain(length: usize) -> String {
    let mut domain = format!("{}.", "d".repeat(60)).repeat(length / 61);
    domain.push_str(&"e".repeat(length - domain.len()));
    domain
}

/// The largest document that a route accepts. **A new route that takes a document** needs a line here: the largest one that passes its
/// rules, whose limit in `server.rs` it then has to fit.
#[expect(
    clippy::too_many_lines,
    reason = "a table with a line for each route with a document"
)]
fn largest(method: &Method, path: &str) -> Largest {
    let token = "0f".repeat(32);
    let password = "p".repeat(1024);
    let new_password = "p".repeat(256);
    let id = "A".repeat(1364);
    let code = "aaaq - eaye - auda - ocaj";
    let email = format!("{}@{}", "a".repeat(64), domain(189));
    let short = path.strip_prefix("/api/v1").unwrap();
    match (method.as_str(), short) {
        ("POST", "/auth/login") => {
            action::<LoginRequest>(json!({"login": "a".repeat(320), "password": password}))
        }
        ("POST", "/auth/register") => action::<RegisterRequest>(
            json!({"login": "a".repeat(32), "email": email, "password": password, "invitation": token}),
        ),
        ("POST", "/auth/password-reset") => action::<PasswordResetRequest>(
            json!({"token": token, "password": password, "end_edit_links": false}),
        ),
        ("POST", "/auth/password-reset/request") => {
            action::<ResetMailRequest>(json!({"login": "a".repeat(320), "language": "de"}))
        }
        ("POST", "/auth/login/second-factor") => {
            action::<SecondFactorLoginRequest>(json!({"challenge": token, "code": code}))
        }
        ("POST", "/auth/step-up") => {
            action::<StepUpRequest>(json!({"password": password, "code": code}))
        }
        ("POST", "/auth/passkey/options") => {
            action::<PasskeyLoginOptionsRequest>(json!({"challenge": token}))
        }
        ("POST", "/auth/passkey" | "/auth/step-up/passkey") => {
            action::<PasskeyAssertionRequest>(json!({
                "ceremony": token,
                "credential": {
                    "id": id, "rawId": id, "type": "public-key", "authenticatorAttachment": "cross-platform", "clientExtensionResults": {},
                    "response": {
                        "clientDataJSON": "A".repeat(4096), "authenticatorData": "A".repeat(2048), "signature": "A".repeat(2048),
                        "userHandle": "A".repeat(86),
                    },
                },
            }))
        }
        ("POST", "/account/passkeys") => action::<PasskeyRegistrationRequest>(json!({
            "ceremony": token,
            "name": "\u{1f345}".repeat(64),
            "credential": {
                "id": id, "rawId": id, "type": "public-key", "authenticatorAttachment": "cross-platform",
                "clientExtensionResults": {"credProps": {"rk": true}},
                // The authenticator data and the public key are in the attestation object, and browsers send them again.
                "response": {
                    "clientDataJSON": "A".repeat(4096), "attestationObject": "A".repeat(32_768), "authenticatorData": "A".repeat(4096),
                    "publicKey": "A".repeat(4096), "publicKeyAlgorithm": -257, "transports": vec!["smart-card"; 16],
                },
            },
        })),
        ("PUT", "/account/passkeys/{id}") => {
            resource::<PasskeySpec>(json!({"name": "\u{1f345}".repeat(64)}))
        }
        ("POST", "/auth/oidc" | "/auth/step-up/oidc" | "/account/identities") => {
            action::<ProviderAnswer>(
                json!({"state": token, "code": "c".repeat(4096), "iss": "i".repeat(512)}),
            )
        }
        ("POST", "/auth/oidc/account") => {
            action::<ProviderAccountRequest>(json!({"ticket": token, "login": "a".repeat(32)}))
        }
        ("POST", "/account/password") => action::<PasswordChangeRequest>(
            json!({"current_password": password, "new_password": password}),
        ),
        ("POST", "/account/totp/confirm") => {
            action::<TotpConfirmRequest>(json!({"code": "123456"}))
        }
        ("POST", "/admin/invitations") => {
            action::<InvitationRequest>(json!({"email": email, "expires_in_hours": 720}))
        }
        ("PUT", "/admin/users/{login}") => {
            resource::<AdminAccountSpec>(json!({"role": "moderator", "state": "disabled"}))
        }
        ("PUT", "/admin/users/{login}/limits") => resource::<AccountLimits>(json!({
            "sites": 100_000, "site_megabytes": 100_000, "site_files": 100_000, "site_folders": 100_000, "storage_megabytes": 100_000_000,
        })),
        ("PUT", "/admin/users/{login}/sign-in") => {
            resource::<AccountSignIn>(json!({"provider_only": false}))
        }
        ("PUT", "/admin/service-accounts/{login}") => {
            resource::<ServiceAccountSpec>(json!({"role": "moderator"}))
        }
        ("PUT", "/tokens/{name}" | "/admin/users/{login}/tokens/{name}") => {
            let scopes: Vec<_> = Permission::all().map(|scope| scope.to_string()).collect();
            resource::<TokenSpec>(json!({"scopes": scopes, "expires_at": "2027-01-31T00:00:00Z"}))
        }
        ("PUT", "/zones/{domain}") => {
            // One for each zone that lies in this one, and one for a former app address: a hundred is more than anybody has.
            let derived: Vec<_> = names(100, 63)
                .into_iter()
                .map(|name| json!({"name": name, "from": "former_app", "address": domain(253)}))
                .collect();
            with_meta::<Zone>(
                json!({
                    "sub_level": "s".repeat(63), "enabled": true, "hosting_roles": ["user", "moderator", "admin"],
                    "hosting_accounts": names(1000, 32), "anonymous_hosting": false, "public_sites": false,
                    "reserved_names": names(1000, 63), "interstitial": false, "dns_provider": "p".repeat(64),
                }),
                json!({"derived_names": derived}),
            )
        }
        ("POST", "/sites") => {
            action::<NewSiteRequest>(json!({"zone": domain(189), "visibility": "internal"}))
        }
        ("PUT", "/sites/{domain}/{name}") => {
            let time = "2026-12-25T12:00:00.123Z";
            let usage = json!({"bytes": u64::MAX, "files": u64::MAX, "folders": u64::MAX});
            with_meta::<SiteSpec>(
                json!({"visibility": "internal"}),
                json!({
                    "zone": domain(189), "name": "n".repeat(63), "address": domain(253), "name_chosen": false, "state": "unpublished",
                    "expires_at": time, "usage": usage, "has_password": false, "id": i64::MAX, "etag": "0".repeat(34), "created_at": time,
                    "updated_at": time,
                    "text": {"title": "\u{1f345}".repeat(200), "files": 50, "pictures_shown": false, "etag": "0".repeat(34), "rewrite_failed_at": time},
                    "version": {"id": "0".repeat(32), "state": "publishing", "usage": usage, "created_at": time, "updated_at": time},
                }),
            )
        }
        ("POST", "/anonymous-sites") => {
            action::<NewAnonymousSiteRequest>(json!({"zone": domain(189)}))
        }
        ("PUT", "/sites/{domain}/{name}/lifetime" | "/anonymous-site/lifetime") => {
            action::<LifetimeRequest>(json!({"lifetime": "2030-01-31T12:00:00Z"}))
        }
        ("POST", "/admin/reports/{id}/handle") => action::<HandleReportRequest>(json!({
            "take_down": true, "note": "\u{1f345}".repeat(1000), "block_content": false,
            "owner_message": "\u{1f345}".repeat(500), "delete_site": false,
        })),
        ("POST", "/sites/{domain}/{name}/appeal") => {
            action::<AppealRequest>(json!({"text": "\u{1f345}".repeat(1000)}))
        }
        ("POST", "/admin/reports/{id}/ban-owner") => {
            action::<BanOwnerRequest>(json!({"reason": "\u{1f345}".repeat(1000)}))
        }
        ("PUT", "/admin/site-blocks/{site}") => resource::<SiteBlock>(json!({
            "note": "\u{1f345}".repeat(1000), "message": "\u{1f345}".repeat(500),
            "appeal_note": "\u{1f345}".repeat(1000), "block_content": false,
        })),
        ("PUT", "/admin/blocklist/{entry}") => resource::<BlocklistEntry>(
            json!({"reason": "\u{1f345}".repeat(1000), "site": i64::MAX}),
        ),
        ("PUT", "/sites/{domain}/{name}/password") => action::<SitePasswordRequest>(
            json!({"password": "\u{1f345}\u{1f346}".repeat(new_password.len() / 2)}),
        ),
        (
            "POST",
            "/sites/{domain}/{name}/versions/{version}/publish"
            | "/anonymous-site/versions/{version}/publish",
        ) => action::<PublishRequest>(json!({"lifetime": "2030-01-31T12:00:00Z"})),
        ("POST", "/sites/{domain}/{name}/text/to-files") => {
            action::<ToFilesRequest>(json!({"accept_types": false}))
        }
        ("PUT", settings) => match settings.strip_prefix("/settings/") {
            Some("appearance") => resource::<Appearance>(json!({"season": "christmas"})),
            Some("legal") => resource::<Legal>(json!({
                "imprint": "\u{1f345}".repeat(MAX_IMPRINT_CHARS), "abuse_email": email,
                "privacy_additions_en": "\u{1f345}".repeat(MAX_ADDITIONS_CHARS),
                "privacy_additions_de": "\u{1f345}".repeat(MAX_ADDITIONS_CHARS),
            })),
            Some("lifetimes") => resource::<Lifetimes>(
                json!({"default_lifetime": "permanent", "max_days": 3650, "grace_days": 90}),
            ),
            Some("oidc") => {
                let roles: Vec<_> = names(100, 256)
                    .into_iter()
                    .map(|group| json!({"group": group, "role": "moderator"}))
                    .collect();
                resource::<Oidc>(json!({
                    "name": "\u{1f345}".repeat(64), "issuer": format!("https://id.example.com/{}", "i".repeat(512 - 23)),
                    "client_id": "c".repeat(256), "client_secret": {"value": password}, "scopes": names(16, 128),
                    "provisioning": "linked-only", "groups_claim": "g".repeat(128), "roles": roles,
                }))
            }
            Some("quotas") => resource::<Quotas>(json!({
                "sites_per_account": 100_000, "site_megabytes": 100_000, "site_files": 100_000, "site_folders": 100_000,
                "storage_megabytes": 100_000_000,
            })),
            Some("reserved-names") => resource::<ReservedNames>(json!({"names": names(1000, 63)})),
            Some("second-factor") => resource::<RequiredFactor>(
                json!({"required_for": "administrators", "deadline_days": 30}),
            ),
            Some("provider-only") => {
                resource::<ProviderOnly>(json!({"access_days": 90, "new_accounts": false}))
            }
            Some("signup") => resource::<Signup>(json!({"mode": "invite-only"})),
            Some("smtp") => resource::<Smtp>(json!({
                "host": domain(253), "port": 65_535, "security": "starttls", "username": "u".repeat(256), "password": {"value": password},
                "from": email, "from_name": "\u{1f345}".repeat(64),
            })),
            Some("texts") => resource::<TextSettings>(json!({
                "max_files": 50, "file_kilobytes": 1000, "text_kilobytes": 2000, "pictures": false,
            })),
            Some("archives") => resource::<ArchiveSettings>(json!({
                "ratio": 1000, "at_once": 16, "at_once_per_account": 4,
            })),
            Some("blocklist") => {
                resource::<BlocklistLimits>(json!({"hashes": 100_000, "paths": 1000, "texts": 200}))
            }
            Some("anonymous-sites") => resource::<AnonymousSites>(json!({
                "site_megabytes": 1000, "site_files": 10_000, "site_folders": 10_000, "max_days": 365, "sites": 10_000,
                "storage_megabytes": 1_000_000,
            })),
            Some("tokens") => resource::<TokenLimits>(json!({"admin_max_days": 365})),
            Some("tools") => resource::<ToolSwitches>(json!({"disabled": TOOL_IDS[..]})),
            _ => panic!("PUT {path} takes a document and is new: say here what the largest one is"),
        },
        _ => {
            panic!("{method} {path} takes a document and is new: say here what the largest one is")
        }
    }
}

/// A document as a client writes it that escapes every character of every text, with a line for every value.
fn escaped(value: &Value, depth: usize, out: &mut String) {
    let text = |text: &str, out: &mut String| {
        out.push('"');
        for unit in text.encode_utf16() {
            write!(out, "\\u{unit:04x}").unwrap();
        }
        out.push('"');
    };
    let line = |depth: usize, out: &mut String| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    match value {
        Value::String(content) => text(content, out),
        Value::Array(list) => {
            out.push('[');
            for (index, entry) in list.iter().enumerate() {
                out.push_str(if index == 0 { "" } else { "," });
                line(depth + 1, out);
                escaped(entry, depth + 1, out);
            }
            line(depth, out);
            out.push(']');
        }
        Value::Object(members) => {
            out.push('{');
            for (index, (name, member)) in members.iter().enumerate() {
                out.push_str(if index == 0 { "" } else { "," });
                line(depth + 1, out);
                text(name, out);
                out.push_str(": ");
                escaped(member, depth + 1, out);
            }
            line(depth, out);
            out.push('}');
        }
        other => out.push_str(&other.to_string()),
    }
}

fn values(value: &Value) -> usize {
    1 + match value {
        Value::Array(list) => list.iter().map(values).sum(),
        Value::Object(members) => members.values().map(values).sum(),
        _ => 0,
    }
}

/// The routes with a document, and the most bytes that each takes.
fn with_document() -> Vec<(Declared, usize)> {
    let routes = declared_routes().into_iter();
    routes
        .filter_map(|route| match route.takes {
            Takes::Json(limit) => Some((route, limit)),
            Takes::Nothing | Takes::Pieces => None,
        })
        .collect()
}

#[test]
fn the_largest_document_of_every_route_fits() {
    for (route, limit) in with_document() {
        let name = format!("{} {}", route.method, route.path);
        let Largest { document, problem } = largest(&route.method, &route.path);
        let mut body = String::new();
        escaped(&document, 0, &mut body);
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), document);
        assert_eq!(problem(body.as_bytes()), None, "{name}");
        assert!(body.len() <= limit, "{name}: {} of {limit}", body.len());
        assert!(
            limit <= SMALL || body.len() > limit / 2,
            "{name}: {} of {limit}, which is more than it needs",
            body.len()
        );
        // Twice as many would do for every document there is now.
        assert!(2 * values(&document) < MAX_VALUES, "{name}");
    }
}

/// `document` with a very long text in place of one of its texts, for each of them; in a list the first one stands for all, once alone and
/// once there twice.
fn with_a_long_text(document: &Value, long: &Value) -> Vec<Value> {
    match document {
        Value::String(_) => vec![long.clone()],
        Value::Array(list) => {
            let first = list.first().into_iter();
            let mut lists: Vec<_> = first
                .flat_map(|first| with_a_long_text(first, long))
                .map(|entry| json!([entry]))
                .collect();
            let twice = lists.iter().map(|list| json!([list[0], list[0]]));
            lists.extend(twice.collect::<Vec<_>>());
            lists
        }
        Value::Object(members) => members
            .iter()
            .flat_map(|(name, member)| {
                with_a_long_text(member, long)
                    .into_iter()
                    .map(move |member| {
                        let mut document = document.clone();
                        document[name] = member;
                        document
                    })
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// No error repeats a long text, neither of the parser nor of the rules (#538): six bytes of an answer for each byte of a body.
#[test]
fn an_error_does_not_repeat_a_long_text() {
    let long = Value::from("\u{7f}".repeat(10_000));
    let mut refused = 0;
    for (route, _limit) in with_document() {
        let name = format!("{} {}", route.method, route.path);
        let Largest { document, problem } = largest(&route.method, &route.path);
        for document in with_a_long_text(&document, &long) {
            let Some(problem) = problem(document.to_string().as_bytes()) else {
                continue;
            };
            assert!(problem.len() < 2000, "{name}: {}", problem.len());
            refused += 1;
        }
    }
    assert!(refused > 50, "only {refused}");
}

/// `document` with as many spaces in front as it takes to have `length` bytes.
fn padded(document: &Value, length: usize) -> String {
    let document = document.to_string();
    format!("{}{document}", " ".repeat(length - document.len()))
}

/// Every route with a document, at its limit and one byte behind it, sent by somebody who may use it.
#[tokio::test]
async fn every_route_refuses_a_body_that_is_longer_than_its_limit() {
    for (route, limit) in with_document() {
        let name = format!("{} {}", route.method, route.path);
        let hosted = Hosted::new().await;
        hosted.create(GARDEN).await;
        put_zone(&hosted.app, "example.org", &zone_for_all());
        let visitor = Visitor::at("192.168.1.20");
        let (holder, _name) = visitor.made(&hosted.app).await;
        let of_site = route.path.starts_with("/api/v1/sites");
        let who = if of_site { &hosted.alice } else { &hosted.root };
        let path = route
            .path
            .replace("{domain}", "example.org")
            .replace("{name}", "garden")
            .replace("{login}", "alice")
            .replace("{version}", &"0".repeat(32))
            .replace("{id}", &"0".repeat(32))
            .replace("{site}", "1")
            .replace("{entry}", "text:evil.example");
        let document = largest(&route.method, &route.path).document;
        for (length, fits) in [(limit, true), (limit + 1, false)] {
            let body = padded(&document, length);
            assert_eq!(body.len(), length, "{name}");
            let mut sender = holder.with("content-type", "application/json");
            if route.requirement != Requirement::SiteKey {
                sender = visitor.with("content-type", "application/json");
                sender = sender.with_session(who);
            }
            let request = sender.request(&route.method, &path, Body::from(body));
            let reply = hosted.app.send(request).await;
            if fits {
                assert!(
                    ![400, 413, 415].contains(&reply.status.as_u16()),
                    "{name}: {}",
                    reply.text()
                );
            } else {
                assert_eq!(reply.status, 413, "{name}: {}", reply.text());
                let problem = reply.problem(413, "payload-too-large");
                let detail = format!("the body is larger than {limit} bytes");
                assert_eq!(problem["detail"], detail, "{name}");
            }
        }
    }
}

/// Whoever hangs up in the middle of a body has sent no large one.
#[tokio::test]
async fn a_body_that_breaks_off_is_a_bad_request() {
    let app = TestApp::new(Policy::Production);
    let mut request =
        Request::post("/api/v1/auth/login").header("content-type", "application/json");
    for (name, value) in csrf_headers() {
        request = request.header(name, value);
    }
    let body = Script::body([Piece::Data(b"{\"login\":"), Piece::Broken]);
    let reply = app.send(request.body(body).unwrap()).await;
    assert_eq!(reply.status, 400, "{}", reply.text());
    assert_eq!(reply.json()["detail"], "the body did not arrive whole");
}

/// `Pieces` is a promise of the handler, so it is no way to go without a limit: these keep it, and their own tests say so.
#[test]
fn only_these_routes_have_limits_of_their_own() {
    let own: Vec<_> = declared_routes()
        .into_iter()
        .filter(|route| route.takes == Takes::Pieces)
        .map(|route| format!("{} {}", route.method, route.path))
        .collect();
    assert_eq!(
        own,
        [
            "PUT /api/v1/sites/{domain}/{name}/text",
            "POST /api/v1/sites/{domain}/{name}/archive",
            "PUT /api/v1/sites/{domain}/{name}/versions/{version}/files/{path}",
            "PUT /api/v1/anonymous-site/versions/{version}/files/{path}",
            "PUT /api/v1/edit-link/text",
        ]
    );
}

#[test]
fn the_openapi_document_says_what_a_route_takes() {
    let document = serde_json::to_value(stuffcloud_app::openapi::document()).unwrap();
    for route in declared_routes() {
        let name = format!("{} {}", route.method, route.path);
        let method = route.method.as_str().to_ascii_lowercase();
        let operation = &document["paths"][&route.path][&method];
        let takes = route.takes != Takes::Nothing;
        assert_eq!(operation.get("requestBody").is_some(), takes, "{name}");
        // An upload that is too large has gone over what the site or the account can have, which is a conflict.
        if route.takes != Takes::Pieces {
            let too_large = operation["responses"].get("413").is_some();
            assert_eq!(too_large, takes, "{name}");
        }
    }
}

/// Nobody without a login can send more than this in one document.
#[test]
fn a_document_without_a_login_is_short() {
    for (route, limit) in with_document() {
        if matches!(
            route.requirement,
            Requirement::Public | Requirement::SiteKey
        ) {
            assert!(limit <= 80 * 1024, "{} {}", route.method, route.path);
        }
    }
}

/// `STUFFCLOUD_MAX_BODY_BYTES` lowers every limit and raises none.
#[tokio::test]
async fn the_limit_of_the_operator_can_only_be_lower() {
    let path = "/api/v1/auth/login";
    let document = json!({"login": "nobody", "password": "a wrong password"});
    for (most, limit) in [(1024, 1024), (64 * 1024 * 1024, SMALL)] {
        let limits = Limits {
            max_body_bytes: most,
            ..Limits::default()
        };
        let app = TestApp::with_limits(Policy::Production, limits);
        for (length, status) in [(limit, 401), (limit + 1, 413)] {
            let mut request = Request::post(path).header("content-type", "application/json");
            for (name, value) in csrf_headers() {
                request = request.header(name, value);
            }
            let request = request.body(Body::from(padded(&document, length)));
            let reply = app.send(request.unwrap()).await;
            assert_eq!(reply.status, status, "{most}: {}", reply.text());
        }
    }
}
