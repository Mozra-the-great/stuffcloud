//! Cuts a text into coloured pieces.
//!
//! This is no parser: it knows comments, strings, numbers and words, and being wrong costs a colour. It reads the text once
//! from the start to the end. A piece that begins is looked for up to its end and then taken as a whole, and every other look
//! ahead ends after a few characters or happens once for each line. So the time grows with the length of the text and
//! with nothing else.

use crate::rules::{Form, Quoted, Reach, Rules};

/// What a piece is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Comment,
    String,
    Number,
    Word,
    /// A tag, or a key before its value.
    Name,
    Added,
    Removed,
}

impl Class {
    /// Every class, for the style sheet and its tests.
    #[cfg(test)]
    pub(crate) const ALL: [Self; 7] = [
        Self::Comment,
        Self::String,
        Self::Number,
        Self::Word,
        Self::Name,
        Self::Added,
        Self::Removed,
    ];

    /// The class in the page.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Comment => "c",
            Self::String => "s",
            Self::Number => "n",
            Self::Word => "w",
            Self::Name => "k",
            Self::Added => "a",
            Self::Removed => "r",
        }
    }
}

/// The most characters between the marks of [`Reach::Char`]: `'\u{10FFFF}'` has ten.
const CHAR_LENGTH: usize = 10;

/// Hands the pieces of `text` to `sink`, in order and without a gap.
pub(crate) fn pieces<'a>(form: &Form, text: &'a str, sink: &mut dyn FnMut(Option<Class>, &'a str)) {
    match form {
        Form::Plain | Form::Markdown => sink(None, text),
        Form::Code(rules) => code(rules, text, sink),
        Form::Markup => markup(text, sink),
        Form::Diff => diff(text, sink),
    }
}

/// What is left to read.
struct Reader<'a, 's> {
    rest: &'a str,
    /// The character before it.
    before: Option<char>,
    /// Whether only spaces and dashes came before it on its line.
    line_begins: bool,
    sink: &'s mut dyn FnMut(Option<Class>, &'a str),
}

