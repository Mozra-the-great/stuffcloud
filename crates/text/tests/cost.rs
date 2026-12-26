//! What a text costs. Time and memory have to grow with its length and with nothing else, for every text: one that does not would
//! stop the server for as long as its sender likes.
//!
//! The parsers are written so that this holds, and these tests look for a mistake in that. They repeat short pieces that mean
//! something to Markdown, in the form `a a a … m b b b …`: whatever begins in the first part is looked for in the second one.

#![expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test"
)]

use std::time::{Duration, Instant};

use stuffcloud_text::{NewFile, Pictures, Text};

/// The largest text of an instance with the defaults. What a larger one costs is in proportion to it; `largest.rs` tries a few.
const TEXT_BYTES: usize = 2_000_000;
const FILE_BYTES: usize = 1_000_000;

fn text(contents: Vec<String>) -> Text {
    let files = (0..)
        .zip(contents)
        .map(|(number, content)| NewFile {
            name: format!("{number}.md"),
            language: Some("markdown".to_owned()),
            content,
        })
        .collect();
    Text::new("", files).unwrap()
}

/// How long the page takes, the shortest of a few times: other programs only make it longer.
fn time(content: &str, tries: usize) -> Duration {
    let text = text(vec![content.to_owned()]);
    (0..tries)
        .map(|_| {
            let start = Instant::now();
            assert_ne!(text.page(Pictures::Shown), "");
            start.elapsed()
        })
        .min()
        .unwrap()
}

/// `a`, `m` and `b`, with about `length` bytes.
fn repeated(a: &str, m: &str, b: &str, length: usize) -> String {
    let half = |piece: &str| piece.repeat(length.checked_div(2 * piece.len()).unwrap_or(0));
    format!("{}{m}{}", half(a), half(b))
}

/// Four times the length may take eight times as long. With the square it would be sixteen times. A text that takes only a moment is
/// not measured again: its time says nothing.
fn grows_with_its_length(a: &str, m: &str, b: &str) {
    const LENGTH: usize = 16_000;
    const MOMENT: Duration = Duration::from_millis(60);
    if time(&repeated(a, m, b, LENGTH), 1) < MOMENT || time(&repeated(a, m, b, LENGTH), 3) < MOMENT
    {
        return;
    }
    let short = time(&repeated(a, m, b, LENGTH), 5);
    let long = time(&repeated(a, m, b, LENGTH * 4), 3);
    assert!(
        long < short * 8,
        "{a:?} {m:?} {b:?}: {short:?}, then {long:?}"
    );
}

#[test]
fn repeated_pieces_take_time_in_proportion() {
    let pieces = [
        "",
        "- ",
        "> ",
        ">",
        "1. ",
        "-\n",
        " ",
        "\t",
        "\n",
        "b\n",
        " \n",
        "  - a\n",
        "*",
        "**a ",
        "a* ",
        "_a",
        "*_",
        "~~",
        "`",
        "`` ",
        "[",
        "![",
        "![a](https://a ",
        "](https://b)",
        "]",
        "[]",
        "[a](b '",
        "[a](b \"",
        "[a](",
        "](b)",
        "[a][b]",
        "[a]: b\n",
        "<",
        "<a ",
        "<https://a",
        "\\",
        "&",
        "&amp;",
        "a|",
        "|",
        "-|",
        "a|b\n",
        "```\n",
        "# ",
        "(",
        ")",
        "a",
    ];
    let middles = [
        "", "a", "\n", " ``` ", "\n\n", "\n-|-\n", "](b)", "    a\n", "<a \n",
    ];
    for (row, a) in pieces.into_iter().enumerate() {
        for (column, b) in pieces.into_iter().enumerate() {
            // The fuzz target `text_repeat` tries what is left out here.
            for m in ["", middles[(row + column) % middles.len()]] {
                grows_with_its_length(a, m, b);
            }
        }
    }
}

