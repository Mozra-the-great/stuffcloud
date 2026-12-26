//! Markdown as HTML.
//!
//! This is a parser of our own for the part of Markdown that a page shows. It writes the page while it reads: only the elements
//! below, without an attribute that comes from the text, except the address of a link and the number that a list starts with. HTML
//! in the text has no element here, so it is shown as it was written.
//!
//! **Its time and its memory grow with the length of the text and with nothing else.** Four rules make that so:
//!
//! - Blocks inside each other are limited ([`MAX_DEPTH`]), so a line is compared with a fixed number of them.
//! - The text of a block is read once, by `inline`, which never starts again from a place that depends on the text.
//! - Whatever a text can use often is worked out once: where a definition leads is known before the first link to it.
//! - What is written is counted while it is written. Nothing is filled up: a row of a table has the cells that it has.

use crate::escape::push_text;
use crate::highlight::{Budget, push_code};
use crate::inline::{Kind, Marks, Style, marks};
use crate::language::{Language, PLAIN};
use crate::limits::{MARKDOWN_EXTRA, MARKDOWN_GROWTH, MAX_DEPTH};
use crate::line::{
    Fence, Line, TAB, cells, ends_fence, fence, heading, is_html, is_rule, is_table, marker,
    underline,
};
use crate::link::{Definitions, To, is_allowed, plain};
use crate::page::Pictures;
use crate::text::TextFile;

/// Bytes that an element adds to a page apart from its growth ([`MARKDOWN_GROWTH`]).
const ELEMENT_BYTES: usize = 24;

/// Levels for quotes, lists and emphasis together. A table has four more, and a link and code in it one each.
const NESTED: usize = MAX_DEPTH.saturating_sub(6);

/// `source` as HTML, or `None` when that needs more elements or bytes than the page may have. `budget` is then as it was.
/// A link to the name of one of `files` leads to its place on the page.
pub(crate) fn render(
    source: &str,
    files: &[TextFile],
    pictures: Pictures,
    budget: &mut Budget,
) -> Option<String> {
    let before = *budget;
    let definitions = Definitions::of(source, |raw| target(raw, files));
    let mut renderer = Renderer {
        page: Page {
            html: String::with_capacity(source.len()),
            source: source.len(),
            files,
            pictures,
            budget,
            before,
        },
        definitions: &definitions,
        blocks: Vec::new(),
        leaf: Leaf::None,
        fresh: false,
    };
    if renderer.all(source).is_none() {
        *renderer.page.budget = before;
        return None;
    }
    Some(renderer.page.html)
}

/// Whether Markdown of `source` bytes may become `html` bytes with this many elements.
const fn fits(html: usize, source: usize, elements: usize) -> bool {
    html <= source
        .saturating_mul(MARKDOWN_GROWTH)
        .saturating_add(MARKDOWN_EXTRA)
        .saturating_add(elements.saturating_mul(ELEMENT_BYTES))
}

/// Where a link leads, if it may. `raw` is the address as it is written.
fn target(raw: &str, files: &[TextFile]) -> Option<String> {
    let address = plain(raw);
    let name = address.strip_prefix("./").unwrap_or(&address);
    if let Some(at) = files.iter().position(|file| file.name() == name) {
        return Some(format!("#file-{}", at.saturating_add(1)));
    }
    is_allowed(&address).then_some(address)
}

/// The address that a picture is loaded from: only one with `https:`, so nobody on the way sees or changes it.
fn source_of(to: To<'_>, page: &Page<'_>) -> Option<String> {
    let address = match (page.pictures, to) {
        (Pictures::AsLinks, _) | (_, To::Nowhere) => return None,
        (Pictures::Shown, To::Written(raw)) => target(raw, page.files)?,
        (Pictures::Shown, To::Defined(to)) => to.to_owned(),
    };
    address
        .get(..8)
        .is_some_and(|start| start.eq_ignore_ascii_case("https://"))
        .then_some(address)
}

