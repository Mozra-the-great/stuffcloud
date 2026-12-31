//! Requests whose session or API token ends while they run (#327): authenticated when they arrived,
//! and the credential is gone when they write. The answer is 401 and nothing is written, for every
//! route that needs a session or a permission, dry runs and idempotent writes included. A token
//! that lives on and lost a permission meanwhile gets 403 and writes nothing either (#334). What the
//! routes refuse after the guard has let a request in leaves a trace in the metrics and the audit log
//! (#354, #367).

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_app::access::{
    BEYOND_ISSUER, Declared, FOREIGN_TOKEN, ISSUER_NARROWED, PERMISSIONS_REDUCED, PERSON_TOKEN,
};
use stuffcloud_app::auth::Authentication;
use stuffcloud_app::connections::{ConnectionLimits, Connections};
use stuffcloud_app::sampler::FIRST_PAUSE;
use stuffcloud_app::server::declared_routes;
use stuffcloud_core::Subdomain;
use stuffcloud_core::account::Login;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::policy::Requirement;
use stuffcloud_core::scope::{Area, Level, Permission};
use stuffcloud_core::session::Role;
use stuffcloud_core::token::Token;
use stuffcloud_core::zone::{Domain, Zone};
use stuffcloud_db::{
    NewSite, Preconditions, SiteHost, SiteName, SiteOwner, TokenLookup, Whose, WriteContext,
    token_hash,
};
use stuffcloud_storage::{DraftId, Limits as StorageLimits};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

use crate::accounts::account;
use crate::authz::router_for;
use crate::common::{Browser, EPOCH, Policy, TestApp, bearer, csrf_headers, publish};
use crate::second_factor::{PASSPHRASE, STEP_MS, challenge_of, enrol, now_digits};
use crate::session_list::id_of;

const SESSION_ENDED: &str = "the session has ended";
const TOKEN_ENDED: &str =
    "the API token of this request was revoked, rotated or has expired while it ran";

const TOKEN_REDUCED: &str = "the API token of this request lost permissions while it ran";

/// The new version of the site of `alice` in a [`Scene`].
macro_rules! version {
    () => {
        "000000000000000000000000000000ab"
    };
}

/// The passkey of `alice` in a [`Scene`].
const PASSKEY: &str = "/api/v1/account/passkeys/0000000000000000000000000000000a";

/// The issuer in a [`Scene`]: nobody listens there.
const PROVIDER: &str = "http://localhost:1/";

const ADMIN_SCOPES: [&str; 10] = [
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
];

/// [`write_request`] for the routes of passkeys: the path to ask (the declared one when it is
/// `None`) and the body.
fn passkey_request(path: &str, method: &str) -> (Option<&'static str>, Option<Value>) {
    match (path, method) {
        ("/api/v1/account/passkeys/options" | "/api/v1/auth/step-up/passkey/options", "POST") => {
            (None, None)
        }
        ("/api/v1/account/passkeys", "POST") => (
            None,
            Some(json!({
                "ceremony": "0".repeat(64),
                "name": "Phone",
                "credential": {
                    "id": "AAAA",
                    "rawId": "AAAA",
                    "type": "public-key",
                    "response": {"clientDataJSON": "AAAA", "attestationObject": "AAAA"},
                },
            })),
        ),
        ("/api/v1/auth/step-up/passkey", "POST") => (
            None,
            Some(json!({
                "ceremony": "0".repeat(64),
                "credential": {
                    "id": "AAAA",
                    "rawId": "AAAA",
                    "type": "public-key",
                    "response": {
                        "clientDataJSON": "AAAA",
                        "authenticatorData": "AAAA",
                        "signature": "AAAA",
                    },
                },
            })),
        ),
        ("/api/v1/account/passkeys/{id}", "PUT") => (Some(PASSKEY), Some(json!({"name": "Mine"}))),
        ("/api/v1/account/passkeys/{id}", "DELETE") => (Some(PASSKEY), None),
        (path, method) => panic!("{method} {path} writes: say here how to ask it"),
    }
}

/// [`write_request`] for the routes of single sign-on. The provider of the [`Scene`] does not answer.
fn provider_request(path: &str, method: &str) -> (Option<&'static str>, Option<Value>) {
    match (path, method) {
        ("/api/v1/account/identities/options" | "/api/v1/auth/step-up/oidc/options", "POST") => {
            (None, None)
        }
        ("/api/v1/account/identities" | "/api/v1/auth/step-up/oidc", "POST") => {
            (None, Some(json!({"state": "0".repeat(64), "code": "code"})))
        }
        ("/api/v1/admin/users/{login}/sign-in", "PUT") => (
            Some("/api/v1/admin/users/bob/sign-in"),
            Some(json!({"provider_only": true})),
        ),
        ("/api/v1/account/identities/{id}", "DELETE") => {
            (Some("/api/v1/account/identities/1"), None)
        }
        ("/api/v1/settings/oidc", "PUT") => (
            None,
            Some(json!({
                "name": "Login",
                "issuer": PROVIDER,
                "client_id": "stuffcloud",
                "client_secret": null,
                "scopes": [],
                "provisioning": "create",
                "groups_claim": null,
                "roles": [],
            })),
        ),
        (path, method) => panic!("{method} {path} writes: say here how to ask it"),
    }
}

/// What the paths have that [`site_request`] knows.
const SITES: &str = "/sites";

/// What the paths have that [`moderator_request`] knows.
const MODERATORS: [&str; 3] = [
    "/admin/reports/",
    "/admin/site-blocks/",
    "/admin/blocklist/",
];

/// [`write_request`] for the routes of sites: `alice` has `garden`, which is online and has a new version, and `lawn`, which is a text.
fn site_request(path: &str, method: &str) -> (Option<&'static str>, Option<Value>) {
    match (path, method) {
        ("/api/v1/sites", "POST") => (
            None,
            Some(json!({"zone": "example.net", "visibility": "internal"})),
        ),
        ("/api/v1/sites/{domain}/{name}", "PUT") => (
            Some("/api/v1/sites/example.net/meadow"),
            Some(json!({"visibility": "internal"})),
        ),
        ("/api/v1/sites/{domain}/{name}", "DELETE") => {
            (Some("/api/v1/sites/example.net/garden"), None)
        }
        ("/api/v1/sites/{domain}/{name}/lifetime", "PUT") => (
            Some("/api/v1/sites/example.net/garden/lifetime"),
            Some(json!({"lifetime": "1d"})),
        ),
        ("/api/v1/sites/{domain}/{name}/text", "PUT") => (
            Some("/api/v1/sites/example.net/garden/text"),
            Some(
                json!({"title": "", "files": [{"name": "a.md", "content": ""}], "pictures": false, "once": false}),
            ),
        ),
        ("/api/v1/sites/{domain}/{name}/text/to-files", "POST") => (
            Some("/api/v1/sites/example.net/lawn/text/to-files"),
            Some(json!({})),
        ),
        ("/api/v1/sites/{domain}/{name}/text/edit-link", "POST" | "DELETE") => (
            Some("/api/v1/sites/example.net/garden/text/edit-link"),
            None,
        ),
        ("/api/v1/sites/{domain}/{name}/password", "PUT") => (
            Some("/api/v1/sites/example.net/garden/password"),
            Some(json!({"password": "tomatoes in may"})),
        ),
        ("/api/v1/sites/{domain}/{name}/password", "DELETE") => {
            (Some("/api/v1/sites/example.net/garden/password"), None)
        }
        ("/api/v1/sites/{domain}/{name}/take-down", "POST") => {
            (Some("/api/v1/sites/example.net/garden/take-down"), None)
        }
        ("/api/v1/sites/{domain}/{name}/put-up", "POST") => {
            (Some("/api/v1/sites/example.net/garden/put-up"), None)
        }
        ("/api/v1/sites/{domain}/{name}/versions", "POST") => {
            (Some("/api/v1/sites/example.net/garden/versions"), None)
        }
        // No archive, which is not looked at before the right to start a version is.
        ("/api/v1/sites/{domain}/{name}/archive", "POST") => (
            Some("/api/v1/sites/example.net/garden/archive"),
            Some(json!({})),
        ),
        ("/api/v1/sites/{domain}/{name}/versions/{version}", "DELETE") => (
            Some(concat!(
                "/api/v1/sites/example.net/garden/versions/",
                version!()
            )),
            None,
        ),
        ("/api/v1/sites/{domain}/{name}/versions/{version}/publish", "POST") => (
            Some(concat!(
                "/api/v1/sites/example.net/garden/versions/",
                version!(),
                "/publish"
            )),
            Some(json!({})),
        ),
        ("/api/v1/sites/{domain}/{name}/versions/{version}/files/{path}", "PUT") => (
            Some(concat!(
                "/api/v1/sites/example.net/garden/versions/",
                version!(),
                "/files/a/new.html"
            )),
            Some(json!({})),
        ),
        ("/api/v1/sites/{domain}/{name}/versions/{version}/files/{path}", "DELETE") => (
            Some(concat!(
                "/api/v1/sites/example.net/garden/versions/",
                version!(),
                "/files/index.html"
            )),
            None,
        ),
        ("/api/v1/admin/sites/{id}", "DELETE") => (Some("/api/v1/admin/sites/1"), None),
        ("/api/v1/sites/{domain}/{name}/appeal", "POST") => (
            Some("/api/v1/sites/example.net/lawn/appeal"),
            Some(json!({"text": "It is mine."})),
        ),
        ("/api/v1/admin/sites/{id}/take-down", "POST") => {
            (Some("/api/v1/admin/sites/1/take-down"), None)
        }
        (path, method) => panic!("{method} {path} writes: say here how to ask it"),
    }
}

