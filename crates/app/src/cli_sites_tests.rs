//! Tests of the `site` commands and their parity with the `OpenAPI` document.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use stuffcloud_core::Subdomain;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::lifetime::{Lifetime, Preset};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::zone::{Domain, Zone};
use stuffcloud_db::{
    Change, Database, NewSite, SiteHost, SiteName, SiteOwner, SiteStep, SiteUsage, WriteContext,
};

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, opened_command, run};
use crate::config::MapEnvironment;
use crate::crafted::{self, Entry};

const DAY: i64 = 86_400_000;

fn call(args: &[&str], env: &MapEnvironment) -> (u8, String, String) {
    call_with(args, b"", env)
}

/// [`call`] with this on stdin.
fn call_with(args: &[&str], input: &[u8], env: &MapEnvironment) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let passwords = || crate::cli::passwords_of_sites(env);
    let code = opened_command(
        env,
        |open| work(open, &passwords, &args, &mut &*input),
        &mut out,
        &mut err,
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap().trim_end().to_owned(),
    )
}

fn ok(args: &[&str], env: &MapEnvironment) -> Value {
    let (code, out, err) = call(args, env);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""), "{args:?}");
    serde_json::from_str(&out).unwrap()
}

/// An instance where `alice` has the site `garden`, online for good for two days, and the empty site `meadow`.
pub(crate) fn instance() -> (tempfile::TempDir, MapEnvironment, Database) {
    let dir = tempfile::tempdir().unwrap();
    let served = dir.path().join("served");
    std::fs::create_dir(&served).unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://stuff.example.org")
        .with("STUFFCLOUD_DATA_DIR", data.to_str().unwrap())
        .with("STUFFCLOUD_ROUTES_DIR", served.to_str().unwrap());
    let db = Database::open(&data.join("stuffcloud.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    let _ = db.bootstrap(&[], None, 1000).unwrap();
    let ctx = WriteContext {
        now: operator_context(false).now.saturating_sub(2 * DAY),
        actor: None,
        dry_run: false,
    };
    let zone = Domain::parse("example.org").unwrap();
    let _written = db
        .put_zone(
            &zone,
            &Zone::default(),
            None,
            &Preconditions::default(),
            &ctx,
        )
        .unwrap();
    let alice = db
        .create_user("alice", UserKind::Person, Role::User, None, ctx.now)
        .unwrap();
    let owner = SiteOwner::Session { user_id: alice.id };
    for name in ["garden", "meadow"] {
        let new = NewSite {
            zone: &zone,
            name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
            visibility: Visibility::Internal,
            app_host: "stuff.example.org",
        };
        let _created = db.create_site(&new, &SiteHost::from(owner), &ctx).unwrap();
    }
    let draft = "0".repeat(32);
    let permanent = Some(Lifetime::Preset(Preset::Permanent));
    for step in [
        db.start_version(1, &draft, &owner, &ctx),
        db.begin_publish(1, &draft, permanent, &owner, &ctx),
        db.finish_publish(1, &draft, &SiteUsage::default(), &ctx),
    ] {
        assert!(matches!(step.unwrap(), SiteStep::Done(Change::Updated, _)));
    }
    (dir, env, db)
}

/// #503: as `DELETE /admin/sites/{id}`.
#[test]
fn a_site_that_cannot_be_read_can_be_deleted_on_the_host() {
    let (dir, env, db) = instance();
    let path = dir.path().join("data").join("stuffcloud.sqlite3");
    rusqlite::Connection::open(path)
        .unwrap()
        .execute_batch(
            "PRAGMA ignore_check_constraints = ON; UPDATE sites SET state = 'later' WHERE id = 1",
        )
        .unwrap();
    assert_eq!(ok(&["list"], &env)["unreadable"], json!([1]));
    let (code, _out, err) = call(&["get", "1"], &env);
    assert_ne!(code, EXIT_OK);
    assert!(err.contains("delete"), "{err}");
    assert_eq!(ok(&["delete", "1"], &env)["result"], "deleted");
    assert_eq!(ok(&["list"], &env).get("unreadable"), None);
    assert_eq!(db.waiting_removals().unwrap().count, 1);
}

/// The operator sees that it is a text, and neither its title nor its entity tag.
#[test]
fn the_title_of_a_text_is_not_shown_on_the_host() {
    let (dir, env, _db) = instance();
    let path = dir.path().join("data").join("stuffcloud.sqlite3");
    let record = r#"{"title":"My plans","files":[{"name":"a.txt","language":null}],"etag":"0123456789abcdef"}"#;
    let _rows = rusqlite::Connection::open(path)
        .unwrap()
        .execute(
            "INSERT INTO site_texts (site_id, record, renderer) VALUES (1, ?1, 1)",
            [record],
        )
        .unwrap();
    for args in [
        &["list"][..],
        &["get", "1"],
        &["take-down", "1"],
        &["delete", "1"],
    ] {
        let (code, out, err) = call(args, &env);
        assert_eq!((code, err.as_str()), (EXIT_OK, ""), "{args:?}");
        assert!(out.contains("\"files\"") && !out.contains("title"), "{out}");
        assert!(
            !out.contains("My plans") && !out.contains("0123456789abcdef"),
            "{out}"
        );
    }
}

/// ADR 0069: the edit link of a text on the host, with the answers of the API.
#[test]
fn the_operator_makes_and_withdraws_an_edit_link() {
    let (dir, env, db) = instance();
    for action in ["set-edit-link", "remove-edit-link"] {
        assert_eq!(call(&[action], &env).0, EXIT_USAGE);
        assert_eq!(call(&[action, "1", "2"], &env).0, EXIT_USAGE);
        assert_eq!(call(&[action, "1", "--limit", "1"], &env).0, EXIT_USAGE);
        for id in ["9", "x"] {
            assert_eq!(call(&[action, id], &env).0, EXIT_FAILURE, "{action} {id}");
        }
    }
    let (code, out, err) = call(&["set-edit-link", "1"], &env);
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
    assert!(err.contains("not a text"), "{err}");
    let record =
        r#"{"title":"","files":[{"name":"a.txt","language":null}],"etag":"0123456789abcdef"}"#;
    let path = dir.path().join("data").join("stuffcloud.sqlite3");
    let _rows = rusqlite::Connection::open(path)
        .unwrap()
        .execute(
            "INSERT INTO site_texts (site_id, record, renderer) VALUES (1, ?1, 1)",
            [record],
        )
        .unwrap();

    let now = operator_context(false).now;
    let opens = |made: &Value| {
        let link = made["link"].as_str().unwrap();
        let secret = link
            .strip_prefix("https://stuff.example.org/edit#text=")
            .unwrap();
        let secret = stuffcloud_core::token::Token::parse(secret.as_bytes()).unwrap();
        db.find_edit_link(&stuffcloud_db::token_hash(&secret), now)
            .unwrap()
            .is_some()
    };
    let planned = ok(&["set-edit-link", "1", "--dry-run"], &env);
    assert_eq!(
        (&planned["dry_run"], planned.get("link")),
        (&json!(true), None)
    );
    assert_eq!(
        db.site_by_id(1, Whose::Everybody)
            .unwrap()
            .unwrap()
            .edit_link_at,
        None
    );
    let first = ok(&["set-edit-link", "1"], &env);
    assert!(first["resource"]["meta"]["text"]["edit_link_since"].is_string());
    assert!(opens(&first));
    let second = ok(&["set-edit-link", "1"], &env);
    assert!(opens(&second) && !opens(&first));

    let planned = ok(&["remove-edit-link", "1", "--dry-run"], &env);
    assert_eq!(planned["result"], "updated");
    assert!(opens(&second));
    let gone = ok(&["remove-edit-link", "1"], &env);
    assert_eq!(
        gone["resource"]["meta"]["text"].get("edit_link_since"),
        None
    );
    assert!(!opens(&second));
    assert_eq!(ok(&["remove-edit-link", "1"], &env)["result"], "unchanged");
}

#[test]
fn the_operator_cleans_up_sites() {
    let (dir, env, _db) = instance();
    let list = ok(&["list"], &env);
    assert_eq!(list["sites"][0]["meta"]["owner"], "alice");
    assert_eq!(list["sites"][1]["meta"]["name"], "meadow");
    let page = ok(&["list", "--limit", "1"], &env);
    assert_eq!(
        (page["sites"].as_array().unwrap().len(), &page["next"]),
        (1, &json!(1))
    );
    let next = ok(&["list", "--after", "1", "--limit", "1"], &env);
    assert_eq!(next, json!({"sites": [list["sites"][1]]}));
    assert_eq!(ok(&["get", "1"], &env), list["sites"][0]);
    assert_eq!(ok(&["list", "--hosting", "allowed"], &env), list);
    assert_eq!(
        ok(&["list", "--hosting", "lost"], &env),
        json!({"sites": []})
    );

    let planned = ok(&["take-down", "1", "--dry-run"], &env);
    assert_eq!(
        (&planned["result"], &planned["dry_run"]),
        (&json!("updated"), &json!(true))
    );
    assert_eq!(ok(&["get", "1"], &env)["meta"]["state"], "published");
    let down = ok(&["take-down", "1"], &env);
    assert_eq!(down["resource"]["meta"]["state"], "unpublished");
    // What the web server is told follows at once.
    let zone = dir.path().join("served").join("example.org");
    let routes = || {
        std::fs::read_dir(&zone).map_or(0, |entries| {
            entries
                .filter(|entry| {
                    !entry
                        .as_ref()
                        .unwrap()
                        .file_name()
                        .to_str()
                        .unwrap()
                        .starts_with('.')
                })
                .count()
        })
    };
    assert_eq!(routes(), 0);

    let planned = ok(&["delete", "1", "--dry-run"], &env);
    assert!(planned["name_held_until"].is_string(), "{planned}");
    assert_eq!(ok(&["list"], &env)["sites"].as_array().unwrap().len(), 2);
    let deleted = ok(&["delete", "1"], &env);
    assert_eq!(
        (&deleted["result"], &deleted["dry_run"]),
        (&json!("deleted"), &json!(false))
    );
    // Never published, so nobody's name has to be kept.
    assert_eq!(ok(&["delete", "2"], &env).get("name_held_until"), None);
    assert_eq!(ok(&["list"], &env), json!({"sites": []}));
}

/// The environment with a directory for the file of `edge`, and that directory.
fn with_edge(dir: &tempfile::TempDir, env: MapEnvironment) -> (MapEnvironment, std::path::PathBuf) {
    let edge = dir.path().join("edge");
    std::fs::create_dir(&edge).unwrap();
    let env = env
        .with("STUFFCLOUD_EDGE_DIR", edge.to_str().unwrap())
        .with("STUFFCLOUD_ARGON2_MEMORY_KIB", "19456")
        .with("STUFFCLOUD_ARGON2_ITERATIONS", "2")
        .with("STUFFCLOUD_ARGON2_PARALLELISM", "1");
    (env, edge)
}

const TOMATOES: &[u8] = br#"{"password": "tomatoes in may"}"#;

/// H-04: the password of a site on the host, with the same document, rule and answer as the API.
#[test]
fn the_operator_sets_and_removes_the_password_of_a_site() {
    let (dir, env, db) = instance();
    let (env, edge) = with_edge(&dir, env);
    let told = || stuffcloud_edge_db::read(&edge).unwrap();
    let set = |args: &[&str], input: &[u8]| {
        let (code, out, err) = call_with(args, input, &env);
        assert!(!out.contains("tomatoes") && !err.contains("tomatoes"));
        assert!(!out.contains("argon2") && !err.contains("argon2"));
        (code, out, err)
    };
    let (code, out, err) = set(&["set-password", "1", "--dry-run"], TOMATOES);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""));
    let planned: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(planned["diff"][0]["pointer"], "/meta/has_password");
    assert!(!edge.join("edge.sqlite3").exists());

    let (code, out, err) = set(&["set-password", "1"], TOMATOES);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""));
    let done: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(done["resource"]["meta"]["has_password"], true);
    let first = told();
    assert_eq!(first.sites.len(), 1);
    assert_eq!(first.sites[0].host, "garden.example.org");
    assert!(
        first.sites[0]
            .password
            .as_ref()
            .unwrap()
            .hash
            .starts_with("$argon2id$v=19$m=19456,t=2,p=1$")
    );
    // The same words are another password: whoever is in has to give it again.
    let (code, _out, _err) = set(&["set-password", "1"], TOMATOES);
    assert_eq!(code, EXIT_OK);
    assert_ne!(told().sites[0].password, first.sites[0].password);

    let dry = ok(&["replace-keys", "--dry-run"], &env);
    assert_eq!(dry, json!({"dry_run": true}));
    assert_eq!(told().keys, first.keys);
    assert_eq!(ok(&["replace-keys"], &env), json!({"dry_run": false}));
    assert_ne!(told().keys, first.keys);

    let removed = ok(&["remove-password", "1"], &env);
    assert_eq!(removed["resource"]["meta"]["has_password"], false);
    assert_eq!(told().sites, []);
    assert_eq!(ok(&["remove-password", "1"], &env)["result"], "unchanged");
    let actions: Vec<String> = db
        .audit_log()
        .unwrap()
        .into_iter()
        .map(|row| {
            assert!(!format!("{row:?}").contains("argon2"));
            row.action
        })
        .filter(|action| action.contains("password") || action.contains("keys"))
        .collect();
    assert_eq!(
        actions,
        [
            "site.password_set",
            "site.password_set",
            "pass_keys.replaced",
            "site.password_removed"
        ]
    );
}

