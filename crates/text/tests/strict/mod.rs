//! A reader of the page that knows only what a page may have, for the tests and the fuzz target `text_page`. It shares no
//! code with the crate: an element, an attribute, a value or a sign that is not listed here is an error, and so is an element in
//! a place where a browser would move it. So what it reads is what a browser builds.

use std::collections::BTreeMap;

/// What the page shows of one file.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Section {
    pub(crate) name: String,
    pub(crate) language: String,
    /// The address of the raw file as it is written.
    pub(crate) raw: String,
    pub(crate) markdown: bool,
    /// The text of the content.
    pub(crate) text: String,
    /// The addresses of the links in the content.
    pub(crate) links: Vec<String>,
    /// The addresses of its pictures. Their words are in `text`.
    pub(crate) pictures: Vec<String>,
    /// How many elements of each kind the content has.
    pub(crate) elements: BTreeMap<String, usize>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Page {
    pub(crate) title: String,
    pub(crate) heading: String,
    pub(crate) style: String,
    pub(crate) policy: String,
    pub(crate) sections: Vec<Section>,
}

const INLINE: &[&str] = &["a", "br", "code", "del", "em", "img", "span", "strong"];
const BLOCKS: &[&str] = &[
    "blockquote",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "ol",
    "p",
    "pre",
    "table",
    "ul",
];

/// Whether `child` may stand in `parent` so that a browser leaves it there. Text counts as `#text`.
fn fits(parent: &str, child: &str) -> bool {
    let inline = child == "#text" || INLINE.contains(&child);
    match parent {
        "" => child == "html",
        "html" => matches!(child, "head" | "body"),
        "head" => matches!(child, "meta" | "title" | "style"),
        "title" | "style" => child == "#text",
        "body" => matches!(child, "h1" | "nav" | "main"),
        "nav" => child == "ul",
        "main" => child == "section",
        "section" => matches!(child, "div" | "pre"),
        "div" => child == "h2" || inline || BLOCKS.contains(&child),
        "blockquote" | "li" => inline || BLOCKS.contains(&child),
        "ul" | "ol" => child == "li",
        "table" => matches!(child, "thead" | "tbody"),
        "thead" | "tbody" => child == "tr",
        "tr" => matches!(child, "th" | "td"),
        "pre" => child == "code",
        _ => inline,
    }
}

fn number_after(value: &str, start: &str) -> bool {
    value
        .strip_prefix(start)
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
}

fn is_link(value: &str) -> bool {
    let start = value.to_ascii_lowercase();
    number_after(value, "#file-")
        || ["http://", "https://", "mailto:"]
            .iter()
            .any(|scheme| start.starts_with(scheme))
            && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn is_raw(value: &str) -> bool {
    value
        .strip_prefix("raw/")
        .and_then(|name| name.strip_suffix(".txt"))
        .is_some_and(|name| {
            name.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-._~%".contains(&byte))
        })
}

/// Whether an element may have these attributes, all of them and in this order.
fn allowed(element: &str, attributes: &[(String, String)]) -> bool {
    let given: Vec<(&str, &str)> = attributes
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let given = given.as_slice();
    match element {
        "html" => matches!(given, [("lang", "en")]),
        "meta" => matches!(
            given,
            [("charset", "utf-8")]
                | [("http-equiv", "Content-Security-Policy"), ("content", _)]
                | [
                    ("name", "viewport"),
                    ("content", "width=device-width, initial-scale=1")
                ]
                | [("name", "referrer"), ("content", "no-referrer")]
        ),
        "h1" => matches!(given, [("dir", "auto")]),
        "nav" => matches!(given, [("aria-label", "Files / Dateien")]),
        "section" => {
            matches!(given, [("class", "file"), ("id", id), ("aria-labelledby", name)]
                if number_after(id, "file-") && number_after(name, "name-"))
        }
        "h2" => {
            matches!(given, [("id", id), ("dir", "auto")] if number_after(id, "name-"))
        }
        "div" => matches!(
            given,
            [("class", "bar")] | [("class", "md"), ("dir", "auto")]
        ),
        "pre" => matches!(given, [] | [("dir", "auto" | "ltr")]),
        "span" => matches!(
            given,
            [("class", "c" | "s" | "n" | "w" | "k" | "a" | "r") | ("lang", "de")]
        ),
        "img" => {
            matches!(given, [("loading", "lazy"), ("src", from), ("alt", _)]
                if is_link(from) && from.to_ascii_lowercase().starts_with("https://"))
        }
        "ol" => match given {
            [] => true,
            [("start", first)] => number_after(first, ""),
            _ => false,
        },
        "a" => match given {
            [("href", to), ("dir", "auto")] => number_after(to, "#file-"),
            [("href", to), ("rel", "nofollow noreferrer")] => is_link(to),
            [("href", to), ("id", id), ("aria-labelledby", names)] => {
                is_raw(to) && number_after(id, "raw-") && names.split(' ').count() == 2
            }
            _ => false,
        },
        _ => given.is_empty(),
    }
}

/// Text without its entities.
fn plain(text: &str) -> Result<String, String> {
    let mut parts = text.split('&');
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let known = [
            ("amp;", '&'),
            ("lt;", '<'),
            ("gt;", '>'),
            ("#34;", '"'),
            ("#39;", '\''),
        ];
        let (rest, c) = known
            .iter()
            .find_map(|(entity, c)| Some((part.strip_prefix(entity)?, *c)))
            .ok_or_else(|| format!("a bare &: {part:.20}"))?;
        plain.push(c);
        plain.push_str(rest);
    }
    if plain
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err("a control character".to_owned());
    }
    Ok(plain)
}

