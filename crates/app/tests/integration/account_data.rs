//! Export and deletion of an account (A-11, ADR 0045), end to end:
//!
//! - the copy holds every value that `stuffcloud_db::TABLES` marks as shown, no secret, and nothing about
//!   others; it is whole however long the audit log is, and breaks off as a broken transfer;
//! - both ask for a session that just proved who it is, never a token; the copy has a limit per account;
//! - a deletion ends the session, sends one last mail and leaves nothing of the person: not in a table, not in
//!   the database files after the clean-up, not in the memory of the process for whoever takes the name next;
//! - the owner deletes the account that was confirmed, whoever's session the browser has by then (#453);
//! - an admin deletes with the rules of the accounts (own account, last admin, `If-Match`).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Method, Request};
use rusqlite::types::Value as Cell;
use serde_json::{Value, json};
use stuffcloud_app::config::{LogFormat, LogLevel};
use stuffcloud_app::maintenance::clean_file;
use stuffcloud_app::telemetry;
use stuffcloud_core::account::Login;
use stuffcloud_core::session::{HOUR_MS, MINUTE_MS, Role};
use stuffcloud_db::{Column, TABLES, Traces, User};
use tower::ServiceExt as _;
use tracing_subscriber::fmt::MakeWriter;

use crate::accounts::login;
use crate::common::{Browser, EPOCH, Policy, Reply, TestApp, bearer};
use crate::mail::{account, ask, configure, until};

const EXPORT: &str = "/api/v1/account/export";
const ACCOUNT: &str = "/api/v1/account";
const USERS: &str = "/api/v1/admin/users";
const PASSPHRASE: &str = "an old passphrase";

async fn person(app: &TestApp, name: &str, role: Role) -> User {
    account(app, name, Some(&format!("{name}@example.org")), role).await
}

async fn export(app: &TestApp, browser: &Browser) -> Reply {
    app.call(Method::POST, EXPORT, &browser.write_headers(), None)
        .await
}

async fn delete(app: &TestApp, browser: &Browser, path: &str) -> Reply {
    app.call(Method::DELETE, path, &browser.write_headers(), None)
        .await
}

/// The headers of a write that names the version it is about.
fn based_on(browser: &Browser, tag: &str) -> Vec<(String, String)> {
    let mut headers = browser.write_headers();
    headers.push(("if-match".to_owned(), tag.to_owned()));
    headers
}

/// What the owner is told before the deletion, and the tag of the account.
async fn ask_own(app: &TestApp, browser: &Browser) -> (Value, String) {
    let dry = delete(app, browser, "/api/v1/account?dry_run=true").await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(dry.set_cookies(), Vec::<String>::new());
    let tag = dry.header("etag").unwrap().to_owned();
    let told = dry.json();
    assert_eq!(told["etag"], tag);
    (told, tag)
}

/// Asks what would go, as the page does, and deletes that account.
async fn delete_own(app: &TestApp, browser: &Browser) -> Reply {
    let (_told, tag) = ask_own(app, browser).await;
    app.call(Method::DELETE, ACCOUNT, &based_on(browser, &tag), None)
        .await
}

/// The number of the account `name`, as SQL.
fn id_of(name: &str) -> String {
    format!("(SELECT id FROM users WHERE login = '{name}')")
}