/// What is written, and how much that may be.
struct Page<'t> {
    html: String,
    source: usize,
    files: &'t [TextFile],
    pictures: Pictures,
    budget: &'t mut Budget,
    before: Budget,
}

impl Page<'_> {
    /// Writes the start of an element. `None` when the page has no room for it.
    fn element(&mut self, html: &str) -> Option<()> {
        if !self.budget.spend() {
            return None;
        }
        self.html.push_str(html);
        self.check()
    }

    fn check(&self) -> Option<()> {
        fits(
            self.html.len(),
            self.source,
            self.before.since(*self.budget),
        )
        .then_some(())
    }

    fn link(&mut self, address: &str) -> Option<()> {
        self.element("<a href=\"")?;
        push_text(&mut self.html, address);
        self.html.push_str("\" rel=\"nofollow noreferrer\">");
        self.check()
    }
}

/// A link that is open, and where its text starts.
struct Link {
    /// How many are around it.
    outside: usize,
    start: usize,
    address: String,
}

/// A picture that is open. Its words are written into an attribute, so nothing in it is an element.
struct Picture {
    /// How many links and pictures are around it.
    outside: usize,
    /// Where its words start.
    start: usize,
}

/// A block that has other blocks in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Block {
    Quote,
    /// An entry of a list: the character of its marker, and the columns before its text.
    Item {
        mark: char,
        indent: usize,
    },
}

impl Block {
    /// The elements that it is made of.
    const fn depth(self) -> usize {
        match self {
            Self::Quote => 1,
            Self::Item { .. } => 2,
        }
    }

    /// Whether `line` is in it too. Its part of the line is read then.
    fn goes_on(self, line: &mut Line<'_>) -> bool {
        match self {
            Self::Quote => quote(line),
            Self::Item { indent, .. } => {
                if !line.is_blank() && line.indent(indent) < indent {
                    return false;
                }
                let _ = line.skip(indent);
                true
            }
        }
    }
}

/// Reads the `>` of a quote.
fn quote(line: &mut Line<'_>) -> bool {
    let mut next = *line;
    let _ = next.skip(TAB.saturating_sub(1));
    if !next.rest().starts_with('>') {
        return false;
    }
    next.take(1);
    let _ = next.skip(1);
    *line = next;
    true
}

/// The block that is being read, and has no others in it.
enum Leaf {
    None,
    Paragraph {
        text: String,
        /// Where its last line starts.
        last: usize,
        /// Whether it is the first thing in an entry of a list.
        fresh: bool,
    },
    /// Code between fences that were indented by so many columns.
    Fenced {
        fence: Fence,
        indent: usize,
        language: &'static Language,
        text: String,
    },
    Indented(String),
    Html(String),
    Table,
}

struct Renderer<'t> {
    page: Page<'t>,
    definitions: &'t Definitions<'t>,
    blocks: Vec<Block>,
    leaf: Leaf,
    /// Whether an entry of a list has begun and has nothing yet.
    fresh: bool,
}