/// What the commands do is tested where the texts are (`text_reads_tests.rs`, `tests/serving`).
#[test]
fn the_operator_says_what_texts_are() {
    let (_dir, env, _db) = instance();
    for what in ["read", "unread"] {
        for (dry_run, more) in [(false, &[][..]), (true, &["--dry-run"])] {
            let args = [&["settle-texts", what], more].concat();
            assert_eq!(ok(&args, &env), json!({"dry_run": dry_run, "texts": 0}));
        }
    }
}

#[test]
fn a_password_that_cannot_be_is_refused_on_the_host() {
    let (dir, env, _db) = instance();
    // Nowhere to tell `edge`: a new password is refused, and an old one can go.
    let refused = "Site passwords not configured (409): this instance cannot ask for the password of a site: its operator has not set STUFFCLOUD_EDGE_DIR";
    for args in [&["set-password", "1"][..], &["replace-keys"]] {
        let (code, out, err) = call_with(args, TOMATOES, &env);
        assert_eq!(
            (code, out.as_str(), err.as_str()),
            (EXIT_FAILURE, "", refused)
        );
    }
    assert_eq!(ok(&["remove-password", "1"], &env)["result"], "unchanged");

    let (configured, _edge) = with_edge(&dir, env.clone());
    let list = dir.path().join("breached.txt");
    std::fs::write(&list, "potatoes in may\n").unwrap();
    let configured = configured.with("STUFFCLOUD_PASSWORD_BLOCKLIST_FILE", list.to_str().unwrap());
    for (input, says) in [
        (
            &br#"{"password": "potatoes in may"}"#[..],
            "on the list of breached or common passwords",
        ),
        // Without the list, and with what belongs to the instance and the site.
        (
            br#"{"password": "sunshine1"}"#,
            "this password is easy to guess",
        ),
        (
            br#"{"password": "stuff example"}"#,
            "this password is easy to guess",
        ),
        // Two ordinary words, of which one is the name of the site or its owner.
        (
            br#"{"password": "garden-monkey"}"#,
            "this password is easy to guess",
        ),
        (
            br#"{"password": "alice-monkey"}"#,
            "this password is easy to guess",
        ),
        (&b"tomatoes in may"[..], "the body is not valid JSON"),
        (br#"{"password": "short"}"#, "/password"),
        (b"{}", "/password"),
        (
            br#"{"password": "garden.example.org"}"#,
            "the password must not be the name or the address of the site",
        ),
    ] {
        let (code, out, err) = call_with(&["set-password", "1"], input, &configured);
        assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
        assert!(err.contains(says), "{err}");
    }
    let (code, _out, err) = call_with(&["set-password", "7"], TOMATOES, &configured);
    assert_eq!(
        (code, err.as_str()),
        (EXIT_FAILURE, "Not found (404): site \"7\" does not exist")
    );
    let (code, _out, _err) = call_with(&["set-password", "1"], TOMATOES, &configured);
    assert_eq!(code, EXIT_OK);

    // A command without the variable changes the route, and says what is missing.
    let (code, _out, err) = call(&["remove-password", "1"], &env);
    assert_eq!(code, EXIT_OK);
    assert!(
        err.starts_with("warning: STUFFCLOUD_EDGE_DIR is not set for this command"),
        "{err}"
    );
}

#[test]
fn what_is_not_possible_is_said() {
    let (_dir, env, _db) = instance();
    let missing = |id: &str| format!("Not found (404): site {id:?} does not exist");
    for id in ["3", "0", "garden"] {
        for command in ["get", "take-down", "delete"] {
            let (code, out, err) = call(&[command, id], &env);
            assert_eq!((code, out.as_str(), err), (EXIT_FAILURE, "", missing(id)));
        }
    }
    let (code, _out, err) = call(&["take-down", "2"], &env);
    assert_eq!(code, EXIT_FAILURE);
    assert!(err.contains("was never published"), "{err}");
    let (code, _out, err) = call(&["list", "--limit", "201"], &env);
    assert_eq!(code, EXIT_FAILURE);
    assert!(err.contains("200"), "{err}");
}

/// #52: what the API would say about an archive, with the limits that every account has.
#[test]
fn the_operator_checks_an_archive() {
    let (dir, env, db) = instance();
    let file = dir.path().join("site.zip");
    let path = file.to_str().unwrap();
    let good = crafted::archive(&[
        Entry::stored("garden/index.html", b"hi"),
        Entry::stored("garden/a.txt", b"x"),
        Entry::stored("garden/.DS_Store", b"x"),
    ]);
    std::fs::write(&file, good).unwrap();
    assert_eq!(
        ok(&["check-archive", path], &env),
        json!({
            "usage": {"bytes": 3, "files": 2, "folders": 0},
            "folder": "garden",
            "left_out": {"count": 1, "names": ["garden/.DS_Store"]},
        })
    );
    let quotas = json!({
        "sites_per_account": 5, "site_megabytes": 1, "site_files": 1, "site_folders": 1, "storage_megabytes": 1,
    });
    let ctx = operator_context(false);
    let _written = db
        .put(
            "settings",
            "quotas",
            &quotas.to_string(),
            &Preconditions::default(),
            &ctx,
        )
        .unwrap();
    let (code, out, err) = call(&["check-archive", path], &env);
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
    assert!(err.contains("1 files"), "{err}");
    // The settings of archives count here too.
    for (group, document) in [
        ("quotas", json!({"sites_per_account": 5})),
        (
            "archives",
            json!({"ratio": 20, "at_once": 1, "at_once_per_account": 1}),
        ),
    ] {
        let none = Preconditions::default();
        let _written = db
            .put("settings", group, &document.to_string(), &none, &ctx)
            .unwrap();
    }
    let zeros = vec![0; 17_000_000];
    std::fs::write(&file, crafted::site([Entry::packed("zero.bin", &zeros)])).unwrap();
    let (code, _out, err) = call(&["check-archive", path], &env);
    assert_eq!(code, EXIT_FAILURE);
    assert!(err.contains("it can be 20 times its size"), "{err}");
    std::fs::write(&file, crafted::site([Entry::stored("../x", b"x")])).unwrap();
    let (code, _out, err) = call(&["check-archive", path], &env);
    assert_eq!(code, EXIT_FAILURE);
    assert!(err.contains("\"../x\""), "{err}");
    let missing = dir.path().join("missing.zip");
    let (code, _out, err) = call(&["check-archive", missing.to_str().unwrap()], &env);
    assert_eq!(code, EXIT_FAILURE);
    assert!(err.contains("missing.zip"), "{err}");
}

#[test]
fn wrong_arguments_print_the_usage() {
    let (_dir, env, db) = instance();
    let wrong: &[&[&str]] = &[
        &[],
        &["list", "1"],
        &["list", "--dry-run"],
        &["list", "--colour", "red"],
        &["get"],
        &["get", "1", "2"],
        &["get", "1", "--dry-run"],
        &["get", "1", "--limit", "5"],
        &["take-down"],
        &["take-down", "1", "--after", "5"],
        &["delete"],
        &["delete", "1", "--limit", "5"],
        &["put-up", "1"],
        &["check-archive"],
        &["check-archive", "a.zip", "b.zip"],
        &["check-archive", "a.zip", "--dry-run"],
        &["check-archive", "a.zip", "--limit", "5"],
        &["set-password"],
        &["set-password", "1", "tomatoes in may"],
        &["set-password", "1", "--limit", "5"],
        &["remove-password"],
        &["remove-password", "1", "2"],
        &["replace-keys", "1"],
        &["replace-keys", "--limit", "5"],
        &["settle-texts"],
        &["settle-texts", "maybe"],
        &["settle-texts", "read", "1"],
        &["settle-texts", "unread", "--limit", "5"],
    ];
    for args in wrong {
        let (code, out, _err) = call(args, &env);
        assert_eq!((code, out.as_str()), (EXIT_USAGE, ""), "{args:?}");
    }
    assert_eq!(
        db.sites_page(Whose::Everybody, &SiteQuery::default())
            .unwrap()
            .sites
            .len(),
        2
    );
}

/// SPEC 10.5: every operation of the API on sites has its command, but for those of an owner. They need the open storage,
/// which only the running app has, or act for one account, which the host is not.
#[test]
fn every_operation_on_sites_has_a_command_or_a_reason() {
    let commands = [
        (
            "listAllSites",
            "site list [--after <id>] [--limit <n>] [--hosting allowed|lost]",
        ),
        ("getAnySite", "site get <id>"),
        ("takeAnySiteDown", "site take-down <id> [--dry-run]"),
        ("deleteAnySite", "site delete <id> [--dry-run]"),
        (
            "setSitePassword",
            "site set-password <id> [--dry-run] < <document>",
        ),
        (
            "removeSitePassword",
            "site remove-password <id> [--dry-run]",
        ),
        (
            "appealSiteBlock",
            "site appeal <id> [--dry-run] < <document>",
        ),
        ("setEditLink", "site set-edit-link <id> [--dry-run]"),
        ("removeEditLink", "site remove-edit-link <id> [--dry-run]"),
        ("replacePassKeys", "site replace-keys [--dry-run]"),
        ("presumeTextsRead", "site settle-texts read [--dry-run]"),
        ("confirmTextsUnread", "site settle-texts unread [--dry-run]"),
    ];
    // Each is sent with an API token, from the host as from anywhere.
    let of_an_owner = [
        "getHosting",
        "listSites",
        "createSite",
        "getSite",
        "putSite",
        "deleteSite",
        "setSiteLifetime",
        "takeSiteDown",
        "putSiteUp",
        "getSiteText",
        "putSiteText",
        "convertTextToFiles",
        "listSiteFiles",
        "startSiteVersion",
        "startSiteVersionFromArchive",
        "dropSiteVersion",
        "publishSiteVersion",
        "listVersionFiles",
        "putSiteFile",
        "deleteSiteFile",
    ];
    // Each is sent by anybody in the local network, with the key where there is a site. The host has no key, and does with such a site what it
    // does with any other.
    let of_nobody = [
        "getAnonymousHosting",
        "createAnonymousSite",
        "getAnonymousSite",
        "deleteAnonymousSite",
        "setAnonymousSiteLifetime",
        "takeAnonymousSiteDown",
        "putAnonymousSiteUp",
        "startAnonymousSiteVersion",
        "dropAnonymousSiteVersion",
        "publishAnonymousSiteVersion",
        "listAnonymousVersionFiles",
        "putAnonymousSiteFile",
        "deleteAnonymousSiteFile",
    ];
    let document = serde_json::to_value(crate::openapi::document()).unwrap();
    let documented: BTreeSet<String> = document["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|item| item.as_object().unwrap().values())
        .filter(|operation| {
            [json!(["sites"]), json!(["anonymous sites"])].contains(&operation["tags"])
        })
        .map(|operation| operation["operationId"].as_str().unwrap().to_owned())
        .collect();
    let known: BTreeSet<String> = commands
        .iter()
        .map(|(id, _command)| *id)
        .chain(of_an_owner)
        .chain(of_nobody)
        .map(str::to_owned)
        .collect();
    assert_eq!(documented, known);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let help = ["help".to_owned()];
    let _code = run(&help, &MapEnvironment::default(), &mut out, &mut err);
    let usage = String::from_utf8(out).unwrap();
    for (id, command) in commands {
        assert!(usage.contains(&format!("| {command} |")), "{id}");
    }
    // The program knows the command.
    let (_dir, env, _db) = instance();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        &["site".to_owned(), "list".to_owned()],
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, EXIT_OK, "{}", String::from_utf8_lossy(&err));
}

/// The owner wrote to the operator instead.
#[test]
fn the_operator_notes_an_appeal_for_an_owner() {
    let (_dir, env, db) = instance();
    let form = r#"{"text":"It is my own page."}"#;
    let call = |args: &[&str], input: &str| {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let none = || Err("no passwords here".to_owned());
        let code = opened_command(
            &env,
            |open| work(open, &none, &args, &mut input.as_bytes()),
            &mut out,
            &mut err,
        );
        let said = if code == EXIT_OK { out } else { err };
        (code, String::from_utf8(said).unwrap())
    };
    let (code, said) = call(&["appeal", "1"], form);
    assert_eq!(code, EXIT_FAILURE);
    assert!(said.contains("no moderator has blocked the site"), "{said}");
    let block = stuffcloud_core::moderation::SiteBlock {
        note: "a".to_owned(),
        message: String::new(),
        appeal_note: String::new(),
        block_content: false,
    };
    let ctx = operator_context(false);
    let _blocked = db
        .put_site_block(1, &block, &Preconditions::default(), &ctx)
        .unwrap();
    assert_eq!(call(&["appeal", "1", "--dry-run"], form).0, EXIT_OK);
    let (code, said) = call(&["appeal", "1"], form);
    assert_eq!(code, EXIT_OK, "{said}");
    let said: Value = serde_json::from_str(&said).unwrap();
    assert!(said["resource"]["meta"]["appealed_at"].is_string());
    let (code, said) = call(&["appeal", "1"], form);
    assert_eq!(code, EXIT_FAILURE);
    assert!(
        said.contains("there is an appeal against this block already"),
        "{said}"
    );
    for (args, input) in [
        (&["appeal", "x"][..], form),
        (&["appeal", "9"], form),
        (&["appeal", "1"], "{}"),
    ] {
        assert_eq!(call(args, input).0, EXIT_FAILURE, "{args:?}");
    }
    assert_eq!(call(&["appeal"], form).0, EXIT_USAGE);
}