/// A row for the account `name` in every table that can have one; `n` makes its values its own.
fn fill(app: &TestApp, name: &str, n: i64) {
    let id = id_of(name);
    // A few minutes ago: what begins ahead of the clock is over (#43).
    let at = |offset: i64| EPOCH - 500_000 + n * 100_000 + offset * 1000;
    let live = |offset: i64| at(offset) + 24 * HOUR_MS;
    let mut sql = String::new();
    write!(
        sql,
        "UPDATE users SET updated_at = {}, admin_until = {}, provider_seen_at = {} WHERE id = {id};
         UPDATE credentials SET created_at = {}, last_used_at = {} WHERE user_id = {id};
         INSERT INTO credentials (user_id, kind, data, created_at, last_used_at, confirmed_at,
                                  failed_attempts, last_failed_at)
         VALUES ({id}, 'totp', '{name}-totp', {}, {}, {}, 2, {});
         INSERT INTO oidc_identities (user_id, issuer, subject, created_at, last_login_at)
         VALUES ({id}, 'https://login.example.com', '{name}-subject', {}, {});
         INSERT INTO recovery_codes (user_id, code_hash, created_at, salt)
         VALUES ({id}, randomblob(32), {}, randomblob(16));
         INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at, stepped_up_at)
         VALUES (randomblob(32), randomblob(32), {id}, {}, {}, {});",
        at(1),
        at(2),
        at(14),
        at(3),
        at(4),
        at(5),
        at(6),
        at(5),
        at(7),
        at(8),
        at(9),
        at(10),
        at(11),
        at(12),
        at(13),
    )
    .unwrap();
    write!(
        sql,
        "INSERT INTO password_resets (token_hash, user_id, created_at, expires_at)
         VALUES (randomblob(32), {id}, {}, {});
         INSERT INTO invitations (token_hash, email, created_by, created_at, expires_at)
         VALUES (randomblob(32), 'guest-of-{name}@example.net', {id}, {}, {});
         INSERT INTO api_tokens (user_id, name, token_hash, prefix, scopes, expires_at, created_at,
                                 updated_at, last_used_at)
         VALUES ({id}, '{name}-laptop', randomblob(32), 'sct_0000000{n}', 'account:read', {}, {}, {}, {});
         INSERT INTO passkeys (user_id, public_id, credential_id, public_key, user_handle, rp_id, name,
                               sign_count, backup_eligible, backed_up, transports, created_at, updated_at,
                               last_used_at)
         VALUES ({id}, '{n:032x}', randomblob(32), randomblob(64), randomblob(64), 'app.example.com',
                 '{name}-phone', 7, 1, 1, 'internal', {}, {}, {});
         INSERT INTO sign_in_changes (user_id, kind, at, mail) VALUES ({id}, 'passkey_added', {}, 0);",
        at(14),
        live(15),
        at(16),
        live(17),
        live(18),
        at(19),
        at(20),
        at(21),
        at(22),
        at(23),
        at(24),
        at(25),
    )
    .unwrap();
    write!(
        sql,
        "INSERT OR IGNORE INTO zones (id, dns_name, enabled, hosting_roles, accounts_only, anonymous_hosting,
                                      public_sites, interstitial, managed, created_at, updated_at)
         VALUES (1, 'sites.example.org', 1, 'user', 1, 0, 1, 1, 0, 1, 1);
         INSERT INTO zone_hosters (zone_id, user_id) VALUES (1, {id});
         INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at,
                            first_published_at, name_held_until, state, expires_at, grace_from, bytes, files, folders)
         VALUES (1, '{name}-site', 0, {id}, 'public', {}, {}, {}, {}, 'expired', {}, 1, 4712, 4713, 4714);
         INSERT INTO site_drafts (site_id, draft, state, bytes, files, folders, created_at, updated_at)
         SELECT id, printf('%032x', id), 'draft', 4715, 4716, 4717, {}, {} FROM sites WHERE owner_id = {id};
         INSERT INTO site_texts (site_id, record, renderer)
         SELECT id, json_object('title', '{name}-title', 'etag', 'x',
                                'files', json_array(json_object('name', '{name}-file', 'language', '{name}-language'))), 1
         FROM sites WHERE owner_id = {id};
         INSERT INTO site_edit_links (site_id, token_hash, created_at)
         SELECT id, randomblob(32), {} FROM sites WHERE owner_id = {id};
         INSERT INTO hosting_periods (site_id, cause, used_ms, lost_at, lost_from) SELECT id, 'role', 4723, {}, 4724 FROM sites WHERE owner_id = {id};
         INSERT INTO site_removals (site_base, name, owner_id, requested_at)
         VALUES ('sites.example.org', 'removed-{n}', {id}, {EPOCH});
         INSERT INTO site_name_holds (site_base, name, owner_id, held_until)
         VALUES ('sites.example.org', 'held-{n}', {id}, {});",
        at(26),
        at(27),
        at(30),
        // Over, so that the deletion of the account leaves only the name below.
        EPOCH - n * 1000,
        at(31),
        at(32),
        at(33),
        at(34),
        at(35),
        live(28),
    )
    .unwrap();
    app.sql(&sql);
    fill_admin_side(app, &id, at(29), at(36));
    fill_moderation(app, name, &id, [at(37), at(38), at(39)]);
}

/// A site of the account that was reported and blocked.
fn fill_moderation(app: &TestApp, name: &str, id: &str, [blocked, reported, appealed]: [i64; 3]) {
    app.sql(&format!(
        "INSERT INTO report_cases (site_id, owner_id, address, opened_at, last_at)
         SELECT id, {id}, name || '.sites.example.org', {reported}, {reported} FROM sites WHERE owner_id = {id};
         INSERT INTO site_reports (case_id, file_id, reason, note, reported_at)
         SELECT id, randomblob(16), 'other', '{name}-accusation', {reported} FROM report_cases WHERE owner_id = {id};
         INSERT INTO judged_sites (site_id, case_id, site_base, name, is_text, reason, digests)
         SELECT site_id, id, 'sites.example.org', '{name}-judged', 0, '{name}-accusation', '{name}-hashes' FROM report_cases WHERE owner_id = {id};
         INSERT INTO site_blocks (site_id, blocked_at, note, message, appeal_note, appeal, appealed_at)
         SELECT id, {blocked}, '{name}-accusation', '{name}-message', '{name}-accusation', '{name}-appeal', {appealed} FROM sites WHERE owner_id = {id};",
    ));
}

/// A key of its site. No site of an account has one, and if it had, nothing of it would be shown.
fn fill_site_key(app: &TestApp, id: &str) {
    app.sql(&format!(
        "INSERT INTO site_keys (site_id, token_hash, created_at)
         SELECT id, randomblob(32), {EPOCH} FROM sites WHERE owner_id = {id};"
    ));
}

/// What an admin set for the account, and the time it had for a second factor; and the key of its site.
fn fill_admin_side(app: &TestApp, id: &str, limits_at: i64, over_at: i64) {
    fill_site_key(app, id);
    app.sql(&format!(
        "INSERT INTO account_limits (user_id, sites, storage_megabytes, site_megabytes, site_files, site_folders, updated_at)
         VALUES ({id}, 4711, 4718, 4719, 4720, 4721, {limits_at});
         INSERT INTO factor_times (user_id, length_ms, used_ms, running_from, over_at)
         VALUES ({id}, 4731, 4730, 4729, {over_at})"
    ));
}

