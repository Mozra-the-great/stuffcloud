//! What the body of a text costs in memory while it is read. A tree of everything in it takes up to ninety times its length, which one account could
//! ask for as often as it likes. This is a test program of its own, because it reads the peak of the whole process.
#![cfg(target_os = "linux")]
#![expect(clippy::unwrap_used, reason = "test code: a panic is a failed test")]

use stuffcloud_app::site_texts::parse_text;
use stuffcloud_app::text_shares::body_bytes;
use stuffcloud_core::text_settings::{KILOBYTE, MOST_TEXT_KILOBYTES};

/// The longest body that an admin can allow.
fn longest() -> usize {
    usize::try_from(body_bytes(u64::from(MOST_TEXT_KILOBYTES) * KILOBYTE)).unwrap()
}

/// The most memory this process ever had, in KiB.
fn peak() -> usize {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn a_body_takes_about_its_length() {
    let longest = longest();
    assert_eq!(longest, 30_262_144);
    // What reading one may take on top of the body: a copy of it, and what the memory allocator keeps.
    let allowed = 3 * longest / 1024;
    let largest = |start: &str, piece: &str, end: &str| {
        let times = (longest - start.len() - end.len()) / piece.len() - 1;
        format!(
            "{start}{}{piece}{end}",
            format!("{piece},").repeat(times / 2)
        )
    };
    let meta =
        r#"{"pictures":false,"once":false,"title":"","files":[{"name":"a","content":""}],"meta":["#;
    for (body, valid) in [
        (largest(meta, r#"{"":0}"#, "]}"), true),
        (largest(meta, "[0]", "]}"), true),
        (largest(meta, "0", "]}"), true),
        (
            largest(
                r#"{"pictures":false,"once":false,"title":"","files":["#,
                "0",
                "]}",
            ),
            false,
        ),
        (
            largest(
                r#"{"pictures":false,"once":false,"title":"","files":["#,
                r#"{"name":"","content":""}"#,
                "]}",
            ),
            true,
        ),
        (
            format!(
                r#"{{"pictures":false,"once":false,"title":"","files":"{}"}}"#,
                "x".repeat(30_000_000)
            ),
            false,
        ),
        (
            format!(
                r#"{{"pictures":false,"once":false,"title":"","files":[],"{}":0}}"#,
                "x".repeat(30_000_000)
            ),
            false,
        ),
    ] {
        let start = body.get(..60).unwrap().to_owned();
        let before = peak();
        assert_eq!(parse_text(body.as_bytes()).is_ok(), valid, "{start}");
        let grown = peak() - before;
        assert!(grown < allowed, "{start}: {grown} KiB more");
    }
}
