//! What the page of the largest text costs that an admin can allow (ADR 0067). A test program of its own, because it reads the peak of the whole
//! process. `cost.rs` has many more shapes, for texts of the usual size.

use std::time::{Duration, Instant};

use stuffcloud_text::limits::MAX_TEXT_BYTES;
use stuffcloud_text::{NewFile, Pictures, Text};

/// Those that took the most time, the most memory while they were read, and the largest pages (release build: 0.3 s, 150 MB and 52 MB).
#[test]
fn the_largest_text_takes_a_moment_and_a_few_times_its_size() {
    for (language, piece) in [
        ("markdown", "- - - - - - - - - - - - a\n"),
        ("markdown", "*"),
        ("markdown", "![a](https://b) "),
        ("rust", "1 "),
        ("python", "'''"),
        ("text", "&"),
    ] {
        let file = NewFile {
            name: "a".to_owned(),
            language: Some(language.to_owned()),
            content: piece.repeat(MAX_TEXT_BYTES / piece.len()),
        };
        let text = Text::new("", vec![file]).unwrap();
        let start = Instant::now();
        let page = text.page(Pictures::Shown);
        // The build that measures the coverage is about sixty times as slow as a release build.
        assert!(start.elapsed() < Duration::from_mins(1), "{piece:?}");
        assert!(page.len() < MAX_TEXT_BYTES * 6, "{piece:?}: {}", page.len());
        #[cfg(target_os = "linux")]
        {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let peak = status
                .lines()
                .find_map(|line| line.strip_prefix("VmHWM:"))
                .unwrap();
            let kilobytes: usize = peak.trim().trim_end_matches(" kB").parse().unwrap();
            assert!(kilobytes < 260_000, "{piece:?}: {kilobytes} kB");
        }
    }
}
