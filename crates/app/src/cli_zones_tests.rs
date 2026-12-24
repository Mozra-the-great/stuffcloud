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
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://stuff.example.org")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&dir.path().join("stuffcloud.sqlite3")).unwrap();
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
fn wrong_arguments_print_the_usage() {
    let (_dir, env, db) = instance();
    let wrong: [&[&str]; 13] = [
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
    crate::stranded::tests::with_a_site(&db);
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
    crate::stranded::tests::with_a_site(&db);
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
