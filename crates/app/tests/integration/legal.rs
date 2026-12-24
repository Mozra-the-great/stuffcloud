//! The settings group `legal` (A-12, ADR 0044) and what the privacy page says about the server: its
//! numbers and names come from `web/apps/web/src/legal/facts.json`, which is compared with the code here.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::auth::{CSRF_COOKIE, SESSION_COOKIE};
use stuffcloud_app::throttle::{
    ACCOUNT_RULE, CLIENT_RULE, EXPORT_RULE, FAREWELL_RULE, KNOWN_FOR_MS, KNOWN_PER_ACCOUNT, REGISTER_RULE, RESET_REQUEST_RULE,
    TOKEN_GUESS_RULE,
};
use stuffcloud_core::session::{HOUR_MS, MINUTE_MS, Role, Timeouts};

use crate::common::{Policy, TestApp, csrf_headers};

const PATH: &str = "/api/v1/settings/legal";

fn facts() -> Value {
    serde_json::from_str(include_str!(
        "../../../../web/apps/web/src/legal/facts.json"
    ))
    .unwrap()
}

fn filled() -> Value {
    json!({
        "imprint": "Example Operator\n1 Example Street",
        "abuse_email": "abuse@example.com",
        "privacy_additions_en": "The proxy keeps its log for 7 days.",
        "privacy_additions_de": "",
    })
}

#[tokio::test]
async fn anyone_reads_it_and_only_an_admin_writes_it() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("admin", Role::Admin);
    let moderator = app.login("moderator", Role::Moderator);
    app.get(PATH).await.assert_problem(404, "not-found");

    let anonymous = app
        .call(Method::PUT, PATH, &csrf_headers(), Some(&filled()))
        .await;
    assert_eq!(anonymous.status, 401, "{}", anonymous.text());
    for (method, sent) in [(Method::PUT, Some(&filled())), (Method::DELETE, None)] {
        app.call(method, PATH, &moderator.write_headers(), sent)
            .await
            .assert_problem(403, "forbidden");
    }
    let created = app
        .call(Method::PUT, PATH, &admin.write_headers(), Some(&filled()))
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let mut read = app.get(PATH).await.json();
    let _meta = read.as_object_mut().unwrap().remove("meta").unwrap();
    assert_eq!(read, filled());
    let reset = app
        .call(Method::DELETE, PATH, &admin.write_headers(), None)
        .await;
    assert_eq!(reset.status, 200, "{}", reset.text());
    assert_eq!(app.get(PATH).await.status, 404);
}

