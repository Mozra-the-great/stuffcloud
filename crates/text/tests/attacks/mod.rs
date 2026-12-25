//! Texts that want to be more than text. The payloads are those of `payloads.json`, which the tests of the serving layer read
//! too. Each one that runs sets the title of the page to `attacked`.

use stuffcloud_text::{NewFile, Text};

const PAYLOADS: &str = include_str!("payloads.json");

/// The payloads of one kind: `html` for every way to show a text, `markdown` for what only Markdown gives a meaning.
pub(crate) fn payloads(kind: &str) -> Vec<String> {
    let all: serde_json::Value = serde_json::from_str(PAYLOADS).unwrap();
    let list = all[kind].as_array().unwrap();
    list.iter()
        .map(|text| text.as_str().unwrap().to_owned())
        .collect()
}

/// Names that a file can have and that mean something to HTML, to an address or to a web server.
pub(crate) const NAMES: &[&str] = &[
    "' onmouseover='document.title=1' x='.html",
    "&lt;script&gt;.svg",
    "&#60;img src=x onerror=alert(1)&#62;.md",
    "javascript&colon;document.title=1.js",
    "%3Cscript%3E.xhtml",
    "%2e%2e%2findex.html",
    "#fragment.php",
    "{env.HOME}.exe",
    "[a-z].htaccess",
    "Ünïcode ✓.rs",
    "no ending",
];

/// One text with every attack there is: as Markdown, as code, as a title and as names.
pub(crate) fn everything() -> Text {
    let html = payloads("html");
    let as_code = html.join("\n");
    // An open comment or an open code block hides everything behind it, so HTML comes last.
    let mut all = payloads("markdown");
    all.extend(html);
    let mut files = vec![
        file("attacks.md", None, &all.join("\n\n")),
        file("attacks.html", None, &as_code),
        file("attacks.js", None, &as_code),
        file("attacks.txt", None, &as_code),
    ];
    files.extend(
        NAMES
            .iter()
            .map(|name| file(name, None, "<script>document.title='attacked'</script>")),
    );
    Text::new(
        "</title></h1><script>document.title='attacked'</script>",
        files,
    )
    .unwrap()
}

pub(crate) fn file(name: &str, language: Option<&str>, content: &str) -> NewFile {
    NewFile {
        name: name.to_owned(),
        language: language.map(str::to_owned),
        content: content.to_owned(),
    }
}
