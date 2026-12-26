//! Tests of [`crate::site_conversions`]: what becomes of each file. The rest is in `tests/integration/site_conversions.rs`.

use stuffcloud_core::content_type::CONTENT_RULES;
use stuffcloud_core::etag::EntityTag;

use super::*;
use crate::site_texts::TextFileSpec;

fn text(names: &[&str]) -> TextSpec {
    TextSpec {
        title: "Notes".to_owned(),
        files: names
            .iter()
            .map(|name| TextFileSpec {
                name: (*name).to_owned(),
                language: None,
                content: "abc".to_owned(),
            })
            .collect(),
        pictures: false,
        once: false,
    }
}

#[test]
fn a_file_changes_its_type_unless_it_is_shown_as_plain_text() {
    let of = |name: &str| {
        let file = converted(&SafeRelPath::parse(name).unwrap()).unwrap();
        (file.content_type, file.download, file.changes_type)
    };
    for name in ["notes.md", "main.rs", "a.txt", "PLAN.TXT"] {
        assert_eq!(of(name), (PLAIN_TEXT.to_owned(), false, false), "{name}");
    }
    for (name, content_type, download) in [
        ("index.html", "text/html; charset=utf-8", false),
        ("PAGE.HTM", "text/html; charset=utf-8", false),
        ("app.js", "text/javascript; charset=utf-8", false),
        ("logo.svg", "image/svg+xml; charset=utf-8", false),
        ("data.json", "application/json; charset=utf-8", false),
        ("Makefile", "application/octet-stream", true),
        ("run.bat", "application/octet-stream", true),
    ] {
        assert_eq!(
            of(name),
            (content_type.to_owned(), download, true),
            "{name}"
        );
    }
}

/// Every row of the table: what no site can have is refused, and nothing that is not plain text goes unsaid.
#[test]
fn no_kind_of_file_changes_in_silence() {
    for rule in CONTENT_RULES {
        for extension in rule.extensions {
            let file = converted(&SafeRelPath::parse(&format!("a.{extension}")).unwrap());
            if rule.account == Delivery::Refuse {
                assert_eq!(file, None, "{extension}");
                continue;
            }
            let file = file.unwrap();
            let plain = rule.account == Delivery::Inline && rule.content_type == PLAIN_TEXT;
            assert_eq!(file.changes_type, !plain, "{extension}");
        }
    }
}

#[test]
fn files_that_no_site_can_have_are_named() {
    let files = become_files(&text(&["b.md", "a.html"])).unwrap();
    let paths: Vec<_> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["b.md", "a.html"], "in the order of the text");
    let problem = become_files(&text(&["a.php", "b.md", "c.shtml"])).unwrap_err();
    assert_eq!(problem.kind(), ProblemKind::Conflict);
    let detail = format!("{problem:?}");
    assert!(
        detail.contains("other names for: a.php, c.shtml"),
        "{detail}"
    );
}

#[test]
fn a_yes_is_needed_for_new_types_and_is_about_one_text() {
    let when = |if_match| Preconditions {
        if_match,
        if_none_match: None,
    };
    let tag = || Condition::Tags(vec![EntityTag::strong("a").unwrap()]);
    let plain = become_files(&text(&["a.md"])).unwrap();
    let page = become_files(&text(&["a.md", "b.html", "c.js"])).unwrap();
    for accept in [false, true] {
        assert!(agreed(&plain, accept, &when(None)).is_ok());
    }
    let refused = agreed(&page, false, &when(Some(tag()))).unwrap_err();
    assert_eq!(refused.kind(), ProblemKind::ValidationFailed);
    let detail = format!("{refused:?}");
    assert!(detail.contains("it needs true: b.html, c.js"), "{detail}");
    for blind in [None, Some(Condition::Any)] {
        let refused = agreed(&page, true, &when(blind)).unwrap_err();
        assert_eq!(refused.kind(), ProblemKind::PreconditionRequired);
    }
    assert!(agreed(&page, true, &when(Some(tag()))).is_ok());
}

#[test]
fn only_the_files_count_and_not_the_page() {
    let usage = usage_of(&text(&["a.md", "b.md"]));
    assert_eq!((usage.bytes, usage.files, usage.folders), (6, 2, 0));
}
