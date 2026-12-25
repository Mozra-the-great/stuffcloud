//! Which files a site may hold and as what they are served (`docs/security/hosting.md` section 7).
//!
//! The type of a file comes from its name and this table, never from the uploader or from a look at the
//! content. The unpacker refuses by it, and the Caddy configuration is generated from it
//! ([`crate::caddy`]). A test compares it with the table in that document, row by row.

use crate::hosting::SiteClass;
use crate::path::SafeRelPath;

/// What happens to a file of a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Served with the type of the row.
    Inline,
    /// Served as plain text.
    Text,
    /// Served with the type of the row, for saving only.
    Download,
    /// Not taken at the upload, and not served should it be there after all.
    Refuse,
}

/// The type of a file with [`Delivery::Text`].
pub const PLAIN_TEXT: &str = "text/plain; charset=utf-8";

/// One row of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentRule {
    /// The extensions in lower case, without the dot. Empty in [`OTHER`].
    pub extensions: &'static [&'static str],
    /// The `Content-Type`.
    pub content_type: &'static str,
    /// On a site without an owner.
    pub anonymous: Delivery,
    /// On a site of an account.
    pub account: Delivery,
}

use Delivery::{Download, Inline, Refuse, Text};

const fn rule(
    extensions: &'static [&'static str],
    content_type: &'static str,
    anonymous: Delivery,
    account: Delivery,
) -> ContentRule {
    ContentRule {
        extensions,
        content_type,
        anonymous,
        account,
    }
}

