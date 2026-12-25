//! Whatever is sent, the page is what the strict reader allows, and it shows what was sent.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test"
)]

mod strict;

use proptest::prelude::*;
use strict::{read, shown};
use stuffcloud_text::language::LANGUAGES;
use stuffcloud_text::{NewFile, Pictures, Text};

/// Pieces that mean something to HTML, to Markdown or to a language, and any other character.
fn content() -> impl Strategy<Value = String> {
    let marks = prop::sample::select(vec![
        "<",
        ">",
        "&",
        "\"",
        "'",
        "`",
        "```",
        "\n",
        "\r",
        "\r\n",
        "\t",
        " ",
        "    ",
        "/",
        "\\",
        "*",
        "**",
        "_",
        "~~",
        "[",
        "]",
        "(",
        ")",
        "![",
        "](",
        "<!--",
        "-->",
        "<script>",
        "</a>",
        "<![CDATA[",
        "<?",
        "|",
        "|-|",
        "\n|a|b|\n|-|-|\n|",
        "- ",
        "1. ",
        "> ",
        "# ",
        "---",
        "===",
        "- [ ] ",
        "[a]: ",
        "https://a.example/",
        "javascript:",
        "mailto:",
        "&#106;",
        "&lt;",
        "&#0;",
        "//",
        "/*",
        "*/",
        "#",
        "\"\"\"",
        "'''",
        "r#\"",
        "--",
        "--[[",
        "=",
        ":",
        "+",
        "@@",
        "=\"",
        "0",
        "1.5",
        "if",
        "a",
        "\0",
        "\u{1b}",
        "\u{85}",
        "\u{202e}",
        "\u{feff}",
    ]);
    prop::collection::vec(
        prop_oneof![8 => marks.prop_map(str::to_owned), 1 => any::<char>().prop_map(String::from)],
        0..60,
    )
    .prop_map(|parts| parts.concat())
}

fn language() -> impl Strategy<Value = &'static str> {
    (0..LANGUAGES.len()).prop_map(|at| LANGUAGES[at].id)
}

fn file(name: &str, language: &str, content: String) -> NewFile {
    NewFile {
        name: name.to_owned(),
        language: Some(language.to_owned()),
        content,
    }
}

/// Pieces of Markdown without what it hides: where a link leads, its title, a definition, the language of a block of code.
fn visible() -> impl Strategy<Value = Vec<&'static str>> {
    let marks = vec![
        "<",
        ">",
        "&",
        "\"",
        "'",
        "` ",
        "\n```\n",
        "\n",
        "\n\n",
        "\t",
        " ",
        "  \n",
        "    ",
        "/",
        "\\",
        "*",
        "**",
        "_",
        "~~",
        "[",
        "]",
        "(",
        ")",
        "![",
        "<!--",
        "-->",
        "\n<div>",
        "</p>",
        "|",
        "\n|-|\n",
        "\na|b\n-|-\n",
        "\n- ",
        "\n1. ",
        "\n> ",
        "\n# ",
        "\n---\n",
        "](b)",
        "[a][b]",
        "][b]",
        "\n===\n",
        "- [ ] ",
        "&lt;",
        "&#0;",
        "<https://a.example/",
        "ä",
        "\0",
    ];
    prop::collection::vec(prop::sample::select(marks), 0..80)
}

proptest! {
    #[test]
    fn code_is_shown_whole_in_every_language(content in content(), language in language()) {
        prop_assume!(language != "markdown");
        let text = Text::new("", vec![file("a", language, content.clone())]).unwrap();
        let page = read(&text.page(Pictures::AsLinks)).map_err(TestCaseError::fail)?;
        prop_assert_eq!(&page.sections[0].text, &shown(&content));
        prop_assert_eq!(text.files()[0].content(), content);
    }

    #[test]
    fn markdown_has_no_element_of_its_own(content in content(), title in content()) {
        let title = if Text::new(&title, vec![file("a", "text", String::new())]).is_ok() { title } else { String::new() };
        let files = vec![file("a.md", "markdown", content), file("b", "text", String::new())];
        let text = Text::new(&title, files).unwrap();
        for pictures in [Pictures::AsLinks, Pictures::Shown] {
            let page = read(&text.page(pictures)).map_err(TestCaseError::fail)?;
            prop_assert_eq!(page.sections.len(), 2);
            prop_assert_eq!(page.title.as_str(), text.heading());
            prop_assert!(page.sections[0].markdown);
            prop_assert!(pictures == Pictures::Shown || page.sections[0].pictures.is_empty());
        }
    }

    #[test]
    fn a_name_that_is_accepted_leads_to_one_raw_file(name in "[^/]{1,20}", other in "[^/]{1,20}") {
        let Ok(text) = Text::new("", vec![file(&name, "text", String::new()), file(&other, "text", String::new())]) else {
            return Ok(());
        };
        let page = read(&text.page(Pictures::AsLinks)).map_err(TestCaseError::fail)?;
        prop_assert_ne!(&page.sections[0].raw, &page.sections[1].raw);
        prop_assert_ne!(text.files()[0].raw_path(), text.files()[1].raw_path());
        prop_assert_eq!(&page.sections[0].name, text.files()[0].name());
    }

    /// A parser can drop a cell, a line or what stands behind a mark, and nobody would see it. Every word has to be on the page, in the order in which it was written.
    #[test]
    fn markdown_loses_no_word(pieces in visible()) {
        let mut content = String::new();
        for (number, piece) in pieces.iter().enumerate() {
            content.push_str(piece);
            let word = format!("w{number}x");
            content.push_str(&word);
        }
        // So that `[a][b]` is a link.
        content.push_str("\n\n[b]: https://b.example/");
        let text = Text::new("", vec![file("a.md", "markdown", content.clone())]).unwrap();
        for pictures in [Pictures::AsLinks, Pictures::Shown] {
            let page = read(&text.page(pictures)).map_err(TestCaseError::fail)?;
            let mut rest = page.sections[0].text.as_str();
            for number in 0..pieces.len() {
                let word = format!("w{number}x");
                let Some((_, after)) = rest.split_once(&word) else {
                    return Err(TestCaseError::fail(format!("{word} is missing: {content:?}")));
                };
                rest = after;
            }
        }
    }
}
