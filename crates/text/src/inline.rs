//! What is inside a paragraph, a heading or a cell: emphasis, code, links.
//!
//! The text is read once from the start to the end. What is found is remembered as marks with their places, and the page is
//! written from them. Nothing here reads the text again from a place that depends on the text:
//!
//! - where a run of backticks ends is known for all of them before the first one is read;
//! - an open bracket is closed by the next bracket that closes, and both are forgotten then;
//! - a mark of emphasis looks back for its partner, and what it passes is forgotten. When it finds none, others of its kind do not
//!   look there again.

use std::collections::BTreeMap;

use crate::limits::MAX_ELEMENTS;
use crate::link::{Definitions, To, entity, escaped, is_allowed, tail};

/// The most marks that one paragraph can have.
const MAX_MARKS: usize = MAX_ELEMENTS.saturating_mul(4);

const SPECIAL: [char; 10] = ['\\', '&', '`', '<', '!', '[', ']', '*', '_', '~'];

/// What a mark means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind<'a> {
    /// Nothing: it is text.
    Text,
    /// This character.
    Char(char),
    /// This code.
    Code(&'a str),
    /// The line ends here.
    Break,
    /// Marks of emphasis; which of them count is in [`Marks::pairs`].
    Run,
    /// A link or a picture starts.
    Open { image: bool, to: To<'a> },
    /// It ends.
    Close,
    /// An address that is a link.
    Address { email: bool, to: &'a str },
}

/// A piece of the text that is more than text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mark<'a> {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) kind: Kind<'a>,
}

/// An element of emphasis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    Emphasis,
    Strong,
    Struck,
}

impl Style {
    /// How many characters of its mark it takes.
    pub(crate) const fn width(self) -> usize {
        match self {
            Self::Emphasis => 1,
            Self::Strong | Self::Struck => 2,
        }
    }
}

/// One end of an element of emphasis, in the mark with this number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pair {
    pub(crate) mark: usize,
    pub(crate) opens: bool,
    pub(crate) style: Style,
}

/// The marks of a text.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Marks<'a> {
    pub(crate) all: Vec<Mark<'a>>,
    /// By mark. Those of one mark are from the inside to the outside.
    pub(crate) pairs: Vec<Pair>,
}

/// A run of `*`, `_` or `~~`.
#[derive(Debug, Clone, Copy)]
struct Run {
    mark: usize,
    c: char,
    length: usize,
    left: usize,
    opens: bool,
    closes: bool,
}

#[derive(Debug, Clone, Copy)]
struct Bracket {
    mark: usize,
    image: bool,
    /// Where the text in it starts.
    start: usize,
    /// How many runs came before it.
    runs: usize,
}

/// A run of backticks, and where the next one of the same length starts.
#[derive(Debug, Clone, Copy)]
struct Ticks {
    start: usize,
    length: usize,
    next: Option<usize>,
}

struct Scan<'a> {
    text: &'a str,
    definitions: &'a Definitions<'a>,
    marks: Marks<'a>,
    runs: Vec<Run>,
    brackets: Vec<Bracket>,
    /// The first of `brackets` that can still be a link: there is none in another one.
    live: usize,
    /// From the last to the first.
    ticks: Vec<Ticks>,
}

/// Reads `text`. `None` when it has more marks than a page can show.
pub(crate) fn marks<'a>(text: &'a str, definitions: &'a Definitions<'a>) -> Option<Marks<'a>> {
    let mut scan = Scan {
        text,
        definitions,
        marks: Marks::default(),
        runs: Vec::new(),
        brackets: Vec::new(),
        live: 0,
        ticks: ticks(text),
    };
    let mut at = 0_usize;
    while let Some(found) = text.get(at..)?.find(|c| c == '\n' || SPECIAL.contains(&c)) {
        let start = at.saturating_add(found);
        // Each of these characters is one byte, and whatever is found, at least that one is read.
        at = start.saturating_add(scan.mark(start).max(1));
        if scan.marks.all.len() > MAX_MARKS {
            return None;
        }
    }
    scan.pair(0);
    scan.marks.pairs.sort_by_key(|pair| pair.mark);
    Some(scan.marks)
}