/// Reads ` name="value"` until nothing is left.
fn attributes(mut text: &str) -> Result<Vec<(String, String)>, String> {
    let mut found = Vec::new();
    while !text.is_empty() {
        let read = || {
            let (name, rest) = text.strip_prefix(' ')?.split_once("=\"")?;
            let (value, rest) = rest.split_once('"')?;
            Some((name, value, rest))
        };
        let (name, value, rest) = read().ok_or_else(|| format!("not an attribute: {text:.40}"))?;
        found.push((name.to_owned(), plain(value)?));
        text = rest;
    }
    Ok(found)
}

struct Reader {
    page: Page,
    open: Vec<(String, Vec<(String, String)>)>,
    deepest: usize,
}

impl Reader {
    /// The section that is open, once its content has begun.
    fn content(&mut self) -> Option<&mut Section> {
        let (at, _) = self
            .open
            .iter()
            .enumerate()
            .find(|(_, (name, _))| name == "section")?;
        let (_, first) = self.open.get(at.saturating_add(1))?;
        if first.first().is_some_and(|(_, value)| value == "bar") {
            return None;
        }
        self.page.sections.last_mut()
    }

    fn text(&mut self, text: &str) -> Result<(), String> {
        let parent = self
            .open
            .last()
            .map_or("", |(name, _)| name.as_str())
            .to_owned();
        if parent == "style" {
            self.page.style.push_str(text);
            return Ok(());
        }
        if text.contains('>') {
            return Err(format!("a bare >: {text:.40}"));
        }
        let text = plain(text)?;
        if !text.trim_matches('\n').is_empty() && !fits(&parent, "#text") {
            return Err(format!("text in {parent:?}: {text:.40}"));
        }
        if let Some(section) = self.content() {
            section.text.push_str(&text);
            return Ok(());
        }
        match parent.as_str() {
            "title" => self.page.title.push_str(&text),
            "h1" => self.page.heading.push_str(&text),
            "h2" => self.page.sections.last_mut().unwrap().name.push_str(&text),
            "p" => self
                .page
                .sections
                .last_mut()
                .unwrap()
                .language
                .push_str(&text),
            _ => {}
        }
        Ok(())
    }

    fn tag(&mut self, tag: &str) -> Result<(), String> {
        if let Some(name) = tag.strip_prefix('/') {
            return match self.open.pop() {
                Some((open, _)) if open == name => Ok(()),
                other => Err(format!("</{name}> closes {other:?}")),
            };
        }
        let (name, rest) = tag.split_at(tag.find(' ').unwrap_or(tag.len()));
        let given = attributes(rest)?;
        let parent = self.open.last().map_or("", |(name, _)| name.as_str());
        if !fits(parent, name) {
            return Err(format!("<{tag}> in {parent:?}"));
        }
        if !allowed(name, &given) {
            return Err(format!("not allowed: <{tag}>"));
        }
        if name == "a" && self.open.iter().any(|(name, _)| name == "a") {
            return Err("a link in a link".to_owned());
        }
        let first = given
            .first()
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        if let Some(section) = self.content() {
            let count = section.elements.entry(name.to_owned()).or_default();
            *count = count.saturating_add(1);
            if name == "a" {
                section.links.push(first);
            } else if name == "img" {
                section.pictures.push(given[1].1.clone());
                section.text.push_str(&given[2].1);
            }
        } else if name == "section" {
            self.page.sections.push(Section::default());
        } else if name == "div" && first == "md" {
            self.page.sections.last_mut().unwrap().markdown = true;
        } else if name == "a" && first.starts_with("raw/") {
            self.page.sections.last_mut().unwrap().raw = first;
        } else if name == "meta" && first == "Content-Security-Policy" {
            self.page.policy.clone_from(&given[1].1);
        }
        if !matches!(name, "br" | "hr" | "img" | "meta") {
            self.open.push((name.to_owned(), given));
            self.deepest = self.deepest.max(self.open.len());
        }
        Ok(())
    }
}

/// Reads a page, or says what is wrong with it.
pub(crate) fn read(html: &str) -> Result<Page, String> {
    let rest = html.strip_prefix("<!DOCTYPE html>\n").ok_or("no doctype")?;
    let mut reader = Reader {
        page: Page::default(),
        open: Vec::new(),
        deepest: 0,
    };
    let mut parts = rest.split('<');
    reader.text(parts.next().unwrap_or_default())?;
    for part in parts {
        let (tag, text) = part
            .split_once('>')
            .ok_or_else(|| format!("no end: {part:.40}"))?;
        reader.tag(tag)?;
        reader.text(text)?;
    }
    if !reader.open.is_empty() {
        return Err(format!("left open: {:?}", reader.open));
    }
    // The frame of the page has five levels, and code in a block has one more for its colours.
    if reader.deepest > 32 + 6 {
        return Err(format!("{} levels", reader.deepest));
    }
    Ok(reader.page)
}

/// What a page shows for `content`: one kind of line end, and signs for control characters and for those that turn the direction.
pub(crate) fn shown(content: &str) -> String {
    let mut shown = String::new();
    for c in content.replace("\r\n", "\n").chars() {
        match u32::from(c) {
            0x0d => shown.push('\n'),
            0x09 | 0x0a => shown.push(c),
            code @ 0..=0x1f => shown.push(char::from_u32(0x2400 + code).unwrap()),
            0x7f => shown.push('\u{2421}'),
            0x80..=0x9f => shown.push('\u{fffd}'),
            code @ (0x202a..=0x202e | 0x2066..=0x2069) => {
                let sign = format!("\u{27e6}U+{code:X}\u{27e7}");
                shown.push_str(&sign);
            }
            _ => shown.push(c),
        }
    }
    shown
}