fn connection(app: &TestApp) -> rusqlite::Connection {
    rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap()
}

fn cells(app: &TestApp, table: &str, column: &str, condition: &str, id: i64) -> Vec<Cell> {
    connection(app)
        .prepare(&format!("SELECT {column} FROM {table} WHERE {condition}"))
        .unwrap()
        .query_map([id], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn rfc3339(millis: i64) -> String {
    stuffcloud_app::resource::rfc3339(millis).unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").unwrap();
        text
    })
}

/// Looks for the values of the account in the text of its copy: each shown one has to be there, no secret may.
/// Returns the columns a value was looked for of.
fn found_in_copy(app: &TestApp, id: i64, text: &str) -> BTreeSet<String> {
    let mut looked_for = BTreeSet::new();
    for table in TABLES {
        // What somebody else made for the account, or the account for somebody else, is not its own.
        let own = match table.name {
            "invitations" => "created_by = ?1",
            "password_resets" => "user_id = ?1",
            "audit_log" => {
                "actor = 'user:' || ?1 OR actor LIKE 'user:' || ?1 || '/%' OR (kind = 'user' AND key = ?1 || '')"
            }
            _ => match table.rows {
                Some(rows) => rows,
                None => continue,
            },
        };
        for (column, shown) in table.columns {
            let values = cells(app, table.name, column, own, id);
            let place = format!("{}.{column}", table.name);
            assert!(
                !values.is_empty() || table.name.starts_with("second_factor"),
                "{place}"
            );
            for value in values {
                match (shown, value) {
                    // All of it but the entity tag, which is only for writes.
                    (Column::Shown, Cell::Text(value)) if place == "site_texts.record" => {
                        let record: Value = serde_json::from_str(&value).unwrap();
                        let file = &record["files"][0];
                        for part in [&record["title"], &file["name"], &file["language"]] {
                            assert!(text.contains(&part.to_string()), "{place}: {part}");
                        }
                        let _new = looked_for.insert(place.clone());
                    }
                    // Who did it is said in words, and a count or a mark is checked below.
                    (Column::Shown, Cell::Integer(at)) if at > EPOCH / 2 => {
                        assert!(text.contains(&rfc3339(at)), "{place}");
                        let _new = looked_for.insert(place.clone());
                    }
                    (Column::Shown, Cell::Text(value)) if *column != "actor" => {
                        assert!(text.contains(&value), "{place}");
                        let _new = looked_for.insert(place.clone());
                    }
                    (Column::Secret, Cell::Blob(value)) => {
                        assert!(!text.contains(&hex(&value)), "{place} is in the copy");
                    }
                    (Column::Secret, Cell::Text(value)) => {
                        assert!(!text.contains(&value), "{place} is in the copy");
                    }
                    (_, _) => {}
                }
            }
        }
    }
    looked_for
}

/// The columns whose values in the copy are compared one by one: numbers, which a search of the text would find anywhere.
const CHECKED_BY_HAND: [&str; 22] = [
    "account_limits.sites",
    "account_limits.storage_megabytes",
    "account_limits.site_megabytes",
    "account_limits.site_files",
    "account_limits.site_folders",
    "audit_log.actor",
    "credentials.failed_attempts",
    "passkeys.backed_up",
    "site_drafts.bytes",
    "site_drafts.files",
    "site_drafts.folders",
    "site_texts.read_at",
    "site_texts.read_presumed",
    "site_texts.read_unknown",
    "sites.zone_id",
    "sites.chosen",
    "sites.bytes",
    "sites.files",
    "sites.folders",
    "users.disabled_at",
    "users.provider_only_since",
    "zone_hosters.zone_id",
];

/// Each limit that an admin set for the account alone.
fn has_limits(document: &Value) {
    for (field, number) in [
        ("sites", 4711),
        ("storage_megabytes", 4718),
        ("site_megabytes", 4719),
        ("site_files", 4720),
        ("site_folders", 4721),
    ] {
        assert_eq!(document["limits"][field], number, "{field}");
    }
}

