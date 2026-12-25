//! Texts as sites (H-07, #51, ADR 0064): somebody sends one or more texts, and a visitor gets one static page that shows them,
//! with a raw link for each.
//!
//! - **Everything here is hostile**: titles, names, contents. Text gets into the page through one function, `push_text`, and
//!   the page has only the elements and attributes that are written out in this crate. Markdown can choose among them and
//!   name the address of a link, and of a picture where its owner wants them ([`Pictures`]), nothing else. HTML in it is shown as text.
//! - **The page is whole without scripts and without colours.** It brings a policy of its own that is stricter than that
//!   of a site of an account ([`page::POLICY`]).
//! - **No I/O, no clock, no regular expressions.** The lexer and the parser of Markdown are our own and read a text
//!   from the start to the end, so time and memory grow with its length and with nothing else. `tests/cost.rs` tries it with texts
//!   that repeat what makes parsers look back, and [`limits`] says how long a text can be.

mod escape;
mod highlight;
mod inline;
pub mod language;
mod lexer;
pub mod limits;
mod line;
mod link;
mod markdown;
pub mod page;
mod rules;
pub mod text;

pub use language::Language;
pub use page::{Pictures, RENDERER};
pub use text::{NewFile, Text, TextFile, TextLimits, raw_path_of};
