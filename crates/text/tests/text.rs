//! What a text may be, and what the page has of it.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::string_slice,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test"
)]

mod strict;

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};
use stuffcloud_core::content_type::{ContentRule, Delivery, PLAIN_TEXT};
use stuffcloud_core::field::FieldErrorCode;
use stuffcloud_core::hosting::SiteClass;
use stuffcloud_text::limits::{
    MAX_FILE_BYTES, MAX_FILES, MAX_NAME_BYTES, MAX_TEXT_BYTES, MAX_TITLE_CHARS,
};
use stuffcloud_text::page::{POLICY, POLICY_WITH_PICTURES};
use stuffcloud_text::{NewFile, Pictures, Text, TextLimits, raw_path_of};

fn file(name: &str, language: Option<&str>, content: &str) -> NewFile {
    NewFile {
        name: name.to_owned(),
        language: language.map(str::to_owned),
        content: content.to_owned(),
    }
}

fn errors(title: &str, files: Vec<NewFile>) -> Vec<(String, FieldErrorCode, String)> {
    Text::new(title, files)
        .unwrap_err()
        .into_iter()
        .map(|error| (error.pointer.to_string(), error.code, error.detail))
        .collect()
}

fn error(title: &str, files: Vec<NewFile>) -> (String, FieldErrorCode, String) {
    let mut found = errors(title, files);
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0)
}

fn is(pointer: &str, code: FieldErrorCode, detail: &str) -> (String, FieldErrorCode, String) {
    (pointer.to_owned(), code, detail.to_owned())
}

#[test]
fn a_text_keeps_what_was_sent() {
    let text = Text::new(
        " a title ",
        vec![file("a.rs", None, "x\r\n\0"), file("b", Some("sql"), "")],
    )
    .unwrap();
    assert_eq!((text.title(), text.heading()), ("a title", "a title"));
    let files: Vec<_> = text
        .files()
        .iter()
        .map(|file| {
            (
                file.name(),
                file.language().id,
                file.content(),
                file.raw_path().as_str(),
            )
        })
        .collect();
    assert_eq!(
        files,
        [
            ("a.rs", "rust", "x\r\n\0", "raw/a.rs.txt"),
            ("b", "sql", "", "raw/b.txt")
        ]
    );
}

#[test]
fn without_a_title_the_first_file_names_the_page() {
    let text = Text::new("  ", vec![file("a.rs", None, ""), file("b", None, "")]).unwrap();
    assert_eq!((text.title(), text.heading()), ("", "a.rs"));
}

#[test]
fn a_title_has_a_length_and_shows_everything() {
    let one = || vec![file("a", None, "")];
    assert!(Text::new(&"ä".repeat(MAX_TITLE_CHARS), one()).is_ok());
    assert_eq!(
        error(&"ä".repeat(MAX_TITLE_CHARS + 1), one()),
        is(
            "/title",
            FieldErrorCode::InvalidValue,
            "the title is longer than 200 characters"
        )
    );
    for title in ["a\nb", "a\0b", "a\u{202e}b", "a\u{200b}b"] {
        assert_eq!(
            error(title, one()),
            is(
                "/title",
                FieldErrorCode::InvalidValue,
                "the title has a control or an invisible character"
            )
        );
    }
}

#[test]
fn the_number_of_files() {
    let files = |count: usize| {
        (0..count)
            .map(|at| file(&at.to_string(), None, ""))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        error("", files(0)),
        is(
            "/files",
            FieldErrorCode::InvalidValue,
            "a text has at least one file"
        )
    );
    assert!(Text::new("", files(MAX_FILES)).is_ok());
    assert_eq!(
        error("", files(MAX_FILES + 1)),
        is(
            "/files",
            FieldErrorCode::TooMany,
            "a text has at most 200 files"
        )
    );
}