#[tokio::test]
async fn the_copy_holds_all_that_is_stored_and_no_secret() {
    let app = TestApp::new(Policy::Production);
    let alice = person(&app, "alice", Role::User).await;
    let bob = person(&app, "bob", Role::Admin).await;
    let browser = app.session_for(alice.id);
    let admin = app.session_for(bob.id);
    // Something another account did to it.
    let put = app
        .call(
            Method::PUT,
            &format!("{USERS}/alice"),
            &admin.write_headers(),
            Some(&json!({"role": "moderator", "state": "active"})),
        )
        .await;
    assert_eq!(put.status, 200, "{}", put.text());
    let browser = if app.db.session_count(alice.id).unwrap() == 0 {
        app.session_for(alice.id)
    } else {
        browser
    };
    fill(&app, "alice", 1);
    fill(&app, "bob", 2);
    let reply = export(&app, &browser).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(
        reply.header("content-disposition"),
        Some("attachment; filename=\"stuffcloud-account.json\"")
    );
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    let (document, text) = (reply.json(), reply.text());

    let looked_for = found_in_copy(&app, alice.id, &text);
    let unchecked: Vec<String> = TABLES
        .iter()
        .flat_map(|table| {
            table
                .columns
                .iter()
                .filter(|(_, shown)| *shown == Column::Shown)
                .map(|(column, _)| format!("{}.{column}", table.name))
        })
        .filter(|place| !looked_for.contains(place))
        .collect();
    assert_eq!(unchecked, CHECKED_BY_HAND);
    assert_eq!(document["second_factor"]["failed_attempts"], 2);
    assert_eq!(document["passkeys"][0]["synced"], true);
    assert!(document["profile"]["disabled_at"].is_null());
    // Of an account that is restricted: `provider_only`.
    assert!(document["profile"]["provider_only_since"].is_null());
    assert_eq!(
        document["sites"][0]["address"],
        "alice-site.sites.example.org"
    );
    assert_eq!(document["sites"][0]["zone"], "sites.example.org");
    assert_eq!(document["sites"][0]["chosen_name"], false);
    assert_eq!(
        document["sites"][0]["usage"],
        json!({"bytes": 4712, "files": 4713, "folders": 4714})
    );
    assert_eq!(
        document["sites"][0]["draft"]["usage"],
        json!({"bytes": 4715, "files": 4716, "folders": 4717})
    );
    assert_eq!(
        document["sites"][0]["hosting_lost"],
        json!({
            "reason": "role",
            "since": rfc3339(EPOCH - 365_000),
            "until": rfc3339(EPOCH - 365_000 + 604_800_000 - 4723),
            "over": false,
        })
    );
    // Of one that was read: `texts_once`.
    let shared = &document["sites"][0]["text"];
    assert_eq!(
        (&shared["once"], &shared["read_at"], &shared["read_state"]),
        (&json!(false), &Value::Null, &Value::Null)
    );
    assert_eq!(
        document["held_site_names"][0]["address"],
        "held-1.sites.example.org"
    );
    assert_eq!(document["hosting_zones"], json!(["sites.example.org"]));
    has_limits(&document);
    let events = document["audit_log"].as_array().unwrap();
    assert_eq!(events[0]["action"], "user.exported");
    assert_eq!(events[0]["by"], "account");
    let changed = events
        .iter()
        .find(|event| event["action"] == "user.role_changed")
        .unwrap();
    assert_eq!(changed["by"], "somebody_else");
    assert_eq!(changed["before"], "user");
    assert_eq!(changed["after"], "moderator");
    // That others reported the site is for the moderators.
    assert!(!text.contains("alice-accusation") && !text.contains("report"));
    // Nothing about the others: not the guest, not the admin.
    for other in ["guest-of", "bob", "sct_00000002"] {
        assert!(!text.contains(other), "{other}");
    }
}

/// The audit rows are the part without a bound: more of them than one page looks at, most of them of others.
#[tokio::test]
async fn a_long_audit_log_is_copied_whole() {
    let app = TestApp::new(Policy::Production);
    let alice = person(&app, "alice", Role::User).await;
    let browser = app.session_for(alice.id);
    app.sql(&format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 45000)
         INSERT INTO audit_log (at, actor, action, kind, key, category)
         SELECT {EPOCH} + i, CASE WHEN i % 5 = 0 OR i > 44000 THEN 'user:' || {id} ELSE 'user:999' END,
                'row.' || i, 'session', i, 'security' FROM n;",
        id = id_of("alice")
    ));
    let reply = export(&app, &browser).await;
    assert_eq!(reply.status, 200);
    let document = reply.json();
    let copied: Vec<u32> = document["audit_log"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| event["action"].as_str()?.strip_prefix("row.")?.parse().ok())
        .collect();
    let expected: Vec<u32> = (1..=45_000)
        .rev()
        .filter(|i| i % 5 == 0 || *i > 44_000)
        .collect();
    assert_eq!(copied.len(), expected.len());
    assert!(copied == expected, "another order or other rows");
}

