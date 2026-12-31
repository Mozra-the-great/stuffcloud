//! Tests of the `blocklist` commands; that every operation has one is tested with those of the moderators (`cli_reports_tests.rs`).

use serde_json::{Value, json};

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, opened_command};
use crate::cli_sites::tests::instance;
use crate::config::MapEnvironment;

fn call(args: &[&str], input: &str, env: &MapEnvironment) -> (u8, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = opened_command(
        env,
        |open| work(open, &args, &mut input.as_bytes()),
        &mut out,
        &mut err,
    );
    let said = if code == EXIT_OK { out } else { err };
    (code, String::from_utf8(said).unwrap())
}

fn ok(args: &[&str], input: &str, env: &MapEnvironment) -> Value {
    let (code, said) = call(args, input, env);
    assert_eq!(code, EXIT_OK, "{args:?}: {said}");
    serde_json::from_str(&said).unwrap()
}

const PATH: &str = "path:*/wp-login.html";
const FORM: &str = r#"{"reason":"a kit","site":null}"#;

#[test]
fn the_operator_keeps_the_list() {
    let (_dir, env, db) = instance();
    let trial = ok(&["put", PATH, "--dry-run"], FORM, &env);
    assert_eq!(
        (&trial["result"], &trial["dry_run"]),
        (&json!("created"), &json!(true))
    );
    let written = ok(&["put", PATH, "--managed", "true"], FORM, &env);
    assert_eq!(written["resource"]["meta"]["managed"], true);
    let read = ok(&["get", PATH], "", &env);
    assert_eq!(
        (&read["entry"], &read["kind"]),
        (&json!(PATH), &json!("path"))
    );
    assert_eq!(
        (&read["reason"], &read["site"]),
        (&json!("a kit"), &json!(null))
    );
    let list = ok(&["list", "--kind", "path", "--limit", "1"], "", &env);
    assert_eq!(list["entries"], json!([read]));
    assert_eq!(
        list["counts"],
        json!([
            {"kind": "sha256", "count": 0, "most": 10_000},
            {"kind": "path", "count": 1, "most": 100},
            {"kind": "text", "count": 0, "most": 50},
        ])
    );
    assert_eq!(
        ok(&["list", "--kind", "text"], "", &env)["entries"],
        json!([])
    );
    assert_eq!(
        ok(&["remove", PATH, "--dry-run"], "", &env)["result"],
        "deleted"
    );
    assert_eq!(ok(&["remove", PATH], "", &env)["dry_run"], false);
    assert_eq!(ok(&["list"], "", &env)["entries"], json!([]));
    let actions: Vec<String> = db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|row| row.kind == "blocklist-entry")
        .map(|row| row.action)
        .collect();
    assert_eq!(
        actions,
        ["created", "managed.set", "deleted", "managed.cleared"]
    );
}

#[test]
fn what_came_from_a_site_goes_at_once() {
    let (_dir, env, _db) = instance();
    let _one = ok(&["put", PATH], r#"{"reason":"a","site":7}"#, &env);
    let _two = ok(&["put", "text:evil.example"], FORM, &env);
    let trial = ok(&["remove-site", "7", "--dry-run"], "", &env);
    assert_eq!(trial, json!({"dry_run": true, "removed": 1}));
    assert_eq!(ok(&["remove-site", "7"], "", &env)["removed"], 1);
    assert_eq!(ok(&["remove-site", "7"], "", &env)["removed"], 0);
    let list = ok(&["list"], "", &env);
    assert_eq!(list["entries"].as_array().unwrap().len(), 1);
}

#[test]
fn what_is_refused() {
    let (_dir, env, _db) = instance();
    for (args, form, message) in [
        (
            &["put", "regex:.*"][..],
            FORM,
            "begins with sha256:, path: or text:",
        ),
        (&["put", PATH], r#"{"reason":"","site":null}"#, "say why"),
        (&["put", PATH], "{", "not valid JSON"),
        (&["get", PATH], "", "does not exist"),
        (&["remove", PATH], "", "does not exist"),
        (&["remove-site", "x"], "", "site \"x\" does not exist"),
        (
            &["list", "--kind", "md5"],
            "",
            "must be sha256, path or text",
        ),
    ] {
        let (code, said) = call(args, form, &env);
        assert_eq!(code, EXIT_FAILURE, "{args:?}");
        assert!(said.contains(message), "{args:?}: {said}");
    }
    for args in [
        &[][..],
        &["list", "1"],
        &["list", "--dry-run"],
        &["get"],
        &["get", PATH, "--dry-run"],
        &["put"],
        &["put", PATH, "--limit", "1"],
        &["put", PATH, "--managed", "yes"],
        &["remove", PATH, "--limit", "1"],
        &["remove-site"],
        &["list", "--managed", "true"],
    ] {
        assert_eq!(call(args, FORM, &env).0, EXIT_USAGE, "{args:?}");
    }
}
