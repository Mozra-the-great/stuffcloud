use super::*;

/// What was found, with the piece of the text that it takes.
fn found<'a>(text: &'a str, definitions: &str) -> Vec<(&'a str, String)> {
    let definitions = Definitions::of(definitions, |raw| Some(raw.to_owned()));
    marks(text, &definitions)
        .unwrap()
        .all
        .iter()
        .map(|mark| {
            (
                text.get(mark.start..mark.end).unwrap(),
                format!("{:?}", mark.kind),
            )
        })
        .collect()
}

/// Emphasis, as `*` for each character of its mark that counts at a place.
fn pairs(text: &str) -> Vec<(usize, char, Style)> {
    let none = Definitions::default();
    let marks = marks(text, &none).unwrap();
    marks
        .pairs
        .iter()
        .map(|pair| {
            (
                marks.all[pair.mark].start,
                if pair.opens { '<' } else { '>' },
                pair.style,
            )
        })
        .collect()
}

#[test]
fn characters_and_lines() {
    let of = |text: &'static str| found(text, "");
    assert_eq!(of("a\\*\\b"), [("\\*", "Char('*')".to_owned())]);
    assert_eq!(of("&amp;&b;"), [("&amp;", "Char('&')".to_owned())]);
    assert_eq!(of("a\\\nb"), [("\\\n", "Break".to_owned())]);
    assert_eq!(of("a   \nb"), [("   \n", "Break".to_owned())]);
    assert_eq!(of("a \nb"), []);
    assert_eq!(
        of("&lt;  \n"),
        [
            ("&lt;", "Char('<')".to_owned()),
            ("  \n", "Break".to_owned())
        ]
    );
    assert_eq!(of("! a ~ ~~~ ] <"), []);
}

#[test]
fn code_ends_with_as_many_marks() {
    let code = |text: &'static str| {
        found(text, "")
            .into_iter()
            .map(|(piece, kind)| format!("{piece} {kind}"))
            .collect::<Vec<_>>()
    };
    assert_eq!(code("`a`"), ["`a` Code(\"a\")"]);
    assert_eq!(code("`` a`b ``c`"), ["`` a`b `` Code(\"a`b\")"]);
    assert_eq!(
        code("`*a*` `b`"),
        ["`*a*` Code(\"*a*\")", "`b` Code(\"b\")"]
    );
    assert_eq!(code("``a` b"), Vec::<String>::new());
    // The first one is a character, and what is left of the run is text.
    assert_eq!(code("\\``a`"), ["\\` Char('`')", "`a` Code(\"a\")"][..1]);
    assert_eq!(code("\\`a`b`"), ["\\` Char('`')", "`b` Code(\"b\")"]);
    assert_eq!(
        (
            super::code("  a "),
            super::code("  "),
            super::code(" a"),
            super::code("\na ")
        ),
        (" a", "  ", " a", "a")
    );
}

#[test]
fn addresses_in_pointed_brackets() {
    let of = |text: &'static str| {
        found(text, "")
            .into_iter()
            .map(|(_, kind)| kind)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        of("<https://a>"),
        ["Address { email: false, to: \"https://a\" }"]
    );
    assert_eq!(
        of("<mailto:a@b>"),
        ["Address { email: false, to: \"mailto:a@b\" }"]
    );
    assert_eq!(of("<a@b>"), ["Address { email: true, to: \"a@b\" }"]);
    for text in [
        "<javascript:a>",
        "<a>",
        "<@b>",
        "<a@>",
        "<a@b@c>",
        "<a:x@b>",
        "<a/x@b>",
        "<a\\x@b>",
        "<a @b>",
        "<https://a",
        "<https://a b>",
        "<https://a<",
        "<a\u{200b}@b>",
    ] {
        assert_eq!(of(text), Vec::<String>::new(), "{text}");
    }
}

