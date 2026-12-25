//! Tests of the `zone` commands and their parity with the `OpenAPI` document.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use stuffcloud_db::Database;

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, opened_command, run};
use crate::config::MapEnvironment;

fn call(args: &[&str], env: &MapEnvironment, input: &str) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = opened_command(
        env,
        |open| work(open, &args, &mut input.as_bytes()),
        &mut out,
        &mut err,
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap().trim_end().to_owned(),
    )
}

fn ok(args: &[&str], env: &MapEnvironment, input: &Value) -> Value {
    let (code, out, err) = call(args, env, &input.to_string());
    assert_eq!((code, err.as_str()), (EXIT_OK, ""), "{args:?}");
    serde_json::from_str(&out).unwrap()
}

fn failure(args: &[&str], env: &MapEnvironment, input: &Value) -> String {
    let (code, out, err) = call(args, env, &input.to_string());
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""), "{args:?}");
    err
}

fn instance() -> (tempfile::TempDir, MapEnvironment, Database) {
    let dir = tempfile::tempdir().unwrap();
    // Without one, every change comes with a warning (its test is in `cli.rs`).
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
    (dir, env, db)
}

fn defaults() -> Value {
    serde_json::to_value(stuffcloud_core::zone::Zone::default()).unwrap()
}

#[test]
fn the_operator_manages_zones() {
    let (_dir, env, db) = instance();
    let none = Value::Null;
    assert_eq!(ok(&["list"], &env, &none), json!({"zones": []}));
    assert_eq!(
        failure(&["get", "example.org"], &env, &none),
        "Not found (404): zone \"example.org\" does not exist"
    );
    let planned = ok(&["put", "example.org", "--dry-run"], &env, &defaults());
    assert_eq!(planned["result"], "created");
    assert_eq!(planned["dry_run"], true);
    assert_eq!(db.zones().unwrap(), []);

    let created = ok(
        &["put", "example.org", "--managed", "true"],
        &env,
        &defaults(),
    );
    assert_eq!(created["dry_run"], false);
    let meta = &created["resource"]["meta"];
    assert_eq!(meta["managed"], true);
    assert_eq!(meta["site_base"], "example.org");
    assert_eq!(
        meta["derived_names"],
        json!([{"name": "stuff", "from": "app", "address": "stuff.example.org"}])
    );
    let read = ok(&["get", "example.org"], &env, &none);
    assert_eq!(read, created["resource"]);
    assert_eq!(ok(&["list"], &env, &none), json!({"zones": [read]}));
    // What was read can be written back.
    let again = ok(&["put", "example.org"], &env, &read);
    assert_eq!(again["result"], "unchanged");

    let planned = ok(&["delete", "example.org", "--dry-run"], &env, &none);
    assert_eq!(planned["result"], "deleted");
    assert_eq!(db.zones().unwrap().len(), 1);
    let deleted = ok(&["delete", "example.org"], &env, &none);
    assert_eq!(deleted["dry_run"], false);
    assert_eq!(db.zones().unwrap(), []);
    let rows: Vec<(String, Option<String>)> = db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|row| row.kind == "zone")
        .map(|row| (row.action, row.actor))
        .collect();
    assert_eq!(
        rows,
        ["created", "managed.set", "deleted", "managed.cleared"]
            .map(|action| (action.to_owned(), None))
    );
}

#[test]
fn a_refusal_reads_like_the_one_of_the_api() {
    let (_dir, env, db) = instance();
    assert_eq!(
        failure(&["put", "Example.org"], &env, &defaults()),
        "Bad request (400): \"Example.org\" is not the domain of a zone: label 1: it has a character other than a-z, 0-9 or '-'"
    );
    let mut zone = defaults();
    zone["hosting_accounts"] = json!(["nobody"]);
    assert_eq!(
        failure(&["put", "example.org"], &env, &zone),
        "Validation failed (422): 1 invalid field\n  /hosting_accounts/0: no account has the login name \"nobody\""
    );
    crate::stranded::tests::with_a_site(&db);
    assert_eq!(
        failure(&["delete", "example.org"], &env, &Value::Null),
        "Sites in the way (409): 1 site is in the way of this change; nothing was written\n  garden.example.org (internal): its zone would be gone"
    );
}

