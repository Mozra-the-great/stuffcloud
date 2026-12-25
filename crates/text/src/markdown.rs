//! Markdown as HTML.
//!
//! The parser says what is there, and this module writes it: only the elements below, without an attribute that comes from
//! the text, except the address of a link and the number that a list starts with. HTML in the text has no element here, so it
//! is shown as it was written. That is why nothing has to be taken out afterwards.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};
use stuffcloud_core::hidden_char::is_hidden_char;

use crate::escape::push_text;
use crate::highlight::{Budget, push_code};
use crate::language::{Language, PLAIN};
use crate::limits::{MARKDOWN_EXTRA, MARKDOWN_GROWTH, MAX_ADDRESS_BYTES, MAX_DEPTH};
use crate::text::TextFile;

/// Where a link may lead. Everything else is no link: `javascript:` and `data:` run or show what the text says, and a page
/// of the same site that is not one of the files does not exist.
const SCHEMES: [&str; 3] = ["https://", "http://", "mailto:"];

/// Bytes that an element adds to a page apart from its growth ([`MARKDOWN_GROWTH`]).
const ELEMENT_BYTES: usize = 24;

/// `source` as HTML, or `None` when that needs more elements or bytes than the page may have. `budget` is then as it was.
/// A link to the name of one of `files` leads to its place on the page.
pub(crate) fn render(source: &str, files: &[TextFile], budget: &mut Budget) -> Option<String> {
    let before = *budget;
    let mut renderer = Renderer {
        html: String::with_capacity(source.len()),
        files,
        budget,
        closers: Vec::new(),
        flat: 0,
        link: None,
        in_head: false,
        code: None,
    };
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(source, options) {
        if renderer.event(event).is_none()
            || !fits(
                renderer.html.len(),
                source.len(),
                before.since(*renderer.budget),
            )
        {
            *renderer.budget = before;
            return None;
        }
    }
    Some(renderer.html)
}

/// Whether Markdown of `source` bytes may become `html` bytes with this many elements.
const fn fits(html: usize, source: usize, elements: usize) -> bool {
    html <= source
        .saturating_mul(MARKDOWN_GROWTH)
        .saturating_add(MARKDOWN_EXTRA)
        .saturating_add(elements.saturating_mul(ELEMENT_BYTES))
}

struct Renderer<'t> {
    html: String,
    files: &'t [TextFile],
    budget: &'t mut Budget,
    /// The end of everything that has begun, empty when nothing was written for it.
    closers: Vec<&'static str>,
    /// How many of them, at the end, are nested too deep to be written.
    flat: usize,
    /// The link that is open: where its text starts, and where it leads.
    link: Option<(usize, String)>,
    /// Whether the cells are those of the first row of a table.
    in_head: bool,
    /// The block of code that is being read.
    code: Option<(&'static Language, String)>,
}

