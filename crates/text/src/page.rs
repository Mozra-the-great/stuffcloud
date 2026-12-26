//! The page of a text: one document with everything in it, so that it can also be sent alone.

use std::fmt::Write as _;

use crate::escape::{one_line_end, push_address_part, push_text};
use crate::highlight::{Budget, push_code};
use crate::markdown::render;
use crate::text::{Text, TextFile};

/// Whether the page shows the pictures that Markdown names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pictures {
    /// There is a link to each. The page loads nothing.
    #[default]
    AsLinks,
    /// It shows those with an `https:` address, the first [`MAX_PICTURES`](crate::limits::MAX_PICTURES) of them. **Their servers learn the network address of everybody who reads the page.** The page
    /// tells them nothing else: neither its own address nor anything in it.
    Shown,
}

/// The policy that the page brings along, next to the one in the headers of its site; a browser obeys both. Nothing runs,
/// nothing is loaded and nothing is sent, and the only styles are those of `STYLE`, by their hash.
pub const POLICY: &str = "default-src 'none'; style-src 'sha256-8lbZSOCXISyZ/2wt4OrYVArN3dg7yrXbHUsMFwsb1NE='; base-uri 'none'; form-action 'none'";

/// The same for [`Pictures::Shown`].
pub const POLICY_WITH_PICTURES: &str = "default-src 'none'; style-src 'sha256-8lbZSOCXISyZ/2wt4OrYVArN3dg7yrXbHUsMFwsb1NE='; img-src https:; base-uri 'none'; form-action 'none'";

/// Which renderer this is. `app` keeps it with each page and writes the pages of another one again from their raw files, so a mistake that
/// was repaired does not live on in old pages (ADR 0067). **Raise it with every change of what a page looks like**; the
/// test `the_number_of_the_renderer_changes_with_its_pages` notices one that was forgotten.
pub const RENDERER: u32 = 3;

/// The styles. Each colour has a contrast of at least 4.5 to 1 on its ground (a test counts). Long lines wrap, so nothing on
/// the page has to be scrolled sideways.
const STYLE: &str = "
:root { color-scheme: light dark; --ground: #ffffff; --panel: #f6f8fa; --line: #818b98; --text: #1f2328; --link: #0550ae;
  --c: #57606a; --s: #0a3069; --n: #0550ae; --w: #a40e26; --k: #116329; --a: #116329; --r: #a40e26 }
@media (prefers-color-scheme: dark) {
  :root { --ground: #0d1117; --panel: #161b22; --line: #6e7681; --text: #e6edf3; --link: #79c0ff;
    --c: #9da7b3; --s: #a5d6ff; --n: #79c0ff; --w: #ff9790; --k: #7ee787; --a: #7ee787; --r: #ff9790 }
}
body { margin: 0 auto; max-width: 70rem; padding: 1.5rem; background: var(--ground); color: var(--text); font: 1rem/1.6 system-ui, sans-serif }
a { color: var(--link) }
h1, h2, h3, h4, h5, h6, p, li, td, th { overflow-wrap: anywhere }
h1 { font-size: 1.6rem; line-height: 1.3 }
h2 { margin: 0; font-size: 1.1rem }
.file { margin: 2rem 0; border: 1px solid var(--line); border-radius: 6px }
.bar { display: flex; flex-wrap: wrap; gap: 0 1.5rem; align-items: baseline; padding: 0.5rem 1rem; background: var(--panel); border-bottom: 1px solid var(--line); border-radius: 6px 6px 0 0 }
.bar p { margin: 0 }
pre, code { font-family: ui-monospace, monospace; font-size: 0.9rem }
pre { margin: 0; padding: 1rem; white-space: pre-wrap; overflow-wrap: anywhere; tab-size: 4 }
.md { padding: 0 1rem }
.md pre, .md :not(pre) > code { background: var(--panel); border-radius: 4px }
.md :not(pre) > code { padding: 0.1em 0.3em }
.md li > p { margin: 0.25rem 0 }
img { max-width: 100%; height: auto }
blockquote { margin: 1rem 0; padding: 0 1rem; border-left: 4px solid var(--line) }
table { border-collapse: collapse }
td, th { border: 1px solid var(--line); padding: 0.3rem 0.6rem; text-align: start }
.c { color: var(--c) }
.s { color: var(--s) }
.n { color: var(--n) }
.w { color: var(--w) }
.k { color: var(--k) }
.a { color: var(--a) }
.r { color: var(--r) }
";

impl Text {
    /// The page: `index.html` of the site. (Writing to a `String` cannot fail.)
    #[must_use]
    pub fn page(&self, pictures: Pictures) -> String {
        let mut html = String::from(
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"",
        );
        html.push_str(match pictures {
            Pictures::AsLinks => POLICY,
            Pictures::Shown => POLICY_WITH_PICTURES,
        });
        html.push_str("\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>");
        push_text(&mut html, self.heading());
        html.push_str("</title>\n<style>");
        html.push_str(STYLE);
        html.push_str("</style>\n</head>\n<body>\n<h1 dir=\"auto\">");
        push_text(&mut html, self.heading());
        html.push_str("</h1>\n");
        if self.files().len() > 1 {
            self.push_list(&mut html);
        }
        html.push_str("<main>\n");
        let mut budget = Budget::new();
        for (file, number) in self.files().iter().zip(1_usize..) {
            self.push_file(&mut html, (file, number), pictures, &mut budget);
        }
        html.push_str("</main>\n</body>\n</html>\n");
        html
    }

    fn push_list(&self, html: &mut String) {
        html.push_str("<nav aria-label=\"Files / Dateien\">\n<ul>\n");
        for (file, number) in self.files().iter().zip(1_usize..) {
            let _ = write!(html, "<li><a href=\"#file-{number}\" dir=\"auto\">");
            push_text(html, file.name());
            html.push_str("</a></li>\n");
        }
        html.push_str("</ul>\n</nav>\n");
    }

    fn push_file(
        &self,
        html: &mut String,
        (file, number): (&TextFile, usize),
        pictures: Pictures,
        budget: &mut Budget,
    ) {
        let language = file.language();
        let _ = write!(
            html,
            "<section class=\"file\" id=\"file-{number}\" aria-labelledby=\"name-{number}\">\n<div class=\"bar\">\n<h2 id=\"name-{number}\" dir=\"auto\">"
        );
        push_text(html, file.name());
        html.push_str("</h2>\n<p>");
        push_text(html, language.name);
        html.push_str("</p>\n<p><a href=\"raw/");
        push_address_part(html, file.raw_path().file_name());
        let _ = write!(
            html,
            "\" id=\"raw-{number}\" aria-labelledby=\"raw-{number} name-{number}\">Raw text / <span lang=\"de\">Rohtext</span></a></p>\n</div>\n"
        );
        let content = one_line_end(file.content());
        let rendered = language
            .is_markdown()
            .then(|| render(&content, self.files(), pictures, budget))
            .flatten();
        if let Some(rendered) = rendered {
            html.push_str("<div class=\"md\" dir=\"auto\">\n");
            html.push_str(&rendered);
            html.push_str("</div>\n");
        } else {
            // Code goes from the left to the right, whatever its first comment is written in.
            let direction = if language.is_code() { "ltr" } else { "auto" };
            let _ = write!(html, "<pre dir=\"{direction}\"><code>");
            push_code(html, language, &content, budget);
            html.push_str("</code></pre>\n");
        }
        html.push_str("</section>\n");
    }
}