#[test]
fn the_operator_releases_a_held_name() {
    let (_dir, env, db) = instance();
    crate::stranded::tests::with_a_site(&db);
    let ctx = operator_context(false);
    let site = stuffcloud_core::zone::Domain::parse("example.org").unwrap();
    let name = stuffcloud_core::Subdomain::parse("garden").unwrap();
    crate::stranded::tests::publish(&db, &site, &name, 1);
    crate::stranded::tests::delete(&db, &site, &name, &ctx);
    let none = Value::Null;
    let list = ["held-names", "example.org", "--limit", "5"];
    let held = ok(&list, &env, &none);
    let entry = &held["held_names"][0];
    assert_eq!(entry["address"], "garden.example.org");
    assert_eq!(entry["owner"], "alice");
    let after = ["held-names", "example.org", "--after", "garden"];
    assert_eq!(ok(&after, &env, &none), json!({"held_names": []}));
    assert_eq!(
        failure(&["held-names", "example.org", "--limit", "0"], &env, &none),
        "parameter \"limit\" must be a number from 1 to 200"
    );
    assert_eq!(
        failure(&["held-names", "example.net"], &env, &none),
        "Not found (404): zone \"example.net\" does not exist"
    );
    let release = ["release-name", "example.org", "garden"];
    let planned = ok(
        &["release-name", "example.org", "garden", "--dry-run"],
        &env,
        &none,
    );
    assert_eq!(planned, json!({"dry_run": true, "released": entry}));
    let done = ok(&release, &env, &none);
    assert_eq!(done, json!({"dry_run": false, "released": entry}));
    assert_eq!(ok(&list, &env, &none), json!({"held_names": []}));
    assert_eq!(
        failure(&release, &env, &none),
        "Not found (404): the name \"garden\" is not held in a zone \"example.org\""
    );
}

/// SF53: a former address of the app goes only with the flag, and the refusal says what that means.
#[test]
fn the_operator_releases_a_former_address_of_the_app() {
    let (_dir, env, db) = instance();
    let now = operator_context(false).now;
    db.hold_app_address("old.example.org", now).unwrap();
    db.hold_app_address("stuff.example.org", now).unwrap();
    let _zone = ok(&["put", "example.org"], &env, &defaults());
    let none = Value::Null;
    let release = ["release-name", "example.org", "old"];
    let why = "Former address of the app (409): this app was at old.example.org until a short time ago: whoever gets the name inherits the bookmarks and the saved passwords of the old app, and what browsers stored for it; to release it all the same, confirm that with former_app=true (on the host: --former-app)";
    assert_eq!(failure(&release, &env, &none), why);
    let dry = ["release-name", "example.org", "old", "--dry-run"];
    assert_eq!(failure(&dry, &env, &none), why);
    let dry = [&dry[..], &["--former-app"]].concat();
    assert_eq!(ok(&dry, &env, &none)["dry_run"], true);
    let done = ok(&[&release[..], &["--former-app"]].concat(), &env, &none);
    assert_eq!(done["released"]["former_app"], json!(["old.example.org"]));
    assert_eq!(done["released"].get("owner"), None);
    let list = ok(&["held-names", "example.org"], &env, &none);
    assert_eq!(list, json!({"held_names": []}));
    assert_eq!(
        failure(
            &["release-name", "example.org", "stuff", "--former-app"],
            &env,
            &none
        ),
        "Conflict (409): this app is at stuff.example.org; the address it has is never released"
    );
}