/// The runs of backticks in `text`, the last one first.
fn ticks(text: &str) -> Vec<Ticks> {
    let mut all = Vec::new();
    let mut next = BTreeMap::new();
    let mut rest = text;
    while let Some(last) = rest.rfind('`') {
        let end = last.saturating_add(1);
        let start = rest
            .get(..end)
            .map_or(0, |found| found.trim_end_matches('`').len());
        let length = end.saturating_sub(start);
        all.push(Ticks {
            start,
            length,
            next: next.insert(length, start),
        });
        rest = rest.get(..start).unwrap_or_default();
    }
    all
}

/// Code between backticks. One space at each side only keeps the marks apart.
fn code(inner: &str) -> &str {
    inner
        .strip_prefix([' ', '\n'])
        .and_then(|inner| inner.strip_suffix([' ', '\n']))
        .filter(|inner| !inner.trim().is_empty())
        .unwrap_or(inner)
}

fn is_mark(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace()
}

impl<'a> Scan<'a> {
    /// Notes a mark of `length` bytes.
    fn push(&mut self, start: usize, length: usize, kind: Kind<'a>) -> usize {
        self.marks.all.push(Mark {
            start,
            end: start.saturating_add(length),
            kind,
        });
        length
    }

    /// Reads what starts at `start`, and says how long it is. 0 when it is only a character.
    fn mark(&mut self, start: usize) -> usize {
        let rest = self.text.get(start..).unwrap_or_default();
        match rest.chars().next() {
            Some('\\') if rest.starts_with("\\\n") => self.push(start, 2, Kind::Break),
            Some('\\') => escaped(rest).map_or(0, |c| self.push(start, 2, Kind::Char(c))),
            Some('&') => {
                entity(rest).map_or(0, |(c, length)| self.push(start, length, Kind::Char(c)))
            }
            Some('\n') => self.line_end(start),
            Some('`') => self.ticks(start, rest),
            Some('<') => self.address(start, rest),
            Some('!') if rest.starts_with("![") => self.open(start, 2),
            Some('[') => self.open(start, 1),
            Some(']') => self.close(start),
            Some(c @ ('*' | '_' | '~')) => self.run(start, rest, c),
            _ => 0,
        }
    }

    /// Two spaces before the end of a line make it one on the page.
    fn line_end(&mut self, start: usize) -> usize {
        let from = self.marks.all.last().map_or(0, |mark| mark.end);
        let before = self.text.get(from..start).unwrap_or_default();
        let spaces = before
            .len()
            .saturating_sub(before.trim_end_matches(' ').len());
        if spaces >= 2 {
            let _ = self.push(
                start.saturating_sub(spaces),
                spaces.saturating_add(1),
                Kind::Break,
            );
        }
        1
    }

    fn ticks(&mut self, start: usize, rest: &'a str) -> usize {
        while self.ticks.last().is_some_and(|ticks| ticks.start < start) {
            let _ = self.ticks.pop();
        }
        // After `\` a run is no longer what it was. It is text then.
        let here = self.ticks.last().filter(|ticks| ticks.start == start);
        let Some(&Ticks {
            length,
            next: Some(next),
            ..
        }) = here
        else {
            return rest
                .len()
                .saturating_sub(rest.trim_start_matches('`').len());
        };
        let inner = self
            .text
            .get(start.saturating_add(length)..next)
            .unwrap_or_default();
        let all = next.saturating_add(length).saturating_sub(start);
        self.push(start, all, Kind::Code(code(inner)))
    }

    /// `<https://example.org>`, `<somebody@example.org>`.
    fn address(&mut self, start: usize, rest: &'a str) -> usize {
        let inner = rest.get(1..).unwrap_or_default();
        let end = inner.find(|c: char| matches!(c, '<' | '>') || c.is_whitespace());
        let Some(to) = end
            .filter(|&end| inner.get(end..).is_some_and(|rest| rest.starts_with('>')))
            .and_then(|end| inner.get(..end))
        else {
            return 0;
        };
        let email = to.split_once('@').is_some_and(|(name, host)| {
            !name.is_empty() && !host.is_empty() && !host.contains('@')
        }) && !to.contains([':', '/', '\\'])
            && is_allowed(&format!("mailto:{to}"));
        if email || is_allowed(to) {
            self.push(
                start,
                to.len().saturating_add(2),
                Kind::Address { email, to },
            )
        } else {
            0
        }
    }

    fn open(&mut self, start: usize, length: usize) -> usize {
        self.brackets.push(Bracket {
            mark: self.marks.all.len(),
            image: length == 2,
            start: start.saturating_add(length),
            runs: self.runs.len(),
        });
        self.push(start, length, Kind::Text)
    }