/// Every known extension.
#[rustfmt::skip]
pub const CONTENT_RULES: &[ContentRule] = &[
    rule(&["html", "htm"], "text/html; charset=utf-8", Inline, Inline),
    rule(&["xhtml", "xht"], "application/xhtml+xml; charset=utf-8", Inline, Inline),
    rule(&["css"], "text/css; charset=utf-8", Inline, Inline),
    rule(&["js", "mjs"], "text/javascript; charset=utf-8", Text, Inline),
    rule(&["json", "map", "geojson"], "application/json; charset=utf-8", Inline, Inline),
    rule(&["webmanifest"], "application/manifest+json; charset=utf-8", Inline, Inline),
    rule(&["wasm"], "application/wasm", Download, Inline),
    rule(&["xml", "rss", "atom", "xsl", "xslt"], "application/xml; charset=utf-8", Inline, Inline),
    rule(&["svg"], "image/svg+xml; charset=utf-8", Inline, Inline),
    rule(&["txt", "md", "csv", "tsv", "log", "yaml", "yml", "toml", "ini"], "text/plain; charset=utf-8", Inline, Inline),
    rule(&["ts", "tsx", "jsx", "vue", "svelte", "rs", "py", "go", "c", "h", "cpp", "hpp", "java", "kt", "swift", "rb", "lua", "sql", "sh", "tex", "diff", "patch"], "text/plain; charset=utf-8", Inline, Inline),
    rule(&["vtt"], "text/vtt; charset=utf-8", Inline, Inline),
    rule(&["png"], "image/png", Inline, Inline),
    rule(&["jpg", "jpeg"], "image/jpeg", Inline, Inline),
    rule(&["gif"], "image/gif", Inline, Inline),
    rule(&["webp"], "image/webp", Inline, Inline),
    rule(&["avif"], "image/avif", Inline, Inline),
    rule(&["bmp"], "image/bmp", Inline, Inline),
    rule(&["ico"], "image/x-icon", Inline, Inline),
    rule(&["woff2"], "font/woff2", Inline, Inline),
    rule(&["woff"], "font/woff", Inline, Inline),
    rule(&["ttf"], "font/ttf", Inline, Inline),
    rule(&["otf"], "font/otf", Inline, Inline),
    rule(&["mp3"], "audio/mpeg", Inline, Inline),
    rule(&["m4a"], "audio/mp4", Inline, Inline),
    rule(&["ogg", "oga", "opus"], "audio/ogg", Inline, Inline),
    rule(&["wav"], "audio/wav", Inline, Inline),
    rule(&["flac"], "audio/flac", Inline, Inline),
    rule(&["mp4", "m4v"], "video/mp4", Inline, Inline),
    rule(&["webm"], "video/webm", Inline, Inline),
    rule(&["ogv"], "video/ogg", Inline, Inline),
    rule(&["pdf"], "application/pdf", Download, Inline),
    rule(&["zip"], "application/zip", Download, Download),
    rule(&["gz", "tgz", "svgz"], "application/gzip", Download, Download),
    rule(&["tar", "7z", "rar", "xz", "bz2", "zst"], "application/octet-stream", Download, Download),
    rule(&["doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "epub"], "application/octet-stream", Download, Download),
    rule(&["exe", "msi", "msix", "appx", "dll", "com", "scr", "cpl", "bat", "cmd", "ps1", "vbs", "vbe", "wsf", "wsh", "hta", "lnk", "url", "scf", "reg", "chm", "xll", "jar", "apk", "deb", "rpm", "dmg", "pkg", "appimage", "iso", "img", "docm", "xlsm", "pptm"], "application/octet-stream", Refuse, Download),
    rule(&["php", "phtml", "php5", "phar", "asp", "aspx", "jsp", "jspx", "cgi", "shtml", "shtm", "stm"], "application/octet-stream", Refuse, Refuse),
    rule(&["mht", "mhtml", "swf", "htc", "xap"], "application/octet-stream", Refuse, Refuse),
];

/// Every other file, also one without an extension: never guess.
pub const OTHER: ContentRule = rule(&[], "application/octet-stream", Download, Download);

impl ContentRule {
    /// The row for a file: its last extension counts, compared without (ASCII) case.
    #[must_use]
    pub fn of(path: &SafeRelPath) -> &'static Self {
        let extension = path
            .file_name()
            .rsplit_once('.')
            .map_or("", |(_, extension)| extension)
            .to_ascii_lowercase();
        CONTENT_RULES
            .iter()
            .find(|rule| rule.extensions.contains(&extension.as_str()))
            .unwrap_or(&OTHER)
    }

    /// What happens to such a file on a site of this class.
    #[must_use]
    pub const fn delivery(&self, class: SiteClass) -> Delivery {
        match class {
            // A text has its page and files that end in `.txt`. Should there be anything else, it may do nothing.
            SiteClass::Anonymous | SiteClass::Text | SiteClass::PicturedText => self.anonymous,
            SiteClass::Account => self.account,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const DOCUMENT: &str = include_str!("../../../docs/security/hosting.md");

    fn delivery(word: &str) -> Delivery {
        match word {
            "inline" => Inline,
            "text" => Text,
            "download" => Download,
            "refuse" => Refuse,
            other => panic!("not a delivery: {other}"),
        }
    }

    fn of(path: &str) -> &'static ContentRule {
        ContentRule::of(&SafeRelPath::parse(path).unwrap())
    }

    #[test]
    fn the_table_is_the_one_in_the_document() {
        let (_, rest) = DOCUMENT.split_once("<!-- content-types:start -->").unwrap();
        let (table, _) = rest.split_once("<!-- content-types:end -->").unwrap();
        let mut documented = Vec::new();
        for line in table.lines().filter(|line| line.starts_with("| `")) {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            documented.push((
                cells[1].trim_matches('`').to_owned(),
                cells[2].trim_matches('`').to_owned(),
                delivery(cells[3]),
                delivery(cells[4]),
            ));
        }
        let mut known: Vec<_> = CONTENT_RULES
            .iter()
            .map(|rule| {
                (
                    rule.extensions.join(" "),
                    rule.content_type.to_owned(),
                    rule.anonymous,
                    rule.account,
                )
            })
            .collect();
        known.push((
            "*".to_owned(),
            OTHER.content_type.to_owned(),
            OTHER.anonymous,
            OTHER.account,
        ));
        assert_eq!(documented, known);
    }

    #[test]
    fn an_extension_has_one_row_and_is_plain() {
        let mut seen = BTreeSet::new();
        for extension in CONTENT_RULES.iter().flat_map(|rule| rule.extensions) {
            assert!(seen.insert(extension), "{extension} is there twice");
            assert!(
                extension
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()),
                "{extension}"
            );
        }
    }

    #[test]
    fn the_last_extension_counts_without_case() {
        for (path, content_type) in [
            ("index.html", "text/html; charset=utf-8"),
            ("a/b/INDEX.HtMl", "text/html; charset=utf-8"),
            ("picture.svg.png", "image/png"),
            ("backup.tar.gz", "application/gzip"),
            ("page.html.exe", "application/octet-stream"),
        ] {
            assert_eq!(of(path).content_type, content_type, "{path}");
        }
        // No letter outside ASCII stands for one inside, whatever a case folding says.
        assert_eq!(of("drawing.\u{17f}vg"), &OTHER);
    }

    #[test]
    fn no_or_an_unknown_extension_is_a_download() {
        for path in ["LICENSE", "a.html/readme", "x.unknown", "html"] {
            assert_eq!(of(path), &OTHER, "{path}");
        }
    }

    #[test]
    fn the_class_picks_the_column() {
        let script = of("app.js");
        assert_eq!(script.delivery(SiteClass::Anonymous), Text);
        assert_eq!(script.delivery(SiteClass::Account), Inline);
        let program = of("setup.exe");
        assert_eq!(program.delivery(SiteClass::Anonymous), Refuse);
        assert_eq!(program.delivery(SiteClass::Account), Download);
    }
}