/// The commands see a former address of the app as the API does.
#[test]
fn a_former_address_of_the_app_is_shown() {
    let (_dir, env, db) = instance();
    let now = operator_context(false).now;
    db.hold_app_address("old.example.org", now).unwrap();
    let _zone = ok(&["put", "example.org"], &env, &defaults());
    let old = json!({"name": "old", "from": "former_app", "address": "old.example.org"});
    let zone = ok(&["get", "example.org"], &env, &Value::Null);
    assert_eq!(zone["meta"]["derived_names"][0], old);
    let list = ok(&["list"], &env, &Value::Null);
    assert_eq!(list["zones"][0]["meta"]["derived_names"][0], old);
}

#[test]
fn wrong_arguments_print_the_usage() {
    let (_dir, env, db) = instance();
    let wrong: [&[&str]; 23] = [
        &[],
        &["list", "x"],
        &["list", "--dry-run"],
        &["list", "--managed", "true"],
        &["get"],
        &["get", "example.org", "--dry-run"],
        &["get", "example.org", "--managed", "true"],
        &["put"],
        &["put", "example.org", "--managed", "yes"],
        &["put", "example.org", "--force"],
        &["delete"],
        &["delete", "example.org", "--managed", "false"],
        &["rename", "example.org"],
        &["held-names"],
        &["held-names", "example.org", "garden"],
        &["held-names", "example.org", "--dry-run"],
        &["held-names", "example.org", "--managed", "true"],
        &["list", "--limit", "5"],
        &["release-name", "example.org"],
        &[
            "release-name",
            "example.org",
            "garden",
            "--former-app",
            "--former-app",
        ],
        &["held-names", "example.org", "--former-app"],
        &["release-name", "example.org", "garden", "shed"],
        &["release-name", "example.org", "garden", "--managed", "true"],
    ];
    for args in wrong {
        let (code, out, _err) = call(args, &env, &defaults().to_string());
        assert_eq!((code, out.as_str()), (EXIT_USAGE, ""), "{args:?}");
    }
    assert_eq!(db.zones().unwrap(), []);
}

/// SPEC 10.5: every operation of the API on zones has its command.
#[test]
fn every_operation_on_zones_has_a_command() {
    let document = serde_json::to_value(crate::openapi::document()).unwrap();
    let mut documented = BTreeSet::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        if path.starts_with("/api/v1/zones") {
            for operation in item.as_object().unwrap().values() {
                let _new = documented.insert(operation["operationId"].as_str().unwrap().to_owned());
            }
        }
    }
    let commands = [
        ("listZones", "zone list"),
        ("getZone", "zone get <domain>"),
        (
            "putZone",
            "zone put <domain> [--managed <true|false>] [--dry-run] < <document>",
        ),
        ("deleteZone", "zone delete <domain> [--dry-run]"),
        (
            "listHeldNames",
            "zone held-names <domain> [--after <name>] [--limit <n>]",
        ),
        (
            "releaseHeldName",
            "zone release-name <domain> <name> [--former-app] [--dry-run]",
        ),
    ];
    let known: BTreeSet<String> = commands.iter().map(|(id, _)| (*id).to_owned()).collect();
    assert_eq!(documented, known);
    let words = |line: &[&str]| -> Vec<String> { line.iter().map(|w| (*w).to_owned()).collect() };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let _code = run(
        &words(&["help"]),
        &MapEnvironment::default(),
        &mut out,
        &mut err,
    );
    let usage = String::from_utf8(out).unwrap();
    for (id, command) in commands {
        assert!(usage.contains(&format!("| {command} |")), "{id}");
    }
    // The program knows the command.
    let (_dir, env, _db) = instance();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&words(&["zone", "list"]), &env, &mut out, &mut err);
    assert_eq!(code, EXIT_OK, "{}", String::from_utf8_lossy(&err));
}