/// [`write_request`] for the routes of moderators. `alice` has two sites that somebody reported, and one of them is blocked.
fn moderator_request(path: &str, method: &str) -> (Option<&'static str>, Option<Value>) {
    match (path, method) {
        ("/api/v1/admin/reports/{id}/handle", "POST") => (
            Some("/api/v1/admin/reports/1/handle"),
            Some(json!({"take_down": true})),
        ),
        ("/api/v1/admin/reports/{id}/ban-owner", "POST") => (
            Some("/api/v1/admin/reports/2/ban-owner"),
            Some(json!({"reason": "again and again"})),
        ),
        ("/api/v1/admin/site-blocks/{site}", "PUT") => (
            Some("/api/v1/admin/site-blocks/1"),
            Some(json!({"note": "a", "message": "", "appeal_note": "", "block_content": false})),
        ),
        ("/api/v1/admin/blocklist/{entry}", "PUT") => (
            Some("/api/v1/admin/blocklist/text:evil.example"),
            Some(json!({"reason": "a", "site": null})),
        ),
        ("/api/v1/admin/blocklist/{entry}", "DELETE") => {
            (Some("/api/v1/admin/blocklist/path:*%2Fwp-login.html"), None)
        }
        ("/api/v1/admin/blocklist/sites/{site}", "DELETE") => {
            (Some("/api/v1/admin/blocklist/sites/7"), None)
        }
        ("/api/v1/admin/site-blocks/{site}", "DELETE") => {
            (Some("/api/v1/admin/site-blocks/2"), None)
        }
        (path, method) => panic!("{method} {path} writes: say here how to ask it"),
    }
}

/// Gives `alice` the site of [`site_request`], in the database and in the storage.
async fn make_site(app: &TestApp, user_id: i64) {
    let zone = Domain::parse("example.net").unwrap();
    let name = Subdomain::parse("garden").unwrap();
    let ctx = WriteContext {
        now: EPOCH,
        actor: None,
        dry_run: false,
    };
    let _zone = app
        .db
        .put_zone(
            &zone,
            &Zone::default(),
            None,
            &Preconditions::default(),
            &ctx,
        )
        .unwrap();
    let owner = SiteOwner::Session { user_id };
    let new = NewSite {
        zone: &zone,
        name: SiteName::Chosen(&name),
        visibility: Visibility::Internal,
        app_host: "app.example.com",
    };
    let _created = app
        .db
        .create_site(&new, &SiteHost::from(owner), &ctx)
        .unwrap();
    publish(&app.db, &zone, &name, EPOCH);
    let site = app
        .db
        .site(&zone, &name, Whose::Everybody)
        .unwrap()
        .unwrap();
    assert_eq!(site.id, 1);
    let _started = app.db.start_version(1, version!(), &owner, &ctx).unwrap();
    let files = app.state.hosting().files().unwrap();
    let draft = DraftId::parse(version!()).unwrap();
    files.create(&draft).await.unwrap();
    let path = SafeRelPath::parse("index.html").unwrap();
    let _stored = files
        .put(
            &draft,
            &path,
            StorageLimits::NONE,
            &mut &b"<!doctype html>"[..],
        )
        .await
        .unwrap();
}

/// A document that the settings group at `path` takes; `oidc` has its own above.
fn settings_document(path: &str) -> Value {
    match path {
        "/api/v1/settings/tokens" => json!({"admin_max_days": 30}),
        "/api/v1/settings/lifetimes" => {
            json!({"default_lifetime": "7d", "max_days": 90, "grace_days": 3})
        }
        "/api/v1/settings/texts" => json!({
            "max_files": 10, "file_kilobytes": 100, "text_kilobytes": 200, "pictures": true
        }),
        "/api/v1/settings/archives" => {
            json!({"ratio": 200, "at_once": 4, "at_once_per_account": 2})
        }
        "/api/v1/settings/blocklist" => json!({"hashes": 500, "paths": 20, "texts": 10}),
        "/api/v1/settings/anonymous-sites" => json!({
            "site_megabytes": 5, "site_files": 50, "site_folders": 20, "max_days": 7, "sites": 10, "storage_megabytes": 40
        }),
        "/api/v1/settings/quotas" => json!({
            "sites_per_account": 5,
            "site_megabytes": 200,
            "site_files": 5000,
            "site_folders": 5000,
            "storage_megabytes": 5000,
        }),
        "/api/v1/settings/appearance" => json!({"season": "off"}),
        "/api/v1/settings/legal" => json!({
            "imprint": "a", "abuse_email": "", "privacy_additions_en": "", "privacy_additions_de": ""
        }),
        "/api/v1/settings/tools" => json!({"disabled": ["jwt"]}),
        "/api/v1/settings/reserved-names" => json!({"names": ["intranet"]}),
        "/api/v1/settings/second-factor" => json!({"required_for": "nobody", "deadline_days": 30}),
        "/api/v1/settings/provider-only" => json!({"access_days": 7, "new_accounts": false}),
        "/api/v1/settings/signup" => json!({"mode": "open"}),
        "/api/v1/settings/smtp" => json!({
            "host": "smtp.example.com",
            "port": 25,
            "security": "none",
            "username": null,
            "password": null,
            "from": "noreply@example.com",
            "from_name": "stuffcloud",
        }),
        _ => panic!("PUT {path} writes: say here what it takes"),
    }
}

/// The writes about an account of somebody else that have no body.
fn of_bob(path: &str, method: &str) -> Option<&'static str> {
    match (path, method) {
        ("/api/v1/admin/users/{login}/password-reset", "POST") => {
            Some("/api/v1/admin/users/bob/password-reset")
        }
        ("/api/v1/admin/users/{login}/second-factor/release", "POST") => {
            Some("/api/v1/admin/users/bob/second-factor/release")
        }
        ("/api/v1/admin/users/{login}/sessions", "DELETE") => {
            Some("/api/v1/admin/users/bob/sessions")
        }
        _ => None,
    }
}