#[test]
fn the_size_of_a_file_and_of_all() {
    // One file can be all of the text.
    assert_eq!(MAX_FILE_BYTES, MAX_TEXT_BYTES);
    let all = "a".repeat(MAX_TEXT_BYTES);
    assert!(Text::new("", vec![file("a", None, &all), file("b", None, "")]).is_ok());
    let found = errors("", vec![file("a", None, &format!("{all}a"))]);
    let details: Vec<_> = found.iter().map(|(_, _, detail)| detail.as_str()).collect();
    assert_eq!(
        details,
        [
            "the files have 10000001 bytes together, a text has at most 10000000",
            "the file has 10000001 bytes, one has at most 10000000",
        ]
    );
    let half = "a".repeat(MAX_TEXT_BYTES / 2);
    assert_eq!(
        error(
            "",
            vec![
                file("a", None, &half),
                file("b", None, &half),
                file("c", None, "a")
            ]
        ),
        is(
            "/files",
            FieldErrorCode::InvalidValue,
            "the files have 10000001 bytes together, a text has at most 10000000"
        )
    );
}

#[test]
fn the_limits_can_be_lower_and_not_higher() {
    let limits = TextLimits {
        files: 2,
        file_bytes: 3,
        text_bytes: 5,
    };
    let files = |contents: &[&str]| {
        (0..)
            .zip(contents)
            .map(|(number, content)| file(&format!("{number}"), None, content))
            .collect::<Vec<_>>()
    };
    let said = |contents: &[&str]| {
        Text::within(limits, "", files(contents))
            .map(|_text| ())
            .map_err(|errors| {
                errors
                    .into_iter()
                    .map(|error| (error.pointer.to_string(), error.detail))
                    .collect::<Vec<_>>()
            })
    };
    assert_eq!(said(&["abc", "de"]), Ok(()));
    let error = |pointer: &str, detail: &str| Err(vec![(pointer.to_owned(), detail.to_owned())]);
    assert_eq!(
        said(&["", "", ""]),
        error("/files", "a text has at most 2 files")
    );
    assert_eq!(
        said(&["abcd"]),
        error(
            "/files/0/content",
            "the file has 4 bytes, one has at most 3"
        )
    );
    assert_eq!(
        said(&["abc", "def"]),
        error(
            "/files",
            "the files have 6 bytes together, a text has at most 5"
        )
    );
    // Whatever they say, the largest text stays the largest.
    let limits = TextLimits {
        files: usize::MAX,
        file_bytes: usize::MAX,
        text_bytes: usize::MAX,
    };
    for contents in [
        vec![""; MAX_FILES + 1],
        vec![&*"a".repeat(MAX_FILE_BYTES + 1)],
        vec![
            &*"a".repeat(MAX_TEXT_BYTES / 2),
            &*"b".repeat(MAX_TEXT_BYTES / 2),
            "c",
        ],
    ] {
        assert_eq!(
            Text::within(limits, "", files(&contents)).map(|_text| ()),
            Text::new("", files(&contents)).map(|_text| ())
        );
        assert!(Text::new("", files(&contents)).is_err());
    }
}

#[test]
fn a_name_is_one_that_every_file_system_takes() {
    let of = |name: &str| error("", vec![file(name, None, "")]);
    let bad = |detail: &str| is("/files/0/name", FieldErrorCode::InvalidValue, detail);
    assert_eq!(
        of("a/b"),
        bad("a file of a text has a name without folders")
    );
    assert_eq!(of("../a"), bad("path has a '.' or '..' component"));
    assert_eq!(of(".a"), bad("path has a component starting with '.'"));
    assert_eq!(of(""), bad("path is empty"));
    assert_eq!(of("<a>"), bad("path contains the forbidden character '<'"));
    assert_eq!(
        of("con.rs"),
        bad("path has a Windows device name component")
    );
    assert_eq!(
        of(&"a".repeat(MAX_NAME_BYTES + 1)),
        bad("the name is longer than 200 bytes")
    );
    let longest = "a".repeat(MAX_NAME_BYTES);
    assert!(Text::new("", vec![file(&longest, None, "")]).is_ok());
}