/// The status is out before the audit rows are read, so a failure there must break the transfer: a document
/// that looks whole and is not would be worse than none.
#[tokio::test]
async fn a_copy_that_fails_on_the_way_does_not_look_whole() {
    let app = TestApp::new(Policy::Production);
    let alice = person(&app, "alice", Role::User).await;
    let browser = app.session_for(alice.id);
    // A time that no calendar has.
    app.sql(&format!(
        "INSERT INTO audit_log (at, actor, action, kind, key, category)
         VALUES ({}, 'user:' || {}, 'session.created', 'session', '1', 'security');",
        i64::MAX,
        id_of("alice")
    ));
    let mut request = Request::builder().method(Method::POST).uri(EXPORT);
    for (name, value) in browser.write_headers() {
        request = request.header(name, value);
    }
    let reply = app
        .router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(reply.status(), 200);
    assert!(
        axum::body::to_bytes(reply.into_body(), usize::MAX)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn both_need_a_session_that_just_proved_who_it_is() {
    let app = TestApp::new(Policy::Production);
    let alice = person(&app, "alice", Role::User).await;
    let old = app.session_created_at(alice.id, EPOCH - 9 * MINUTE_MS);
    let token = app.token_for(alice.id, "all", &["account:write"], None);
    for (method, path) in [(Method::POST, EXPORT), (Method::DELETE, ACCOUNT)] {
        app.call(method.clone(), path, &old.write_headers(), None)
            .await
            .assert_problem(403, "step-up-required");
        app.call(method.clone(), path, &[bearer(&token)], None)
            .await
            .assert_problem(403, "forbidden");
        app.call(method, path, &old.read_headers(), None)
            .await
            .assert_problem(403, "csrf-rejected");
    }
    assert_eq!(app.db.user(alice.id).unwrap(), Some(alice));
    assert!(!app.audit_actions().contains(&"user.exported".to_owned()));
}

/// A copy hands out the data whatever the query says, so its audit row is always written.
#[tokio::test]
async fn no_dry_run_takes_a_copy_without_a_trace() {
    let app = TestApp::new(Policy::Production);
    let alice = person(&app, "alice", Role::User).await;
    let browser = app.session_for(alice.id);
    let headers = browser.write_headers();
    let path = format!("{EXPORT}?dry_run=true");
    let reply = app.call(Method::POST, &path, &headers, None).await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["profile"]["login"], "alice");
    assert!(app.audit_actions().contains(&"user.exported".to_owned()));
}

#[tokio::test]
async fn an_account_gets_six_copies_and_then_waits() {
    let app = TestApp::frozen(Policy::Production);
    let alice = person(&app, "alice", Role::User).await;
    let bob = person(&app, "bob", Role::User).await;
    let (browser, other) = (app.session_for(alice.id), app.session_for(bob.id));
    for _ in 0..6 {
        assert_eq!(export(&app, &browser).await.status, 200);
    }
    let refused = export(&app, &browser).await;
    refused.assert_problem(429, "too-many-requests");
    assert_eq!(refused.header("retry-after"), Some("60"));
    assert_eq!(export(&app, &other).await.status, 200);
    app.clock.advance(60_000);
    assert_eq!(export(&app, &browser).await.status, 200);
}

/// The acceptance test of A-11: after the deletion through the API and the next clean-up, no value of the person
/// is in any table or in the database files.
#[tokio::test]
async fn a_deleted_account_leaves_nothing() {
    let app = TestApp::new(Policy::Production).hosting_on();
    let _admin = person(&app, "root", Role::Admin).await;
    let alice = person(&app, "zora-quill", Role::User).await;
    let browser = app.session_for(alice.id);
    assert_eq!(login(&app, "zora-quill", PASSPHRASE).await.status, 200);
    fill(&app, "zora-quill", 3);
    assert!(files_hold(&app, "zora-quill"));

    let (mut foretold, tag) = ask_own(&app, &browser).await;
    assert_eq!(app.db.user(alice.id).unwrap(), Some(alice.clone()));

    let gone = app
        .call(Method::DELETE, ACCOUNT, &based_on(&browser, &tag), None)
        .await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    assert_eq!(gone.header("etag"), None);
    let told = gone.json();
    foretold["dry_run"] = json!(false);
    let _tag = foretold.as_object_mut().unwrap().remove("etag");
    assert_eq!(foretold, told);
    assert_eq!(told["login"], "zora-quill");
    assert_eq!(told["deleted"]["email"], "zora-quill@example.org");
    assert_eq!(told["deleted"]["password"], true);
    assert_eq!(told["deleted"]["authenticator_app"], true);
    assert_eq!(told["deleted"]["recovery_codes"], 1);
    assert_eq!(told["deleted"]["passkeys"], 1);
    assert_eq!(told["deleted"]["identities"], 1);
    assert_eq!(told["deleted"]["tokens"], 1);
    assert_eq!(told["deleted"]["invitations"], 1);
    assert_eq!(told["deleted"]["reset_links"], 1);
    assert_eq!(told["deleted"]["sign_in_changes"], 1);
    assert_eq!(told["deleted"]["sites"], 1);
    assert_eq!(told["deleted"]["held_names"], 2);
    assert_eq!(
        told["affected_tokens"][0]["meta"]["name"],
        "zora-quill-laptop"
    );
    assert!(told.get("service_accounts_to_check").is_none());
    // Both cookies go, and the session is over.
    let cookies = gone.set_cookies();
    assert_eq!(cookies.len(), 2, "{cookies:?}");
    assert!(cookies.iter().all(|cookie| cookie.contains("Max-Age=0")));
    app.call(Method::GET, ACCOUNT, &browser.read_headers(), None)
        .await
        .assert_problem(401, "unauthenticated");
    login(&app, "zora-quill", PASSPHRASE)
        .await
        .assert_problem(401, "invalid-credentials");

    // The name of the site stays until its files are gone.
    for removal in app.db.site_removals(0, 9).unwrap() {
        assert!(app.db.removal_done(removal.id).unwrap());
    }
    // It was blocked, so it is held for nobody after that.
    assert!(files_hold(&app, "zora-quill"));
    assert_eq!(app.db.purge_ended_name_holds(i64::MAX).unwrap(), 2);
    assert_eq!(clean_file(&app.state).await, Some(Traces::Gone));
    assert!(!files_hold(&app, "zora-quill"));
    for table in TABLES {
        let Some(rows) = table.rows else { continue };
        assert_eq!(
            cells(&app, table.name, "1", rows, alice.id),
            [],
            "{}",
            table.name
        );
    }
}

/// #453: the browser had the session of alice when she was asked, and has the one of bob when the answer is sent. The
/// path names nobody, so the tag has to.
#[tokio::test]
async fn a_deletion_hits_only_the_account_that_was_confirmed() {
    let app = TestApp::new(Policy::Production);
    let _admin = person(&app, "root", Role::Admin).await;
    let alice = person(&app, "alice", Role::User).await;
    let bob = person(&app, "bob", Role::User).await;
    let (first, second) = (app.session_for(alice.id), app.session_for(bob.id));
    let (_told, tag) = ask_own(&app, &first).await;
    let (_told, tag_of_bob) = ask_own(&app, &second).await;
    assert_ne!(tag, tag_of_bob);

    let audited = app.audit_actions().len();
    let detail =
        "send the etag of the dry run (?dry_run=true) as If-Match: it says which account you mean";
    let without = delete(&app, &second, ACCOUNT).await;
    assert_eq!(
        without.problem(428, "precondition-required")["detail"],
        detail
    );
    assert_eq!(without.set_cookies(), Vec::<String>::new());
    let mut only_new = second.write_headers();
    only_new.push(("if-none-match".to_owned(), "\"x\"".to_owned()));
    for headers in [based_on(&second, "*"), only_new] {
        app.call(Method::DELETE, ACCOUNT, &headers, None)
            .await
            .assert_problem(428, "precondition-required");
    }
    for (wrong, status, slug) in [
        (tag.clone(), 412, "precondition-failed"),
        (format!("W/{tag_of_bob}"), 412, "precondition-failed"),
        ("bob".to_owned(), 400, "bad-request"),
    ] {
        let headers = based_on(&second, &wrong);
        for path in [ACCOUNT, "/api/v1/account?dry_run=true"] {
            let refused = app.call(Method::DELETE, path, &headers, None).await;
            refused.assert_problem(status, slug);
            assert_eq!(refused.set_cookies(), Vec::<String>::new());
        }
    }
    // Nobody was deleted, and both are still signed in.
    assert_eq!(app.audit_actions().len(), audited);
    for (user, browser) in [(&alice, &first), (&bob, &second)] {
        assert_eq!(app.db.user(user.id).unwrap().as_ref(), Some(user));
        let read = app
            .call(Method::GET, ACCOUNT, &browser.read_headers(), None)
            .await;
        assert_eq!(read.status, 200);
    }

    let gone = app
        .call(
            Method::DELETE,
            ACCOUNT,
            &based_on(&second, &tag_of_bob),
            None,
        )
        .await;
    assert_eq!(gone.json()["login"], "bob");
    // The name is taken again: what was confirmed for the old account says nothing about the new one.
    let newcomer = person(&app, "bob", Role::User).await;
    let headers = based_on(&app.session_for(newcomer.id), &tag_of_bob);
    app.call(Method::DELETE, ACCOUNT, &headers, None)
        .await
        .assert_problem(412, "precondition-failed");
    assert_eq!(app.db.user(newcomer.id).unwrap(), Some(newcomer));
}

/// The tag names the account and not what goes with it, which changes by itself; another role does change it, because
/// then others are concerned too (ADR 0045).
#[tokio::test]
async fn what_goes_may_change_after_the_question_but_not_the_role() {
    let app = TestApp::new(Policy::Production).hosting_on();
    let _admin = person(&app, "root", Role::Admin).await;
    let alice = person(&app, "alice", Role::User).await;
    let browser = app.session_for(alice.id);
    let (_told, tag) = ask_own(&app, &browser).await;
    let _another = app.session_for(alice.id);
    fill(&app, "alice", 1);
    assert_eq!(ask_own(&app, &browser).await.1, tag);
    app.sql("UPDATE users SET role = 'admin' WHERE login = 'alice'");
    app.call(Method::DELETE, ACCOUNT, &based_on(&browser, &tag), None)
        .await
        .assert_problem(412, "precondition-failed");
    assert_eq!(delete_own(&app, &browser).await.status, 200);
}

/// Whether the text is in the database file or its write-ahead log.
fn files_hold(app: &TestApp, text: &str) -> bool {
    ["test.sqlite3", "test.sqlite3-wal"].iter().any(|name| {
        std::fs::read(app.dir.path().join(name))
            .unwrap_or_default()
            .windows(text.len())
            .any(|window| window == text.as_bytes())
    })
}

#[tokio::test]
async fn one_last_mail_says_that_it_is_done() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = person(&app, "root", Role::Admin).await;
    let admin = app.session_for(admin.id);
    configure(&app, &admin).await;
    let alice = person(&app, "alice", Role::User).await;
    let browser = app.session_for(alice.id);
    assert_eq!(delete_own(&app, &browser).await.status, 200);
    until(|| app.mail.sent().len() == 1).await;
    let mail = app.mail.sent().remove(0);
    assert_eq!(mail.to.as_str(), "alice@example.org");
    assert_eq!(
        mail.subject,
        "stuffcloud: your account was deleted / stuffcloud: dein Konto wurde gel\u{f6}scht"
    );
    assert!(mail.text.contains("the account \"alice\" on"));
    assert!(!mail.text.contains("Service accounts"));
    // Nothing in it acts, and nobody else is told by the reset page.
    assert!(!mail.text.contains("token="));
    assert_eq!(ask(&app, "alice").await.status, 202);

    // Whoever makes and deletes accounts with an address that is not theirs fills no mailbox with it: three a
    // day, also when an admin deletes.
    for round in 0..4 {
        let _again = person(&app, "alice", Role::User).await;
        let gone = delete(&app, &admin, &format!("{USERS}/alice")).await;
        assert_eq!(gone.status, 200, "{round}: {}", gone.text());
    }
    // One more to another address goes out after them.
    let _bob = person(&app, "bob", Role::User).await;
    assert_eq!(
        delete(&app, &admin, &format!("{USERS}/bob")).await.status,
        200
    );
    until(|| {
        app.mail
            .sent()
            .iter()
            .any(|mail| mail.to.as_str() == "bob@example.org")
    })
    .await;
    let to_alice = app
        .mail
        .sent()
        .iter()
        // The reset link asked for above can find the account that took the name.
        .filter(|mail| mail.to.as_str() == "alice@example.org" && mail.subject.contains("deleted"))
        .count();
    assert_eq!(to_alice, 3);
}

