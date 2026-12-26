//! Shows the input as a text of a site: in the language that the first byte chooses, as Markdown, as its title and as the
//! name of a file. Fails on a panic, when the page has anything that the strict reader of the tests does not know, when code is not
//! shown whole, and when the page is larger or shows more pictures than
//! the limits allow.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_text::language::LANGUAGES;
use stuffcloud_text::limits::MAX_PICTURES;
use stuffcloud_text::{NewFile, Pictures, Text};

#[path = "../../crates/text/tests/strict/mod.rs"]
mod strict;

fn file(name: &str, language: &str, content: &str) -> NewFile {
    NewFile {
        name: name.to_owned(),
        language: Some(language.to_owned()),
        content: content.to_owned(),
    }
}

/// The pages of a text, and what the strict reader makes of the one without pictures.
fn read(text: &Text) -> strict::Page {
    let [page, pictured] = [Pictures::AsLinks, Pictures::Shown].map(|pictures| {
        let html = text.page(pictures);
        let bytes: usize = text.files().iter().map(|file| file.content().len()).sum();
        // Eight times the text, 24 bytes for each of 100 000 elements, and the frame of the page.
        assert!(html.len() <= bytes * 8 + 2_400_000 + 20_000);
        strict::read(&html).unwrap()
    });
    assert!(
        page.sections
            .iter()
            .all(|section| section.pictures.is_empty())
    );
    assert_eq!(page.sections.len(), pictured.sections.len());
    let shown: usize = pictured
        .sections
        .iter()
        .map(|section| section.pictures.len())
        .sum();
    assert!(shown <= MAX_PICTURES);
    page
}

fuzz_target!(|data: &[u8]| {
    let Some((first, rest)) = data.split_first() else {
        return;
    };
    let content = String::from_utf8_lossy(rest);
    let language = &LANGUAGES[usize::from(*first) % LANGUAGES.len()];
    let files = vec![
        file("a", language.id, &content),
        file("b.md", "markdown", &content),
    ];
    let text = Text::new("", files).unwrap();
    let page = read(&text);
    if !language.is_markdown() {
        assert_eq!(page.sections[0].text, strict::shown(&content));
    }
    assert_eq!(text.files()[0].content(), content);

    let start: String = content.chars().take(60).collect();
    if let Ok(text) = Text::new(&start, vec![file(&start, "text", "")]) {
        let page = read(&text);
        assert_eq!(page.title, text.heading());
        assert_eq!(page.sections[0].name, text.files()[0].name());
    }
});
