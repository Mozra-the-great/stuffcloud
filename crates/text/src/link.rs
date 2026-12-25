//! Where links lead: addresses, their definitions, and the characters that are written as `&amp;` or `\*`.

use std::collections::BTreeMap;

use stuffcloud_core::hidden_char::is_hidden_char;

use crate::limits::MAX_ADDRESS_BYTES;

/// Where a link may lead. Everything else is no link: `javascript:` and `data:` run or show what the text says, and a page
/// of the same site that is not one of the files does not exist.
const SCHEMES: [&str; 3] = ["https://", "http://", "mailto:"];

/// The most bytes of a name that a definition and its links share.
const MAX_LABEL_BYTES: usize = 200;

/// Brackets inside each other in an address. Links inside each other would otherwise be read once for each of them.
const MAX_BRACKETS: usize = 32;

/// The most bytes between `&` and `;`.
const MAX_ENTITY_BYTES: usize = 8;

/// Characters with a name. Others stay as they are written.
const ENTITIES: [(&str, char); 12] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("copy", '©'),
    ("reg", '®'),
    ("hellip", '…'),
    ("ndash", '–'),
    ("mdash", '—'),
    ("colon", ':'),
];

/// Whether a link may lead there. Browsers take white space and control characters out of an address before they read it, so
/// one that has them is refused.
pub(crate) fn is_allowed(address: &str) -> bool {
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

/// The character that `text` starts with when it is written as `&amp;`, `&#38;` or `&#x26;`, and the length of that.
pub(crate) fn entity(text: &str) -> Option<(char, usize)> {
    let inner = text.strip_prefix('&')?;
    let end = inner
        .bytes()
        .take(MAX_ENTITY_BYTES.saturating_add(1))
        .position(|byte| byte == b';')?;
    let name = inner.get(..end)?;
    let c = if let Some(number) = name.strip_prefix('#') {
        let (digits, radix) = number
            .strip_prefix(['x', 'X'])
            .map_or((number, 10), |digits| (digits, 16));
        if !digits.starts_with(|c: char| c.is_digit(radix)) {
            return None;
        }
        let code = u32::from_str_radix(digits, radix).ok()?;
        char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
    } else {
        ENTITIES.iter().find(|(known, _)| *known == name)?.1
    };
    Some((c, end.saturating_add(2)))
}

/// The character that `text` starts with when it is written as `\*`.
pub(crate) fn escaped(text: &str) -> Option<char> {
    let c = text.strip_prefix('\\')?.chars().next()?;
    c.is_ascii_punctuation().then_some(c)
}

/// An address without its `\*` and `&amp;`.
pub(crate) fn plain(raw: &str) -> String {
    let mut plain = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        let (c, length) = escaped(rest)
            .map(|c| (c, 2))
            .or_else(|| entity(rest))
            .unwrap_or((c, c.len_utf8()));
        plain.push(c);
        // Whatever it is, something is read.
        rest = rest.get(length.max(1)..).unwrap_or_default();
    }
    plain
}

/// The address that `text` starts with, as it is written, and the length of that.
fn address(text: &str) -> Option<(&str, usize)> {
    let pointed = text.strip_prefix('<');
    let inner = pointed.unwrap_or(text);
    let mut open = 0_usize;
    let mut skip = false;
    let mut end = inner.len();
    for (at, c) in inner.char_indices() {
        if at > MAX_ADDRESS_BYTES {
            return None;
        }
        if std::mem::take(&mut skip) {
            continue;
        }
        let ends = match c {
            '\\' => {
                skip = inner.get(at..).and_then(escaped).is_some();
                false
            }
            '\n' => true,
            '<' | '>' if pointed.is_some() => true,
            _ if pointed.is_some() => false,
            '(' => {
                open = open.saturating_add(1);
                if open > MAX_BRACKETS {
                    return None;
                }
                false
            }
            ')' => {
                let closes = open == 0;
                open = open.saturating_sub(1);
                closes
            }
            _ => c == ' ' || c.is_control(),
        };
        if ends {
            end = at;
            break;
        }
    }
    let raw = inner.get(..end)?;
    if pointed.is_none() {
        return (open == 0 && !raw.is_empty()).then_some((raw, end));
    }
    inner
        .get(end..)?
        .starts_with('>')
        .then_some((raw, end.saturating_add(2)))
}

fn skip_space(text: &str) -> &str {
    text.trim_start_matches([' ', '\t', '\n'])
}

/// The address in `(address "title")`, as it is written, and the length of all of it.
pub(crate) fn tail(text: &str) -> Option<(&str, usize)> {
    let inner = skip_space(text.strip_prefix('(')?);
    // Without an address there is nothing to lead to.
    let (raw, length) = if inner.starts_with(')') {
        ("", 0)
    } else {
        address(inner)?
    };
    let after = inner.get(length..)?;
    let rest = skip_space(after);
    let rest = if rest.len() < after.len() {
        skip_space(title(rest)?)
    } else {
        rest
    };
    let end = rest.strip_prefix(')')?;
    Some((raw, text.len().saturating_sub(end.len())))
}

