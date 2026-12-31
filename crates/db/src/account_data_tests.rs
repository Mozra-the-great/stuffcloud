//! Tests of [`crate::account_data`], and an account with a row in every table for those of
//! [`crate::account_deletion`].

use std::collections::BTreeSet;

use rusqlite::types::Value;
use stuffcloud_core::session::{Role, SignedInWith, UserKind};
use stuffcloud_core::token::Token;

use super::*;
use crate::{Database, TokenHash, User, token_hash};

pub(crate) const NOW: i64 = 1_800_000_000_000;

/// The limits that [`fill`] gives an account.
const LIMITS: AccountLimits = AccountLimits {
    sites: Some(4711),
    storage_megabytes: Some(4718),
    site_megabytes: Some(4719),
    site_files: Some(4720),
    site_folders: Some(4721),
};

pub(crate) fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::tests::migrated(&dir.path().join("personal.sqlite3"));
    (dir, db)
}

pub(crate) const fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: None,
        dry_run,
    }
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

/// The hashes that [`fill`] stores for an account, from `first` on.
pub(crate) fn hashes(first: u8) -> Vec<Vec<u8>> {
    (0..12)
        .map(|offset| hash(first.wrapping_add(offset))[..].to_vec())
        .collect()
}

/// What [`fill`] stores of the account `name` as text.
pub(crate) fn texts(name: &str) -> Vec<String> {
    let mut texts = vec![
        name.to_owned(),
        format!("{name}@example.org"),
        format!("{name}-subject"),
        format!("{name}-laptop"),
        format!("{name}-phone"),
        format!("{name}-password"),
        format!("{name}-totp"),
        format!("{name}-label"),
        format!("{name}-site"),
    ];
    texts.push(format!("sct_{name:0>8.8}"));
    texts
}