/// Every declared route that changes something for an authenticated caller, as a request that would
/// succeed or conflict: the declared path, the method, the path to ask and the body.
fn write_request(route: &Declared) -> (String, Option<Value>) {
    let token = json!({"scopes": ["tokens:read"], "expires_at": null});
    let (path, body) = match (route.path.as_str(), route.method.as_str()) {
        ("/api/v1/account/password", "POST") => (
            None,
            Some(json!({
                "current_password": PASSPHRASE,
                "new_password": "a brand new passphrase",
            })),
        ),
        ("/api/v1/auth/step-up", "POST") => (None, Some(json!({"password": PASSPHRASE}))),
        ("/api/v1/account/totp/confirm", "POST") => (None, Some(json!({"code": "000000"}))),
        (
            "/api/v1/account/export"
            | "/api/v1/account/recovery-codes"
            | "/api/v1/account/totp"
            | "/api/v1/admin/secrets/rewrap",
            "POST",
        )
        | (
            "/api/v1/account"
            | "/api/v1/account/totp"
            | "/api/v1/auth/session"
            | "/api/v1/auth/sessions"
            | "/api/v1/tokens",
            "DELETE",
        ) => (None, None),
        (path, method) if path.contains("/passkey") => passkey_request(path, method),
        (path, "POST" | "DELETE")
            if path.contains("/identities") || path.contains("/step-up/oidc") =>
        {
            provider_request(path, route.method.as_str())
        }
        (path @ ("/api/v1/settings/oidc" | "/api/v1/admin/users/{login}/sign-in"), "PUT") => {
            provider_request(path, "PUT")
        }
        ("/api/v1/admin/invitations", "POST") => (None, Some(json!({}))),
        ("/api/v1/admin/invitations/{id}", "DELETE") => (Some("/api/v1/admin/invitations/1"), None),
        (path, method) if of_bob(path, method).is_some() => (of_bob(path, method), None),
        ("/api/v1/admin/users/{login}", "DELETE") => (Some("/api/v1/admin/users/bob"), None),
        ("/api/v1/account/sessions/{id}", "DELETE") => (
            Some("/api/v1/account/sessions/0000000000000000000000000000000b"),
            None,
        ),
        ("/api/v1/admin/users/{login}/limits", "PUT") => (
            Some("/api/v1/admin/users/bob/limits"),
            Some(
                json!({"sites": 5, "storage_megabytes": 6, "site_megabytes": 7, "site_files": 8, "site_folders": 9}),
            ),
        ),
        ("/api/v1/admin/users/{login}", "PUT") => (
            Some("/api/v1/admin/users/bob"),
            Some(json!({"role": "moderator", "state": "active"})),
        ),
        ("/api/v1/admin/service-accounts/{login}", "PUT") => (
            Some("/api/v1/admin/service-accounts/robot"),
            Some(json!({"role": "moderator"})),
        ),
        ("/api/v1/admin/service-accounts/{login}", "DELETE") => {
            (Some("/api/v1/admin/service-accounts/robot"), None)
        }
        ("/api/v1/admin/users/{login}/tokens", "DELETE") => {
            (Some("/api/v1/admin/users/robot/tokens"), None)
        }
        ("/api/v1/admin/users/{login}/tokens/{name}", "PUT") => {
            (Some("/api/v1/admin/users/robot/tokens/new"), Some(token))
        }
        ("/api/v1/admin/users/{login}/tokens/{name}", "DELETE") => {
            (Some("/api/v1/admin/users/robot/tokens/test"), None)
        }
        ("/api/v1/admin/users/{login}/tokens/{name}/rotate", "POST") => {
            (Some("/api/v1/admin/users/robot/tokens/test/rotate"), None)
        }
        ("/api/v1/zones/{domain}", "PUT") => (
            Some("/api/v1/zones/example.org"),
            Some(serde_json::to_value(Zone::default()).unwrap()),
        ),
        ("/api/v1/zones/{domain}", "DELETE") => (Some("/api/v1/zones/example.com"), None),
        ("/api/v1/zones/{domain}/held-names/{name}", "DELETE") => {
            (Some("/api/v1/zones/example.com/held-names/garden"), None)
        }
        ("/api/v1/tokens/{name}", "PUT") => (Some("/api/v1/tokens/new"), Some(token)),
        ("/api/v1/tokens/{name}", "DELETE") => (Some("/api/v1/tokens/own"), None),
        ("/api/v1/tokens/{name}/rotate", "POST") => (Some("/api/v1/tokens/own/rotate"), None),
        (path, method) if MODERATORS.iter().any(|part| path.contains(part)) => {
            moderator_request(path, method)
        }
        (path, method) if path.contains(SITES) => site_request(path, method),
        (
            "/api/v1/admin/pass-keys/replace"
            | "/api/v1/admin/texts/presume-read"
            | "/api/v1/admin/texts/confirm-unread",
            "POST",
        ) => (None, None),
        (path, "PUT") if path.starts_with("/api/v1/settings/") => {
            (None, Some(settings_document(path)))
        }
        (path, "DELETE") if path.starts_with("/api/v1/settings/") => (None, None),
        (path, method) => panic!("{method} {path} writes: say here how to ask it"),
    };
    (path.map_or_else(|| route.path.clone(), str::to_owned), body)
}

/// What the routes act on: an admin with a password, a token and a live session, a person, a service
/// account with a token, an invitation and a value of every settings group.
struct Scene {
    app: TestApp,
    admin: Browser,
}

async fn scene() -> Scene {
    let app = TestApp::frozen(Policy::Production).with_hosting().await;
    let user = account(&app, "alice", "alice@example.com", Role::Admin, PASSPHRASE).await;
    let _bob = account(&app, "bob", "bob@example.com", Role::User, PASSPHRASE).await;
    let _robot = app.service_token("robot", Role::User, &["sites:read"]);
    let _own = app.token_for(user.id, "own", &["tokens:read"], None);
    let _invited = app
        .db
        .create_invitation(
            &token_hash(&Token::from_bytes([9; 32])),
            None,
            Some((user.id, "user:1/session")),
            EPOCH + 3_600_000,
            EPOCH,
        )
        .unwrap();
    app.sql(
        "INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at, public_id)
         SELECT randomblob(32), randomblob(32), id, 0, 0, '0000000000000000000000000000000b'
         FROM users WHERE login = 'alice';
         INSERT INTO oidc_identities (user_id, issuer, subject, created_at)
         SELECT id, 'http://localhost:1/', 'alice', 0 FROM users WHERE login = 'alice';
         INSERT INTO oidc_identities (user_id, issuer, subject, created_at)
         SELECT id, 'http://localhost:1/', 'bob', 0 FROM users WHERE login = 'bob';
         INSERT INTO passkeys (user_id, public_id, credential_id, public_key, user_handle, rp_id,
             name, sign_count, backup_eligible, backed_up, transports, created_at, updated_at)
         SELECT id, '0000000000000000000000000000000a', x'01', x'02', zeroblob(64),
             'app.example.com', 'Phone', 0, 1, 1, '', 0, 0 FROM users WHERE login = 'alice';
         INSERT INTO site_name_holds (site_base, name, owner_id, held_until)
         VALUES ('example.com', 'garden', NULL, 9000000000000)",
    );
    let _zone = app
        .db
        .put_zone(
            &Domain::parse("example.com").unwrap(),
            &Zone::default(),
            None,
            &Preconditions::default(),
            &WriteContext {
                now: EPOCH,
                actor: None,
                dry_run: false,
            },
        )
        .unwrap();
    make_site(&app, user.id).await;
    let admin = app.session_for(user.id);
    let text = json!({"title": "", "files": [{"name": "a.md", "content": "a"}], "pictures": false, "once": false});
    for (path, body) in [
        (
            "/api/v1/sites/example.net/lawn",
            json!({"visibility": "internal"}),
        ),
        ("/api/v1/sites/example.net/lawn/text", text),
    ] {
        let reply = app
            .call(Method::PUT, path, &admin.write_headers(), Some(&body))
            .await;
        assert_eq!(reply.status, 201, "{path}: {}", reply.text());
    }
    app.sql(
        "INSERT INTO report_cases (site_id, owner_id, address, opened_at, last_at)
         SELECT id, owner_id, 'garden.example.net', 0, 0 FROM sites WHERE id = 1;
         INSERT INTO site_blocks (site_id, blocked_at) VALUES (2, 0)",
    );
    for group in declared_routes() {
        if group.method == Method::PUT && group.path.starts_with("/api/v1/settings/") {
            let (path, body) = write_request(&group);
            let reply = app
                .call(Method::PUT, &path, &admin.write_headers(), body.as_ref())
                .await;
            assert_eq!(reply.status.as_u16(), 201, "{path}: {}", reply.text());
        }
    }
    Scene { app, admin }
}

/// The token of `alice` with every scope, as the middleware would hand it over.
fn token_caller(scene: &Scene) -> Authentication {
    acting_token(scene, &ADMIN_SCOPES, None)
}

/// The same with these scopes and this expiry.
fn acting_token(scene: &Scene, scopes: &[&str], expires_at: Option<i64>) -> Authentication {
    let secret = scene
        .app
        .token_for(scene.admin.session.user.id, "acting", scopes, expires_at);
    let hash = stuffcloud_app::tokens::issued(&secret).hash;
    let found = scene.app.db.find_token(&hash, EPOCH).unwrap();
    let TokenLookup::Active(token) = found else {
        panic!("{found:?}");
    };
    Authentication::Token(stuffcloud_app::auth::ApiCaller {
        owner: token.owner,
        scopes: token.scopes,
        token_id: token.id,
        expires_at: token.expires_at,
        token_hash: hash,
        owner_lacks_factor: token.owner_lacks_factor,
        awaits_provider: false,
    })
}

/// Sends the write of `route` as `caller`, already past the authentication.
async fn send(
    app: &TestApp,
    caller: &Authentication,
    route: &Declared,
    dry_run: bool,
) -> (u16, String) {
    let (path, body) = write_request(route);
    ask(app, caller, &route.method, &path, body.as_ref(), dry_run).await
}

