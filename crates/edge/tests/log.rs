//! What is logged. In a program of its own: a test without a subscriber that reaches the same lines first could hide them
//! (`crates/app/tests/callsite_interest.rs`).

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "clippy.toml allows these inside #[test] functions; the helpers here are only called from tests"
)]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use common::{ASK, fill, rest, send, start};
use stuffcloud_edge::logging::subscriber;
use stuffcloud_edge::server::LIMITS;
use stuffcloud_edge_db::FILE_NAME;
use tracing_subscriber::filter::LevelFilter;

/// What a subscriber wrote.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Log {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

/// All of it runs on the thread of the test, which has the subscriber.
#[tokio::test]
async fn the_log_says_nothing_about_who_and_where() {
    let log = Log::default();
    let writer = log.clone();
    let _guard =
        tracing::subscriber::set_default(subscriber(LevelFilter::DEBUG, true, move || {
            writer.clone()
        }));
    let edge = start(LIMITS).await;
    let _asked = rest(send(edge.address, ASK).await).await;
    let form = "password=canary-word";
    let unlock = format!(
        "POST /.stuffcloud/unlock?canary-query HTTP/1.1\r\nHost: open.example.org\r\nOrigin: https://open.example.org\r\nX-Forwarded-For: 192.0.2.77\r\nCookie: __Host-stuffcloud-site=canary-cookie\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
        form.len()
    );
    assert!(
        rest(send(edge.address, &unlock).await)
            .await
            .starts_with("HTTP/1.1 503")
    );
    // Whoever has no address is worth one line, not one for each request.
    let unnamed = unlock.replace("X-Forwarded-For: 192.0.2.77\r\n", "");
    for _ in 0..2 {
        let _closed = rest(send(edge.address, &unnamed).await).await;
    }
    // There is no directory for reports.
    let form = "reason=other&note=canary-note";
    let report = format!(
        "POST /.stuffcloud/report HTTP/1.1\r\nHost: canary.example.org\r\nOrigin: https://canary.example.org\r\nX-Forwarded-For: 192.0.2.77\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
        form.len()
    );
    for _ in 0..2 {
        let answer = rest(send(edge.address, &report).await).await;
        assert!(answer.starts_with("HTTP/1.1 503"));
    }
    let _nothing = rest(
        send(
            edge.address,
            "GET /canary-path HTTP/1.1\r\nHost: canary-host.example.org\r\n\r\n",
        )
        .await,
    )
    .await;
    std::fs::remove_file(edge.directory.path().join(FILE_NAME)).unwrap();
    for _ in 0..2 {
        let _closed = rest(send(edge.address, ASK).await).await;
    }
    fill(edge.directory.path());
    for _ in 0..2 {
        let _open = rest(send(edge.address, ASK).await).await;
    }
    let _before = edge.stop.send_replace(true);
    edge.done.await.unwrap();
    let text = log.text();
    for word in [
        "canary",
        "example.org",
        "192.0.2.77",
        "127.0.0.1",
        "no hash",
    ] {
        assert!(!text.contains(word));
    }
    // A form is worth a line in every log, a file of a site only when somebody looks for a mistake.
    for (request, level) in [
        ("unlock", "INFO"),
        ("report", "INFO"),
        ("authorize", "DEBUG"),
        ("nothing", "DEBUG"),
    ] {
        let request = format!(r#""request":"{request}""#);
        let level = format!(r#""level":"{level}""#);
        let mut lines = text.lines().filter(|line| line.contains(&request));
        assert!(lines.all(|line| line.contains(&level)), "{text}");
    }
    let count = |what: &str| text.matches(what).count();
    assert_eq!(
        count(r#""request":"authorize","status":401,"ms":"#),
        3,
        "{text}"
    );
    assert_eq!(count(r#""request":"unlock","status":503"#), 3, "{text}");
    assert_eq!(count(r#""request":"nothing","status":404"#), 1, "{text}");
    assert_eq!(count("a password could not be checked"), 3);
    assert_eq!(count(r#""request":"report","status":503"#), 2, "{text}");
    assert_eq!(count("a report about a site was lost"), 1);
    assert_eq!(count("STUFFCLOUD_EDGE_REPORTS_DIR is not set"), 1);
    assert_eq!(count("nobody can tell the visitors apart"), 1);
    assert_eq!(
        count("the file of the app cannot be read"),
        1,
        "once, not for each request"
    );
    assert_eq!(count("the file of the app can be read again"), 1);
    assert!(text.contains(r#""side":"internet""#));
}

#[test]
fn the_level_and_the_format_of_the_log_are_configurable() {
    let lines = |level, json| {
        let log = Log::default();
        let writer = log.clone();
        tracing::subscriber::with_default(subscriber(level, json, move || writer.clone()), || {
            tracing::debug!(target: "stuffcloud_edge", "own debug");
            tracing::info!(target: "stuffcloud_edge", "own info");
            tracing::info!(target: "hyper", "foreign info");
            tracing::warn!(target: "hyper", "foreign warning");
        });
        log.text()
    };
    let said = |text: &str| {
        ["own debug", "own info", "foreign info", "foreign warning"].map(|line| text.contains(line))
    };
    let info = lines(LevelFilter::INFO, true);
    assert_eq!(said(&info), [false, true, false, true]);
    assert!(info.starts_with('{'));
    let debug = lines(LevelFilter::DEBUG, false);
    assert_eq!(said(&debug), [true, true, false, true]);
    assert!(!debug.starts_with('{'));
    assert_eq!(said(&lines(LevelFilter::ERROR, true)), [false; 4]);
}