/// #445: whoever got into the session of an admin made a token for a service account and deleted the admin before the
/// mail about the token went out. The last mail spoke of "everything", and only the intruder saw what stays.
#[tokio::test]
async fn the_last_mail_says_that_service_accounts_stay() {
    let app = TestApp::with_mail(Policy::Production);
    let root = person(&app, "root", Role::Admin).await;
    let admin = app.session_for(root.id);
    configure(&app, &admin).await;
    for (n, by_admin) in [(1, false), (2, true)] {
        let name = format!("alice{n}");
        let alice = person(&app, &name, Role::Admin).await;
        let browser = app.session_for(alice.id);
        let put = async |path: &str, body: Value| {
            let reply = app
                .call(Method::PUT, path, &browser.write_headers(), Some(&body))
                .await;
            assert!(reply.status.is_success(), "{}", reply.text());
        };
        // Its role and its token are those of anybody, so it is not one of the accounts to check.
        let service = format!("robot{n}");
        put(
            &format!("/api/v1/admin/service-accounts/{service}"),
            json!({"role": "user"}),
        )
        .await;
        put(
            &format!("{USERS}/{service}/tokens/ci"),
            json!({"scopes": ["sites:write"], "expires_at": null}),
        )
        .await;
        let gone = if by_admin {
            delete(&app, &admin, &format!("{USERS}/{name}")).await
        } else {
            delete_own(&app, &browser).await
        };
        assert_eq!(gone.status, 200, "{}", gone.text());
        assert!(gone.json().get("service_accounts_to_check").is_none());
        // The mail about the token may have gone out before (#487).
        let last = || {
            let mut mails = app.mail.sent();
            mails.retain(|mail| mail.subject.contains("your account was deleted"));
            mails
        };
        until(|| last().len() == n).await;
        let mail = last().remove(n - 1);
        assert_eq!(mail.to.as_str(), format!("{name}@example.org"));
        for part in [
            "Service accounts and their API tokens are not part of it and stay",
            "Ein Admin dieser Instanz sollte sie sich ansehen.",
        ] {
            assert!(mail.text.contains(part), "{}", mail.text);
        }
        assert!(!mail.text.contains("robot"), "{}", mail.text);
    }
}