/// An account with a row in every table that can have one of it, each with values of its own.
#[expect(clippy::too_many_lines, reason = "one statement for each table")]
pub(crate) fn fill(db: &Database, name: &str, role: Role, first: u8) -> User {
    let user = db
        .create_user(name, UserKind::Person, role, None, NOW)
        .unwrap();
    let conn = db.lock().unwrap();
    let run = |sql: &str, values: &[&dyn rusqlite::ToSql]| {
        let _rows = conn.execute(sql, values).unwrap();
    };
    let hash = |offset: u8| hash(first.wrapping_add(offset))[..].to_vec();
    let id = user.id;
    run(
        "UPDATE users SET email = ?1, updated_at = ?2, admin_until = ?3 WHERE id = ?4",
        &[&format!("{name}@example.org"), &(NOW + 1), &(NOW + 2), &id],
    );
    run(
        "INSERT INTO credentials (user_id, kind, label, data, created_at, last_used_at)
         VALUES (?1, 'password', ?2, ?3, ?4, ?5)",
        &[
            &id,
            &format!("{name}-label"),
            &format!("{name}-password"),
            &(NOW + 3),
            &(NOW + 4),
        ],
    );
    run(
        "INSERT INTO credentials (user_id, kind, data, created_at, last_used_at, confirmed_at,
                                  failed_attempts, last_failed_at)
         VALUES (?1, 'totp', ?2, ?3, ?4, ?5, 2, ?6)",
        &[
            &id,
            &format!("{name}-totp"),
            &(NOW + 5),
            &(NOW + 6),
            &(NOW + 7),
            &(NOW + 8),
        ],
    );
    let credential = conn.last_insert_rowid();
    run(
        "INSERT INTO second_factor_failures (credential_id, at) VALUES (?1, ?2)",
        &[&credential, &NOW],
    );
    run(
        "INSERT INTO oidc_identities (user_id, issuer, subject, created_at, last_login_at)
         VALUES (?1, 'https://login.example.com', ?2, ?3, ?4)",
        &[&id, &format!("{name}-subject"), &(NOW + 9), &(NOW + 10)],
    );
    run(
        "INSERT INTO recovery_codes (user_id, code_hash, created_at, salt)
         VALUES (?1, ?2, ?3, zeroblob(16))",
        &[&id, &hash(0), &(NOW + 11)],
    );
    run(
        "INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at, stepped_up_at,
                               signed_in_with)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'password')",
        &[&hash(1), &hash(2), &id, &(NOW + 12), &(NOW + 13), &(NOW + 14)],
    );
    run(
        "INSERT INTO second_factor_challenges (token_hash, user_id, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?3)",
        &[&hash(3), &id, &NOW],
    );
    run(
        "INSERT INTO password_resets (token_hash, user_id, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4)",
        &[&hash(4), &id, &(NOW + 15), &(NOW + 1_000_016)],
    );
    run(
        "INSERT INTO invitations (token_hash, email, created_by, created_at, expires_at)
         VALUES (?1, 'guest@example.net', ?2, ?3, ?4)",
        &[&hash(5), &id, &(NOW + 17), &(NOW + 1_000_018)],
    );
    // Somebody else invited the address of this account.
    run(
        "INSERT INTO invitations (token_hash, email, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
        &[
            &hash(6),
            &format!("{name}@example.org"),
            &NOW,
            &(NOW + 1_000_000),
        ],
    );
    run(
        "INSERT INTO api_tokens (user_id, name, token_hash, prefix, scopes, expires_at, created_at,
                                 updated_at, last_used_at)
         VALUES (?1, ?2, ?3, ?4, 'account:read', ?5, ?6, ?7, ?8)",
        &[
            &id,
            &format!("{name}-laptop"),
            &hash(7),
            &format!("sct_{name:0>8.8}"),
            &(NOW + 1_000_019),
            &(NOW + 20),
            &(NOW + 21),
            &(NOW + 22),
        ],
    );
    run(
        "INSERT INTO passkeys (user_id, public_id, credential_id, public_key, user_handle, rp_id, name,
                               sign_count, backup_eligible, backed_up, transports, created_at, updated_at,
                               last_used_at)
         VALUES (?1, ?2, ?3, ?4, zeroblob(64), 'app.example.com', ?5, 7, 1, 1, 'internal', ?6, ?7, ?8)",
        &[
            &id,
            &format!("{first:032x}"),
            &hash(8),
            &hash(9),
            &format!("{name}-phone"),
            &(NOW + 23),
            &(NOW + 24),
            &(NOW + 25),
        ],
    );
    run(
        "INSERT INTO sign_in_changes (user_id, kind, at, mail) VALUES (?1, 'passkey_added', ?2, 1)",
        &[&id, &(NOW + 26)],
    );
    run(
        "INSERT OR IGNORE INTO zones (id, dns_name, enabled, hosting_roles, accounts_only, anonymous_hosting,
                                      public_sites, interstitial, managed, created_at, updated_at)
         VALUES (1, 'example.org', 1, 'user', 1, 0, 1, 1, 0, 1, 1)",
        &[],
    );
    run(
        "INSERT INTO zone_hosters (zone_id, user_id) VALUES (1, ?1)",
        &[&id],
    );
    // Not a chosen name: the hold that a deletion leaves of one is looked at in `sites_tests.rs`.
    run(
        "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at,
                            first_published_at, name_held_until, state, expires_at, grace_from, bytes, files, folders,
                            password_hash, password_version)
         VALUES (1, ?1, 0, ?2, 'public', ?3, ?4, ?5, ?6, 'expired', ?7, 1, 4712, 4713, 4714, ?8, zeroblob(16))",
        &[
            &format!("{name}-site"),
            &id,
            &(NOW + 27),
            &(NOW + 28),
            &(NOW + 31),
            // Over, so that a deletion leaves no name behind.
            &(NOW - 32),
            &(NOW + 33),
            &format!("{name}-site-hash"),
        ],
    );
    run(
        "INSERT INTO site_drafts (site_id, draft, state, bytes, files, folders, created_at, updated_at)
         SELECT id, printf('%032x', id), 'draft', 4715, 4716, 4717, ?2, ?3 FROM sites WHERE owner_id = ?1",
        &[&id, &(NOW + 34), &(NOW + 35)],
    );
    run(
        "INSERT INTO site_texts (site_id, record, renderer, rewrite_failed_at)
         SELECT id, ?2, 4722, ?3 FROM sites WHERE owner_id = ?1",
        &[
            &id,
            &format!(
                r#"{{"title":"{name}-title","files":[{{"name":"{name}-file","language":null}}],"etag":"x"}}"#
            ),
            &(NOW + 37),
        ],
    );
    run(
        "INSERT INTO site_edit_links (site_id, token_hash, created_at)
         SELECT id, ?2, ?3 FROM sites WHERE owner_id = ?1",
        &[&id, &hash(10), &(NOW + 38)],
    );
    // Nothing in the program writes one for the site of an account.
    run(
        "INSERT INTO site_keys (site_id, token_hash, created_at) SELECT id, ?2, 4726 FROM sites WHERE owner_id = ?1",
        &[&id, &hash(11)],
    );
    run(
        "INSERT INTO hosting_periods (site_id, cause, used_ms, lost_at, lost_from)
         SELECT id, 'zone', 4723, ?2, 4724 FROM sites WHERE owner_id = ?1",
        &[&id, &(NOW + 39)],
    );
    run(
        "INSERT INTO site_blocks (site_id, blocked_at, note, message, appeal_note, block_content, appealed_at, appeal)
         SELECT id, ?2, ?3, ?4, ?5, 1, ?6, ?7 FROM sites WHERE owner_id = ?1",
        &[
            &id,
            &(NOW + 40),
            &format!("{name}-block-note"),
            &format!("{name}-block-message"),
            &format!("{name}-appeal-note"),
            &(NOW + 45),
            &format!("{name}-appeal"),
        ],
    );
    run(
        "INSERT INTO report_cases (site_id, owner_id, address, opened_at, last_at)
         SELECT id, owner_id, ?2, ?3, ?4 FROM sites WHERE owner_id = ?1",
        &[&id, &format!("{name}-reported"), &(NOW + 41), &(NOW + 42)],
    );
    run(
        "INSERT INTO site_reports (case_id, file_id, reason, note, reported_at, not_kept)
         SELECT id, CAST(printf('%016d', id) AS BLOB), 'other', ?2, ?3, 4725 FROM report_cases WHERE owner_id = ?1",
        &[&id, &format!("{name}-report"), &(NOW + 43)],
    );
    run(
        "INSERT INTO judged_sites (site_id, case_id, site_base, name, is_text, reason)
         SELECT site_id, id, 'example.org', ?2, 0, ?3 FROM report_cases WHERE owner_id = ?1",
        &[&id, &format!("judged{first}"), &format!("{name}-judged")],
    );
    run(
        "INSERT INTO site_removals (site_base, name, owner_id, requested_at)
         VALUES ('example.org', ?1, ?2, ?3)",
        &[&format!("removed{first}"), &id, &(NOW + 36)],
    );
    run(
        "INSERT INTO site_name_holds (site_base, name, owner_id, held_until)
         VALUES ('example.org', ?1, ?2, ?3)",
        &[&format!("held{first}"), &id, &(NOW + 1_000_029)],
    );
    run(
        "INSERT INTO account_limits (user_id, sites, storage_megabytes, site_megabytes, site_files, site_folders, updated_at)
         VALUES (?1, 4711, 4718, 4719, 4720, 4721, ?2)",
        &[&id, &(NOW + 30)],
    );
    run(
        "INSERT INTO factor_times (user_id, length_ms, used_ms, running_from, over_at) VALUES (?1, 4731, 4730, 4729, ?2)",
        &[&id, &(NOW + 31)],
    );
    user
}

