//! Tests of the `report` and `site-block` commands and their parity with the `OpenAPI` document.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use stuffcloud_core::site_report::{Reason, Report, ReportId};
use stuffcloud_db::Database;

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, opened_command, run};
use crate::cli_sites::tests::instance;
use crate::config::MapEnvironment;

fn call(args: &[&str], input: &str, env: &MapEnvironment) -> (u8, String, String) {
    let words: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (command, rest) = words.split_first().unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = opened_command(
        env,
        |open| match command.as_str() {
            "report" => report(open, Intake::On, rest, &mut input.as_bytes()),
            "blocklist" => crate::cli_blocklist::work(open, rest, &mut input.as_bytes()),
            _ => site_block(open, rest, &mut input.as_bytes()),
        },
        &mut out,
        &mut err,
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap().trim_end().to_owned(),
    )
}

fn ok(args: &[&str], input: &str, env: &MapEnvironment) -> Value {
    let (code, out, err) = call(args, input, env);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""), "{args:?}");
    serde_json::from_str(&out).unwrap()
}

fn refused(args: &[&str], input: &str, env: &MapEnvironment) -> String {
    let (code, out, err) = call(args, input, env);
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""), "{args:?}");
    err
}

fn report_garden(db: &Database, number: u128) {
    let report = Report {
        host: "garden.example.org".to_owned(),
        reason: Reason::Phishing,
        note: "It asks for <b>my</b> card.".to_owned(),
        at: 1_800_000_000_000,
    };
    let id = ReportId::from_bytes(number.to_be_bytes());
    let _taken = db.take_report(id, &report, i64::MAX).unwrap();
}

/// The rows of the audit log about reports and blocks.
fn actions(db: &Database) -> Vec<(String, String, Option<String>)> {
    let rows = db.audit_log().unwrap().into_iter();
    rows.filter(|row| row.action.starts_with("report.") || row.action.starts_with("site."))
        .map(|row| (row.action, row.key, row.actor))
        .collect()
}

#[test]
fn the_operator_takes_a_site_down_and_ends_that() {
    let (dir, env, db) = instance();
    report_garden(&db, 1);
    let list = ok(&["report", "list"], "", &env);
    assert_eq!(list["intake"], "on");
    assert_eq!(list["cases"][0]["address"], "garden.example.org");
    assert_eq!(list["cases"][0]["reports"], Value::Null);
    assert_eq!(list["cases"][0]["site"]["owner"], "alice");
    assert_eq!(list["next"], Value::Null);
    let case = ok(&["report", "get", "1"], "", &env);
    assert_eq!(
        case["reports"][0]["note"],
        json!("It asks for <b>my</b> card.")
    );
    let trial = ["report", "handle", "1", "--dry-run"];
    let form = r#"{"take_down":true,"note":"a copy of a bank"}"#;
    let done = ok(&trial, form, &env);
    assert_eq!(done["dry_run"], true);
    assert_eq!(done["case"]["handling"]["taken_down"], true);
    assert_eq!(ok(&["site-block", "list"], "", &env), json!({"sites": []}));
    let served = dir.path().join("served").join("example.org");
    let is_served = || {
        std::fs::read_dir(&served).is_ok_and(|mut files| {
            files.any(|file| !file.unwrap().file_name().to_string_lossy().starts_with('.'))
        })
    };
    let done = ok(&["report", "handle", "1"], form, &env);
    assert_eq!(done["dry_run"], false);
    assert_eq!(done["case"]["handling"]["note"], "a copy of a bank");
    // What the web server serves follows at once.
    assert!(!is_served());
    let blocked = ok(&["site-block", "list"], "", &env);
    assert_eq!(blocked["sites"][0]["address"], "garden.example.org");
    assert_eq!(blocked["sites"][0]["state"], "published");
    let site = crate::sites::admin_read(&db, 1).unwrap();
    assert_eq!(
        json!(site.meta.blocked_since),
        blocked["sites"][0]["blocked_since"]
    );
    // A moderator who has seen the site knows its address and not its number.
    let read = ok(&["site-block", "get", "Garden.example.org"], "", &env);
    assert_eq!(read, ok(&["site-block", "get", "1"], "", &env));
    let form = json!({"note": "a", "message": "b", "appeal_note": "", "block_content": false});
    let put = ["site-block", "put", "garden.example.org", "--dry-run"];
    assert_eq!(ok(&put, &form.to_string(), &env)["result"], "updated");
    let trial = ok(&["site-block", "remove", "1", "--dry-run"], "", &env);
    assert_eq!(trial["dry_run"], true);
    assert_eq!(trial["site"]["blocked_since"], Value::Null);
    assert!(!is_served());
    let ended = ok(&["site-block", "remove", "1"], "", &env);
    assert_eq!(
        (&ended["dry_run"], &ended["site"]["owner"]),
        (&json!(false), &json!("alice"))
    );
    assert!(is_served());
    let handled = ok(&["report", "list", "--state", "handled"], "", &env);
    assert_eq!(handled["cases"][0]["id"], 1);
    let actions = actions(&db);
    for action in ["report.handled", "site.blocked", "site.released"] {
        let row = actions.iter().find(|(name, _, _)| name == action).unwrap();
        assert_eq!((row.1.as_str(), row.2.as_deref()), ("1", None));
    }
}