impl Renderer<'_> {
    fn all(&mut self, source: &str) -> Option<()> {
        for line in source.split('\n') {
            self.line(Line::new(line))?;
        }
        self.close(0, false)
    }

    fn line(&mut self, mut line: Line<'_>) -> Option<()> {
        let mut inside = 0_usize;
        for block in &self.blocks {
            if !block.goes_on(&mut line) {
                break;
            }
            inside = inside.saturating_add(1);
        }
        if inside == self.blocks.len() && self.go_on(&line)? {
            return Some(());
        }
        for _ in 0..NESTED {
            if !self.open(&mut line, inside)? {
                break;
            }
            inside = self.blocks.len();
        }
        let done = self.start(line, inside);
        if !line.is_blank() {
            self.fresh = false;
        }
        done
    }

    /// Reads a line of a block that takes every line until its end.
    fn go_on(&mut self, line: &Line<'_>) -> Option<bool> {
        let mut line = *line;
        match &mut self.leaf {
            Leaf::Fenced {
                fence,
                indent,
                text,
                ..
            } => {
                let mut end = line;
                let _ = end.skip(TAB.saturating_sub(1));
                if ends_fence(end.rest(), *fence) {
                    self.finish()?;
                } else {
                    let _ = line.skip(*indent);
                    line.push_to(text);
                }
                Some(true)
            }
            Leaf::Indented(text) if line.is_blank() || line.indent(TAB) == TAB => {
                let _ = line.skip(TAB);
                line.push_to(text);
                Some(true)
            }
            Leaf::Html(text) if !line.is_blank() => {
                line.push_to(text);
                Some(true)
            }
            _ => Some(false),
        }
    }

    fn depth(&self, blocks: usize) -> usize {
        self.blocks
            .iter()
            .take(blocks)
            .fold(0, |depth, block| depth.saturating_add(block.depth()))
    }

    /// Opens the quote or the entry of a list that `line` begins with, inside the first `inside` blocks.
    fn open(&mut self, line: &mut Line<'_>, inside: usize) -> Option<bool> {
        let indent = line.indent(TAB);
        if indent == TAB {
            return Some(false);
        }
        let mut next = *line;
        let mut number = None;
        let block = if quote(&mut next) {
            Block::Quote
        } else {
            let _ = next.skip(indent);
            let Some(marker) = marker(next.rest()).filter(|_| !is_rule(next.rest())) else {
                return Some(false);
            };
            next.take(marker.length);
            number = marker.number;
            // `1984.` or a lonely `-` at the start of a line is mostly no list.
            let in_text =
                inside == self.blocks.len() && matches!(self.leaf, Leaf::Paragraph { .. });
            if in_text && (next.is_blank() || number.is_some_and(|number| number != 1)) {
                return Some(false);
            }
            // More spaces are those of a block of code.
            let spaces = Some(next.indent(TAB.saturating_add(1)))
                .filter(|&spaces| spaces <= TAB && !next.is_blank())
                .unwrap_or(1);
            let _ = next.skip(spaces);
            Block::Item {
                mark: marker.mark,
                indent: indent.saturating_add(marker.length).saturating_add(spaces),
            }
        };
        if self.depth(inside).saturating_add(block.depth()) > NESTED {
            return Some(false);
        }
        let in_list = matches!(
            (self.blocks.get(inside), block),
            (Some(Block::Item { mark: one, .. }), Block::Item { mark: other, .. }) if *one == other
        );
        self.close(inside, in_list)?;
        match (block, number) {
            (Block::Quote, _) => self.page.element("<blockquote>\n")?,
            _ if in_list => {}
            (_, None) => self.page.element("<ul>\n")?,
            (_, Some(number)) => self.page.element(&format!("<ol start=\"{number}\">\n"))?,
        }
        self.fresh = block != Block::Quote;
        if self.fresh {
            self.page.element("<li>")?;
        }
        self.blocks.push(block);
        *line = next;
        Some(true)
    }

    /// Ends every block but the first `inside`. With `in_list` the list of the last one that ends goes on.
    fn close(&mut self, inside: usize, in_list: bool) -> Option<()> {
        self.finish()?;
        let ended = self.blocks.split_off(inside.min(self.blocks.len()));
        for (at, block) in ended.iter().enumerate().rev() {
            self.page.html.push_str(match block {
                Block::Quote => "</blockquote>\n",
                Block::Item { .. } if in_list && at == 0 => "</li>\n",
                Block::Item {
                    mark: '.' | ')', ..
                } => "</li>\n</ol>\n",
                Block::Item { .. } => "</li>\n</ul>\n",
            });
        }
        Some(())
    }

    /// Reads what is left of a line after the starts of its blocks.
    fn start(&mut self, line: Line<'_>, inside: usize) -> Option<()> {
        if line.is_blank() {
            return self.close(inside, false);
        }
        let indent = line.indent(TAB);
        let mut next = line;
        let _ = next.skip(indent);
        if indent < TAB {
            if self.start_leaf(line, next.rest(), inside)? {
                return Some(());
            }
        } else if !matches!(self.leaf, Leaf::Paragraph { .. }) {
            self.close(inside, false)?;
            let mut code = String::new();
            next.push_to(&mut code);
            self.leaf = Leaf::Indented(code);
            return Some(());
        }
        let text = next.rest().trim_start_matches([' ', '\t']);
        if let Leaf::Paragraph {
            text: all, last, ..
        } = &mut self.leaf
        {
            // Also when the line has none of the marks of the blocks around it.
            all.push('\n');
            *last = all.len();
            all.push_str(text);
        } else {
            self.close(inside, false)?;
            self.leaf = Leaf::Paragraph {
                text: text.to_owned(),
                last: 0,
                fresh: self.fresh,
            };
        }
        Some(())
    }

    /// Whether `text`, the line without its spaces, was the start of something else than a paragraph.
    fn start_leaf(&mut self, line: Line<'_>, text: &str, inside: usize) -> Option<bool> {
        if inside == self.blocks.len() {
            if let Leaf::Paragraph {
                text: all, last, ..
            } = &self.leaf
            {
                let (before, head) = all.split_at_checked(*last).unwrap_or((all, ""));
                if is_table(head, text) {
                    let (before, head) = (before.to_owned(), head.to_owned());
                    self.leaf = Leaf::None;
                    self.paragraph(&before, false)?;
                    self.table(&head)?;
                    return Some(true);
                }
                if let Some(level) = underline(text) {
                    let title = self.without_definitions(all).to_owned();
                    self.leaf = Leaf::None;
                    // Below nothing it is no line of a heading.
                    if !title.is_empty() {
                        self.heading(level, &title)?;
                        return Some(true);
                    }
                }
            } else if matches!(self.leaf, Leaf::Table)
                && heading(text).is_none()
                && fence(text).is_none()
                && !is_html(text)
                && !is_rule(text)
            {
                self.row(text, "<td>", "</td>")?;
                return Some(true);
            }
        }
        if let Some((level, title)) = heading(text) {
            self.close(inside, false)?;
            self.heading(level, title)?;
        } else if is_rule(text) {
            self.close(inside, false)?;
            self.page.element("<hr>\n")?;
        } else if let Some((fence, language)) = fence(text) {
            self.close(inside, false)?;
            self.leaf = Leaf::Fenced {
                fence,
                indent: line.indent(TAB),
                language,
                text: String::new(),
            };
        } else if is_html(text) {
            self.close(inside, false)?;
            let mut html = String::new();
            line.push_to(&mut html);
            self.leaf = Leaf::Html(html);
        } else {
            return Some(false);
        }
        Some(true)
    }

    /// Writes the block that was being read.
    fn finish(&mut self) -> Option<()> {
        match std::mem::replace(&mut self.leaf, Leaf::None) {
            Leaf::None => Some(()),
            Leaf::Paragraph { text, fresh, .. } => self.paragraph(&text, fresh),
            Leaf::Fenced { language, text, .. } => self.code(language, &text),
            Leaf::Indented(text) | Leaf::Html(text) => {
                self.code(&PLAIN, text.trim_end_matches('\n'))
            }
            Leaf::Table => {
                self.page.html.push_str("</tbody>\n</table>\n");
                Some(())
            }
        }
    }

    fn code(&mut self, language: &'static Language, text: &str) -> Option<()> {
        self.page.element("<pre><code>")?;
        push_code(&mut self.page.html, language, text, self.page.budget);
        self.page.html.push_str("</code></pre>\n");
        self.page.check()
    }

    /// `text` without the definitions of links at its start.
    fn without_definitions<'a>(&self, text: &'a str) -> &'a str {
        let mut rest = text;
        while !rest.is_empty() {
            let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
            if !self.definitions.has(line) {
                break;
            }
            rest = after;
        }
        rest
    }

    fn paragraph(&mut self, text: &str, fresh: bool) -> Option<()> {
        let text = self.without_definitions(text).trim_end();
        if text.is_empty() {
            return Some(());
        }
        self.page.element("<p>")?;
        let task = [("[ ] ", "☐ "), ("[x] ", "☑ "), ("[X] ", "☑ ")]
            .into_iter()
            .filter(|_| fresh)
            .find_map(|(mark, sign)| Some((sign, text.strip_prefix(mark)?)));
        let text = task.map_or(text, |(sign, text)| {
            self.page.html.push_str(sign);
            text
        });
        self.inline(text)?;
        self.page.html.push_str("</p>\n");
        Some(())
    }

    /// The page has the first two levels of headings: its title and the names of the files.
    fn heading(&mut self, level: usize, text: &str) -> Option<()> {
        let (open, close) = match level {
            1 => ("<h3>", "</h3>\n"),
            2 => ("<h4>", "</h4>\n"),
            3 => ("<h5>", "</h5>\n"),
            _ => ("<h6>", "</h6>\n"),
        };
        self.page.element(open)?;
        self.inline(text.trim_end())?;
        self.page.html.push_str(close);
        Some(())
    }

    fn table(&mut self, head: &str) -> Option<()> {
        self.page.element("<table>\n")?;
        self.page.element("<thead>\n")?;
        self.row(head, "<th>", "</th>")?;
        self.page.html.push_str("</thead>\n");
        self.page.element("<tbody>\n")?;
        self.leaf = Leaf::Table;
        Some(())
    }

    fn row(&mut self, text: &str, open: &str, close: &str) -> Option<()> {
        self.page.element("<tr>")?;
        for cell in cells(text) {
            self.page.element(open)?;
            // It is `\|` in a table also inside code.
            self.inline(&cell.replace("\\|", "|"))?;
            self.page.html.push_str(close);
        }
        self.page.html.push_str("</tr>\n");
        Some(())
    }

    /// Writes the text of a block.
    fn inline(&mut self, text: &str) -> Option<()> {
        let Marks { all, pairs } = marks(text, self.definitions)?;
        let mut pairs = pairs.as_slice();
        let mut writer = Inline {
            room: NESTED.saturating_sub(self.depth(self.blocks.len())),
            flat: 0,
            links: 0,
            link: None,
            picture: None,
        };
        let mut at = 0_usize;
        for (number, mark) in all.iter().enumerate() {
            let piece = |from: usize, to: usize| text.get(from..to).unwrap_or_default();
            push_text(&mut self.page.html, piece(at, mark.start));
            at = mark.end;
            let source = piece(mark.start, mark.end);
            match mark.kind {
                Kind::Text => push_text(&mut self.page.html, source),
                Kind::Char(c) => push_text(&mut self.page.html, c.encode_utf8(&mut [0; 4])),
                Kind::Break if writer.picture.is_some() => self.page.html.push('\n'),
                Kind::Break => self.page.element("<br>\n")?,
                Kind::Code(code) if writer.picture.is_some() => {
                    push_text(&mut self.page.html, code);
                }
                Kind::Code(code) => {
                    self.page.element("<code>")?;
                    push_text(&mut self.page.html, &code.replace('\n', " "));
                    self.page.html.push_str("</code>");
                }
                Kind::Run => {
                    let count = pairs.partition_point(|pair| pair.mark == number);
                    let (these, rest) = pairs.split_at_checked(count).unwrap_or((pairs, &[]));
                    pairs = rest;
                    let used = these.iter().fold(0_usize, |used, pair| {
                        used.saturating_add(pair.style.width())
                    });
                    for pair in these.iter().filter(|pair| !pair.opens) {
                        writer.end(&mut self.page, pair.style);
                    }
                    push_text(&mut self.page.html, source.get(used..).unwrap_or_default());
                    for pair in these.iter().rev().filter(|pair| pair.opens) {
                        writer.begin(&mut self.page, pair.style)?;
                    }
                }
                Kind::Open { image, to } => writer.open(&mut self.page, image, to)?,
                Kind::Close => writer.close(&mut self.page),
                Kind::Address { email, to } => writer.address(&mut self.page, email, to)?,
            }
        }
        push_text(&mut self.page.html, text.get(at..).unwrap_or_default());
        self.page.check()
    }
}

