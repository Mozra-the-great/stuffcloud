use super::*;
use crate::language::Language;

/// The coloured pieces with the names of their classes, `c:` for a comment and so on. Pieces without a class are left out.
fn coloured(language: &str, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut all = String::new();
    pieces(
        &Language::of_id(language).unwrap().form,
        text,
        &mut |class, piece| {
            all.push_str(piece);
            if let Some(class) = class {
                found.push(format!("{}:{piece}", class.name()));
            }
        },
    );
    assert_eq!(all, text);
    found
}

#[test]
fn every_class_has_a_name_of_its_own() {
    let names: std::collections::BTreeSet<_> =
        Class::ALL.iter().map(|class| class.name()).collect();
    assert_eq!(names.len(), Class::ALL.len());
    assert!(names.iter().all(|name| name.len() == 1));
}

#[test]
fn text_and_markdown_have_no_colours() {
    for language in ["text", "markdown"] {
        assert_eq!(
            coloured(language, "if 1 \"a\" // <b>"),
            Vec::<String>::new()
        );
    }
}

#[test]
fn comments_end_where_they_should() {
    assert_eq!(coloured("c", "a // b\nc"), ["c:// b"]);
    assert_eq!(coloured("c", "a//b"), ["c://b"]);
    assert_eq!(
        coloured("c", "/* a\n/* */ if */"),
        ["c:/* a\n/* */", "w:if"]
    );
    assert_eq!(coloured("c", "/* a"), ["c:/* a"]);
    assert_eq!(coloured("c", "/*/ a */"), ["c:/*/ a */"]);
    assert_eq!(
        coloured("lua", "--[[ a\nb ]] if -- c"),
        ["c:--[[ a\nb ]]", "w:if", "c:-- c"]
    );
}

