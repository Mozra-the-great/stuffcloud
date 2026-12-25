use super::*;

#[test]
fn a_tab_goes_to_the_next_stop() {
    for (text, indent) in [
        ("a", 0),
        (" a", 1),
        ("\ta", 4),
        ("  \ta", 4),
        ("    \ta", 8),
        ("   ", 3),
        ("\t\t", 8),
        ("", 0),
    ] {
        assert_eq!(Line::new(text).indent(9), indent, "{text:?}");
    }
    assert_eq!(Line::new("     a").indent(4), 4);
    assert_eq!(Line::new("\ta").indent(2), 2);
}

#[test]
fn a_part_of_a_tab_can_be_read() {
    let left = |mut line: Line<'_>, columns: usize| {
        let missing = line.skip(columns);
        let mut code = String::new();
        line.push_to(&mut code);
        (missing, code)
    };
    assert_eq!(left(Line::new("\ta"), 1), (0, "   a\n".to_owned()));
    assert_eq!(left(Line::new("\ta"), 4), (0, "a\n".to_owned()));
    assert_eq!(left(Line::new(" a"), 3), (2, "a\n".to_owned()));
    assert_eq!(left(Line::new(""), 1), (1, "\n".to_owned()));
    let mut line = Line::new("\t\ta");
    assert_eq!((line.skip(3), line.skip(3)), (0, 0));
    assert_eq!(left(line, 0), (0, "  a\n".to_owned()));
    // The column counts from the start of the line, also behind a mark.
    let mut line = Line::new("- \ta");
    line.take(1);
    assert_eq!(line.indent(9), 3);
    assert_eq!(line.rest(), " \ta");
}

#[test]
fn white_space_at_the_end_is_blank() {
    for (text, blank) in [("", true), (" \t", true), ("a", false), (" a ", false)] {
        assert_eq!(Line::new(text).is_blank(), blank, "{text:?}");
    }
    let mut line = Line::new("-  ");
    assert!(!line.is_blank());
    line.take(1);
    assert!(line.is_blank());
}

#[test]
fn markers_of_lists() {
    let of = |text: &str| marker(text).map(|found| (found.mark, found.length, found.number));
    for (text, found) in [
        ("- a", Some(('-', 1, None))),
        ("+\ta", Some(('+', 1, None))),
        ("*", Some(('*', 1, None))),
        ("1. a", Some(('.', 2, Some(1)))),
        ("007) a", Some((')', 4, Some(7)))),
        ("999999999. a", Some(('.', 10, Some(999_999_999)))),
        ("1234567890. a", None),
        ("-a", None),
        ("1.a", None),
        ("1- a", None),
        (". a", None),
        (") a", None),
        ("1", None),
        ("a", None),
        ("", None),
    ] {
        assert_eq!(of(text), found, "{text}");
    }
}

#[test]
fn lines_across_the_page() {
    for text in ["***", "---", "___", "- - -", "*\t*  * ", "----------"] {
        assert!(is_rule(text), "{text}");
    }
    for text in ["", "**", "--", "- - a", "***a", "**-", "+++", "===", "a---"] {
        assert!(!is_rule(text), "{text}");
    }
}

#[test]
fn headings() {
    for (text, found) in [
        ("# a", Some((1, "a"))),
        ("###### a", Some((6, "a"))),
        ("####### a", None),
        ("#a", None),
        ("a", None),
        ("#", Some((1, ""))),
        ("## ", Some((2, ""))),
        ("#\ta b ", Some((1, "a b"))),
        ("# a ##", Some((1, "a"))),
        ("# a#", Some((1, "a#"))),
        ("# a \\#", Some((1, "a \\#"))),
        ("# #", Some((1, ""))),
    ] {
        assert_eq!(heading(text), found, "{text}");
    }
    for (text, level) in [
        ("=", Some(1)),
        ("---  ", Some(2)),
        ("=-", None),
        ("-=", None),
        ("- -", None),
        ("a", None),
        ("", None),
    ] {
        assert_eq!(underline(text), level, "{text}");
    }
}

#[test]
fn fences() {
    let of = |text: &str| fence(text).map(|(fence, language)| (fence, language.id));
    for (text, found) in [
        ("```", Some((('`', 3), "text"))),
        ("~~~~ rust", Some((('~', 4), "rust"))),
        ("```\trs,ignore", Some((('`', 3), "rust"))),
        ("```rust{1}", Some((('`', 3), "rust"))),
        ("```rust\tx", Some((('`', 3), "rust"))),
        ("``` a`b", None),
        ("~~~ a`b", Some((('~', 3), "text"))),
        ("``", None),
        ("--- a", None),
        ("", None),
    ] {
        assert_eq!(of(text), found, "{text}");
    }
    for (text, ends) in [
        ("```", true),
        ("````` ", true),
        ("``", false),
        ("``` a", false),
        ("~~~", false),
        ("", false),
    ] {
        assert_eq!(ends_fence(text, ('`', 3)), ends, "{text}");
    }
}

#[test]
fn html_starts_with_an_element_that_is_a_block() {
    for text in [
        "<div>",
        "</DIV>",
        "<p class",
        "<h1",
        "<script>",
        "<!-- a",
        "<!DOCTYPE html>",
        "<?php",
        "<textarea>",
        "<figcaption>",
    ] {
        assert!(is_html(text), "{text}");
    }
    for text in [
        "<b>",
        "<https://example.org>",
        "<",
        "",
        "<>",
        "< div>",
        "<divx>",
        "</",
        "div",
        "<figcaptions>",
        "<figcaptionsss",
    ] {
        assert!(!is_html(text), "{text}");
    }
}

#[test]
fn cells_of_a_table() {
    let of = |text: &str| cells(text).map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(of("| a | b |"), ["a", "b"]);
    assert_eq!(of(" a|b "), ["a", "b"]);
    assert_eq!(of("a||b"), ["a", "", "b"]);
    assert_eq!(of("a\\|b|c\\|"), ["a\\|b", "c\\|"]);
    assert_eq!(of("|"), [""]);
    for (head, text, is) in [
        ("a|b", "-|-", true),
        ("|a|", "|:-:|", true),
        ("a|b", ":--|--:", true),
        ("a", "-", false),
        ("a|b", "-|", false),
        ("a|b", "-|-|-", false),
        ("a|b", "-|a", false),
        ("a|b", "-|:", false),
        ("a|b", "-|-:-", false),
        ("a|b", "|-|-|", true),
    ] {
        assert_eq!(is_table(head, text), is, "{head} {text}");
    }
}