/// What is open inside a block.
struct Inline {
    /// How many more elements of emphasis can be inside each other.
    room: usize,
    /// Elements that would be nested deeper. They are the innermost ones, and nothing is written for them.
    flat: usize,
    /// How many links and pictures are open, also those that lead nowhere.
    links: usize,
    /// The one of them that is written. There is none in another one.
    link: Option<Link>,
    /// The picture whose words are being written.
    picture: Option<Picture>,
}

impl Inline {
    fn begin(&mut self, page: &mut Page<'_>, style: Style) -> Option<()> {
        // Emphasis ends on the same side of a picture as it begins.
        if self.picture.is_some() {
            return Some(());
        }
        let Some(room) = self.room.checked_sub(1) else {
            self.flat = self.flat.saturating_add(1);
            return Some(());
        };
        self.room = room;
        page.element(match style {
            Style::Emphasis => "<em>",
            Style::Strong => "<strong>",
            Style::Struck => "<del>",
        })
    }

    fn end(&mut self, page: &mut Page<'_>, style: Style) {
        if self.picture.is_some() {
            return;
        }
        if let Some(flat) = self.flat.checked_sub(1) {
            self.flat = flat;
            return;
        }
        self.room = self.room.saturating_add(1);
        page.html.push_str(match style {
            Style::Emphasis => "</em>",
            Style::Strong => "</strong>",
            Style::Struck => "</del>",
        });
    }