impl Renderer<'_> {
    /// Writes an event. `None` when there are no more elements.
    fn event(&mut self, event: Event<'_>) -> Option<()> {
        match event {
            Event::Start(tag) => self.start(&tag)?,
            Event::End(end) => self.end(end),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => match &mut self.code
            {
                Some((_, code)) => code.push_str(&text),
                None => push_text(&mut self.html, &text),
            },
            Event::Code(text) => {
                self.element("<code>")?;
                push_text(&mut self.html, &text);
                self.html.push_str("</code>");
            }
            Event::SoftBreak => self.html.push('\n'),
            Event::HardBreak => self.element("<br>\n")?,
            Event::Rule => self.element("<hr>\n")?,
            Event::TaskListMarker(done) => self.html.push_str(if done { "☑ " } else { "☐ " }),
            // Not switched on.
            Event::InlineMath(_) | Event::DisplayMath(_) | Event::FootnoteReference(_) => {}
        }
        Some(())
    }

    fn element(&mut self, html: &str) -> Option<()> {
        self.budget.spend().then(|| self.html.push_str(html))
    }

    fn start(&mut self, tag: &Tag<'_>) -> Option<()> {
        // A table without cells and a list without entries would be worse than none, so their parts have to fit too.
        let levels: usize = match tag {
            Tag::Table(_) => 3,
            Tag::List(_) => 2,
            _ => 1,
        };
        match tag {
            Tag::CodeBlock(kind) => {
                let label = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split([' ', ',', '{']).next().unwrap_or_default()
                    }
                    CodeBlockKind::Indented => "",
                };
                self.code = Some((Language::of_label(label), String::new()));
            }
            Tag::HtmlBlock => self.code = Some((&PLAIN, String::new())),
            Tag::TableHead => self.in_head = true,
            _ => {}
        }
        if self.flat > 0 || self.closers.len().saturating_add(levels) > MAX_DEPTH {
            self.flat = self.flat.saturating_add(1);
            self.closers.push("");
            return Some(());
        }
        let (open, close) = match tag {
            Tag::Paragraph => ("<p>", "</p>\n"),
            // The page has the first two levels: the title and the names of the files.
            Tag::Heading {
                level: HeadingLevel::H1,
                ..
            } => ("<h3>", "</h3>\n"),
            Tag::Heading {
                level: HeadingLevel::H2,
                ..
            } => ("<h4>", "</h4>\n"),
            Tag::Heading {
                level: HeadingLevel::H3,
                ..
            } => ("<h5>", "</h5>\n"),
            Tag::Heading { .. } => ("<h6>", "</h6>\n"),
            Tag::BlockQuote(_) => ("<blockquote>\n", "</blockquote>\n"),
            Tag::CodeBlock(_) | Tag::HtmlBlock => ("<pre><code>", "</code></pre>\n"),
            Tag::List(None) => ("<ul>\n", "</ul>\n"),
            Tag::List(Some(first)) => {
                let close = "</ol>\n";
                self.closers.push(close);
                return self.element(&format!("<ol start=\"{first}\">\n"));
            }
            Tag::Item => ("<li>", "</li>\n"),
            Tag::Table(_) => ("<table>\n", "</tbody>\n</table>\n"),
            Tag::TableHead => ("<thead>\n<tr>", "</tr>\n</thead>\n<tbody>\n"),
            Tag::TableRow => ("<tr>", "</tr>\n"),
            Tag::TableCell if self.in_head => ("<th>", "</th>"),
            Tag::TableCell => ("<td>", "</td>"),
            Tag::Emphasis => ("<em>", "</em>"),
            Tag::Strong => ("<strong>", "</strong>"),
            Tag::Strikethrough => ("<del>", "</del>"),
            Tag::Link {
                link_type,
                dest_url,
                ..
            } => {
                let address = self.address(*link_type, dest_url);
                return self.open_link(address);
            }
            Tag::Image {
                link_type,
                dest_url,
                ..
            } => {
                // A picture from elsewhere would tell its server who reads the text, so there is a link to it.
                let address = self.address(*link_type, dest_url);
                self.open_link(address)?;
                self.html.push_str("🖼 ");
                return Some(());
            }
            // Not switched on.
            Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::Superscript
            | Tag::Subscript
            | Tag::MetadataBlock(_) => {
                self.closers.push("");
                return Some(());
            }
        };
        self.closers.push(close);
        self.element(open)
    }

    /// Opens a link, unless there is no address for it or it stands in another one.
    fn open_link(&mut self, address: Option<String>) -> Option<()> {
        let Some(address) = address.filter(|_| self.link.is_none()) else {
            self.closers.push("");
            return Some(());
        };
        self.closers.push("</a>");
        self.element("<a href=\"")?;
        push_text(&mut self.html, &address);
        self.html.push_str("\" rel=\"nofollow\">");
        self.link = Some((self.html.len(), address));
        Some(())
    }

    fn end(&mut self, end: TagEnd) {
        if let Some((language, code)) = self.code.take() {
            push_code(&mut self.html, language, &code, self.budget);
        }
        if end == TagEnd::TableHead {
            self.in_head = false;
        }
        let close = self.closers.pop().unwrap_or_default();
        if self.flat > 0 {
            // What was a block of its own is at least a word of its own.
            self.flat = self.flat.saturating_sub(1);
            self.html.push('\n');
        }
        if close == "</a>"
            && let Some((start, address)) = self.link.take()
            && start == self.html.len()
        {
            push_text(&mut self.html, &address);
        }
        self.html.push_str(close);
    }

    /// Where a link leads, if it may.
    fn address(&self, link_type: LinkType, address: &str) -> Option<String> {
        let name = address.strip_prefix("./").unwrap_or(address);
        if let Some(at) = self.files.iter().position(|file| file.name() == name) {
            return Some(format!("#file-{}", at.saturating_add(1)));
        }
        let address = if link_type == LinkType::Email {
            format!("mailto:{address}")
        } else {
            address.to_owned()
        };
        is_allowed(&address).then_some(address)
    }
}

/// Whether a link may lead there. Browsers take white space and control characters out of an address before they read it, so
/// one that has them is refused.
fn is_allowed(address: &str) -> bool {
    address.len() <= MAX_ADDRESS_BYTES
        && !address
            .chars()
            .any(|c| c.is_whitespace() || is_hidden_char(c))
        && SCHEMES.iter().any(|scheme| {
            address
                .get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        })
}

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;