#[test]
fn two_names_that_look_alike_to_a_file_system_are_refused() {
    assert_eq!(
        error(
            "",
            vec![
                file("a.txt", None, ""),
                file("b", None, ""),
                file("A.TXT", None, "")
            ]
        ),
        is(
            "/files/2/name",
            FieldErrorCode::Duplicate,
            "another file has this name, or one that some file systems take for it"
        )
    );
    // The raw files of these do not collide either.
    let text = Text::new(
        "",
        vec![
            file("a", None, ""),
            file("a.txt", None, ""),
            file("a.txt.txt", None, ""),
        ],
    )
    .unwrap();
    let raw: Vec<_> = text
        .files()
        .iter()
        .map(|file| file.raw_path().as_str())
        .collect();
    assert_eq!(raw, ["raw/a.txt", "raw/a.txt.txt", "raw/a.txt.txt.txt"]);
}

#[test]
fn every_error_is_there_at_once() {
    let long = "a".repeat(MAX_FILE_BYTES + 1);
    let found = errors(
        "\0",
        vec![file("/", Some("no"), &long), file("b", Some("Rust"), "")],
    );
    let places: Vec<_> = found
        .iter()
        .map(|(pointer, _, _)| pointer.as_str())
        .collect();
    assert_eq!(
        places,
        [
            "/title",
            "/files",
            "/files/0/content",
            "/files/0/language",
            "/files/0/name",
            "/files/1/language"
        ]
    );
    assert_eq!(
        found[5],
        is(
            "/files/1/language",
            FieldErrorCode::InvalidValue,
            "there is no such language"
        )
    );
}

#[test]
fn nothing_that_was_written_gets_into_a_log() {
    let new = file("secret.rs", None, "secret");
    assert_eq!(format!("{new:?}"), "NewFile(6 bytes)");
    let text = Text::new("secret", vec![new]).unwrap();
    assert_eq!(format!("{text:?}"), "Text([TextFile(rust, 6 bytes)])");
}

/// The rule of `docs/security/hosting.md`: raw links are always plain text, whatever the file is called.
#[test]
fn a_raw_file_is_served_as_plain_text() {
    for name in [
        "index.html",
        "a.svg",
        "a.js",
        "a.php",
        "a.exe",
        "a",
        "a.txt",
        "a.HTML",
        "a.svgz",
    ] {
        let text = Text::new("", vec![file(name, None, "")]).unwrap();
        let raw = text.files()[0].raw_path();
        assert_eq!(raw_path_of(name).as_ref(), Some(raw));
        let rule = ContentRule::of(raw);
        assert_eq!(rule.content_type, PLAIN_TEXT, "{name}");
        for class in [SiteClass::Anonymous, SiteClass::Account] {
            assert_eq!(rule.delivery(class), Delivery::Inline, "{name}");
        }
    }
}

#[test]
fn a_name_that_no_text_has_leads_to_no_raw_file() {
    for name in ["", "..", "a/b", "a\\b", ".hidden", "../x"] {
        assert_eq!(raw_path_of(name), None, "{name}");
    }
}