#[tokio::test]
async fn an_admin_deletes_with_the_rules_of_the_accounts() {
    let app = TestApp::new(Policy::Production);
    let root = person(&app, "root", Role::Admin).await;
    let admin = app.session_for(root.id);
    let alice = person(&app, "alice", Role::Admin).await;
    let _robot = app.service_token("robot", Role::Admin, &["admin:users:read"]);
    for (path, status, slug) in [
        ("root", 409, "own-account"),
        ("robot", 404, "not-found"),
        ("nobody", 404, "not-found"),
        ("NOT%20A%20LOGIN", 404, "not-found"),
        ("alice?dry_run=perhaps", 400, "bad-request"),
    ] {
        delete(&app, &admin, &format!("{USERS}/{path}"))
            .await
            .assert_problem(status, slug);
    }
    let path = format!("{USERS}/alice");
    let read = app
        .call(Method::GET, &path, &admin.read_headers(), None)
        .await;
    let etag = read.header("etag").unwrap().to_owned();
    let with_tag = |tag: &str| based_on(&admin, tag);
    app.call(Method::DELETE, &path, &with_tag("\"other\""), None)
        .await
        .assert_problem(412, "precondition-failed");
    assert_eq!(app.db.user(alice.id).unwrap(), Some(alice.clone()));
    let gone = app
        .call(Method::DELETE, &path, &with_tag(&etag), None)
        .await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    assert_eq!(gone.json()["service_accounts_to_check"], json!(["robot"]));
    assert_eq!(gone.set_cookies(), Vec::<String>::new());
    // The name is free, and what was read of the old account does not fit the new one.
    let newcomer = person(&app, "alice", Role::Admin).await;
    assert_ne!(newcomer.id, alice.id);
    app.call(Method::DELETE, &path, &with_tag(&etag), None)
        .await
        .assert_problem(412, "precondition-failed");
    assert_eq!(delete(&app, &admin, &path).await.status, 200);

    // The last admin stays, whoever asks, and the refusal is in the audit log.
    let own = app.db.person(&Login::parse("root").unwrap()).unwrap();
    let own = based_on(&admin, &format!("\"{}\"", own.unwrap().etag()));
    let refused = app.call(Method::DELETE, ACCOUNT, &own, None).await;
    let problem = refused.problem(409, "last-admin");
    assert_eq!(
        problem["detail"],
        "\"root\" is the only active admin with a password; make another person an admin first"
    );
    assert_eq!(refused.set_cookies(), Vec::<String>::new());
    assert_eq!(app.db.user(root.id).unwrap(), Some(root));
    let denied: Vec<String> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "access.denied")
        .map(|entry| entry.key)
        .collect();
    assert_eq!(denied, ["write:own_account", "write:last_admin"]);
}

