//! Repeats pieces of the input until they are a long Markdown file: `a a a … m b b b …`. Fails when its page takes too long. A parser
//! that reads a part of the text again for each of its marks is quick with the few kilobytes that a fuzzer makes, and takes minutes
//! for a megabyte.
#![no_main]

use std::time::{Duration, Instant};

use libfuzzer_sys::fuzz_target;
use stuffcloud_text::{NewFile, Text};

/// Bytes of each half.
const HALF: usize = 100_000;

/// With the instrumentation of a fuzzer it takes a few hundredths of a second. With the square of the length it would be a minute.
const LONGEST: Duration = Duration::from_secs(4);

fuzz_target!(|data: &[u8]| {
    let input = String::from_utf8_lossy(data);
    let mut pieces = input.splitn(3, '\u{1f}');
    let [a, m, b] = [(); 3].map(|()| pieces.next().unwrap_or_default());
    let half = |piece: &str| piece.repeat(HALF.checked_div(piece.len()).unwrap_or(0));
    let file = NewFile {
        name: "a.md".to_owned(),
        language: None,
        content: format!("{}{m}{}", half(a), half(b)),
    };
    let text = Text::new("", vec![file]).unwrap();
    let start = Instant::now();
    let page = text.page();
    let took = start.elapsed();
    assert!(took < LONGEST, "{took:?}: {a:?} {m:?} {b:?}");
    assert!(page.len() <= (2 * HALF + m.len()) * 8 + 2_500_000);
});
