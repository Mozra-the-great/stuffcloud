//! What a JSON body costs in memory (#532). A tree of everything in it took a hundred times its length, and nobody had to log in for that.
//! This is a test program of its own, because it reads the peak of the whole process, and Linux only, which is what says it.
#![cfg(target_os = "linux")]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test, and the helpers outside #[test] functions are test code too"
)]

#[path = "integration/common.rs"]
#[expect(dead_code, reason = "the integration tests use the rest of it")]
mod common;

use axum::body::Body;
use axum::http::Request;
use stuffcloud_core::account::LoginRequest;
use stuffcloud_core::body::{parse_action, parse_writable};
use stuffcloud_core::settings::ReservedNames;
use stuffcloud_core::smtp::Smtp;
use tower::ServiceExt as _;

use common::{Policy, TestApp, csrf_headers};

const MIB: usize = 1024 * 1024;
/// How many come at once.
const REQUESTS: usize = 64;

/// The most memory that this process had since [`forget_peak`], in bytes.
fn peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .unwrap();
    let number = line.trim().strip_suffix(" kB").unwrap();
    number.parse::<usize>().unwrap() * 1024
}

fn forget_peak() {
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
}

/// `start`, as many `piece` as fit into `length` bytes, and `end`.
fn filled(start: &str, piece: &str, end: &str, length: usize) -> String {
    let times = (length - start.len() - end.len() - piece.len()) / (piece.len() + 1);
    let pieces = format!("{piece},").repeat(times);
    format!("{start}{pieces}{piece}{end}")
}

/// The shapes with the most values for a byte.
const PIECES: [&str; 5] = [r#"{"":0}"#, "[0]", "[]", "0", r#""""#];

const LOGIN: &str = r#"{"login":"nobody","password":"p""#;
const SMTP: &str = r#"{"host":"h","port":1,"security":"none","username":null,"from":"a@example.com","from_name":null"#;

/// The reader alone, with bodies of a megabyte, which is more than any route takes.
fn the_reader_needs_a_few_megabytes() {
    for piece in PIECES {
        for (start, end) in [
            // Skipped, unknown, of a wrong type, too many, and in a field with a secret, which is read as a tree.
            (r#"{"names":[],"meta":["#.to_owned(), "]}"),
            (r#"{"names":[],"x":["#.to_owned(), "]}"),
            (r#"{"names":["#.to_owned(), "]}"),
            (format!(r#"{LOGIN},"x":["#), "]}"),
            (r#"{"password":"p","login":["#.to_owned(), "]}"),
            (format!(r#"{SMTP},"password":["#), "]}"),
            (format!(r#"{SMTP},"password":{{"value":["#), "]}}"),
        ] {
            let body = filled(&start, piece, end, MIB);
            forget_peak();
            let before = peak();
            let read = if start.starts_with(LOGIN) || start.contains("\"login\"") {
                parse_action::<LoginRequest>(body.as_bytes()).is_ok()
            } else if start.starts_with(SMTP) {
                parse_writable::<Smtp>(body.as_bytes()).is_ok()
            } else {
                parse_writable::<ReservedNames>(body.as_bytes()).is_ok()
            };
            let more = peak().saturating_sub(before);
            assert_eq!(read, start.contains("meta"), "{start}");
            // The code of the reader itself is loaded with the first body, and that of a debug build is large.
            assert!(
                more < 8 * MIB,
                "{start}{piece}: {more} bytes more at the peak"
            );
        }
    }
}

/// One text that fills the body, of the character that gets longest in a message: where a rule, a list or the type refuses it.
fn a_long_text_is_not_repeated() {
    for (start, end) in [
        (r#"{"names":[""#, r#""]}"#),
        (r#"{"names":[],"meta":""#, r#""}"#),
        (r#"{"names":[],"x":""#, r#""}"#),
        (r#"{"names":""#, r#""}"#),
    ] {
        let text = "\u{7f}".repeat(MIB - start.len() - end.len());
        let body = format!("{start}{text}{end}");
        forget_peak();
        let before = peak();
        let read = parse_writable::<ReservedNames>(body.as_bytes());
        let more = peak().saturating_sub(before);
        assert_eq!(read.is_ok(), start.contains("meta"), "{start}");
        let answer = read.map_or_else(|error| error.to_string(), |_read| String::new());
        assert!(answer.len() < 1000, "{start}: {}", answer.len());
        // `serde` makes its message of a text where a list has to be out of all of it, before it is cut.
        let most = if start == r#"{"names":""# { 32 } else { 8 };
        assert!(more < most * MIB, "{start}: {more} bytes more at the peak");
    }
}

/// `count` requests at once, each with `body`; the most memory they took, and the status of each.
async fn at_once(app: &TestApp, path: &str, body: &str, count: usize) -> (usize, Vec<u16>) {
    forget_peak();
    let before = peak();
    let mut open = Vec::new();
    for _ in 0..count {
        let mut request = Request::builder()
            .method(if path.contains("settings") {
                "PUT"
            } else {
                "POST"
            })
            .uri(path)
            .header("content-type", "application/json");
        for (name, value) in csrf_headers() {
            request = request.header(name, value);
        }
        let request = request.body(Body::from(body.to_owned())).unwrap();
        open.push(tokio::spawn(app.router.clone().oneshot(request)));
    }
    let mut answers = Vec::new();
    for reply in open {
        answers.push(reply.await.unwrap().unwrap().status().as_u16());
    }
    (peak().saturating_sub(before), answers)
}

/// One test, so that nothing else is in the peak.
#[test]
fn a_json_body_takes_about_its_length() {
    the_reader_needs_a_few_megabytes();
    a_long_text_is_not_repeated();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(8)
        .enable_all()
        .build()
        .unwrap();
    let app = {
        let _inside = runtime.enter();
        TestApp::new(Policy::AllowAll)
    };
    for piece in PIECES {
        // Without a login: 64 bodies of a megabyte are 64 megabytes that the client has to send, and this test holds them.
        for (length, status) in [(16 * 1024, 422), (MIB, 413)] {
            let body = filled(&format!(r#"{LOGIN},"x":["#), piece, "]}", length);
            let (more, answers) =
                runtime.block_on(at_once(&app, "/api/v1/auth/login", &body, REQUESTS));
            assert_eq!(answers, [status; REQUESTS], "{piece}, {length}");
            let sent = REQUESTS * length;
            assert!(
                more < sent + 24 * MIB,
                "{piece}, {length}: {more} bytes more"
            );
        }
        // With one: the names of an admin.
        let length = 512 * 1024;
        for (start, status) in [(r#"{"names":[],"meta":["#, 200), (r#"{"names":["#, 422)] {
            let body = filled(start, piece, "]}", length);
            let path = "/api/v1/settings/reserved-names?dry_run=true";
            let (more, answers) = runtime.block_on(at_once(&app, path, &body, REQUESTS));
            assert_eq!(answers, [status; REQUESTS], "{start}{piece}");
            // Each is there as it was sent and as it was read.
            let sent = 2 * REQUESTS * length;
            assert!(more < sent + 32 * MIB, "{start}{piece}: {more} bytes more");
        }
    }
}