/// The same for any request.
async fn ask(
    app: &TestApp,
    caller: &Authentication,
    method: &Method,
    path: &str,
    body: Option<&Value>,
    dry_run: bool,
) -> (u16, String) {
    let query = if dry_run { "?dry_run=true" } else { "" };
    let mut request = Request::builder()
        .method(method.clone())
        .uri(format!("{path}{query}"))
        .header(
            "content-type",
            if path.ends_with("/archive") {
                "application/zip"
            } else {
                "application/json"
            },
        );
    if path == "/api/v1/account" {
        // Its deletion says which account it means; whether the session is there is asked before that is compared.
        request = request.header("if-match", "\"some-account\"");
    }
    if path.contains("/files/") || path.ends_with("/archive") {
        request = request.header(
            "content-length",
            body.map_or(0, |json| json.to_string().len()),
        );
    }
    let request = request
        .body(body.map_or_else(Body::empty, |json| Body::from(json.to_string())))
        .unwrap();
    let reply = router_for(app, caller.clone())
        .oneshot(request)
        .await
        .unwrap();
    let status = reply.status().as_u16();
    let bytes = axum::body::to_bytes(reply.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// The change counter SQLite keeps for other connections' commits.
fn commits(watcher: &rusqlite::Connection) -> i64 {
    watcher
        .query_row("PRAGMA data_version", [], |row| row.get(0))
        .unwrap()
}

/// Whether the route takes `?dry_run`: the routes of resources do, the actions do not.
fn has_dry_run(route: &Declared) -> bool {
    route.path.starts_with("/api/v1/settings/")
        || route.path == "/api/v1/admin/users/{login}"
        || route.path == "/api/v1/admin/users/{login}/limits"
        || route.path == "/api/v1/admin/users/{login}/sign-in"
        || route.path.ends_with("/second-factor/release")
        || route.path.contains("/service-accounts/")
        || route.path.contains("/tokens")
        || route.path.contains("/passkeys/{id}")
        || route.path.contains("/identities/{id}")
        || route.path.contains("/secrets/")
        || route.path.starts_with("/api/v1/admin/reports/")
        || route.path.starts_with("/api/v1/admin/site-blocks/")
        || route.path.starts_with("/api/v1/admin/blocklist/")
        || (route.path.contains("/sites") && !route.path.contains("/files/"))
}

/// The writes that a token can reach: the others are for browser sessions only (403 for every token).
fn token_writes() -> Vec<Declared> {
    let routes: Vec<Declared> = writes()
        .into_iter()
        .filter(|route| {
            matches!(
                route.requirement,
                Requirement::Permit(_) | Requirement::Account(_) | Requirement::Issue(_)
            )
        })
        .collect();
    assert!(routes.len() >= 15, "{}", routes.len());
    routes
}

/// The audit rows of refusals: actor, kind and key.
fn refusals(app: &TestApp) -> Vec<(Option<String>, String, String)> {
    app.db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "access.denied")
        .map(|entry| (entry.actor, entry.kind, entry.key))
        .collect()
}

/// The audit row of a write of `caller` whose token lost a permission.
fn reduced_row(caller: &Authentication) -> (Option<String>, String, String) {
    refused_row(caller, "permissions_reduced")
}

/// The audit row of a write of `caller` that `rule` refused: it names the token, so that its owner
/// can revoke the right one (#383).
fn refused_row(caller: &Authentication, rule: &str) -> (Option<String>, String, String) {
    let actor = match caller {
        Authentication::Token(token) => {
            format!("user:{}/token:{}", token.owner.id, token.token_id)
        }
        Authentication::Session(session) => format!("user:{}", session.user.id),
        Authentication::Anonymous | Authentication::EditLink(_) | Authentication::SiteKey(_) => {
            panic!("nobody is refused by name")
        }
    };
    (Some(actor), "token".to_owned(), format!("use:{rule}"))
}

/// How many writes of a token that lost a permission the metrics count.
async fn reduced_count(app: &TestApp) -> usize {
    refused_count(app, "permissions_reduced").await
}

/// How many refusals by `rule` the metrics count.
async fn refused_count(app: &TestApp, rule: &str) -> usize {
    let metrics = app.get("/metrics").await.text();
    let name = format!("stuffcloud_auth_rejections_total{{reason=\"{rule}\"}} ");
    metrics
        .lines()
        .find_map(|line| line.strip_prefix(&name))
        .map_or(0, |count| count.parse().unwrap())
}

const NARROW_ACTING: &str = "UPDATE api_tokens SET scopes = replace(scopes, 'moderation:write', 'moderation:read') WHERE name = 'acting'";

/// #354: the routes of tokens and service accounts left no trace of such a refusal, because their
/// operation had turned the error into an answer already. Every route of the table is asked, each
/// time on an app of its own, so the limit of the audit rows hides none; a dry run counts too.
#[tokio::test]
async fn every_route_records_a_write_whose_token_lost_a_permission() {
    for route in &token_writes() {
        for dry_run in [false, true] {
            if dry_run && !has_dry_run(route) {
                continue;
            }
            let name = format!("{} {} dry run: {dry_run}", route.method, route.path);
            let scene = scene().await;
            let caller = token_caller(&scene);
            scene.app.sql(NARROW_ACTING);
            assert_eq!(refusals(&scene.app), [], "{name}");
            assert_eq!(reduced_count(&scene.app).await, 0, "{name}");
            let (status, text) = send(&scene.app, &caller, route, dry_run).await;
            // The text is not shown: an answer of these routes may carry a new secret.
            assert_eq!(status, 403, "{name}");
            assert!(text.contains(TOKEN_REDUCED), "{name}");
            assert_eq!(refusals(&scene.app), [reduced_row(&caller)], "{name}");
            assert_eq!(reduced_count(&scene.app).await, 1, "{name}");
        }
    }
}

/// #354: the refusal is recorded where the check happens, so a client that hangs up while its write
/// waits leaves the same trace.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_is_recorded_for_a_client_that_hung_up() {
    let scene = scene().await;
    let app = &scene.app;
    let caller = token_caller(&scene);
    let router = router_for(app, caller.clone());
    let blocker = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let request = json_request(Method::DELETE, "/api/v1/tokens/own", &[], &json!({}));
    let running = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
    wait_until_it_writes(app, &running).await;
    running.abort();
    assert!(running.await.unwrap_err().is_cancelled());
    blocker.execute_batch(NARROW_ACTING).unwrap();
    blocker.execute_batch("COMMIT").unwrap();
    for _ in 0..500 {
        if !refusals(app).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(refusals(app), [reduced_row(&caller)]);
    assert_eq!(reduced_count(app).await, 1);
}

/// A request that the token routes refuse because of who asks: the scopes and expiry of the token that
/// sends it, what happens to the database after its authentication, whose target it names on the admin
/// routes, and the answer.
struct Refused {
    rule: &'static str,
    scopes: &'static [&'static str],
    expires_at: Option<i64>,
    meanwhile: &'static str,
    login: &'static str,
    status: u16,
    detail: &'static str,
}

const ISSUING: [&str; 3] = ["tokens:write", "admin:tokens:write", "sites:read"];

/// The tokens the requests are about are `own` and `test`, without an expiry. Each request asks for
/// `sites:read` without an expiry, or rotates the token.
const REFUSED: [Refused; 5] = [
    Refused {
        rule: "foreign_token",
        scopes: &ADMIN_SCOPES,
        expires_at: None,
        meanwhile: "",
        login: "robot",
        status: 403,
        detail: "a token changes or rotates only itself and the tokens it made",
    },
    Refused {
        rule: "beyond_issuer",
        scopes: &["tokens:write", "admin:tokens:write"],
        expires_at: None,
        meanwhile: "UPDATE api_tokens SET scopes = 'sites:read' WHERE name = 'own'",
        login: "robot",
        status: 403,
        detail: "the issuer does not have sites:read itself; a token can only grant scopes it has",
    },
    // Without this one a stolen token that expires could try to rotate every token that does not, and
    // the answer 422 would come before the one about a foreign token.
    Refused {
        rule: "beyond_issuer",
        scopes: &ADMIN_SCOPES,
        expires_at: Some(EPOCH + 3_600_000),
        meanwhile: "",
        login: "robot",
        status: 422,
        detail: "a token made by a token that expires must expire too, no later than it",
    },
    Refused {
        rule: "issuer_narrowed",
        scopes: &ISSUING,
        expires_at: None,
        meanwhile: "UPDATE api_tokens SET scopes = 'sites:read', issued_by_token_id =
                      (SELECT id FROM api_tokens WHERE name = 'acting') WHERE name IN ('own', 'test');
                    UPDATE api_tokens SET expires_at = 9000000000000 WHERE name = 'acting'",
        login: "robot",
        status: 403,
        detail: "it was narrowed while the request ran",
    },
    Refused {
        rule: "person_token",
        scopes: &ADMIN_SCOPES,
        expires_at: None,
        meanwhile: "",
        login: "bob",
        status: 403,
        detail: "an admin issues tokens for service accounts only",
    },
];

/// The requests that issue a token, on the caller's own routes and on those of admins.
fn issuing_requests(login: &str) -> Vec<(Method, String, Option<Value>)> {
    let spec = json!({"scopes": ["sites:read"], "expires_at": null});
    let admin = format!("/api/v1/admin/users/{login}/tokens/test");
    let mut requests = vec![
        (Method::PUT, admin.clone(), Some(spec.clone())),
        (Method::POST, format!("{admin}/rotate"), None),
    ];
    // The caller's own routes never name another person.
    if login == "robot" {
        let own = "/api/v1/tokens/own";
        requests.push((Method::PUT, own.to_owned(), Some(spec)));
        requests.push((Method::POST, format!("{own}/rotate"), None));
    }
    requests
}

