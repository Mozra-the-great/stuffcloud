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
    assert_eq!(coloured("ini", "--a: b\n-"), ["k:a"]);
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

#[test]
fn a_step_that_reads_nothing_ends_the_reading() {
    let mut found = Vec::new();
    let mut steps = 0;
    each_step(
        "ab c",
        &mut |class, piece| found.push((class, piece)),
        |reader| {
            steps += 1;
            if steps == 1 {
                reader.take(Some(Class::Word), 1);
            }
        },
    );
    assert_eq!(found, [(Some(Class::Word), "a"), (None, "b c")]);
    assert_eq!(steps, 2);
}

/// One text for each table in `rules.rs`, which has something for each of its fields.
const EXPECTED: &[(&str, &str, &[&str])] = &[
    (
        "c",
        "int '\"' // a\n/* b */ 'a b",
        &["w:int", "s:'\"'", "c:// a", "c:/* b */"],
    ),
    (
        "cpp",
        "class 'a' // a\n/* b */",
        &["w:class", "s:'a'", "c:// a", "c:/* b */"],
    ),
    (
        "csharp",
        "using @\"a\\\" \"\"\"a\n\"\"\" 'a' // a\n/* b */",
        &[
            "w:using",
            "s:@\"a\\\"",
            "s:\"\"\"a\n\"\"\"",
            "s:'a'",
            "c:// a",
            "c:/* b */",
        ],
    ),
    (
        "java",
        "package \"\"\"a\n\"\"\" 'a' // a\n/* b */",
        &[
            "w:package",
            "s:\"\"\"a\n\"\"\"",
            "s:'a'",
            "c:// a",
            "c:/* b */",
        ],
    ),
    (
        "kotlin",
        "fun \"\"\"a\n\"\"\" 'a' // a\n/* b */",
        &["w:fun", "s:\"\"\"a\n\"\"\"", "s:'a'", "c:// a", "c:/* b */"],
    ),
    (
        "swift",
        "guard \"\"\"a\n\"\"\" 'a' // a\n/* b */",
        &["w:guard", "s:\"\"\"a\n\"\"\"", "c:// a", "c:/* b */"],
    ),
    (
        "go",
        "func `a\n\\` 'a' // a\n/* b */",
        &["w:func", "s:`a\n\\`", "s:'a'", "c:// a", "c:/* b */"],
    ),
    (
        "rust",
        "fn r##\"a\"# \"## r\"\\\" \"a\nb\" 'a // a\n/* b */",
        &[
            "w:fn",
            "s:r##\"a\"# \"##",
            "s:r\"\\\"",
            "s:\"a\nb\"",
            "c:// a",
            "c:/* b */",
        ],
    ),
    (
        "javascript",
        "let `a\nb` 'a b' // a\n/* b */",
        &["w:let", "s:`a\nb`", "s:'a b'", "c:// a", "c:/* b */"],
    ),
    ("typescript", "keyof", &["w:keyof"]),
    (
        "php",
        "Echo \"a\nb\" 'a\nb' // a\n# c\n/* b */",
        &[
            "w:Echo",
            "s:\"a\nb\"",
            "s:'a\nb'",
            "c:// a",
            "c:# c",
            "c:/* b */",
        ],
    ),
    (
        "css",
        "a: http://b 'c' // a\n/* b */",
        &["k:a", "s:'c'", "c:// a", "c:/* b */"],
    ),
    (
        "json",
        "true 'a' \"b\" // a\n/* b */",
        &["w:true", "s:\"b\"", "c:// a", "c:/* b */"],
    ),
    (
        "python",
        "def '''a\nb''' \"\"\"a\nb\"\"\" 'c' \"d\" # a",
        &[
            "w:def",
            "s:'''a\nb'''",
            "s:\"\"\"a\nb\"\"\"",
            "s:'c'",
            "s:\"d\"",
            "c:# a",
        ],
    ),
    (
        "ruby",
        "def 'a' \"b\" # a\n=begin\nb\n=end",
        &["w:def", "s:'a'", "s:\"b\"", "c:# a", "c:=begin\nb\n=end"],
    ),
    (
        "lua",
        "local 'a' \"b\" [[a\nb]] -- a\n--[[b\n]]",
        &[
            "w:local",
            "s:'a'",
            "s:\"b\"",
            "s:[[a\nb]]",
            "c:-- a",
            "c:--[[b\n]]",
        ],
    ),
    (
        "sql",
        "Select 'a\n\\' \"b\\\" -- a\n/* b */",
        &["w:Select", "s:'a\n\\'", "s:\"b\\\"", "c:-- a", "c:/* b */"],
    ),
    (
        "shell",
        "fi a#b \"a\nb\" 'a\n\\' # a",
        &["w:fi", "s:\"a\nb\"", "s:'a\n\\'", "c:# a"],
    ),
    (
        "powershell",
        "Param a#b \"a\n`\"\" 'a\n\\' # a\n<# b #>",
        &["w:Param", "s:\"a\n`\"\"", "s:'a\n\\'", "c:# a", "c:<# b #>"],
    ),
    (
        "dockerfile",
        "From a#b 'c' # a",
        &["w:From", "s:'c'", "c:# a"],
    ),
    (
        "makefile",
        "a: b#c 'd'\nifeq # a",
        &["k:a", "s:'d'", "w:ifeq", "c:# a"],
    ),
    (
        "yaml",
        "a: b#c 'd' true # a",
        &["k:a", "s:'d'", "w:true", "c:# a"],
    ),
    (
        "toml",
        "a = b#c '\\' \"\"\"a\nb\"\"\" '''a\nb''' \"d\" true # a",
        &[
            "k:a",
            "s:'\\'",
            "s:\"\"\"a\nb\"\"\"",
            "s:'''a\nb'''",
            "s:\"d\"",
            "w:true",
            "c:# a",
        ],
    ),
    (
        "ini",
        "a = b#c 'd' \"e\" # a\n; b",
        &["k:a", "s:\"e\"", "c:# a", "c:; b"],
    ),
];

#[test]
fn every_field_of_a_table_counts() {
    for (language, text, pieces) in EXPECTED {
        assert_eq!(coloured(language, text), *pieces, "{language}");
    }
    let coded = crate::language::LANGUAGES
        .iter()
        .filter(|language| matches!(language.form, Form::Code(_)))
        .count();
    assert_eq!(EXPECTED.len(), coded);
}

/// Texts that make a lexer look ahead again and again. Each takes a few milliseconds. If one were read over and over, the time
/// would grow with the square of its length, to several seconds.
#[test]
fn no_text_takes_long() {
    let seeds = [
        "'", "\"", "\\'", "'\\", "`", "/*", "*/", "/", "-", "- ", "--", "--[", "[", "[[", "a.",
        "a-", "a ", " ", "\n", "\n-", "</", "<!", "<!--", "<a ", "<a '", "#", " #", "r#", "r#\"",
        "\"\"\"", "'''", "1.", "$", "\n[", "\n ", "ä", "@\"", "<#",
    ];
    for id in [
        "rust", "python", "lua", "shell", "yaml", "csharp", "html", "diff",
    ] {
        for seed in seeds {
            let text = seed.repeat(20_000_usize.div_euclid(seed.len()));
            let start = std::time::Instant::now();
            let mut length = 0;
            pieces(
                &Language::of_id(id).unwrap().form,
                &text,
                &mut |_, piece| length += piece.len(),
            );
            assert_eq!(length, text.len());
            let took = start.elapsed();
            assert!(took.as_millis() < 1_000, "{id}, {seed:?}: {took:?}");
        }
    }
}