    fn close(&mut self, start: usize) -> usize {
        let Some(bracket) = self.brackets.pop() else {
            return 0;
        };
        let before = self.brackets.len();
        let live = bracket.image || before >= self.live;
        self.live = self.live.min(before);
        let text = self.text.get(bracket.start..start).unwrap_or_default();
        let after = self.text.get(start.saturating_add(1)..).unwrap_or_default();
        if !live {
            return 0;
        }
        let written = tail(after).map(|(raw, length)| (To::Written(raw), length));
        let Some((to, length)) = written.or_else(|| self.definitions.tail(text, after)) else {
            return 0;
        };
        if let Some(mark) = self.marks.all.get_mut(bracket.mark) {
            mark.kind = Kind::Open {
                image: bracket.image,
                to,
            };
        }
        // Emphasis begins and ends on the same side of a link.
        self.pair(bracket.runs);
        if !bracket.image {
            self.live = before;
        }
        self.push(start, length.saturating_add(1), Kind::Close)
    }

    fn run(&mut self, start: usize, rest: &str, c: char) -> usize {
        let length = rest.len().saturating_sub(rest.trim_start_matches(c).len());
        if c == '~' && length != 2 {
            return length;
        }
        let end = start.saturating_add(length);
        let before = self
            .text
            .get(..start)
            .and_then(|text| text.chars().next_back());
        let after = self.text.get(end..).and_then(|text| text.chars().next());
        let (before, after) = (before.unwrap_or(' '), after.unwrap_or(' '));
        let left = !after.is_whitespace()
            && (!is_mark(after) || is_mark(before) || before.is_whitespace());
        let right = !before.is_whitespace()
            && (!is_mark(before) || is_mark(after) || after.is_whitespace());
        // `a_b_c` is a word.
        let word = c == '_';
        self.runs.push(Run {
            mark: self.marks.all.len(),
            c,
            length,
            left: length,
            opens: left && (!word || !right || is_mark(before)),
            closes: right && (!word || !left || is_mark(after)),
        });
        self.push(start, length, Kind::Run)
    }

    /// Finds the pairs among the runs from `first` on, and forgets these runs.
    fn pair(&mut self, first: usize) {
        let mut open: Vec<Run> = Vec::new();
        // For each kind of run: before which mark there is no partner for it.
        let mut none: BTreeMap<(char, bool, usize), usize> = BTreeMap::new();
        for mut run in self.runs.split_off(first.min(self.runs.len())) {
            let third = run.length.checked_rem(3).unwrap_or(0);
            let kind = (run.c, run.opens, third);
            while run.closes && run.left > 0 {
                let from = none.get(&kind).copied().unwrap_or(0);
                let partner = open
                    .iter()
                    .rposition(|other| other.mark < from || fit(other, &run));
                let Some(at) =
                    partner.filter(|&at| open.get(at).is_some_and(|other| other.mark >= from))
                else {
                    let _ = none.insert(kind, run.mark);
                    break;
                };
                open.truncate(at.saturating_add(1));
                let Some(other) = open.last_mut() else {
                    break;
                };
                let style = match (run.c, other.left.min(run.left)) {
                    ('~', _) => Style::Struck,
                    (_, 1) => Style::Emphasis,
                    _ => Style::Strong,
                };
                // Each round takes something away, so there is a last one.
                let width = style.width().max(1);
                other.left = other.left.saturating_sub(width);
                run.left = run.left.saturating_sub(width);
                for (mark, opens) in [(other.mark, true), (run.mark, false)] {
                    self.marks.pairs.push(Pair { mark, opens, style });
                }
                if other.left == 0 {
                    let _ = open.pop();
                }
            }
            if run.opens && run.left > 0 {
                open.push(run);
            }
        }
    }
}

/// Whether two runs can be the ends of one element. `*a**b*` is one with two marks in it.
fn fit(open: &Run, close: &Run) -> bool {
    let both = open.closes || close.opens;
    let three = |length: usize| length.checked_rem(3) == Some(0);
    // When both together can be divided by three and one of them can, the other one can too.
    let odd = three(open.length.saturating_add(close.length)) && !three(open.length);
    open.c == close.c && !(both && odd)
}

#[cfg(test)]
#[path = "inline_tests.rs"]
mod tests;