#[test]
fn emphasis() {
    use Style::{Emphasis, Strong, Struck};
    for (text, expected) in [
        ("*a*", vec![(0, '<', Emphasis), (2, '>', Emphasis)]),
        ("__a__", vec![(0, '<', Strong), (3, '>', Strong)]),
        ("~~a~~", vec![(0, '<', Struck), (3, '>', Struck)]),
        (
            "***a***",
            vec![
                (0, '<', Strong),
                (0, '<', Emphasis),
                (4, '>', Strong),
                (4, '>', Emphasis),
            ],
        ),
        ("*a**b*", vec![(0, '<', Emphasis), (5, '>', Emphasis)]),
        ("**a*", vec![(0, '<', Emphasis), (3, '>', Emphasis)]),
        ("*a _b* c_", vec![(0, '<', Emphasis), (5, '>', Emphasis)]),
        (
            "*a*b*c*",
            vec![
                (0, '<', Emphasis),
                (2, '>', Emphasis),
                (4, '<', Emphasis),
                (6, '>', Emphasis),
            ],
        ),
        ("a_b_c", vec![]),
        ("a*b*c", vec![(1, '<', Emphasis), (3, '>', Emphasis)]),
        ("(_a_)", vec![(1, '<', Emphasis), (3, '>', Emphasis)]),
        ("_a_b", vec![]),
        ("a_b_", vec![]),
        ("* a*", vec![]),
        ("*a *", vec![]),
        ("a*.b*", vec![]),
        ("*a.*b", vec![]),
        (".*a*.", vec![(1, '<', Emphasis), (3, '>', Emphasis)]),
        ("*.a*", vec![(0, '<', Emphasis), (3, '>', Emphasis)]),
        ("*a.*", vec![(0, '<', Emphasis), (3, '>', Emphasis)]),
        ("~a~ ~~~b~~~", vec![]),
        ("*a_ b_*", vec![(0, '<', Emphasis), (6, '>', Emphasis)]),
        ("*`*`", vec![]),
    ] {
        assert_eq!(pairs(text), expected, "{text}");
    }
}

/// A mark that found no partner once does not hide the ones that begin after it.
#[test]
fn a_partner_can_come_later() {
    use Style::Emphasis;
    assert_eq!(
        pairs("a* *b* c* *d*"),
        [
            (3, '<', Emphasis),
            (5, '>', Emphasis),
            (10, '<', Emphasis),
            (12, '>', Emphasis)
        ]
    );
    assert_eq!(
        pairs("a_ *b* c_ _d_"),
        [
            (3, '<', Emphasis),
            (5, '>', Emphasis),
            (10, '<', Emphasis),
            (12, '>', Emphasis)
        ]
    );
}

#[test]
fn links() {
    let of = |text: &'static str| {
        found(text, "[r]: s\n[t u]: v")
            .into_iter()
            .map(|(piece, kind)| format!("{piece}={kind}"))
            .collect::<Vec<_>>()
    };
    let open = |image: bool, to: &str| {
        let to = if matches!(to, "s" | "v") {
            format!("Defined({to:?})")
        } else {
            format!("Written({to:?})")
        };
        format!("Open {{ image: {image}, to: {to} }}")
    };
    assert_eq!(
        of("[a](b)c"),
        [format!("[={}", open(false, "b")), "](b)=Close".to_owned()]
    );
    assert_eq!(
        of("![a](b)"),
        [format!("![={}", open(true, "b")), "](b)=Close".to_owned()]
    );
    assert_eq!(
        of("[a][r]"),
        [format!("[={}", open(false, "s")), "][r]=Close".to_owned()]
    );
    assert_eq!(
        of("[T\nu][]"),
        [format!("[={}", open(false, "v")), "][]=Close".to_owned()]
    );
    assert_eq!(
        of("[r]"),
        [format!("[={}", open(false, "s")), "]=Close".to_owned()]
    );
    assert_eq!(of("[a]"), ["[=Text"]);
    assert_eq!(of("[a][b]"), ["[=Text", "[=Text"]);
    assert_eq!(of("[a](b"), ["[=Text"]);
    assert_eq!(of("\\[a](b)"), ["\\[=Char('[')"]);
    // No link in a link: the inner one counts. A picture can be in a link.
    assert_eq!(
        of("[a [r] b](c)"),
        [
            "[=Text".to_owned(),
            format!("[={}", open(false, "s")),
            "]=Close".to_owned()
        ]
    );
    assert_eq!(
        of("[![a](b)](c)"),
        [
            format!("[={}", open(false, "c")),
            format!("![={}", open(true, "b")),
            "](b)=Close".to_owned(),
            "](c)=Close".to_owned()
        ]
    );
    assert_eq!(of("[[r] ] [r]").len(), 5);
    assert_eq!(
        of("![a [r]](c)"),
        [
            format!("![={}", open(true, "c")),
            format!("[={}", open(false, "s")),
            "]=Close".to_owned(),
            "](c)=Close".to_owned()
        ]
    );
}

#[test]
fn emphasis_does_not_reach_into_a_link() {
    assert_eq!(pairs("*a [b*](c)"), []);
    assert_eq!(pairs("[*a](b)*"), []);
    assert_eq!(
        pairs("*[*a*](b)*"),
        [
            (0, '<', Style::Emphasis),
            (2, '<', Style::Emphasis),
            (4, '>', Style::Emphasis),
            (9, '>', Style::Emphasis)
        ]
    );
    // Brackets that are no link do not matter.
    assert_eq!(pairs("*a [b*]").len(), 2);
}

#[test]
fn a_paragraph_has_a_most_of_marks() {
    let of = |count: usize| marks(&"\\*".repeat(count), &Definitions::default()).is_some();
    assert!(of(MAX_MARKS));
    assert!(!of(MAX_MARKS + 1));
}