#[test]
fn the_rules_of_refused_writes_have_fixed_names() {
    assert_eq!(
        [
            FOREIGN_TOKEN,
            BEYOND_ISSUER,
            ISSUER_NARROWED,
            PERSON_TOKEN,
            PERMISSIONS_REDUCED
        ],
        [
            "foreign_token",
            "beyond_issuer",
            "issuer_narrowed",
            "person_token",
            "permissions_reduced"
        ]
    );
}

/// #367: a stolen token could try to rotate or widen tokens it did not make, and nobody saw it. Every
/// such refusal is counted and audited once, on every route that issues a token, dry runs included;
/// the row has the account's id and the rule, never a name from the request.
#[tokio::test]
async fn every_refused_attempt_to_issue_a_token_is_recorded() {
    for refused in &REFUSED {
        for (method, path, body) in issuing_requests(refused.login) {
            for dry_run in [false, true] {
                let name = format!("{} {method} {path} dry run: {dry_run}", refused.detail);
                let scene = scene().await;
                let app = &scene.app;
                let caller = acting_token(&scene, refused.scopes, refused.expires_at);
                app.sql(refused.meanwhile);
                assert_eq!(refusals(app), [], "{name}");
                assert_eq!(refused_count(app, refused.rule).await, 0, "{name}");
                let (status, text) =
                    ask(app, &caller, &method, &path, body.as_ref(), dry_run).await;
                // The text is not shown: an answer of these routes may carry a new secret.
                assert_eq!(status, refused.status, "{name}");
                assert!(text.contains(refused.detail), "{name}");
                assert!(!text.contains(refused.rule), "{name}");
                assert_eq!(
                    refusals(app),
                    [refused_row(&caller, refused.rule)],
                    "{name}"
                );
                assert_eq!(refused_count(app, refused.rule).await, 1, "{name}");
            }
        }
    }
}

/// #367: also for a browser session that asks for more than its account may do, under its own account.
#[tokio::test]
async fn a_session_that_asks_for_too_much_is_recorded() {
    let scene = scene().await;
    let app = &scene.app;
    let user_id = app
        .db
        .user_by_login(&Login::parse("bob").unwrap())
        .unwrap()
        .unwrap()
        .id;
    let caller = Authentication::Session(app.session_for(user_id).session);
    let body = json!({"scopes": ["admin:zones:read"], "expires_at": null});
    let path = "/api/v1/tokens/new";
    let (status, _text) = ask(app, &caller, &Method::PUT, path, Some(&body), false).await;
    assert_eq!(status, 403);
    assert_eq!(refusals(app), [refused_row(&caller, "beyond_issuer")]);
    assert_eq!(refused_count(app, "beyond_issuer").await, 1);
}

/// #367: a refusal for a rule that holds for everybody is a mistake, not an attempt: no trace, and
/// neither for what is allowed.
#[tokio::test]
async fn a_mistake_and_a_success_are_not_recorded() {
    let scene = scene().await;
    let app = &scene.app;
    let caller = token_caller(&scene);
    let put = |scopes: Value, expires_at: Value| {
        (
            Method::PUT,
            "/api/v1/tokens/new",
            Some(json!({"scopes": scopes, "expires_at": expires_at})),
        )
    };
    for ((method, path, body), expected) in [
        (
            put(json!(["sites:read"]), json!("2001-01-01T00:00:00Z")),
            422,
        ),
        (put(json!(["admin:zones:read"]), Value::Null), 422),
        (put(json!(["sites:read"]), Value::Null), 201),
        ((Method::POST, "/api/v1/tokens/new/rotate", None), 200),
        ((Method::POST, "/api/v1/tokens/nothing/rotate", None), 404),
        ((Method::DELETE, "/api/v1/tokens/own", None), 200),
    ] {
        let (status, _text) = ask(app, &caller, &method, path, body.as_ref(), false).await;
        assert_eq!(status, expected, "{method} {path}");
    }
    assert_eq!(refusals(app), []);
    for refused in &REFUSED {
        assert_eq!(
            refused_count(app, refused.rule).await,
            0,
            "{}",
            refused.rule
        );
    }
}

/// #367: the limit is the one of every refusal: each is counted, one a minute per account and rule is
/// audited, whatever the route.
#[tokio::test]
async fn refused_attempts_are_audited_once_a_minute_per_rule() {
    let scene = scene().await;
    let app = &scene.app;
    let caller = token_caller(&scene);
    for login in ["robot", "bob"] {
        for (method, path, body) in issuing_requests(login) {
            let (status, _text) = ask(app, &caller, &method, &path, body.as_ref(), false).await;
            assert_eq!(status, 403, "{method} {path}");
        }
    }
    assert_eq!(
        refusals(app),
        [
            refused_row(&caller, "foreign_token"),
            refused_row(&caller, "person_token")
        ]
    );
    assert_eq!(refused_count(app, "foreign_token").await, 4);
    assert_eq!(refused_count(app, "person_token").await, 2);
}

/// #367: whoever hangs up before the answer leaves the same trace.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_attempt_is_recorded_for_a_client_that_hung_up() {
    let scene = scene().await;
    let app = &scene.app;
    let caller = token_caller(&scene);
    let router = router_for(app, caller.clone());
    let blocker = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let request = json_request(Method::POST, "/api/v1/tokens/own/rotate", &[], &json!({}));
    let running = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
    wait_until_it_writes(app, &running).await;
    running.abort();
    assert!(running.await.unwrap_err().is_cancelled());
    blocker.execute_batch("COMMIT").unwrap();
    for _ in 0..500 {
        if !refusals(app).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(refusals(app), [refused_row(&caller, "foreign_token")]);
    assert_eq!(refused_count(app, "foreign_token").await, 1);
}

/// #367: a failed audit write used up the minute of its account and rule. The key is given back, and
/// all refusals together wait for the pause before the next try, so a write that keeps failing does
/// not hold the one connection at every request. The guard and the routes behave alike.
#[tokio::test]
async fn a_failed_audit_write_gives_the_minute_back_after_a_pause() {
    let settings = Permission::new(Area::AdminSettings, Level::Write);
    for by_guard in [false, true] {
        let scene = scene().await;
        let app = &scene.app;
        let user_id = scene.admin.session.user.id;
        let (caller, path, key) = if by_guard {
            (
                acting_token(&scene, &["tokens:write"], None),
                "/api/v1/settings/reserved-names",
                (user_id, Some(settings), "missing_scope", None),
            )
        } else {
            (
                token_caller(&scene),
                "/api/v1/tokens/own",
                (user_id, None, FOREIGN_TOKEN, None),
            )
        };
        let body = json!({"scopes": [], "expires_at": null});
        app.sql(
            "CREATE TRIGGER injected BEFORE INSERT ON audit_log
             BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
        );
        let before = Instant::now();
        let (status, _text) = ask(app, &caller, &Method::PUT, path, Some(&body), false).await;
        // The refusal stands and is counted.
        assert_eq!(status, 403, "{path}");
        assert_eq!(refused_count(app, key.2).await, 1, "{path}");
        app.sql("DROP TRIGGER injected");
        assert_eq!(refusals(app), [], "{path}");
        let audit = app.state.denial_audit();
        // Nobody is admitted during the pause; then the same key is, long before its minute is over.
        assert!(!audit.admit_at((user_id + 1, None, FOREIGN_TOKEN, None), before));
        assert!(!audit.admit_at(key, before), "{path}");
        assert!(audit.admit_at(key, Instant::now() + FIRST_PAUSE), "{path}");
    }
}

fn writes() -> Vec<Declared> {
    declared_routes()
        .into_iter()
        .filter(|route| route.method != Method::GET)
        // What a link may write is in `edit_links.rs`, and a key in `anonymous_sites.rs`. Whoever makes a site without an account is
        // nobody, whatever became of the session that came along.
        .filter(|route| {
            !matches!(
                route.requirement,
                Requirement::Public | Requirement::EditLink | Requirement::SiteKey
            ) && route.path != "/api/v1/anonymous-sites"
        })
        .collect()
}

#[tokio::test]
async fn no_route_writes_for_a_session_that_ended_meanwhile() {
    let routes = writes();
    assert!(routes.len() >= 29, "{}", routes.len());
    for route in &routes {
        let name = format!("{} {}", route.method, route.path);
        let scene = scene().await;
        let caller = Authentication::Session(scene.admin.session.clone());
        assert!(
            scene
                .app
                .db
                .end_session(scene.admin.session.id, EPOCH)
                .unwrap()
        );
        let watcher =
            rusqlite::Connection::open(scene.app.dir.path().join("test.sqlite3")).unwrap();
        let before = commits(&watcher);
        for dry_run in [false, true] {
            if dry_run && !has_dry_run(route) {
                continue;
            }
            let (status, text) = send(&scene.app, &caller, route, dry_run).await;
            assert_eq!(status, 401, "{name}: {text}");
            assert!(text.contains(SESSION_ENDED), "{name}: {text}");
        }
        assert_eq!(commits(&watcher), before, "{name} wrote something");
        // The same request of a session that still exists is not refused.
        let alive = app_session(&scene);
        let (status, text) = send(&scene.app, &alive, route, false).await;
        // This one asks the provider, which does not answer here.
        let unanswered = route.path == "/api/v1/auth/step-up/oidc/options" && status == 503;
        assert!(
            unanswered || (status != 401 && status < 500),
            "{name}: {status} {text}"
        );
    }
}

