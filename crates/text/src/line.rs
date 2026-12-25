//! One line of Markdown: its spaces, and what can start on it. Every function here reads a line at most a few times.

use crate::language::Language;

/// White space inside a line.
pub(crate) const SPACE: [char; 2] = [' ', '\t'];

/// Columns between two tab stops, and the spaces that make a block of code.
pub(crate) const TAB: usize = 4;

/// Elements of HTML that stand for a block. A line that begins with one starts a block of source.
const BLOCKS: [&str; 45] = [
    "address",
    "article",
    "aside",
    "body",
    "center",
    "details",
    "dialog",
    "dd",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "li",
    "link",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "script",
    "section",
    "style",
    "summary",
    "table",
    "td",
    "textarea",
    "th",
    "tr",
    "ul",
];

/// What is left of a line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Line<'a> {
    rest: &'a str,
    /// The column where `rest` begins, or where `spare` begins.
    column: usize,
    /// Spaces that are left of a tab of which a part was read.
    spare: usize,
    /// The bytes of white space at the end.
    tail: usize,
}

impl<'a> Line<'a> {
    pub(crate) fn new(line: &'a str) -> Self {
        Self {
            rest: line,
            column: 0,
            spare: 0,
            tail: line
                .len()
                .saturating_sub(line.trim_end_matches(SPACE).len()),
        }
    }

    pub(crate) const fn rest(&self) -> &'a str {
        self.rest
    }

    /// Whether nothing but white space is left.
    pub(crate) const fn is_blank(&self) -> bool {
        self.rest.len() <= self.tail
    }

    /// How many columns of white space come next. It counts up to `most`.
    pub(crate) fn indent(&self, most: usize) -> usize {
        let mut other = *self;
        most.saturating_sub(other.skip(most))
    }

    /// Reads up to `columns` of white space, and says how many are missing.
    pub(crate) fn skip(&mut self, columns: usize) -> usize {
        for missing in (1..=columns).rev() {
            if self.spare == 0 {
                self.spare = match self.rest.chars().next() {
                    Some(' ') => 1,
                    Some('\t') => TAB.saturating_sub(self.column.checked_rem(TAB).unwrap_or(0)),
                    _ => return missing,
                };
                self.rest = self.rest.get(1..).unwrap_or_default();
            }
            self.spare = self.spare.saturating_sub(1);
            self.column = self.column.saturating_add(1);
        }
        0
    }

    /// Reads a mark of `length` ASCII characters.
    pub(crate) fn take(&mut self, length: usize) {
        self.rest = self.rest.get(length..).unwrap_or_default();
        self.column = self.column.saturating_add(length);
    }

    /// Writes what is left as a line of code.
    pub(crate) fn push_to(&self, code: &mut String) {
        code.extend(std::iter::repeat_n(' ', self.spare));
        code.push_str(self.rest);
        code.push('\n');
    }
}

/// What starts an entry of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Marker {
    /// The character that all entries of a list share: `-`, `+`, `*`, `.` or `)`.
    pub(crate) mark: char,
    pub(crate) length: usize,
    /// The number, when it has one.
    pub(crate) number: Option<u32>,
}

/// The marker of a list that `text` starts with.
pub(crate) fn marker(text: &str) -> Option<Marker> {
    let digits = text
        .len()
        .saturating_sub(text.trim_start_matches(|c: char| c.is_ascii_digit()).len());
    let mark = text.get(digits..)?.chars().next()?;
    let number = match (digits, mark) {
        (0, '-' | '+' | '*') => None,
        (1..=9, '.' | ')') => Some(text.get(..digits)?.parse().ok()?),
        _ => return None,
    };
    let length = digits.saturating_add(1);
    let rest = text.get(length..)?;
    (rest.is_empty() || rest.starts_with(SPACE)).then_some(Marker {
        mark,
        length,
        number,
    })
}