impl<'a, 's> Reader<'a, 's> {
    fn new(text: &'a str, sink: &'s mut dyn FnMut(Option<Class>, &'a str)) -> Self {
        Self {
            rest: text,
            before: None,
            line_begins: true,
            sink,
        }
    }

    /// Hands on the next `length` bytes.
    fn take(&mut self, class: Option<Class>, length: usize) {
        // Every length is that of a piece of `rest`. Whatever it is, nothing gets lost.
        let (piece, rest) = self
            .rest
            .split_at_checked(length)
            .unwrap_or((self.rest, ""));
        self.rest = rest;
        if let Some(last) = piece.chars().next_back() {
            self.before = Some(last);
            self.line_begins =
                last == '\n' || (self.line_begins && matches!(piece, " " | "\t" | "-"));
            (self.sink)(class, piece);
        }
    }
}

/// Reads `text` step by step. The one loop over a whole text, and it always ends: a step that reads nothing would do the same again
/// for ever, so what is left is then handed on without a class.
fn each_step<'a>(
    text: &'a str,
    sink: &mut dyn FnMut(Option<Class>, &'a str),
    mut step: impl FnMut(&mut Reader<'a, '_>),
) {
    let mut reader = Reader::new(text, sink);
    while !reader.rest.is_empty() {
        let left = reader.rest.len();
        step(&mut reader);
        if reader.rest.len() == left {
            (reader.sink)(None, reader.rest);
            return;
        }
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

/// The length of the start of `text` whose characters are all `wanted`.
fn length_of(text: &str, wanted: impl Fn(char) -> bool) -> usize {
    text.find(|c| !wanted(c)).unwrap_or(text.len())
}

/// The length up to the end of the first `mark`, or of everything.
fn through(text: &str, mark: &str) -> usize {
    text.find(mark)
        .map_or(text.len(), |at| at.saturating_add(mark.len()))
}

fn code<'a>(rules: &Rules, text: &'a str, sink: &mut dyn FnMut(Option<Class>, &'a str)) {
    each_step(text, sink, |reader| {
        if let Some(first) = reader.rest.chars().next() {
            let (class, length) = next(rules, reader, first);
            reader.take(class, length);
        }
    });
}

fn next(rules: &Rules, reader: &Reader<'_, '_>, first: char) -> (Option<Class>, usize) {
    let rest = reader.rest;
    if let Some(length) = comment(rules, rest, reader.before) {
        return (Some(Class::Comment), length);
    }
    if !(rules.loose && reader.before.is_some_and(is_word))
        && let Some(length) = rules.strings.iter().find_map(|quoted| string(quoted, rest))
    {
        return (Some(Class::String), length);
    }
    if rules.keys
        && reader.line_begins
        && let Some(length) = key(rest)
    {
        return (Some(Class::Name), length);
    }
    if first.is_ascii_digit() {
        return (
            Some(Class::Number),
            length_of(rest, |c| is_word(c) || c == '.'),
        );
    }
    if is_word(first) {
        let length = length_of(rest, is_word);
        let word = rest.get(..length).unwrap_or_default();
        let known = rules
            .words
            .iter()
            .any(|&known| known == word || (rules.any_case && known.eq_ignore_ascii_case(word)));
        return (known.then_some(Class::Word), length);
    }
    (None, first.len_utf8())
}

fn comment(rules: &Rules, rest: &str, before: Option<char>) -> Option<usize> {
    if rules.loose && before.is_some_and(|c| !c.is_whitespace()) {
        return None;
    }
    let block = rules.block_comments.iter().find_map(|(open, close)| {
        let inner = rest.strip_prefix(open)?;
        Some(open.len().saturating_add(through(inner, close)))
    });
    block.or_else(|| {
        let line = rules
            .line_comments
            .iter()
            .any(|mark| rest.starts_with(mark));
        line.then(|| length_of(rest, |c| c != '\n'))
    })
}

/// The length of the string that starts here.
fn string(quoted: &Quoted, rest: &str) -> Option<usize> {
    let inner = rest.strip_prefix(quoted.open)?;
    let most = match quoted.reach {
        Reach::Char => CHAR_LENGTH.saturating_add(1),
        Reach::Line | Reach::Text => usize::MAX,
    };
    let mut escaped = false;
    for (at, c) in inner.char_indices().take(most) {
        if c == '\n' && quoted.reach != Reach::Text {
            return (quoted.reach == Reach::Line).then(|| quoted.open.len().saturating_add(at));
        }
        if escaped {
            escaped = false;
        } else if quoted.escape == Some(c) {
            escaped = true;
        } else if inner
            .get(at..)
            .is_some_and(|tail| tail.starts_with(quoted.close))
        {
            // `'a, 'b` has two lifetimes and no character between the marks.
            let one = at == length_of_one(inner);
            let whole = quoted
                .open
                .len()
                .saturating_add(at)
                .saturating_add(quoted.close.len());
            return (quoted.reach != Reach::Char || one || inner.starts_with('\\'))
                .then_some(whole);
        }
    }
    (quoted.reach != Reach::Char).then_some(rest.len())
}

/// The length of the first character.
fn length_of_one(text: &str) -> usize {
    text.chars().next().map_or(0, char::len_utf8)
}

/// The length of a name before `:` or `=`, or of a section in brackets, at the start of a line.
fn key(rest: &str) -> Option<usize> {
    if rest.starts_with('[') {
        let inside = length_of(rest, |c| !matches!(c, '\n' | ']'));
        let closed = rest.get(inside..)?.starts_with(']');
        return closed.then(|| inside.saturating_add(1));
    }
    // The dashes of a list are read one by one, and each would look through all the others.
    if rest.starts_with('-') {
        return None;
    }
    let length = length_of(rest, |c| is_word(c) || matches!(c, '-' | '.'));
    // Without a name there is nothing to look for: in a row of spaces each would look through all the others.
    let (name, after) = rest.split_at_checked(length)?;
    (!name.is_empty() && after.trim_start_matches(' ').starts_with([':', '='])).then_some(length)
}

fn markup<'a>(text: &'a str, sink: &mut dyn FnMut(Option<Class>, &'a str)) {
    each_step(text, sink, |reader| {
        let plain = length_of(reader.rest, |c| c != '<');
        reader.take(None, plain);
        if reader.rest.starts_with("<!--") {
            let length = through(reader.rest, "-->");
            reader.take(Some(Class::Comment), length);
        } else {
            tag(reader);
        }
    });
}

/// A tag from its `<` to its `>`, or a `<` that starts none.
fn tag(reader: &mut Reader<'_, '_>) {
    let inner = reader.rest.strip_prefix('<').unwrap_or_default();
    let marks = length_of(inner, |c| matches!(c, '/' | '!' | '?'));
    let name = inner.get(marks..).unwrap_or_default();
    if !name.starts_with(|c: char| c.is_alphabetic()) {
        reader.take(None, marks.saturating_add(1));
        return;
    }
    let length = length_of(name, |c| is_word(c) || matches!(c, '-' | ':' | '.'));
    reader.take(
        Some(Class::Name),
        marks.saturating_add(1).saturating_add(length),
    );
    loop {
        // `<a <b>` has two tags.
        let between = length_of(reader.rest, |c| !matches!(c, '"' | '\'' | '<' | '>'));
        reader.take(None, between);
        match reader.rest.chars().next() {
            Some(mark @ ('"' | '\'')) => {
                let inner = reader.rest.strip_prefix(mark).unwrap_or_default();
                let length = inner
                    .find(mark)
                    .map_or(inner.len(), |at| at.saturating_add(1));
                reader.take(Some(Class::String), length.saturating_add(1));
            }
            Some('>') => return reader.take(Some(Class::Name), 1),
            _ => return,
        }
    }
}

fn diff<'a>(text: &'a str, sink: &mut dyn FnMut(Option<Class>, &'a str)) {
    for line in text.split_inclusive('\n') {
        let class = if line.starts_with("+++") || line.starts_with("---") {
            Some(Class::Word)
        } else {
            match line.chars().next() {
                Some('+') => Some(Class::Added),
                Some('-') => Some(Class::Removed),
                Some('@') => Some(Class::Name),
                Some(' ' | '\n') => None,
                _ => Some(Class::Comment),
            }
        };
        sink(class, line);
    }
}

#[cfg(test)]
#[path = "lexer_tests.rs"]
mod tests;