#[test]
fn the_page_has_every_file_in_its_order() {
    let text = Text::new(
        "Two",
        vec![
            file("b.rs", None, "fn a() {}\r\n"),
            file("a.md", None, "# *x*\r\n"),
            file("c", None, "\n plain \x1b"),
        ],
    )
    .unwrap();
    let html = text.page(Pictures::AsLinks);
    let page = strict::read(&html).unwrap();
    assert_eq!((page.title.as_str(), page.heading.as_str()), ("Two", "Two"));
    let seen: Vec<_> = page
        .sections
        .iter()
        .map(|file| {
            (
                file.name.as_str(),
                file.language.as_str(),
                file.raw.as_str(),
                file.markdown,
                file.text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("b.rs", "Rust", "raw/b.rs.txt", false, "fn a() {}\n"),
            ("a.md", "Markdown", "raw/a.md.txt", true, "\nx\n"),
            ("c", "Text", "raw/c.txt", false, "\n plain ␛"),
        ]
    );
    for number in 1..=3 {
        assert_eq!(html.matches(&format!("href=\"#file-{number}\"")).count(), 1);
        assert_eq!(html.matches(&format!(" id=\"file-{number}\" ")).count(), 1);
        assert_eq!(
            html.matches(&format!("aria-labelledby=\"raw-{number} name-{number}\""))
                .count(),
            1
        );
    }
    // The reader of the tests knows what is shown for what.
    assert_eq!(page.sections[2].text, strict::shown("\n plain \x1b"));
    // Code from the left to the right, sentences as they are.
    assert_eq!(html.matches("<pre dir=\"ltr\">").count(), 1);
    assert_eq!(html.matches("<pre dir=\"auto\">").count(), 1);
}

#[test]
fn one_file_needs_no_list() {
    let html = Text::new("", vec![file("a", None, "")])
        .unwrap()
        .page(Pictures::AsLinks);
    assert!(!html.contains("<nav"));
}

#[test]
fn markdown_that_needs_too_much_is_shown_as_it_was_written() {
    let source = "*a* ".repeat(100_001);
    let text = Text::new(
        "",
        vec![file("a.md", None, &source), file("b.rs", None, "if")],
    )
    .unwrap();
    let page = strict::read(&text.page(Pictures::AsLinks)).unwrap();
    assert!(!page.sections[0].markdown);
    assert_eq!(page.sections[0].text, source);
    // It took nothing from the file after it.
    assert_eq!(
        page.sections[1].elements,
        BTreeMap::from([("code".to_owned(), 1), ("span".to_owned(), 1)])
    );
}

/// No script and no style of a text can count, even if one got into the page.
#[test]
fn the_policy_allows_the_styles_of_the_page_and_nothing_else() {
    let html = Text::new("", vec![file("a", None, "")])
        .unwrap()
        .page(Pictures::AsLinks);
    let page = strict::read(&html).unwrap();
    let hash = base64::Engine::encode(
        &base64::prelude::BASE64_STANDARD,
        Sha256::digest(page.style.as_bytes()),
    );
    assert_eq!(
        POLICY,
        format!(
            "default-src 'none'; style-src 'sha256-{hash}'; base-uri 'none'; form-action 'none'"
        )
    );
    assert_eq!(page.policy, POLICY);
    // With pictures there is one thing more that it allows, and the rest of the page is the same.
    let shown = Text::new("", vec![file("a", None, "")])
        .unwrap()
        .page(Pictures::Shown);
    assert_eq!(
        POLICY_WITH_PICTURES,
        POLICY.replace(" base-uri", " img-src https:; base-uri")
    );
    assert_eq!(shown, html.replace(POLICY, POLICY_WITH_PICTURES));
    // It counts for what comes after it.
    let policy = html.find("Content-Security-Policy").unwrap();
    assert!(policy < html.find("<title>").unwrap() && policy < html.find("<style>").unwrap());
}

fn colours(rule: &str) -> BTreeMap<String, [f64; 3]> {
    rule.split(['{', ';', '}'])
        .filter_map(|part| part.trim().strip_prefix("--")?.split_once(": #"))
        .map(|(name, hex)| {
            let of =
                |at: usize| f64::from(u8::from_str_radix(&hex[at..at + 2], 16).unwrap()) / 255.0;
            (name.to_owned(), [of(0), of(2), of(4)])
        })
        .collect()
}

fn luminance(colour: [f64; 3]) -> f64 {
    let [r, g, b] = colour.map(|part| {
        if part <= 0.040_45 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(one: [f64; 3], other: [f64; 3]) -> f64 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

#[test]
fn every_colour_can_be_read_on_every_ground() {
    let html = Text::new("", vec![file("a", None, "")])
        .unwrap()
        .page(Pictures::AsLinks);
    let style = strict::read(&html).unwrap().style;
    let (light, dark) = style
        .split_once("@media (prefers-color-scheme: dark)")
        .unwrap();
    for rule in [light, dark] {
        let colours = colours(rule);
        assert_eq!(colours.len(), 12);
        for ground in ["ground", "panel"] {
            for (name, colour) in &colours {
                if !["ground", "panel", "line"].contains(&name.as_str()) {
                    let found = contrast(*colour, colours[ground]);
                    assert!(found >= 4.5, "{name} on {ground}: {found:.2}");
                }
            }
            let line = contrast(colours["line"], colours[ground]);
            assert!(line >= 3.0, "line on {ground}: {line:.2}");
        }
    }
}
