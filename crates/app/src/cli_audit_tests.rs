//! Tests of the `audit` command and its parity with the OpenAPI document.

use std::collections::BTreeSet;

use serde_json::Value;
use stuffcloud_db::Database;

use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, run};
use crate::config::{MapEnvironment, from_env};

fn call(args: &[&str], env: &MapEnvironment) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args, env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap().trim_end().to_owned(),
    )
}

#[test]
fn the_operator_reads_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&from_env(&env).unwrap().database_path()).unwrap();
    let _ = db.migrate().unwrap();
    let _ = db.bootstrap(&[], None, 1000).unwrap();
    db.record_security_event(None, "user.enabled", "user", "7", 2000)
        .unwrap();
    let list = |args: &[&str]| -> Value {
        let args: Vec<&str> = ["audit", "list"].iter().chain(args).copied().collect();
        let (code, out, err) = call(&args, &env);
        assert_eq!(code, EXIT_OK, "{args:?}: {err}");
        serde_json::from_str(&out).unwrap()
    };
    let first = list(&["--limit", "1"]);
    assert_eq!(first["next"], 2);
    assert_eq!(
        first["entries"],
        serde_json::json!([{
            "id": 2, "at": "1970-01-01T00:00:02Z", "action": "user.enabled",
            "kind": "user", "key": "7", "category": "security",
        }])
    );
    for filters in [
        &["--after", "2"][..],
        &[
            "--actor",
            "bootstrap",
            "--action",
            "bootstrap",
            "--kind",
            "instance",
        ],
        &["--key", "bootstrap", "--category", "resource"],
        &[
            "--from",
            "1970-01-01T00:00:01Z",
            "--until",
            "1970-01-01T00:00:02Z",
        ],
    ] {
        let page = list(filters);
        assert_eq!(page["entries"][0]["id"], 1, "{filters:?}");
        assert_eq!(page["entries"].as_array().unwrap().len(), 1);
    }
    let (code, out, err) = call(&["audit", "list", "--from", "yesterday"], &env);
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
    assert_eq!(
        err,
        "parameter \"from\" must be a time in UTC such as 2026-01-31T00:00:00Z"
    );
}

#[test]
fn what_is_no_command_prints_the_usage() {
    for args in [
        &["audit"][..],
        &["audit", "get"],
        &["audit", "list", "user"],
        &["audit", "list", "--dry-run"],
        &["audit", "list", "--search", "x"],
        &["audit", "list", "--key"],
        &["audit", "list", "--key", "1", "--key", "2"],
    ] {
        let (code, out, err) = call(args, &MapEnvironment::default());
        assert_eq!((code, out.as_str()), (EXIT_USAGE, ""), "{args:?}");
        assert!(err.starts_with("usage: "), "{args:?}");
    }
}

/// The one operation on the log, its host command, and an option for every parameter.
#[test]
fn the_command_takes_what_the_api_takes() {
    let document = serde_json::to_value(crate::openapi::document()).unwrap();
    let path = &document["paths"]["/api/v1/admin/audit"];
    let methods: Vec<&String> = path.as_object().unwrap().keys().collect();
    assert_eq!(methods, ["get"], "nothing writes or deletes a row");
    let documented: BTreeSet<&str> = path["get"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|parameter| parameter["name"].as_str().unwrap())
        .collect();
    let known: BTreeSet<&str> = stuffcloud_core::audit::PARAMETERS
        .iter()
        .map(|parameter| parameter.name)
        .collect();
    assert_eq!(documented, known);
    let (_code, usage, _err) = call(&["help"], &MapEnvironment::default());
    let command = usage
        .split(" | ")
        .find(|part| part.starts_with("audit list"))
        .unwrap();
    for name in known {
        assert!(command.contains(&format!("[--{name} ")), "{name}");
    }
}