/// Texts of the usual largest size that make a parser look back, or fill up what is missing.
fn worst() -> Vec<String> {
    let half = FILE_BYTES / 2;
    let fill = |a: &str, m: &str, b: &str| {
        let mut text = repeated(a, m, b, FILE_BYTES - m.len());
        text.truncate(FILE_BYTES);
        text
    };
    let table = format!(
        "{}\n{}\n{}\n",
        "a|".repeat(362),
        "-|".repeat(362),
        "a\n".repeat(725)
    );
    vec![
        fill("- ", " ``` ", "\n"),
        fill("- ", "    a", "\n"),
        fill("", "[a](b '", "b\n"),
        fill("> ", "<a ", "b\n"),
        fill("- ", "a", "b\n"),
        fill(">", "a", "b\n"),
        fill("- > ", "a", "b\n"),
        fill("> ", "[a", "b\n"),
        fill("- ", "a|", "-|\n"),
        table.repeat(FILE_BYTES / table.len()),
        fill("a|", "\n", "-|"),
        fill("\n", "a|b\n-|-\n", "|a|b|\n"),
        fill("*a ", "", "a* "),
        fill("*", "a", "*"),
        fill("[", "", "](b)"),
        fill("![", "a", "](b)"),
        fill("![", "a", "](https://b)"),
        fill(
            "![a](https://b.example)",
            "",
            "![*`a`* <https://c>](https://b)\n\n",
        ),
        fill("[a][b]", "\n\n", "[b]: https://a.example/\n"),
        fill(
            "- - - - - - - - - - - - a\n",
            "",
            "> > > > > > > > > > > > a\n",
        ),
        fill("\\*", "", "&amp;"),
        fill("[a](((((((((((((((((((((((((((((((", "", "[a](b \"'"),
        fill(
            &format!("{}a{}", "[".repeat(99), "]".repeat(99)),
            "",
            "[r]: b\n",
        ),
        fill("[r]: b\n", "\n", &format!("[{}][] ", "a ".repeat(99))),
        fill(&format!("[a](https://{} ", "a".repeat(1_980)), "", "](<a "),
        defined("x&a", "[a]\n\n"),
        defined("javascript:a", "[a]"),
        defined("https://a.example/", "[a] "),
        defined(&format!("https://{}\u{200b}", "a".repeat(1_980)), "[a][a]"),
        defined("https://a", "![[a][a][a]](https://b.example)\n\n"),
        defined("https://a", "![a]"),
        format!(
            "[a]: {}\n\n{}",
            "x&".repeat(half / 2),
            "[a]".repeat(half / 3 - 3)
        ),
        "\u{202e}".repeat(FILE_BYTES / 3),
        " ".repeat(half) + &"\t".repeat(half),
    ]
}

/// One definition with an address that is as long as it can be, or nearly, made from `piece`. The rest of the file uses it.
fn defined(piece: &str, link: &str) -> String {
    let address = piece.repeat((2_000 / piece.len()).max(1));
    let start = format!("[a]: {address}\n\n");
    let count = (FILE_BYTES - start.len()) / link.len();
    start + &link.repeat(count)
}

/// What is written once and used often. The work for each use must not be the length of what is used, also when nothing is written
/// for it: that would still be in proportion to the length of the text, but a thousand times as slow.
#[test]
fn what_is_used_often_is_worked_out_once() {
    for piece in [
        "&a",
        "\\*",
        "&#x26;",
        "a",
        "ä",
        "(\\(",
        "https://a",
        "\u{200b}",
        "javascript:",
    ] {
        for link in [
            "[a]",
            "[a]\n\n",
            "[b][a]",
            "![[a]](https://b)",
            "![a]",
            "[a][]*",
            "|[a]",
            "> [a]\n",
        ] {
            let content = defined(piece, link);
            let content: String = content.chars().take(200_000).collect();
            let took = time(&content, 1);
            assert!(
                took < Duration::from_secs(3),
                "{piece:?} {link:?}: {took:?}"
            );
        }
    }
}

/// One text at a time, with two files of that size, in a debug build. A release build takes
/// about a tenth of a second for the slowest. The build that measures the coverage took more than six seconds on a runner of the CI,
/// and work that grows with the square of the length would take minutes: the limit is between the two.
#[test]
fn a_large_text_takes_a_moment() {
    for content in worst() {
        let start: String = content.chars().take(40).collect();
        let text = text(vec![content.clone(), content]);
        assert!(
            text.files()
                .iter()
                .map(|file| file.content().len())
                .sum::<usize>()
                <= TEXT_BYTES
        );
        for pictures in [Pictures::AsLinks, Pictures::Shown] {
            let time = Instant::now();
            let page = text.page(pictures);
            let took = time.elapsed();
            assert!(took < Duration::from_secs(20), "{start:?}: {took:?}");
            assert!(
                page.len() <= TEXT_BYTES * 8 + 2_500_000,
                "{start:?}: {}",
                page.len()
            );
        }
        #[cfg(target_os = "linux")]
        {
            // The most that this program has ever had, with its texts and pages.
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let most = status
                .lines()
                .find_map(|line| line.strip_prefix("VmHWM:"))
                .unwrap();
            let kilobytes: usize = most.trim().trim_end_matches(" kB").parse().unwrap();
            assert!(kilobytes < 200_000, "{start:?}: {kilobytes} kB");
        }
    }
}
