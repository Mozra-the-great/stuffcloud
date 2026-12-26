//! How large a text can be, and what one page can have.
//!
//! These are upper bounds of the renderer: what an admin can allow at most (ADR 0068). By default a text can have less. The limits of the account and of its sites come on top (ADR 0061).

/// Files in a text.
pub const MAX_FILES: usize = 200;

/// Bytes of one file.
pub const MAX_FILE_BYTES: usize = 10_000_000;

/// Bytes of all files of a text together.
pub const MAX_TEXT_BYTES: usize = 10_000_000;

/// Bytes of the name of a file. The raw file has more behind it, and a file system takes 255.
pub const MAX_NAME_BYTES: usize = 200;

/// Characters of a title.
pub const MAX_TITLE_CHARS: usize = 200;

/// Coloured pieces and elements of Markdown on one page. A browser has to keep each of them. What comes after them is shown
/// without colours, and a Markdown file that would need more is shown as it was written.
pub const MAX_ELEMENTS: usize = 100_000;

/// Pictures on one page. There is a link to each one after them. `loading="lazy"` is no limit: a picture has no height until it is there, so
/// a browser finds thousands of them near the reader and asks for all of them at once.
pub const MAX_PICTURES: usize = 500;

/// Elements of Markdown inside each other. What is nested deeper is there as text.
pub const MAX_DEPTH: usize = 32;

/// Bytes of the address of a link.
pub const MAX_ADDRESS_BYTES: usize = 2_000;

/// The most that Markdown can become: this many times its size, and [`MARKDOWN_EXTRA`]. A few bytes can repeat a long address
/// many times. Ordinary Markdown stays far below.
pub const MARKDOWN_GROWTH: usize = 8;

/// See [`MARKDOWN_GROWTH`].
pub const MARKDOWN_EXTRA: usize = 4_096;