/// A person who takes a free name gets nothing the process remembered of the one before: the address that
/// was known for the old account is a stranger's for the new one.
#[tokio::test]
async fn a_newcomer_with_the_name_starts_from_nothing() {
    let app = TestApp::frozen(Policy::Production);
    let _root = person(&app, "root", Role::Admin).await;
    let alice = person(&app, "alice", Role::User).await;
    assert_eq!(login(&app, "alice", PASSPHRASE).await.status, 200);
    let browser = app.session_for(alice.id);
    let _copy = export(&app, &browser).await;
    assert!(app.state.accounts().throttles().sizes()[3] > 0);
    assert_eq!(delete_own(&app, &browser).await.status, 200);
    assert_eq!(app.state.accounts().throttles().sizes()[3], 0);
    let newcomer = person(&app, "alice", Role::User).await;
    let copy = export(&app, &app.session_for(newcomer.id)).await.json();
    let events: Vec<&Value> = copy["audit_log"].as_array().unwrap().iter().collect();
    assert!(
        events.iter().all(|event| event["action"] != "user.deleted"
            && event["action"] != "session.ended_by_deletion"),
        "{events:?}"
    );
}

/// #438: nobody confirmed the address, so whoever signed up with it must not learn that somebody was invited
/// there. An admin sees it, and the invitation goes in any case.
#[tokio::test]
async fn an_owner_does_not_learn_of_invitations_for_the_address() {
    let app = TestApp::new(Policy::Production);
    let root = person(&app, "root", Role::Admin).await;
    let admin = app.session_for(root.id);
    let invite = |address: &str| {
        app.sql(&format!(
            "INSERT INTO invitations (token_hash, email, created_by, created_at, expires_at)
             VALUES (randomblob(32), '{address}', {}, {EPOCH}, {});",
            id_of("root"),
            EPOCH + 24 * HOUR_MS
        ));
    };
    let pending = || cells(&app, "invitations", "email", "id > ?1", 0);
    let alice = person(&app, "alice", Role::User).await;
    invite("alice@example.org");
    invite("bob@example.org");
    let browser = app.session_for(alice.id);
    let seen = delete(&app, &admin, &format!("{USERS}/alice?dry_run=true")).await;
    assert_eq!(seen.json()["deleted"]["invitations"], 1);
    let (told, _tag) = ask_own(&app, &browser).await;
    assert_eq!(told["deleted"]["invitations"], 0);
    assert_eq!(pending().len(), 2);
    let gone = delete_own(&app, &browser).await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    assert_eq!(gone.json()["deleted"]["invitations"], 0);
    assert_eq!(pending(), [Cell::Text("bob@example.org".to_owned())]);
}

/// What the app logs on the thread of a test.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for Log {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        self.clone()
    }
}

/// #438: only the operator can end the other program, so the log has to say it. No other test of this program reaches
/// that line, so none without a subscriber can hide it (`tests/callsite_interest.rs`).
#[tokio::test]
async fn traces_that_another_program_holds_are_in_the_log() {
    const WARNING: &str = "have traces in the write-ahead log";
    let log = Log::default();
    let _capture = tracing::subscriber::set_default(telemetry::subscriber(
        LogLevel::Warn,
        LogFormat::Text,
        log.clone(),
    ));
    let warnings = || {
        String::from_utf8(log.0.lock().unwrap().clone())
            .unwrap()
            .matches(WARNING)
            .count()
    };
    let app = TestApp::new(Policy::Production);
    let alice = person(&app, "alice", Role::User).await;
    let browser = app.session_for(alice.id);
    assert_eq!(delete_own(&app, &browser).await.status, 200);
    let mut reader = connection(&app);
    {
        let tx = reader.transaction().unwrap();
        let _rows: i64 = tx
            .query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))
            .unwrap();
        assert_eq!(clean_file(&app.state).await, Some(Traces::Held));
    }
    drop(reader);
    assert_eq!(warnings(), 1);
    assert_eq!(clean_file(&app.state).await, Some(Traces::Gone));
    assert_eq!(warnings(), 1);
    // A failure is not "nothing left".
    app.sql("DROP TABLE instance_state;");
    assert_eq!(clean_file(&app.state).await, None);
}