/// ADR 0050: the app may not run, so the command makes the routes itself, and says when it could not.
#[test]
fn a_command_that_changes_a_zone_writes_the_routes() {
    let (dir, env, db) = instance();
    let routes = dir.path().join("routes");
    let env = env.with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap());
    let mut zone = defaults();
    zone["interstitial"] = json!(false);
    let put = ["put", "example.org"];
    let (code, out, err) = call(&put, &env, &zone.to_string());
    assert_eq!(code, EXIT_FAILURE);
    assert!(out.contains("\"created\""), "it is saved: {out}");
    let start = "the change is saved, but a site may still be served as it was";
    assert!(err.starts_with(start), "{err}");
    let reason = ": the directory of the routes cannot be read: ";
    assert!(err.contains(reason), "{err}");

    // The same again changes nothing, and is no success either.
    let (code, out, err) = call(&put, &env, &zone.to_string());
    assert_eq!(code, EXIT_FAILURE);
    assert!(out.contains("\"unchanged\""), "{out}");
    let start = "nothing had to be changed, but a site may still be served that should not be";
    assert!(err.starts_with(start) && err.contains(reason), "{err}");
    let (code, _, err) = call(&["delete", "example.net"], &env, "");
    assert_eq!(code, EXIT_FAILURE);
    assert!(err.contains(start), "{err}");
    // A question promises nothing.
    let (code, _, err) = call(
        &["put", "example.org", "--dry-run"],
        &env,
        &zone.to_string(),
    );
    assert_eq!(code, EXIT_OK, "{err}");

    std::fs::create_dir(&routes).unwrap();
    assert_eq!(ok(&put, &env, &zone)["result"], "unchanged");
    assert_eq!(
        ok(&["list"], &env, &Value::Null)["zones"][0]["interstitial"],
        false
    );
    let marker = routes.join("example.org/.no-interstitial");
    assert!(marker.exists(), "the command compares all the same");

    let site = routes.join("example.org/garden.internal-account");
    crate::stranded::tests::with_a_published_site(&db);
    zone["public_sites"] = json!(true);
    assert_eq!(ok(&put, &env, &zone)["result"], "updated");
    assert!(marker.exists() && site.exists());
    zone["enabled"] = json!(false);
    let mut planned = put.to_vec();
    planned.push("--dry-run");
    assert_eq!(ok(&planned, &env, &zone)["result"], "updated");
    assert!(site.exists());
    assert_eq!(ok(&put, &env, &zone)["result"], "updated");
    assert!(!marker.exists() && !site.exists());
}

/// SF54, on the host: the sites of a disabled account go, and the command fails while one may be left.
#[test]
fn a_command_that_disables_an_account_takes_its_sites_down() {
    let (dir, env, db) = instance();
    let routes = dir.path().join("routes");
    std::fs::create_dir(&routes).unwrap();
    let env = env.with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap());
    crate::stranded::tests::with_a_published_site(&db);
    let site = routes.join("example.org/garden.internal-account");
    let set = |state: &str| {
        let args = ["user", "put", "alice", "user", state].map(str::to_owned);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&args, &env, &mut out, &mut err);
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (code, text(out), text(err))
    };
    let (code, _, err) = set("active");
    assert_eq!((code, err.as_str()), (EXIT_OK, ""));
    assert!(site.exists());

    let away = dir.path().join("away");
    std::fs::rename(&routes, &away).unwrap();
    for start in ["the change is saved, ", "nothing had to be changed, "] {
        let (code, _, err) = set("disabled");
        assert_eq!(code, EXIT_FAILURE);
        assert!(err.starts_with(start), "{err}");
    }
    std::fs::rename(&away, &routes).unwrap();
    let (code, out, err) = set("disabled");
    assert_eq!((code, err.as_str()), (EXIT_OK, ""));
    assert!(out.contains("\"unchanged\""), "{out}");
    assert!(!site.exists());
    let (code, out, _) = set("active");
    assert_eq!(code, EXIT_OK);
    assert!(out.contains("\"sites_online\""), "{out}");
    assert!(site.exists());
}