/// Another session of the admin, as the middleware would hand it over.
fn app_session(scene: &Scene) -> Authentication {
    Authentication::Session(scene.app.session_for(scene.admin.session.user.id).session)
}

/// The first point of #323 is one of these: an invitation made by a token that is being revoked.
#[tokio::test]
async fn no_route_writes_for_a_token_that_was_revoked_meanwhile() {
    let mut checked = 0;
    for route in &writes() {
        // The others are for browser sessions only (403 for every token).
        if !matches!(
            route.requirement,
            Requirement::Permit(_) | Requirement::Account(_) | Requirement::Issue(_)
        ) {
            continue;
        }
        let name = format!("{} {}", route.method, route.path);
        let scene = scene().await;
        let caller = token_caller(&scene);
        let user_id = scene.admin.session.user.id;
        let revoked = WriteContext {
            now: EPOCH,
            actor: None,
            dry_run: false,
        };
        let _ = scene.app.db.revoke_all_tokens(user_id, &revoked).unwrap();
        // The token `own` is a target of the routes, so it is made again.
        let _own = scene.app.token_for(user_id, "own", &["tokens:read"], None);
        let watcher =
            rusqlite::Connection::open(scene.app.dir.path().join("test.sqlite3")).unwrap();
        let before = commits(&watcher);
        for dry_run in [false, true] {
            if dry_run && !has_dry_run(route) {
                continue;
            }
            let (status, text) = send(&scene.app, &caller, route, dry_run).await;
            assert_eq!(status, 401, "{name}: {text}");
            assert!(text.contains(TOKEN_ENDED), "{name}: {text}");
        }
        assert_eq!(commits(&watcher), before, "{name} wrote something");
        let (status, text) = send(&scene.app, &token_caller(&scene), route, false).await;
        assert!(status != 401 && status < 500, "{name}: {status} {text}");
        checked += 1;
    }
    assert!(checked >= 15, "{checked}");
}

/// #334: the token is still there, and may do less: its scopes were narrowed, or its account
/// was demoted. It is refused even where the write needs only what is left.
#[tokio::test]
async fn no_route_writes_for_a_token_that_lost_a_permission_meanwhile() {
    let mut checked = 0;
    for route in &writes() {
        if !matches!(
            route.requirement,
            Requirement::Permit(_) | Requirement::Account(_) | Requirement::Issue(_)
        ) {
            continue;
        }
        let name = format!("{} {}", route.method, route.path);
        let scene = scene().await;
        let caller = token_caller(&scene);
        // The audit row of the refusal, once a minute, is no write of the route
        // (`a_reduced_token_is_counted_and_audited_once_a_minute`).
        let user_id = scene.admin.session.user.id;
        assert!(
            scene
                .app
                .state
                .denial_audit()
                .admit((user_id, None, PERMISSIONS_REDUCED, None))
        );
        for (change, undo) in [
            (
                "UPDATE api_tokens SET scopes = replace(scopes, 'moderation:write', 'moderation:read') WHERE name = 'acting'",
                "UPDATE api_tokens SET scopes = replace(scopes, 'moderation:read', 'moderation:write') WHERE name = 'acting'",
            ),
            (
                "UPDATE users SET role = 'moderator' WHERE login = 'alice'",
                "UPDATE users SET role = 'admin' WHERE login = 'alice'",
            ),
        ] {
            scene.app.sql(change);
            let watcher =
                rusqlite::Connection::open(scene.app.dir.path().join("test.sqlite3")).unwrap();
            let before = commits(&watcher);
            for dry_run in [false, true] {
                if dry_run && !has_dry_run(route) {
                    continue;
                }
                let (status, text) = send(&scene.app, &caller, route, dry_run).await;
                assert_eq!(status, 403, "{name}: {text}");
                assert!(text.contains(TOKEN_REDUCED), "{name}: {text}");
            }
            assert_eq!(commits(&watcher), before, "{name} wrote something");
            scene.app.sql(undo);
        }
        let (status, text) = send(&scene.app, &caller, route, false).await;
        assert!(status < 500, "{name}: {status} {text}");
        assert!(!text.contains(TOKEN_REDUCED), "{name}: {text}");
        checked += 1;
    }
    assert!(checked >= 15, "{checked}");
}

/// #342: such a refusal left no trace. It is counted each time and in the audit log once a minute per
/// account, whatever the route or the token, like a refusal by the guard.
#[tokio::test]
async fn a_reduced_token_is_counted_and_audited_once_a_minute() {
    let scene = scene().await;
    let caller = token_caller(&scene);
    scene.app.sql(NARROW_ACTING);
    let routes = token_writes();
    for route in &routes {
        let (status, text) = send(&scene.app, &caller, route, false).await;
        assert_eq!(status, 403, "{text}");
    }
    assert_eq!(refusals(&scene.app), [reduced_row(&caller)]);
    assert_eq!(reduced_count(&scene.app).await, routes.len());
}

/// A write that would change nothing is refused like any other.
#[tokio::test]
async fn an_idempotent_write_of_an_ended_session_is_refused() {
    let scene = scene().await;
    let route = writes()
        .into_iter()
        .find(|route| route.path.ends_with("/settings/signup") && route.method == Method::PUT)
        .unwrap();
    let alive = app_session(&scene);
    let (status, text) = send(&scene.app, &alive, &route, false).await;
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("\"unchanged\""), "{text}");
    let caller = Authentication::Session(scene.admin.session.clone());
    assert!(
        scene
            .app
            .db
            .end_session(scene.admin.session.id, EPOCH)
            .unwrap()
    );
    let (status, text) = send(&scene.app, &caller, &route, false).await;
    assert_eq!(status, 401, "{text}");
}

/// `GET /api/v1/auth/session` binds a new CSRF token to the session. When that ended meanwhile, the
/// client is told that it has none, instead of an error.
#[tokio::test]
async fn the_state_of_a_session_that_ended_meanwhile_is_anonymous() {
    let app = TestApp::frozen(Policy::Production);
    let alice = app.login("alice", Role::User);
    let router = router_for(&app, Authentication::Session(alice.session.clone()));
    let ask = || {
        Request::builder()
            .uri("/api/v1/auth/session")
            .header("sec-fetch-site", "same-origin")
            .body(Body::empty())
            .unwrap()
    };
    for authenticated in [true, false] {
        if !authenticated {
            assert!(app.db.end_session(alice.session.id, EPOCH).unwrap());
        }
        let reply = router.clone().oneshot(ask()).await.unwrap();
        assert_eq!(reply.status().as_u16(), 200);
        let bytes = axum::body::to_bytes(reply.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["authenticated"], authenticated, "{body}");
        assert_eq!(body["user"].is_null(), !authenticated, "{body}");
    }
    // Any other failure of that write stays an error.
    let bob = app.login("bob", Role::User);
    let router = router_for(&app, Authentication::Session(bob.session));
    app.sql(
        "CREATE TRIGGER injected BEFORE UPDATE ON sessions BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
    );
    let reply = router.oneshot(ask()).await.unwrap();
    assert_eq!(reply.status().as_u16(), 500);
}