/// Whether `text` is a line across the page: `***`, `- - -`.
pub(crate) fn is_rule(text: &str) -> bool {
    let Some(mark @ ('*' | '-' | '_')) = text.chars().next() else {
        return false;
    };
    let mut marks = 0_usize;
    for c in text.chars() {
        if c == mark {
            marks = marks.saturating_add(1);
        } else if !SPACE.contains(&c) {
            return false;
        }
    }
    marks >= 3
}

/// The level and the text of a heading.
pub(crate) fn heading(text: &str) -> Option<(usize, &str)> {
    let rest = text.trim_start_matches('#');
    let level = text.len().saturating_sub(rest.len());
    if !(1..=6).contains(&level) || !(rest.is_empty() || rest.starts_with(SPACE)) {
        return None;
    }
    let rest = rest.trim_matches(SPACE);
    let open = rest.trim_end_matches('#');
    // `# a #` ends with a mark, `# a#` does not.
    let closed = open.is_empty() || open.ends_with(SPACE);
    Some((
        level,
        if closed {
            open.trim_end_matches(SPACE)
        } else {
            rest
        },
    ))
}

/// The level of the heading that this line makes of the text above it.
pub(crate) fn underline(text: &str) -> Option<usize> {
    let marks = text.trim_end_matches(SPACE);
    match marks.chars().next()? {
        '=' if marks.trim_matches('=').is_empty() => Some(1),
        '-' if marks.trim_matches('-').is_empty() => Some(2),
        _ => None,
    }
}

/// The character and the length of a fence.
pub(crate) type Fence = (char, usize);

/// The start of a block of code, and its language.
pub(crate) fn fence(text: &str) -> Option<(Fence, &'static Language)> {
    let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let label = text.trim_start_matches(mark);
    let length = text.len().saturating_sub(label.len());
    if length < 3 || (mark == '`' && label.contains('`')) {
        return None;
    }
    let label = label.trim_start_matches(SPACE);
    let label = label
        .split([' ', '\t', ',', '{'])
        .next()
        .unwrap_or_default();
    Some(((mark, length), Language::of_label(label)))
}

/// Whether `text` ends the block of code that began with `fence`.
pub(crate) fn ends_fence(text: &str, (mark, length): Fence) -> bool {
    let rest = text.trim_start_matches(mark);
    text.len().saturating_sub(rest.len()) >= length && rest.trim_matches(SPACE).is_empty()
}

/// Whether a block of HTML starts here. It is shown as it is.
pub(crate) fn is_html(text: &str) -> bool {
    let Some(inner) = text.strip_prefix('<') else {
        return false;
    };
    if inner.starts_with(['!', '?']) {
        return true;
    }
    let inner = inner.strip_prefix('/').unwrap_or(inner);
    let end = inner
        .bytes()
        .take(12)
        .position(|byte| !byte.is_ascii_alphanumeric());
    let name = end.map_or(inner, |end| inner.get(..end).unwrap_or_default());
    BLOCKS.iter().any(|block| block.eq_ignore_ascii_case(name))
}

/// The cells of a row of a table.
pub(crate) fn cells(text: &str) -> impl Iterator<Item = &str> {
    let text = text.trim_matches(SPACE);
    let text = text.strip_prefix('|').unwrap_or(text);
    let text = match text.strip_suffix('|') {
        Some(rest) if !rest.ends_with('\\') => rest,
        _ => text,
    };
    let mut escaped = false;
    text.split(move |c| !std::mem::replace(&mut escaped, c == '\\') && c == '|')
        .map(|cell| cell.trim_matches(SPACE))
}

/// Whether `text` is the line below the first row of a table, and that row has as many cells.
pub(crate) fn is_table(head: &str, text: &str) -> bool {
    text.contains('|')
        && cells(text).all(|cell| {
            let marks = cell.strip_prefix(':').unwrap_or(cell);
            let marks = marks.strip_suffix(':').unwrap_or(marks);
            !marks.is_empty() && marks.trim_matches('-').is_empty()
        })
        && cells(head).count() == cells(text).count()
}

#[cfg(test)]
#[path = "line_tests.rs"]
mod tests;