/// How many rows of the table an account has.
pub(crate) fn rows_of(db: &Database, table: &StoredTable, user_id: i64) -> Option<i64> {
    let condition = table.rows?;
    let conn = db.lock().unwrap();
    let count = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM {} WHERE {condition}", table.name),
            [user_id],
            |row| row.get(0),
        )
        .unwrap();
    Some(count)
}

/// Every value of the database with its table and column.
pub(crate) fn everything(db: &Database) -> Vec<(String, Value)> {
    let conn = db.lock().unwrap();
    let mut found = Vec::new();
    for (table, columns) in schema(&conn) {
        for column in columns {
            let mut statement = conn
                .prepare(&format!("SELECT \"{column}\" FROM \"{table}\""))
                .unwrap();
            let values = statement.query_map([], |row| row.get(0)).unwrap();
            for value in values {
                found.push((format!("{table}.{column}"), value.unwrap()));
            }
        }
    }
    found
}

/// The tables with their columns, as the database has them.
fn schema(conn: &Connection) -> Vec<(String, Vec<String>)> {
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    tables
        .into_iter()
        .map(|table| {
            let columns = conn
                .prepare("SELECT name FROM pragma_table_xinfo(?1) ORDER BY cid")
                .unwrap()
                .query_map([&table], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            (table, columns)
        })
        .collect()
}

/// A migration that adds a table or a column fails here until [`TABLES`] says what becomes of it.
#[test]
fn every_column_of_the_schema_is_accounted_for() {
    let (_dir, db) = db();
    let found: Vec<(String, Vec<String>)> = schema(&db.lock().unwrap())
        .into_iter()
        // The counters of `AUTOINCREMENT`, which SQLite keeps for itself.
        .filter(|(table, _columns)| table != "sqlite_sequence")
        .collect();
    let listed: Vec<(String, Vec<String>)> = TABLES
        .iter()
        .map(|table| {
            let columns = table.columns.iter().map(|(name, _)| (*name).to_owned());
            (table.name.to_owned(), columns.collect())
        })
        .collect();
    assert_eq!(found, listed);
}

/// A table that refers to an account, directly or through another table, has rows of accounts; one that
/// holds nothing about accounts has none.
#[test]
fn every_table_that_leads_to_an_account_says_how() {
    let (_dir, db) = db();
    let conn = db.lock().unwrap();
    let mut leading = BTreeSet::from(["users".to_owned()]);
    loop {
        let before = leading.len();
        for table in TABLES {
            let parents: Vec<String> = conn
                .prepare("SELECT \"table\" FROM pragma_foreign_key_list(?1)")
                .unwrap()
                .query_map([table.name], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            if parents.iter().any(|parent| leading.contains(parent)) {
                let _new = leading.insert(table.name.to_owned());
            }
        }
        if leading.len() == before {
            break;
        }
    }
    let with_rows: BTreeSet<String> = TABLES
        .iter()
        .filter(|table| table.rows.is_some())
        .map(|table| table.name.to_owned())
        .collect();
    assert_eq!(leading, with_rows);
    for table in TABLES {
        let about_nobody = table.columns.iter().all(|(_, column)| *column == Instance);
        assert_eq!(
            about_nobody,
            table.rows.is_none() && table.name != "audit_log",
            "{}",
            table.name
        );
    }
}

/// `docs/ACCOUNT-DATA.md` is what the privacy page and an operator read.
#[test]
fn the_document_names_every_table() {
    let document = include_str!("../../../docs/ACCOUNT-DATA.md");
    for table in TABLES {
        assert!(
            document.contains(&format!("| `{}` |", table.name)),
            "{} is missing in docs/ACCOUNT-DATA.md",
            table.name
        );
    }
}

/// The text that [`fill`] gives the site.
fn has_text(site: &Site) {
    let text = site.text.as_ref().unwrap();
    assert!(!format!("{site:?}").contains("site-hash"));
    assert_eq!(text.record.title, "personal-wanda-title");
    assert_eq!(text.record.files[0].name, "personal-wanda-file");
    assert_eq!(
        (text.page.renderer, text.rewrite_failed_at),
        (4722, Some(NOW + 37))
    );
}

/// What the site and its version of [`fill`] use.
fn has_usage(site: &Site) {
    let usage = |bytes, files, folders| crate::SiteUsage {
        bytes,
        files,
        folders,
    };
    assert_eq!(
        (site.state.as_str(), site.expires_at, site.usage),
        ("expired", Some(NOW + 33), usage(4712, 4713, 4714))
    );
    let version = site.version.as_ref().unwrap();
    assert_eq!(
        (version.usage, version.created_at, version.updated_at),
        (usage(4715, 4716, 4717), NOW + 34, NOW + 35)
    );
}

fn has_reset_link(data: &AccountData) {
    assert_eq!(
        data.reset_link,
        Some(Validity {
            created_at: NOW + 15,
            expires_at: NOW + 1_000_016,
        })
    );
}

#[test]
fn an_account_is_read_with_all_that_is_stored_about_it() {
    let (_dir, db) = db();
    let _other = fill(&db, "other-person", Role::Admin, 100);
    let user = fill(&db, "personal-wanda", Role::User, 1);
    let data = db.export_account(user.id, &ctx(false)).unwrap().unwrap();
    assert_eq!(
        data.account,
        db.person(&stuffcloud_core::account::Login::parse("personal-wanda").unwrap())
            .unwrap()
            .unwrap()
    );
    assert_eq!(data.password_set_at, Some(NOW + 3));
    assert_eq!(data.password_last_used_at, Some(NOW + 4));
    assert_eq!(data.totp_last_used_at, Some(NOW + 6));
    assert_eq!(
        data.second_factor,
        db.second_factor_status(user.id, NOW).unwrap()
    );
    assert_eq!(data.second_factor.enabled_at, Some(NOW + 7));
    assert_eq!(data.passkeys, db.passkeys(user.id).unwrap());
    assert_eq!(data.passkeys.len(), 1);
    assert_eq!(
        data.identities,
        [LinkedIdentity {
            issuer: "https://login.example.com".to_owned(),
            subject: "personal-wanda-subject".to_owned(),
            created_at: NOW + 9,
            last_login_at: Some(NOW + 10),
        }]
    );
    assert_eq!(
        data.sessions,
        [SessionTimes {
            created_at: NOW + 12,
            last_seen_at: NOW + 13,
            stepped_up_at: Some(NOW + 14),
            signed_in_with: Some(SignedInWith::Password),
        }]
    );
    assert_eq!(data.tokens, db.tokens_of(user.id, NOW).unwrap());
    assert_eq!(data.tokens.len(), 1);
    assert_eq!(data.sign_in_changes, db.sign_in_changes(user.id).unwrap());
    assert_eq!(data.sign_in_changes.len(), 1);
    // The one somebody else made for its address is not among them.
    assert_eq!(
        data.invitations,
        [Validity {
            created_at: NOW + 17,
            expires_at: NOW + 1_000_018,
        }]
    );
    has_reset_link(&data);
    assert_eq!(data.limits, LIMITS);
    assert_eq!(data.limits_changed_at, Some(NOW + 30));
    let site = &data.sites[0];
    assert_eq!(data.sites.len(), 1);
    assert_eq!(site.address, "personal-wanda-site.example.org");
    assert_eq!((site.created_at, site.updated_at), (NOW + 27, NOW + 28));
    assert_eq!(
        (site.first_published_at, site.name_held_until),
        (Some(NOW + 31), Some(NOW - 32))
    );
    assert_eq!(
        site.password,
        Some(stuffcloud_core::site_pass::PasswordVersion([0; 16]))
    );
    assert_eq!(
        site.hosting_lost,
        Some(crate::HostingLoss {
            cause: stuffcloud_core::hosting_period::LossCause::Zone,
            since: NOW + 39,
            until: NOW + 39 + 604_800_000 - 4723,
            over: false,
        })
    );
    assert_eq!(
        site.blocked.as_ref().map(|blocked| blocked.at),
        Some(NOW + 40)
    );
    has_text(site);
    has_usage(site);
    assert_eq!(
        data.held_names,
        [HeldName {
            address: "held1.example.org".to_owned(),
            held_until: NOW + 1_000_029,
        }]
    );
    assert_eq!(data.hosting_zones, ["example.org"]);
    // The export is on record, and the last row it shows.
    let row = db.audit_log().unwrap().pop().unwrap();
    assert_eq!(
        (row.id, row.actor, row.action.as_str(), row.kind.as_str()),
        (data.audit_before - 1, None, "user.exported", "user")
    );
    assert_eq!(row.key, user.id.to_string());
    assert_eq!(db.export_account(99, &ctx(false)).unwrap(), None);
    assert_eq!(db.audit_log().unwrap().len(), 3, "nothing for nobody");
}

#[test]
fn what_no_longer_works_is_not_read() {
    let (_dir, db) = db();
    let user = fill(&db, "personal-wanda", Role::User, 1);
    for (now, left) in [(NOW + 1_000_015, true), (NOW + 1_000_016, false)] {
        let ctx = WriteContext { now, ..ctx(false) };
        let data = db.export_account(user.id, &ctx).unwrap().unwrap();
        assert_eq!(data.reset_link.is_some(), left);
        assert_eq!(data.invitations.len(), 1);
    }
    let late = WriteContext {
        now: NOW + 1_000_018,
        ..ctx(false)
    };
    let data = db.export_account(user.id, &late).unwrap().unwrap();
    assert_eq!(data.invitations, []);
    for (now, held) in [(NOW + 1_000_028, 1), (NOW + 1_000_029, 0)] {
        let ctx = WriteContext { now, ..ctx(false) };
        let data = db.export_account(user.id, &ctx).unwrap().unwrap();
        assert_eq!(data.held_names.len(), held);
    }
}

#[test]
fn an_account_without_anything_is_read_too() {
    let (_dir, db) = db();
    let bare = db
        .create_user("bare", UserKind::Person, Role::User, None, NOW)
        .unwrap();
    let data = db.export_account(bare.id, &ctx(false)).unwrap().unwrap();
    assert_eq!(data.password_set_at, None);
    assert_eq!(data.password_last_used_at, None);
    assert_eq!(data.totp_last_used_at, None);
    assert_eq!(data.reset_link, None);
}

fn log(db: &Database, actor: Option<&str>, kind: &str, key: &str) {
    db.record_security_event(actor, "test.event", kind, key, NOW)
        .unwrap();
}

#[test]
fn the_audit_rows_of_an_account_are_its_own_and_those_about_it() {
    let (_dir, db) = db();
    let own = [
        (Some("user:3"), "session", "8"),
        (Some("user:3/session"), "settings", "signup"),
        (Some("user:3/token:5"), "user", "7"),
        (None, "user", "3"),
        (Some("user:1/session"), "user", "3"),
    ];
    for (actor, kind, key) in own {
        log(&db, actor, kind, key);
    }
    for (actor, kind, key) in [
        (Some("user:30"), "user", "30"),
        (Some("user:30/session"), "user", "13"),
        (Some("user:1"), "session", "3"),
        (None, "user", "33"),
    ] {
        log(&db, actor, kind, key);
    }
    let page = db.account_audit_page(3, 10).unwrap();
    let found: Vec<i64> = page.entries.iter().map(|entry| entry.id).collect();
    assert_eq!(found, [5, 4, 3, 2, 1]);
    assert_eq!(page.next, None);
    // The row before which it reads is not part of it.
    let page = db.account_audit_page(3, 5).unwrap();
    assert_eq!(page.entries.first().map(|entry| entry.id), Some(4));
}

#[test]
fn the_pages_of_audit_rows_cover_the_log_once() {
    let (_dir, db) = db();
    for _row in 0..10 {
        log(&db, Some("user:3"), "session", "8");
    }
    for span in [1, 3, 9, 10, 11] {
        let mut before = Some(11);
        let mut found = Vec::new();
        while let Some(id) = before {
            let page = db.account_audit_within(3, id, span).unwrap();
            assert!(page.entries.len() <= usize::try_from(span).unwrap());
            found.extend(page.entries.iter().map(|entry| entry.id));
            before = page.next;
        }
        assert_eq!(found, (1..=10).rev().collect::<Vec<i64>>(), "span {span}");
    }
}

/// A page that ends exactly at the oldest row is the last one; one row earlier it is not.
#[test]
fn no_empty_page_follows_the_oldest_row() {
    let (_dir, db) = db();
    for _row in 0..10 {
        log(&db, Some("user:3"), "session", "8");
    }
    let next = |span| db.account_audit_within(3, 11, span).unwrap().next;
    assert_eq!(next(9), Some(2));
    assert_eq!(next(10), None);
    assert_eq!(next(11), None);
}

#[test]
fn an_empty_log_has_one_empty_page() {
    let (_dir, db) = db();
    let page = db.account_audit_page(3, 1).unwrap();
    assert_eq!(page.entries, []);
    assert_eq!(page.next, None);
}