/// Runs `change` on the database between the reads and the write of a request: another connection
/// holds the write lock until the request waits for it.
pub(crate) async fn while_waiting_to_write(
    app: &TestApp,
    request: Request<Body>,
    change: &str,
) -> (u16, String) {
    let blocker = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let router = app.router.clone();
    let running = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
    wait_until_it_writes(app, &running).await;
    blocker.execute_batch(change).unwrap();
    blocker.execute_batch("COMMIT").unwrap();
    let reply = running.await.unwrap();
    let status = reply.status().as_u16();
    let bytes = axum::body::to_bytes(reply.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// Returns once a write of the request `running` waits for the lock that another connection holds.
async fn wait_until_it_writes<T>(app: &TestApp, running: &tokio::task::JoinHandle<T>) {
    // The app has one connection. A read that does not come back means that a write of the request
    // holds it and waits for the lock (SQLite gives up after five seconds).
    loop {
        assert!(!running.is_finished(), "the request never wrote");
        let db = Arc::clone(&app.db);
        let read = tokio::task::spawn_blocking(move || db.session_count(1).unwrap());
        if tokio::time::timeout(Duration::from_millis(300), read)
            .await
            .is_err()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

pub(crate) fn json_request(
    method: Method,
    path: &str,
    headers: &[(String, String)],
    body: &Value,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    for (name, value) in headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

/// The whole application, cookies and guard included: the credential passes, and is gone when the
/// write gets its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_credential_that_ends_before_the_write_gets_its_turn_is_refused() {
    let app = TestApp::frozen(Policy::Production);
    let admin = app.login("alice", Role::Admin);
    let secret = app.token_for(
        admin.session.user.id,
        "acting",
        &["admin:settings:write"],
        None,
    );
    let path = "/api/v1/settings/reserved-names";
    let body = json!({"names": ["intranet"]});
    for (headers, change, detail) in [
        (admin.write_headers(), "DELETE FROM sessions", SESSION_ENDED),
        (vec![bearer(&secret)], "DELETE FROM api_tokens", TOKEN_ENDED),
    ] {
        // The first use of a token is written down by the authentication; that is over with here.
        // The credential passes, and nothing is stored under that name yet.
        let read = app.call(Method::GET, path, &headers, None).await;
        assert_eq!(read.status.as_u16(), 404, "{}", read.text());
        let request = json_request(Method::PUT, path, &headers, &body);
        let (status, text) = while_waiting_to_write(&app, request, change).await;
        assert_eq!(status, 401, "{text}");
        assert!(text.contains(detail), "{text}");
        assert_eq!(app.db.get("settings", "reserved-names").unwrap(), None);
    }
}

/// #334, as it was found: a service account asks for the role of admin for itself, and is demoted
/// (or its token narrowed) before the write gets its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_cannot_undo_the_demotion_of_its_account_with_a_request_it_held_open() {
    for change in [
        "UPDATE users SET role = 'user' WHERE login = 'robot'",
        "UPDATE users SET role = 'user' WHERE login = 'robot'; UPDATE api_tokens SET scopes = 'sites:read'",
    ] {
        let app = TestApp::frozen(Policy::Production);
        let secret = app.service_token("robot", Role::Admin, &["admin:users:write"]);
        let headers = vec![bearer(&secret)];
        let path = "/api/v1/admin/service-accounts/robot";
        let read = app.call(Method::GET, path, &headers, None).await;
        assert_eq!(read.status.as_u16(), 200, "{}", read.text());
        let request = json_request(Method::PUT, path, &headers, &json!({"role": "admin"}));
        let (status, text) = while_waiting_to_write(&app, request, change).await;
        assert_eq!(status, 403, "{text}");
        assert!(text.contains(TOKEN_REDUCED), "{text}");
        let robot = app
            .db
            .service_account(&Login::parse("robot").unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(robot.role, Role::User);
        // Sent again, the request is judged by what the token may do now.
        let again = app
            .call(Method::PUT, path, &headers, Some(&json!({"role": "admin"})))
            .await;
        again.assert_problem(403, "forbidden");
        assert!(!again.text().contains(TOKEN_REDUCED), "{}", again.text());
    }
}

/// #327 (settled by #305): a second step whose challenge ends between its look-up and the check of
/// the code is a failed login and in the audit log like one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_step_whose_challenge_vanishes_is_audited_as_a_failed_login() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let challenge = challenge_of(&app, "alice").await;
    let failed = || {
        app.audit_actions()
            .iter()
            .filter(|action| *action == "login.failed")
            .count()
    };
    assert_eq!(failed(), 0);
    let request = json_request(
        Method::POST,
        "/api/v1/auth/login/second-factor",
        &csrf_headers(),
        &json!({"challenge": challenge, "code": now_digits(&app, &alice.secret)}),
    );
    let sessions = app.db.session_count(alice.user.id).unwrap();
    let (status, text) =
        while_waiting_to_write(&app, request, "DELETE FROM second_factor_challenges").await;
    assert_eq!(status, 401, "{text}");
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), sessions);
    // The row is written after the answer was decided, by a task of its own.
    for _ in 0..200 {
        if failed() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(failed(), 1);
}

/// The application on a real socket, for requests whose bodies are held back.
async fn listen(app: &TestApp) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let _server = tokio::spawn(stuffcloud_app::connections::serve(
        listener,
        app.router.clone(),
        Connections::new(ConnectionLimits::default(), app.state.metrics()),
        std::future::pending(),
    ));
    address
}

/// When a held request gives up on its answer. Nothing that works comes near it.
const LIMIT: Duration = Duration::from_secs(30);

/// A request that has sent everything but its body.
struct Held {
    stream: tokio::net::TcpStream,
    body: String,
}

impl Held {
    /// Sends the head of `POST path` and returns once the handler asks for the body. The server says
    /// `100 Continue` when the body is read for the first time, and the handlers read it after the
    /// authentication: from here on the request is let in.
    async fn open(
        address: std::net::SocketAddr,
        path: &str,
        headers: &[(String, String)],
        body: &Value,
    ) -> Self {
        let body = body.to_string();
        let mut head = format!(
            "POST {path} HTTP/1.1\r\nHost: app.example.com\r\nConnection: close\r\nExpect: 100-continue\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        for (name, value) in headers {
            head.extend([name.as_str(), ": ", value.as_str(), "\r\n"]);
        }
        head.push_str("\r\n");
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream.write_all(head.as_bytes()).await.unwrap();
        let expected = b"HTTP/1.1 100 Continue\r\n\r\n";
        let mut answer = vec![0; expected.len()];
        let read = tokio::time::timeout(LIMIT, stream.read_exact(&mut answer));
        // The server asks for the body.
        let _read = read.await.unwrap().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&answer),
            String::from_utf8_lossy(expected)
        );
        Self { stream, body }
    }

    /// Sends the body and returns the status and the document of the answer.
    async fn finish(mut self) -> (u16, String) {
        self.stream.write_all(self.body.as_bytes()).await.unwrap();
        let mut answer = String::new();
        let read = tokio::time::timeout(LIMIT, self.stream.read_to_string(&mut answer));
        let _read = read.await.unwrap().unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, body.to_owned())
    }
}

/// How the session of a held request ends.
#[derive(Debug, Clone, Copy)]
enum Ending {
    Everywhere,
    Logout,
    Rotation,
    Reset,
    /// From another session of the account.
    FromTheList,
    ByAnAdmin,
}

/// The token of a new reset link for `alice`.
fn reset_link(app: &TestApp) -> Token {
    let token = Token::from_bytes([8; 32]);
    let _issued = app
        .db
        .issue_password_reset(
            &Login::parse("alice").unwrap(),
            &token_hash(&token),
            None,
            EPOCH + 3_600_000,
            EPOCH,
        )
        .unwrap();
    token
}

async fn end(app: &TestApp, alice: &Browser, ending: Ending) {
    let headers = alice.write_headers();
    let reply = match ending {
        Ending::FromTheList => {
            let path = format!("/api/v1/account/sessions/{}", id_of(app, alice).await);
            let other = app.session_for(alice.session.user.id);
            app.call(Method::DELETE, &path, &other.write_headers(), None)
                .await
        }
        Ending::ByAnAdmin => {
            let admin = app.login("root", Role::Admin);
            let path = "/api/v1/admin/users/alice/sessions";
            app.call(Method::DELETE, path, &admin.write_headers(), None)
                .await
        }
        Ending::Everywhere => {
            app.call(Method::DELETE, "/api/v1/auth/sessions", &headers, None)
                .await
        }
        Ending::Logout => {
            app.call(Method::DELETE, "/api/v1/auth/session", &headers, None)
                .await
        }
        Ending::Rotation => {
            let body = json!({"password": PASSPHRASE});
            app.call(Method::POST, "/api/v1/auth/step-up", &headers, Some(&body))
                .await
        }
        Ending::Reset => {
            let token = reset_link(app);
            let body = json!({"token": token.to_hex(), "password": PASSPHRASE});
            app.call(
                Method::POST,
                "/api/v1/auth/password-reset",
                &csrf_headers(),
                Some(&body),
            )
            .await
        }
    };
    assert!(reply.status.is_success(), "{ending:?}: {}", reply.text());
}

/// #342: a request that was let in and holds its body back while its session ends checks nothing. Its
/// answer is the same for a right and a wrong password, and it books no failure anywhere.
#[tokio::test]
async fn a_held_request_of_an_ended_session_checks_no_password() {
    let step_up = |password: &str| ("/api/v1/auth/step-up", json!({"password": password}));
    let change = |password: &str| {
        (
            "/api/v1/account/password",
            json!({"current_password": password, "new_password": "a brand new passphrase"}),
        )
    };
    let confirm = || ("/api/v1/account/totp/confirm", json!({"code": "000000"}));
    for ending in [
        Ending::Everywhere,
        Ending::Logout,
        Ending::Rotation,
        Ending::Reset,
        Ending::FromTheList,
        Ending::ByAnAdmin,
    ] {
        let app = TestApp::frozen(Policy::Production);
        let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
        let alice = app.session_for(user.id);
        let address = listen(&app).await;
        let mut held = Vec::new();
        for (path, body) in [
            step_up(PASSPHRASE),
            step_up("a wrong passphrase"),
            change(PASSPHRASE),
            change("a wrong passphrase"),
            confirm(),
        ] {
            held.push(Held::open(address, path, &alice.write_headers(), &body).await);
        }
        end(&app, &alice, ending).await;
        let before = app.state.accounts().throttles().sizes();
        let mut answers = Vec::new();
        for request in held {
            answers.push(request.finish().await);
        }
        for (status, text) in &answers {
            assert_eq!(*status, 401, "{ending:?}: {text}");
            assert!(text.contains(SESSION_ENDED), "{ending:?}: {text}");
            assert_eq!(text, &answers[0].1, "{ending:?}");
        }
        // No key is remembered for them: neither the address nor either count of the account.
        assert_eq!(
            app.state.accounts().throttles().sizes(),
            before,
            "{ending:?}"
        );
    }
}

