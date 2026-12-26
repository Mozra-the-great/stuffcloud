//! Code with colours, as HTML.

use crate::escape::push_text;
use crate::language::Language;
use crate::lexer::pieces;
use crate::limits::{MAX_ELEMENTS, MAX_PICTURES};

/// How many elements the page can still have, and how many of them can be pictures.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Budget {
    left: usize,
    pictures: usize,
}

impl Budget {
    pub(crate) const fn new() -> Self {
        Self {
            left: MAX_ELEMENTS,
            pictures: MAX_PICTURES,
        }
    }

    /// Takes one, if there is one.
    pub(crate) fn spend(&mut self) -> bool {
        let left = self.left.checked_sub(1);
        self.left = left.unwrap_or(0);
        left.is_some()
    }

    /// Takes a picture, if there is one. Its element is another matter.
    pub(crate) fn picture(&mut self) -> bool {
        let left = self.pictures.checked_sub(1);
        self.pictures = left.unwrap_or(0);
        left.is_some()
    }

    /// How many were taken from this one until it was `later`.
    pub(crate) const fn since(self, later: Self) -> usize {
        self.left.saturating_sub(later.left)
    }
}

/// Writes `code` with its colours, for as long as `budget` lasts. All of the text is there in any case.
pub(crate) fn push_code(html: &mut String, language: &Language, code: &str, budget: &mut Budget) {
    pieces(&language.form, code, &mut |class, piece| {
        if let Some(class) = class.filter(|_| budget.spend()) {
            html.push_str("<span class=\"");
            html.push_str(class.name());
            html.push_str("\">");
            push_text(html, piece);
            html.push_str("</span>");
        } else {
            push_text(html, piece);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coloured(language: &str, code: &str, budget: &mut Budget) -> String {
        let mut html = String::new();
        push_code(&mut html, Language::of_id(language).unwrap(), code, budget);
        html
    }

    #[test]
    fn a_piece_with_a_class_is_an_element() {
        assert_eq!(
            coloured("rust", "let x = \"<b>\"; // &", &mut Budget::new()),
            "<span class=\"w\">let</span> x = <span class=\"s\">&#34;&lt;b&gt;&#34;</span>; <span class=\"c\">// &amp;</span>"
        );
    }

    #[test]
    fn without_a_budget_the_text_is_there_without_colours() {
        let mut budget = Budget {
            left: 2,
            pictures: 0,
        };
        assert_eq!(
            coloured("json", "[1, 2, 3, 4]", &mut budget),
            "[<span class=\"n\">1</span>, <span class=\"n\">2</span>, 3, 4]"
        );
        assert!(!budget.spend());
        assert_eq!(coloured("json", "1", &mut budget), "1");
    }

    #[test]
    fn a_page_has_as_many_elements_as_the_limit_says() {
        let mut budget = Budget::new();
        let html = coloured("json", &"1 ".repeat(MAX_ELEMENTS + 1), &mut budget);
        assert_eq!(html.matches("<span ").count(), MAX_ELEMENTS);
        assert!(html.ends_with("<span class=\"n\">1</span> 1 "));
    }
}
