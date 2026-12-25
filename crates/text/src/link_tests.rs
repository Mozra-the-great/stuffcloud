use super::*;

#[test]
fn three_schemes_are_allowed() {
    for address in ["https://a", "HTTP://a", "mailto:a", "https://ä/ü?a&b#c"] {
        assert!(is_allowed(address), "{address}");
    }
    for address in [
        "",
        "https:a",
        "javascript:a",
        "data:a",
        "//a",
        "/a",
        " https://a",
        "https://a b",
        "https://a\u{200b}",
        "https://a\u{85}",
        "http:/",
        "ä",
    ] {
        assert!(!is_allowed(address), "{address}");
    }
    let longest = format!("https://{}", "a".repeat(MAX_ADDRESS_BYTES - 8));
    assert!(is_allowed(&longest));
    assert!(!is_allowed(&format!("{longest}a")));
}

#[test]
fn characters_with_a_name_or_a_number() {
    for (text, found) in [
        ("&amp;b", Some(('&', 5))),
        ("&hellip;", Some(('…', 8))),
        ("&#65;", Some(('A', 5))),
        ("&#x41;&", Some(('A', 6))),
        ("&#X1f600;", Some(('😀', 9))),
        ("&#1114112;", Some(('\u{fffd}', 10))),
        ("&#x110000;", Some(('\u{fffd}', 10))),
        ("&#xd800;", Some(('\u{fffd}', 8))),
        ("&#0;", Some(('\0', 4))),
        ("&#;", None),
        ("&#x;", None),
        ("&#+5;", None),
        ("&#a;", None),
        ("&nothing;", None),
        ("&amp", None),
        ("&;", None),
        ("&12345678;", None),
        ("a&amp;", None),
    ] {
        assert_eq!(entity(text), found, "{text}");
    }
    for (name, _) in ENTITIES {
        assert!(name.len() <= MAX_ENTITY_BYTES);
    }
}

#[test]
fn an_address_is_read_without_its_escapes() {
    assert_eq!(plain("a\\*b&amp;\\a\\"), "a*b&\\a\\");
    assert_eq!(plain("ä&#x6a;"), "äj");
    assert_eq!(escaped("\\ "), None);
    assert_eq!(escaped("\\ä"), None);
    assert_eq!(escaped("*"), None);
}

#[test]
fn addresses() {
    for (text, found) in [
        ("a b", Some(("a", 1))),
        ("a", Some(("a", 1))),
        ("a)", Some(("a", 1))),
        ("a(b)c)d", Some(("a(b)c", 5))),
        ("a(b", None),
        ("a\\(b)", Some(("a\\(b", 4))),
        ("a\\)b)", Some(("a\\)b", 4))),
        ("a\nb", Some(("a", 1))),
        ("a\tb", Some(("a", 1))),
        ("", None),
        (")", None),
        ("<a b>c", Some(("a b", 5))),
        ("<>", Some(("", 2))),
        ("<a(\\>)>", Some(("a(\\>)", 7))),
        ("<a", None),
        ("<a\nb>", None),
        ("<a<b>", None),
        ("a<b>", Some(("a<b>", 4))),
    ] {
        assert_eq!(address(text), found, "{text:?}");
    }
    let nested = |depth: usize| format!("{}{}", "(".repeat(depth), ")".repeat(depth));
    assert!(address(&nested(MAX_BRACKETS)).is_some());
    assert_eq!(address(&nested(MAX_BRACKETS + 1)), None);
    let longest = "a".repeat(MAX_ADDRESS_BYTES);
    assert_eq!(
        address(&format!("{longest} ")),
        Some((longest.as_str(), MAX_ADDRESS_BYTES))
    );
    assert_eq!(address(&format!("{longest}ab")), None);
}

#[test]
fn the_end_of_a_link() {
    for (text, found) in [
        ("(a)b", Some(("a", 3))),
        ("( \n a \n )", Some(("a", 9))),
        ("()", Some(("", 2))),
        ("(a \"b\")", Some(("a", 7))),
        ("(a 'b' )", Some(("a", 8))),
        ("(a \"b\\\"c\")", Some(("a", 10))),
        ("(a \"b\"c)", None),
        ("(a \"b)", None),
        ("(a b)", None),
        ("(a\"b\")", Some(("a\"b\"", 6))),
        ("(<a>\"b\")", None),
        ("(<a> \"b\")", Some(("a", 9))),
        ("(a", None),
        ("a", None),
        ("", None),
    ] {
        assert_eq!(tail(text), found, "{text:?}");
    }
}

#[test]
fn definitions_of_links() {
    let source = "[A  b]: https://a\n> [c]: <d e> \"f\"\n[a b]: g\n  [h]:i\nj [k]: l\n[m]: n o\n[p]: q \"r\" s\n[t]:\n[ ]: u\n[v]: w'x'";
    let all = Definitions::of(source, |raw| (raw != "i").then(|| raw.to_uppercase()));
    let known: Vec<_> = all
        .0
        .iter()
        .map(|(key, address)| (key.as_str(), address.raw))
        .collect();
    assert_eq!(
        known,
        [
            ("a b", "https://a"),
            ("c", "d e"),
            ("h", "i"),
            ("v", "w'x'")
        ]
    );
    assert_eq!(all.get(" a\nB "), Some(To::Defined("HTTPS://A")));
    assert_eq!((all.get("z"), all.get("a[b")), (None, None));
    assert!(all.has("[a B]: https://a \"title\""));
    // The first one counts, and the other one is text.
    // White space belongs before a title.
    let titles = Definitions::of("[a]: <b>\"c\"\n[d]: <e> \"f\" ", |_| None);
    assert_eq!(
        (titles.get("a"), titles.get("d")),
        (None, Some(To::Nowhere))
    );
    assert!(!all.has("[a b]: g") && !all.has("[z]: a") && !all.has("a"));
    assert_eq!(all.tail("c", "[h]j"), Some((To::Nowhere, 3)));
    assert_eq!(all.tail("c", "[]j"), Some((To::Defined("D E"), 2)));
    assert_eq!(all.tail("c", "j"), Some((To::Defined("D E"), 0)));
    assert_eq!(all.tail("c", "[z]"), None);
    assert_eq!(all.tail("z", ""), None);
    assert_eq!(Definitions::default().get("a"), None);
    assert!(!Definitions::default().has("[a]: b"));
}

#[test]
fn a_name_has_a_longest_length() {
    let longest = "a".repeat(MAX_LABEL_BYTES);
    assert_eq!(key(&longest), Some(longest.clone()));
    assert_eq!(key(&format!("{longest}a")), None);
    assert_eq!((key(" "), key("a]")), (None, None));
}

#[test]
fn where_a_definition_leads_is_found_out_once() {
    let asked = std::cell::RefCell::new(Vec::new());
    let all = Definitions::of("[a]: b\n[c]: d\n[a]: e", |raw| {
        asked.borrow_mut().push(raw.to_owned());
        None
    });
    for _ in 0..3 {
        assert_eq!(
            (all.get("a"), all.get("c")),
            (Some(To::Nowhere), Some(To::Nowhere))
        );
    }
    assert_eq!(asked.into_inner(), ["b", "d"]);
}