/// `text` without the title that it starts with. A title is not shown.
///
/// The mark of a title stands after white space, so the search for its end stops at the start of the next title with the same
/// mark, if not before. Links inside each other can share one title, and there are at most [`MAX_BRACKETS`] and one of them. So no
/// part of a text is searched more often than that for each of the two marks.
fn title(text: &str) -> Option<&str> {
    let Some(mark @ ('"' | '\'')) = text.chars().next() else {
        return Some(text);
    };
    let inner = text.get(1..)?;
    let mut skip = false;
    for (at, c) in inner.char_indices() {
        if std::mem::take(&mut skip) {
            continue;
        }
        if c == mark {
            return inner.get(at.saturating_add(1)..);
        }
        skip = c == '\\';
    }
    None
}

/// The name in `[name]`, and what comes after it.
fn name(text: &str) -> Option<(&str, &str)> {
    let inner = text.strip_prefix('[')?;
    let end = inner.find(['[', ']'])?;
    let rest = inner.get(end..)?.strip_prefix(']')?;
    Some((inner.get(..end)?, rest))
}

/// The form in which the name of a definition and that of a link are equal.
fn key(name: &str) -> Option<String> {
    if name.len() > MAX_LABEL_BYTES || name.contains(['[', ']']) || name.trim().is_empty() {
        return None;
    }
    let words: Vec<&str> = name.split_whitespace().collect();
    Some(words.join(" ").to_lowercase())
}

/// Where a link leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum To<'a> {
    /// To the address that stands behind it, as it is written. Whether it may is not known.
    Written(&'a str),
    /// To an address from a definition.
    Defined(&'a str),
    /// To one from a definition that leads nowhere.
    Nowhere,
}

/// An address behind a name.
#[derive(Debug)]
struct Definition<'a> {
    /// As it is written.
    raw: &'a str,
    /// Where it leads, if it may.
    to: Option<String>,
}

/// The addresses that a text defines on lines like `[name]: https://example.org`.
///
/// Where one leads is found out once, and not for each link to it: a text can have an address of [`MAX_ADDRESS_BYTES`] and
/// hundreds of thousands of links to it that are three bytes long. One that leads nowhere writes nothing, so no other limit would end that.
#[derive(Debug, Default)]
pub(crate) struct Definitions<'a>(BTreeMap<String, Definition<'a>>);

impl<'a> Definitions<'a> {
    /// Finds them on every line, also in quotes. Which come from a block of code does no harm. `target` says where an address
    /// leads.
    pub(crate) fn of(source: &'a str, target: impl Fn(&str) -> Option<String>) -> Self {
        let mut all = BTreeMap::new();
        if source.contains("]:") {
            for line in source.split('\n') {
                if let Some((key, raw)) = definition(line.trim_start_matches([' ', '\t', '>'])) {
                    let _ = all.entry(key).or_insert_with(|| Definition {
                        raw,
                        to: target(raw),
                    });
                }
            }
        }
        Self(all)
    }

    /// Whether `line` is one of them. It is not shown then.
    pub(crate) fn has(&self, line: &str) -> bool {
        !self.0.is_empty()
            && definition(line)
                .is_some_and(|(key, raw)| self.0.get(&key).is_some_and(|known| known.raw == raw))
    }

    /// Where a name leads, if it has a definition.
    pub(crate) fn get(&self, name: &str) -> Option<To<'_>> {
        if self.0.is_empty() {
            return None;
        }
        let known = self.0.get(&key(name)?)?;
        Some(known.to.as_deref().map_or(To::Nowhere, To::Defined))
    }

    /// Where a link with this text leads, as in [`Self::get`], when `after` comes behind it: `[name]`, `[]` or nothing. And the length
    /// of that.
    pub(crate) fn tail(&self, text: &str, after: &str) -> Option<(To<'_>, usize)> {
        if let Some((name, rest)) = name(after) {
            let name = if name.is_empty() { text } else { name };
            return Some((self.get(name)?, after.len().saturating_sub(rest.len())));
        }
        Some((self.get(text)?, 0))
    }
}

fn definition(line: &str) -> Option<(String, &str)> {
    let (name, rest) = name(line)?;
    let rest = skip_space(rest.strip_prefix(':')?);
    let (raw, length) = address(rest)?;
    let after = rest.get(length..)?;
    let title = skip_space(after);
    let is_title = title.is_empty()
        || (title.len() < after.len()
            && self::title(title)
                .is_some_and(|rest| rest.len() < title.len() && skip_space(rest).is_empty()));
    is_title.then_some((key(name)?, raw))
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