#[tokio::test]
async fn every_wrong_field_is_named_and_none_may_be_missing() {
    let app = TestApp::new(Policy::AllowAll);
    let refused = app
        .put_json(
            PATH,
            &json!({
                "imprint": "x".repeat(4001),
                "abuse_email": "nobody",
                "privacy_additions_en": " a",
                "privacy_additions_de": "a\u{202e}b",
            }),
            &[],
        )
        .await
        .problem(422, "validation-failed");
    let named: Vec<&str> = refused["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| error["pointer"].as_str().unwrap())
        .collect();
    assert_eq!(
        named,
        [
            "/imprint",
            "/abuse_email",
            "/privacy_additions_en",
            "/privacy_additions_de"
        ]
    );
    app.put_json(PATH, &json!({"imprint": "a"}), &[])
        .await
        .assert_problem(422, "validation-failed");
    assert_eq!(app.get(PATH).await.status, 404);
}

#[tokio::test]
async fn the_bootstrap_file_takes_the_group() {
    let parse = |document: Value| {
        stuffcloud_app::bootstrap::parse_file(
            json!({"version": 1, "settings": {"legal": document}})
                .to_string()
                .as_bytes(),
        )
    };
    let writes = parse(filled()).unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!((writes[0].0, writes[0].1), ("settings", "legal"));
    assert_eq!(
        serde_json::from_str::<Value>(&writes[0].2).unwrap(),
        filled()
    );
    assert!(parse(json!({"imprint": "a"})).is_err());
}

/// The privacy page names the cookies and periods of this file. A failure here means: change the file, and
/// read `web/apps/web/src/i18n/pages/legal.ts` again, because its sentences may be wrong now.
#[test]
fn the_facts_of_the_privacy_page_are_those_of_the_code() {
    let longest = [
        CLIENT_RULE,
        REGISTER_RULE,
        RESET_REQUEST_RULE,
        TOKEN_GUESS_RULE,
    ]
    .map(|rule| rule.window_ms)
    .into_iter()
    .max()
    .unwrap();
    let mut said = facts();
    let web_only = ["storage", "cachePrefix"];
    for name in web_only {
        assert!(said.as_object_mut().unwrap().remove(name).is_some());
    }
    let timeouts = Timeouts::default();
    assert_eq!(
        said,
        json!({
            "cookies": {"session": SESSION_COOKIE.name(), "csrf": CSRF_COOKIE.name()},
            "retention": {
                "audit_log_days": stuffcloud_core::audit::DEFAULT_RETENTION_DAYS,
                "session_idle_minutes": timeouts.idle_ms / MINUTE_MS,
                "session_max_minutes": timeouts.absolute_ms / MINUTE_MS,
            },
            "addressHours": longest / HOUR_MS,
            "nameHours": ACCOUNT_RULE.window_ms / HOUR_MS,
            "knownAddressDays": KNOWN_FOR_MS / (24 * HOUR_MS),
            "knownAddresses": KNOWN_PER_ACCOUNT,
            "loginStepMinutes": stuffcloud_core::second_factor::CHALLENGE_TTL_MS / MINUTE_MS,
            "wrongCodeHours": stuffcloud_core::second_factor::CAP_WINDOW_MS / HOUR_MS,
            "resetLinkMinutes": stuffcloud_app::accounts::RESET_TTL_MS / MINUTE_MS,
            "invitationDays": stuffcloud_core::account::MAX_INVITATION_HOURS / 24,
            "tokenPrefix": stuffcloud_core::api_token::VISIBLE_LEN,
            "cleanUpMinutes": stuffcloud_app::maintenance::PURGE_INTERVAL.as_secs() / 60,
            "copyRequestHours": EXPORT_RULE.window_ms / HOUR_MS,
            "deletedAddressHours": FAREWELL_RULE.window_ms / HOUR_MS,
            "lastMailMinutes": stuffcloud_core::mail::RETRY_DELAYS_SECS.iter().sum::<u64>().div_ceil(60),
            "changesKept": stuffcloud_core::sign_in_change::KEPT_PER_KIND,
        })
    );
}

/// Every table of the database is covered by the privacy page. A new table fails here: decide what the page
/// says about it (`web/apps/web/src/i18n/pages/legal.ts`), then add it.
#[test]
fn the_privacy_page_was_written_for_these_tables() {
    let app = TestApp::new(Policy::AllowAll);
    let db = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
    let mut statement = db
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .unwrap();
    let tables: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let covered = [
        "api_tokens",
        "audit_log",
        "credentials",
        // About the instance, not about a person.
        "instance_state",
        "invitations",
        // No login uses it yet (A-06); the test below notices when that changes.
        "oidc_identities",
        "passkeys",
        "password_resets",
        // A counter for the clean-up of the file.
        "plain_text_traces",
        "recovery_codes",
        // Settings of the instance.
        "resources",
        // About the versions of the database.
        "schema_migrations",
        "second_factor_challenges",
        "second_factor_failures",
        // The passwords the instance itself uses.
        "secrets",
        "sessions",
        "sign_in_changes",
        "users",
    ];
    assert_eq!(tables, covered);
}

/// The privacy page says nothing about a login through an OpenID provider, because there is none yet: the store
/// can do it, but the app never asks it to. When this fails, the page needs a part about it (what is stored, what the provider learns).
#[test]
fn no_route_or_command_stores_identities_of_a_provider() {
    let sources = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut read = 0;
    for entry in std::fs::read_dir(sources).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            read += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            for call in ["complete_provider_login", "link_identity"] {
                assert!(!text.contains(call), "{call} in {}", path.display());
            }
        }
    }
    assert!(read > 5, "only {read} files read");
}
