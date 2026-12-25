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
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = opened_command(env, |open| work(open, &args), &mut out, &mut err);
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
fn instance() -> (tempfile::TempDir, MapEnvironment, Database) {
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
        ("listAllSites", "site list [--after <id>] [--limit <n>]"),
        ("getAnySite", "site get <id>"),
        ("takeAnySiteDown", "site take-down <id> [--dry-run]"),
        ("deleteAnySite", "site delete <id> [--dry-run]"),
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
        "listSiteFiles",
        "startSiteVersion",
        "startSiteVersionFromArchive",
        "dropSiteVersion",
        "publishSiteVersion",
        "listVersionFiles",
        "putSiteFile",
        "deleteSiteFile",
    ];
    let document = serde_json::to_value(crate::openapi::document()).unwrap();
    let documented: BTreeSet<String> = document["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|item| item.as_object().unwrap().values())
        .filter(|operation| operation["tags"] == json!(["sites"]))
        .map(|operation| operation["operationId"].as_str().unwrap().to_owned())
        .collect();
    let known: BTreeSet<String> = commands
        .iter()
        .map(|(id, _command)| *id)
        .chain(of_an_owner)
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