#[test]
fn what_is_refused() {
    let (_dir, env, db) = instance();
    report_garden(&db, 1);
    for (args, form, message) in [
        (
            &["report", "list", "--state", "closed"][..],
            "",
            "parameter \"state\" must be open or handled",
        ),
        (
            &["site-block", "list", "--limit", "0"],
            "",
            "parameter \"limit\" must be a number from 1 to 200",
        ),
        (&["report", "get", "2"], "", "report \"2\" does not exist"),
        (&["report", "get", "x"], "", "report \"x\" does not exist"),
        (
            &["report", "handle", "2"],
            r#"{"take_down":false}"#,
            "report \"2\" does not exist",
        ),
        (
            &["report", "handle", "x"],
            r#"{"take_down":false}"#,
            "report \"x\" does not exist",
        ),
        (&["report", "handle", "1"], "{", "not valid JSON"),
        (&["report", "handle", "1"], "{}", "take_down"),
        (
            &["site-block", "remove", "1"],
            "",
            "there is no blocked site 1",
        ),
        (
            &["site-block", "remove", "x"],
            "",
            "site \"x\" does not exist",
        ),
        (
            &["site-block", "remove", "shed.example.org"],
            "",
            "site \"shed.example.org\" does not exist",
        ),
    ] {
        let said = refused(args, form, &env);
        assert!(said.contains(message), "{args:?}: {said}");
    }
    let close = r#"{"take_down":false}"#;
    let _closed = ok(&["report", "handle", "1"], close, &env);
    let said = refused(&["report", "handle", "1"], close, &env);
    assert!(said.contains("somebody has dealt with these reports already"));
    let wrong: [&[&str]; 19] = [
        &["report", "ban-owner"],
        &["report", "ban-owner", "1", "--limit", "5"],
        &["site-block", "get", "1", "--dry-run"],
        &["site-block", "put"],
        &["site-block", "put", "1", "--limit", "5"],
        &["report"],
        &["report", "list", "1"],
        &["report", "list", "--dry-run"],
        &["report", "list", "--host", "a"],
        &["report", "get"],
        &["report", "get", "1", "--dry-run"],
        &["report", "get", "1", "--limit", "5"],
        &["report", "handle"],
        &["report", "handle", "1", "--limit", "5"],
        &["site-block"],
        &["site-block", "list", "--state", "open"],
        &["site-block", "list", "--dry-run"],
        &["site-block", "remove"],
        &["site-block", "remove", "1", "--limit", "5"],
    ];
    for args in wrong {
        let (code, out, _err) = call(args, "", &env);
        assert_eq!((code, out.as_str()), (EXIT_USAGE, ""), "{args:?}");
    }
}

#[test]
fn the_pages_of_the_lists() {
    let (_dir, env, db) = instance();
    report_garden(&db, 1);
    let next = ok(&["report", "list", "--after", "1"], "", &env);
    assert_eq!(next["cases"], json!([]));
    let form = r#"{"take_down":true}"#;
    let _done = ok(&["report", "handle", "1"], form, &env);
    let next = ok(&["site-block", "list", "--after", "1"], "", &env);
    assert_eq!(next["sites"], json!([]));
}

