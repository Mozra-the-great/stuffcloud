//! Texts as sites (H-07, #51, ADR 0064): somebody sends one or more texts, and a visitor gets one static page that shows them,
//! with a raw link for each.
//!
//! - **Everything here is hostile**: titles, names, contents. Text gets into the page through one function, `push_text`, and
//!   the page has only the elements and attributes that are written out in this crate. Markdown can choose among them and
//!   name the address of a link, nothing else. HTML in it is shown as text.
//! - **The page is whole without scripts and without colours.** It brings a policy of its own that is stricter than that
//!   of a site of an account ([`page::POLICY`]).
//! - **No I/O, no clock, no regular expressions.** Highlighting and rendering take time and memory in proportion to the
//!   text, whatever it is, and [`limits`] says how much there can be.

mod escape;
mod highlight;
pub mod language;
mod lexer;
pub mod limits;
mod markdown;
pub mod page;
mod rules;
pub mod text;

pub use language::Language;
pub use text::{NewFile, Text, TextFile};
