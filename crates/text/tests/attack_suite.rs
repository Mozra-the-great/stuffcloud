//! Every attack in every place where a text of a stranger gets into the page (HT-01 of `docs/security/hosting.md`).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::string_slice,
    clippy::arithmetic_side_effects,
    clippy::panic,
    reason = "test code: a panic is a failed test"
)]

mod attacks;
mod strict;

use std::path::Path;

use attacks::{everything, file, payloads};
use sha2::{Digest, Sha256};
use strict::{Page, read, shown};
use stuffcloud_text::language::LANGUAGES;
use stuffcloud_text::page::POLICY;
use stuffcloud_text::{NewFile, RENDERER, Text};

fn page_of(title: &str, files: Vec<NewFile>) -> Page {
    let text = Text::new(title, files).unwrap();
    let page = read(&text.page()).unwrap_or_else(|error| panic!("{error}\n{text:?}"));
    assert_eq!(page.policy, POLICY);
    page
}

fn every_payload() -> Vec<String> {
    let mut all = payloads("html");
    all.extend(payloads("markdown"));
    all
}

#[test]
fn as_code_every_character_is_shown_in_every_language() {
    for payload in every_payload() {
        for language in LANGUAGES.iter().filter(|language| !language.is_markdown()) {
            let page = page_of("", vec![file("a", Some(language.id), &payload)]);
            assert_eq!(page.sections[0].text, shown(&payload), "{}", language.id);
            assert_eq!(page.sections[0].links, Vec::<String>::new());
        }
    }
}

#[test]
fn as_markdown_nothing_but_harmless_elements_is_left() {
    for payload in every_payload() {
        // In the places where Markdown has other rules: alone, in a list, a quote, a table, emphasis, a link and a heading.
        for around in [
            "@",
            "- @",
            "> @",
            "|@|\n|-|\n|@|",
            "*@*",
            "[@](https://example.org/)",
            "# @",
            "a\n@\nb",
            "```\n@\n```",
        ] {
            let content = around.replace('@', &payload);
            let page = page_of("", vec![file("a.md", None, &content)]);
            for link in &page.sections[0].links {
                assert!(
                    link.starts_with("https://evil.example/") || link == "https://example.org/",
                    "{link} from {content}"
                );
            }
        }
    }
}

#[test]
fn html_in_markdown_is_shown_as_it_was_written() {
    for payload in [
        "<script>x</script>",
        "a <b onclick=\"x\">b</b>",
        "<!-- a -->",
        "<div>\na\n</div>",
    ] {
        let page = page_of("", vec![file("a.md", None, payload)]);
        assert_eq!(page.sections[0].text.trim(), payload);
    }
}

#[test]
fn a_title_is_text() {
    for payload in every_payload() {
        // A title has no control characters, and 200 characters at most.
        let Ok(text) = Text::new(&payload, vec![file("a", None, "")]) else {
            continue;
        };
        let page = read(&text.page()).unwrap();
        assert_eq!(
            (page.title.as_str(), page.heading.as_str()),
            (payload.trim(), payload.trim())
        );
    }
}

#[test]
fn a_name_is_text_and_leads_to_its_raw_file() {
    for name in attacks::NAMES {
        let page = page_of("", vec![file(name, Some("text"), "x")]);
        assert_eq!((page.title.as_str(), page.heading.as_str()), (*name, *name));
        assert_eq!(page.sections[0].name, *name);
        let address = page.sections[0].raw.strip_prefix("raw/").unwrap();
        assert_eq!(decoded(address), format!("{name}.txt"));
    }
}

fn decoded(address: &str) -> String {
    let mut parts = address.split('%');
    let mut bytes = parts.next().unwrap().as_bytes().to_vec();
    for part in parts {
        bytes.push(u8::from_str_radix(&part[..2], 16).unwrap());
        bytes.extend_from_slice(&part.as_bytes()[2..]);
    }
    String::from_utf8(bytes).unwrap()
}

/// The files that the tests of the serving layer give to Caddy and to the browsers. After a change of the page or of the
/// attacks they are written with `STUFFCLOUD_WRITE_ATTACK_SITE=1 cargo test -p stuffcloud-text --test attack_suite`.
#[test]
fn the_site_in_the_repository_is_the_one_that_is_made() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/serving/attack_site");
    let text = everything();
    let page = text.page();
    let markdown = read(&page).unwrap().sections.remove(0);
    for element in ["a", "ol", "table", "blockquote", "code", "h3", "em", "ul"] {
        assert!(
            markdown.elements.contains_key(element),
            "no {element} is tried"
        );
    }
    let mut files = vec![("index.html".to_owned(), page.as_str())];
    for file in text.files() {
        files.push((file.raw_path().to_string(), file.content()));
    }
    if std::env::var_os("STUFFCLOUD_WRITE_ATTACK_SITE").is_some() {
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("raw")).unwrap();
        for (path, content) in &files {
            std::fs::write(folder.join(path), content).unwrap();
        }
    }
    for (path, content) in &files {
        let there = std::fs::read_to_string(folder.join(path)).unwrap_or_default();
        assert!(
            there == *content,
            "{path} is stale, see the comment of this test"
        );
    }
    let raw = std::fs::read_dir(folder.join("raw")).unwrap().count();
    assert_eq!(raw, text.files().len(), "a file too many");
}

/// Pages that another renderer wrote are written again (ADR 0067), which `RENDERER` decides. When this test fails and the page looks
/// different, raise `RENDERER` and put the new pair here. When only the attacks are others, the hash is enough.
#[test]
fn the_number_of_the_renderer_changes_with_its_pages() {
    let hash = Sha256::digest(everything().page().as_bytes());
    let hash: Vec<_> = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(
        (RENDERER, hash.concat().as_str()),
        (
            1,
            "9b3d3f04f76161c4371d82a34f88f48539f88cb46e01e05186914948b717801a"
        )
    );
}