    fn open(&mut self, page: &mut Page<'_>, image: bool, to: To<'_>) -> Option<()> {
        let outside = self.links;
        self.links = outside.saturating_add(1);
        if self.picture.is_some() {
            return Some(());
        }
        if image
            && let Some(source) = source_of(to, page)
            && page.budget.picture()
        {
            // Loaded when a reader comes near it. The page says that no address of it is sent along.
            page.element("<img loading=\"lazy\" src=\"")?;
            push_text(&mut page.html, &source);
            page.html.push_str("\" alt=\"");
            self.picture = Some(Picture {
                outside,
                start: page.html.len(),
            });
            return Some(());
        }
        let address = match to {
            _ if self.link.is_some() => None,
            To::Written(raw) => target(raw, page.files),
            To::Defined(to) => Some(to.to_owned()),
            To::Nowhere => None,
        };
        if let Some(address) = &address {
            page.link(address)?;
        }
        if image {
            // A picture from elsewhere tells its server who reads the text, so there is a link to it unless its owner wants the picture. So it is
            // with every one that is too many.
            page.html.push_str("🖼 ");
        }
        if let Some(address) = address {
            self.link = Some(Link {
                outside,
                start: page.html.len(),
                address,
            });
        }
        Some(())
    }

    fn close(&mut self, page: &mut Page<'_>) {
        self.links = self.links.saturating_sub(1);
        if self.picture.is_some() {
            if let Some(picture) = self.picture.take_if(|it| it.outside == self.links) {
                // A link needs words, and without any the picture has them.
                if picture.start == page.html.len()
                    && let Some(link) = &self.link
                {
                    push_text(&mut page.html, &link.address);
                }
                page.html.push_str("\">");
            }
            return;
        }
        if let Some(link) = self.link.take_if(|link| link.outside == self.links) {
            if link.start == page.html.len() {
                push_text(&mut page.html, &link.address);
            }
            page.html.push_str("</a>");
        }
    }

    fn address(&self, page: &mut Page<'_>, email: bool, to: &str) -> Option<()> {
        let linked = self.link.is_some() || self.picture.is_some();
        if !linked {
            page.link(&format!("{}{to}", if email { "mailto:" } else { "" }))?;
        }
        push_text(&mut page.html, to);
        if !linked {
            page.html.push_str("</a>");
        }
        Some(())
    }
}

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;
