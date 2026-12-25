//! Repeats pieces of the input until they are a long Markdown file: `a a a … m b b b …`. Fails when its page takes too long or shows too many pictures. A parser
//! that reads a part of the text again for each of its marks is quick with the few kilobytes that a fuzzer makes, and takes minutes
//! for a megabyte.
#![no_main]

use std::time::{Duration, Instant};

use libfuzzer_sys::fuzz_target;
use stuffcloud_text::limits::MAX_PICTURES;
use stuffcloud_text::{NewFile, Pictures, Text};

/// Bytes of each half.
const HALF: usize = 100_000;

/// Bytes of an address in front of them.
const ADDRESS: usize = 1_990;

/// With the instrumentation of a fuzzer it takes a few hundredths of a second. With the square of the length it would be a minute.
const LONGEST: Duration = Duration::from_secs(2);

fuzz_target!(|data: &[u8]| {
    let input = String::from_utf8_lossy(data);
    let mut pieces = input.splitn(4, '\u{1f}');
    let [a, m, b, d] = [(); 4].map(|()| pieces.next().unwrap_or_default());
    let half = |piece: &str| piece.repeat(HALF.checked_div(piece.len()).unwrap_or(0));
    // An address that is long, which the rest can use with `[r]`.
    let definition = if d.is_empty() {
        String::new()
    } else {
        format!(
            "[r]: {}\n\n",
            d.repeat(ADDRESS.checked_div(d.len()).unwrap_or(0))
        )
    };
    let file = NewFile {
        name: "a.md".to_owned(),
        language: None,
        content: format!("{definition}{}{m}{}", half(a), half(b)),
    };
    let text = Text::new("", vec![file]).unwrap();
    let start = Instant::now();
    let page = text.page(Pictures::Shown);
    let took = start.elapsed();
    assert!(took < LONGEST, "{took:?}: {a:?} {m:?} {b:?} {d:?}");
    assert!(page.len() <= (2 * HALF + ADDRESS + 8 + m.len()) * 8 + 2_500_000);
    // A `<` of the text is escaped, so this is an element.
    assert!(page.matches("<img ").count() <= MAX_PICTURES);
});