#[test]
fn strings_end_where_they_should() {
    assert_eq!(coloured("c", r#""a\"b" "c""#), [r#"s:"a\"b""#, r#"s:"c""#]);
    assert_eq!(coloured("c", r#""a\\" if"#), [r#"s:"a\\""#, "w:if"]);
    // Without an end: up to the line end, or to the end of the text.
    assert_eq!(coloured("python", "\"a\nif"), ["s:\"a", "w:if"]);
    assert_eq!(coloured("python", "\"a"), ["s:\"a"]);
    assert_eq!(
        coloured("python", "\"\"\"a\n\"b\"\n\"\"\" if"),
        ["s:\"\"\"a\n\"b\"\n\"\"\"", "w:if"]
    );
    assert_eq!(
        coloured("javascript", "`a\nb` if `c\n"),
        ["s:`a\nb`", "w:if", "s:`c\n"]
    );
    // A backslash means nothing in these.
    assert_eq!(coloured("shell", "'a\\' if"), ["s:'a\\'", "w:if"]);
    assert_eq!(
        coloured("rust", "r#\"a\"b\\\"# if"),
        ["s:r#\"a\"b\\\"#", "w:if"]
    );
}

#[test]
fn an_escaped_line_end_does_not_make_a_string_longer() {
    assert_eq!(coloured("python", "\"a\\\nif"), ["s:\"a\\", "w:if"]);
}

#[test]
fn a_mark_of_a_character_can_be_something_else() {
    assert_eq!(
        coloured("rust", "'a' 'ä' '\\n' '\\''"),
        ["s:'a'", "s:'ä'", "s:'\\n'", "s:'\\''"]
    );
    assert_eq!(coloured("rust", "<'a, 'b>"), Vec::<String>::new());
    assert_eq!(coloured("rust", "''"), Vec::<String>::new());
    assert_eq!(coloured("rust", "'\n'"), Vec::<String>::new());
    // Ten characters between the marks are the most.
    assert_eq!(coloured("rust", r"'\u{10FFFF}'"), [r"s:'\u{10FFFF}'"]);
    assert_eq!(coloured("rust", r"'\_123456789'"), Vec::<String>::new());
}

#[test]
fn words_count_as_a_whole() {
    assert_eq!(coloured("c", "if iff _if if_ $if If if"), ["w:if", "w:if"]);
    assert_eq!(
        coloured("sql", "SELECT Select selected"),
        ["w:SELECT", "w:Select"]
    );
}

#[test]
fn numbers_start_with_a_digit() {
    assert_eq!(
        coloured("c", "1 0x1F 1.5e3 1_000 a1 .5"),
        ["n:1", "n:0x1F", "n:1.5e3", "n:1_000", "n:5"]
    );
}

#[test]
fn a_loose_language_wants_space_before_a_comment_and_none_of_a_word_before_a_string() {
    assert_eq!(coloured("shell", "a#b ${c#d} # e"), ["c:# e"]);
    assert_eq!(coloured("shell", "#!/bin/sh"), ["c:#!/bin/sh"]);
    assert_eq!(coloured("yaml", "- don't\n- 'x' # y"), ["s:'x'", "c:# y"]);
    assert_eq!(coloured("shell", "a=\"b\""), ["s:\"b\""]);
    assert_eq!(coloured("python", "a#b\nf'x'"), ["c:#b", "s:'x'"]);
}

#[test]
fn keys_stand_at_the_start_of_a_line() {
    assert_eq!(
        coloured("yaml", "a: b\n  c-d.e : f: g\n- h: true\ni"),
        ["k:a", "k:c-d.e", "k:h", "w:true"]
    );
    assert_eq!(
        coloured("toml", "[a.b]\nc = 1\n\td=2 e=3"),
        ["k:[a.b]", "k:c", "n:1", "k:d", "n:2", "n:3"]
    );
    assert_eq!(coloured("ini", "[a\nb] c\n: d"), Vec::<String>::new());
    assert_eq!(
        coloured(
            "ini", "--a: b
-"
        ),
        ["k:a"]
    );
    // Other languages have none.
    assert_eq!(coloured("json", "a: [b]"), Vec::<String>::new());
}

#[test]
fn tags_and_their_attributes() {
    assert_eq!(
        coloured("html", "a > b <p class=\"x>\" id='y'>c</p><br/>"),
        [
            "k:<p", "s:\"x>\"", "s:'y'", "k:>", "k:</p", "k:>", "k:<br", "k:>"
        ]
    );
    assert_eq!(
        coloured("html", "<!DOCTYPE html><!-- <b> --><x-y:z.a>"),
        ["k:<!DOCTYPE", "k:>", "c:<!-- <b> -->", "k:<x-y:z.a", "k:>"]
    );
    assert_eq!(coloured("html", "a < b </ > <1 <"), Vec::<String>::new());
    assert_eq!(coloured("html", "<a <b>"), ["k:<a", "k:<b", "k:>"]);
    assert_eq!(coloured("html", "<a b=\"c"), ["k:<a", "s:\"c"]);
    assert_eq!(coloured("html", "<a"), ["k:<a"]);
    assert_eq!(coloured("html", "<!-- a"), ["c:<!-- a"]);
}

#[test]
fn lines_of_a_diff() {
    assert_eq!(
        coloured(
            "diff",
            "diff a b\n--- a\n+++ b\n@@ -1 +1 @@\n a\n-b\n+c\n\n+d"
        ),
        [
            "c:diff a b\n",
            "w:--- a\n",
            "w:+++ b\n",
            "k:@@ -1 +1 @@\n",
            "r:-b\n",
            "a:+c\n",
            "a:+d"
        ]
    );
}

/// Texts that make a lexer look ahead again and again. Each takes a moment; if one were read over and over, the time would
/// grow with the square of its length, to minutes.
#[test]
fn no_text_takes_long() {
    let seeds = [
        "'", "\"", "\\'", "'\\", "`", "/*", "*/", "/", "-", "- ", "--", "--[", "[", "[[", "a.",
        "a-", "a ", " ", "\n", "\n-", "</", "<!", "<!--", "<a ", "<a '", "#", " #", "r#", "r#\"",
        "\"\"\"", "'''", "1.", "$", "\n[", "\n ", "ä", "@\"", "<#",
    ];
    let start = std::time::Instant::now();
    for id in [
        "rust", "python", "lua", "shell", "yaml", "csharp", "html", "diff",
    ] {
        for seed in seeds {
            let text = seed.repeat(100_000_usize.div_euclid(seed.len()));
            let mut length = 0;
            pieces(
                &Language::of_id(id).unwrap().form,
                &text,
                &mut |_, piece| length += piece.len(),
            );
            assert_eq!(length, text.len());
        }
    }
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}