#[test]
fn the_operator_blocks_by_hand_and_says_why() {
    let (_dir, env, db) = instance();
    let form = r#"{"note":"a bank","message":"Please write to us.","appeal_note":"","block_content":false}"#;
    let trial = ok(&["site-block", "put", "1", "--dry-run"], form, &env);
    assert_eq!(
        (&trial["dry_run"], &trial["result"]),
        (&json!(true), &json!("created"))
    );
    assert_eq!(ok(&["site-block", "list"], "", &env), json!({"sites": []}));
    let written = ok(&["site-block", "put", "1"], form, &env);
    let read = ok(&["site-block", "get", "1"], "", &env);
    assert_eq!(written["resource"], read);
    assert_eq!(read["note"], "a bank");
    assert_eq!(read["meta"]["site"]["owner"], "alice");
    let site = crate::sites::admin_read(&db, 1).unwrap();
    assert_eq!(
        site.meta.blocked_message.as_deref(),
        Some("Please write to us.")
    );
    let said = refused(&["site-block", "put", "1"], r#"{"note":""}"#, &env);
    assert!(said.contains("block_content"), "{said}");
    let said = refused(&["site-block", "put", "9"], form, &env);
    assert!(said.contains("site \"9\" does not exist"), "{said}");
    let said = refused(&["site-block", "get", "9"], "", &env);
    assert!(said.contains("there is no blocked site 9"), "{said}");
}

#[test]
fn the_operator_bans_the_owner_of_a_reported_site() {
    let (_dir, env, db) = instance();
    report_garden(&db, 1);
    let form = r#"{"reason":"the third one"}"#;
    let trial = ok(&["report", "ban-owner", "1", "--dry-run"], form, &env);
    assert_eq!(
        (&trial["result"], &trial["dry_run"]),
        (&json!("updated"), &json!(true))
    );
    let banned = ok(&["report", "ban-owner", "1"], form, &env);
    assert_eq!(banned["case"]["ban"]["reason"], "the third one");
    assert_eq!(banned["sites_offline"], 1);
    let again = ok(&["report", "ban-owner", "1"], form, &env);
    assert_eq!(again["result"], "unchanged");
    let said = refused(&["report", "ban-owner", "1"], r#"{"reason":" "}"#, &env);
    assert!(said.contains("say why"), "{said}");
    let said = refused(&["report", "ban-owner", "7"], form, &env);
    assert!(said.contains("report \"7\" does not exist"), "{said}");
}

/// SPEC 10.5: every operation of the API has its command.
#[test]
fn every_operation_of_moderators_has_a_command() {
    let commands = [
        (
            "listReports",
            "report list [--state open|handled] [--after <id>] [--limit <n>]",
        ),
        ("getReport", "report get <id>"),
        (
            "handleReport",
            "report handle <id> [--dry-run] < <document>",
        ),
        (
            "listSiteBlocks",
            "site-block list [--appealed <true|false>] [--after <id>] [--limit <n>]",
        ),
        ("getSiteBlock", "site-block get <id|address>"),
        (
            "putSiteBlock",
            "site-block put <id|address> [--dry-run] < <document>",
        ),
        ("endSiteBlock", "site-block remove <id|address> [--dry-run]"),
        (
            "banReportedOwner",
            "report ban-owner <id> [--dry-run] < <document>",
        ),
        (
            "listBlocklist",
            "blocklist list [--kind <kind>] [--after <id>] [--limit <n>]",
        ),
        ("getBlocklistEntry", "blocklist get <entry>"),
        (
            "putBlocklistEntry",
            "blocklist put <entry> [--managed <true|false>] [--dry-run] < <document>",
        ),
        (
            "deleteBlocklistEntry",
            "blocklist remove <entry> [--dry-run]",
        ),
        ("allowSiteContent", "blocklist remove-site <id> [--dry-run]"),
    ];
    let document = serde_json::to_value(crate::openapi::document()).unwrap();
    let documented: BTreeSet<&str> = document["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|item| item.as_object().unwrap().values())
        .filter(|operation| operation["tags"] == json!(["moderation"]))
        .map(|operation| operation["operationId"].as_str().unwrap())
        .collect();
    let known: BTreeSet<&str> = commands.iter().map(|(id, _command)| *id).collect();
    assert_eq!(documented, known);
    let whole = |args: &[&str], env: &MapEnvironment| {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&args, env, &mut out, &mut err);
        assert_eq!(code, EXIT_OK, "{}", String::from_utf8_lossy(&err));
        String::from_utf8(out).unwrap()
    };
    let usage = whole(&["help"], &MapEnvironment::default());
    for (id, command) in commands {
        assert!(usage.contains(&format!("| {command} |")), "{id}");
    }
    // The program knows the commands, and says whether reports arrive.
    let (dir, env, _db) = instance();
    // Only the list of all sites has the one that is not blocked.
    assert!(whole(&["site", "list"], &env).contains("garden"));
    assert!(whole(&["site-block", "list"], &env).contains("\"sites\": []"));
    assert!(whole(&["blocklist", "list"], &env).contains("\"entries\": []"));
    assert!(whole(&["report", "list"], &env).contains("\"intake\": \"off\""));
    let reports = dir.path().join("reports");
    let with = env.with("STUFFCLOUD_EDGE_REPORTS_DIR", reports.to_str().unwrap());
    assert!(whole(&["report", "list"], &with).contains("\"intake\": \"failing\""));
    std::fs::create_dir(&reports).unwrap();
    assert!(whole(&["report", "list"], &with).contains("\"intake\": \"on\""));
}