/// #342: eleven wrong attempts, and eleven more held open across "log out everywhere", were 22
/// guesses from one stolen session, and the second eleven held back the owner's next step-up.
#[tokio::test]
async fn requests_held_open_across_a_logout_everywhere_are_no_new_round_of_guesses() {
    let app = TestApp::frozen(Policy::Production).with_hosting().await;
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let stolen = app.session_for(user.id);
    let owner = app.session_for(user.id);
    let address = listen(&app).await;
    let wrong = json!({"password": "a wrong passphrase"});
    let path = "/api/v1/auth/step-up";
    let mut held = Vec::new();
    for _ in 0..11 {
        held.push(Held::open(address, path, &stolen.write_headers(), &wrong).await);
    }
    for n in 0..12 {
        let reply = app
            .call(Method::POST, path, &stolen.write_headers(), Some(&wrong))
            .await;
        let expected = if n < 11 { 422 } else { 429 };
        assert_eq!(reply.status.as_u16(), expected, "{n}: {}", reply.text());
    }
    end(&app, &owner, Ending::Everywhere).await;
    for request in held {
        let (status, text) = request.finish().await;
        assert_eq!(status, 401, "{text}");
    }
    let again = app.session_for(user.id);
    let right = json!({"password": PASSPHRASE});
    let reply = app
        .call(Method::POST, path, &again.write_headers(), Some(&right))
        .await;
    assert_eq!(reply.status.as_u16(), 200, "{}", reply.text());
}

/// #342: the count of the sessions is forgotten also when the client hangs up while the sessions
/// end. The request is dropped while its write waits for the lock, so the rest runs without it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_hangs_up_does_not_keep_the_count_of_the_ended_sessions() {
    for ending in [Ending::Everywhere, Ending::Reset] {
        let app = TestApp::frozen(Policy::Production);
        let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
        let alice = app.session_for(user.id);
        let wrong = json!({"password": "a wrong passphrase"});
        for _ in 0..11 {
            let reply = app
                .call(
                    Method::POST,
                    "/api/v1/auth/step-up",
                    &alice.write_headers(),
                    Some(&wrong),
                )
                .await;
            assert_eq!(reply.status.as_u16(), 422, "{}", reply.text());
        }
        let request = match ending {
            Ending::Reset => {
                let token = reset_link(&app);
                json_request(
                    Method::POST,
                    "/api/v1/auth/password-reset",
                    &csrf_headers(),
                    &json!({"token": token.to_hex(), "password": PASSPHRASE}),
                )
            }
            _ => json_request(
                Method::DELETE,
                "/api/v1/auth/sessions",
                &alice.write_headers(),
                &json!({}),
            ),
        };
        let blocker = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
        blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
        let router = app.router.clone();
        let running = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
        wait_until_it_writes(&app, &running).await;
        running.abort();
        assert!(running.await.unwrap_err().is_cancelled());
        blocker.execute_batch("ROLLBACK").unwrap();
        let throttles = app.state.accounts().throttles();
        let from = stuffcloud_core::client_ip::Bucket::of([192, 0, 2, 9].into());
        let mut forgotten = false;
        for _ in 0..500 {
            if let Ok(place) = throttles.reserve_in_session(from, user.id, EPOCH) {
                place.refund();
                forgotten = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(forgotten, "{ending:?}");
        assert_eq!(app.db.session_count(user.id).unwrap(), 0, "{ending:?}");
    }
}

/// The routes that check a password or a code for a session, with a body that is right or, for the
/// code, well-formed.
fn checks() -> [(&'static str, Value); 3] {
    [
        ("/api/v1/auth/step-up", json!({"password": PASSPHRASE})),
        (
            "/api/v1/account/password",
            json!({
                "current_password": PASSPHRASE,
                "new_password": "a brand new passphrase",
            }),
        ),
        ("/api/v1/account/totp/confirm", json!({"code": "000000"})),
    ]
}

/// Whether a session of the account gets another attempt; none is used up by asking.
fn has_attempt_left(app: &TestApp, user_id: i64) -> bool {
    let from = stuffcloud_core::client_ip::Bucket::of([203, 0, 113, 9].into());
    let throttles = app.state.accounts().throttles();
    throttles
        .reserve_in_session(from, user_id, EPOCH)
        .map(stuffcloud_app::throttle::Reservation::refund)
        .is_ok()
}

/// An account whose sessions have one attempt left before they have to wait, and a session of it.
async fn one_attempt_left(app: &TestApp) -> Browser {
    let user = account(app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    for n in 0..10 {
        let from = stuffcloud_core::client_ip::Bucket::of([198, 51, 100, n].into());
        app.state
            .accounts()
            .throttles()
            .reserve_in_session(from, user.id, EPOCH)
            .unwrap()
            .failed(EPOCH);
    }
    assert!(has_attempt_left(app, user.id));
    app.session_for(user.id)
}

/// #354: a client that hangs up while the session is looked up has guessed nothing. The one
/// connection of the app is held by a write that waits for the lock, so the look-up waits for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hang_up_during_the_look_up_costs_no_attempt() {
    for (path, body) in checks() {
        let app = TestApp::frozen(Policy::Production);
        let alice = one_attempt_left(&app).await;
        let user_id = alice.session.user.id;
        let before = app.state.accounts().throttles().sizes();
        let blocker = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
        blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
        let db = Arc::clone(&app.db);
        let holder = tokio::task::spawn_blocking(move || db.end_session(i64::MAX, EPOCH));
        wait_until_it_writes(&app, &holder).await;
        let router = router_for(&app, Authentication::Session(alice.session));
        let request = json_request(Method::POST, path, &[], &body);
        let running = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
        // Its address is counted from the moment it has its place.
        while app.state.accounts().throttles().sizes() == before {
            assert!(!running.is_finished(), "{path} did not wait");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(!has_attempt_left(&app, user_id), "{path}");
        assert!(!holder.is_finished(), "{path}: the look-up did not wait");
        running.abort();
        assert!(running.await.unwrap_err().is_cancelled(), "{path}");
        assert!(has_attempt_left(&app, user_id), "{path}");
        // Nothing is remembered for the address either.
        assert_eq!(app.state.accounts().throttles().sizes(), before, "{path}");
        blocker.execute_batch("ROLLBACK").unwrap();
        assert!(!holder.await.unwrap().unwrap(), "{path}");
    }
}

/// The other side: once the check has begun, hanging up is a failed attempt. The code of an
/// authenticator is checked in the write, and a step-up writes after its password check.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hang_up_after_the_check_has_begun_costs_an_attempt() {
    for (path, body) in checks() {
        // The password change gives its place back as soon as the password was right.
        let counts = path != "/api/v1/account/password";
        let app = TestApp::frozen(Policy::Production);
        let alice = one_attempt_left(&app).await;
        let user_id = alice.session.user.id;
        let blocker = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
        blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
        let router = router_for(&app, Authentication::Session(alice.session));
        let request = json_request(Method::POST, path, &[], &body);
        let running = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
        wait_until_it_writes(&app, &running).await;
        running.abort();
        assert!(running.await.unwrap_err().is_cancelled(), "{path}");
        assert_eq!(has_attempt_left(&app, user_id), !counts, "{path}");
        blocker.execute_batch("ROLLBACK").unwrap();
    }
}

/// A rotation keeps the row and the id of a token and changes its secret.
#[tokio::test]
async fn a_token_that_was_rotated_meanwhile_is_refused() {
    let scene = scene().await;
    let caller = token_caller(&scene);
    let route = writes()
        .into_iter()
        .find(|route| route.path == "/api/v1/admin/invitations" && route.method == Method::POST)
        .unwrap();
    scene
        .app
        .sql("UPDATE api_tokens SET token_hash = zeroblob(32) WHERE name = 'acting'");
    let before = scene.app.db.pending_invitations(EPOCH).unwrap().len();
    let (status, text) = send(&scene.app, &caller, &route, false).await;
    assert_eq!(status, 401, "{text}");
    assert!(text.contains(TOKEN_ENDED), "{text}");
    assert_eq!(
        scene.app.db.pending_invitations(EPOCH).unwrap().len(),
        before
    );
}
