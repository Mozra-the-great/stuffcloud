# ADR 0064: The page of a text

- Status: Accepted
- Date: 2026-12-25
- Decided in: issue [#51](https://github.com/Mozra-the-great/stuffcloud/issues/51), part 1: the renderer. The owner has not confirmed the numbers of
  decision 6 yet
- Follows the rules for #51 in [hosting.md](../security/hosting.md) (section 7, and HT-01 of the threat model)

## Context

- Somebody sends one or more texts, and a site shows them: source code with colours, Markdown, and the raw text of each file (SPEC 8.1).
- The input is hostile. The page is on the origin of the site, never on that of the app, and a site without an account runs no scripts. So a highlighter in
  the browser is out, and so is trust in the class of the site: a text of an account must be as harmless as one without.
- "Burn after reading" (SPEC 8.3) comes later and is for texts only. `edge` has to be able to send such a text as one answer.
- Colours and Markdown are parsers. A slow one is a way to stop the server.

## Decision

1. **The server writes the page once, when the text is saved.** `crates/text` makes files, and the store and Caddy treat them like those of any other site. It has no I/O, no clock and no
   regular expression. It is a crate of its own so that no parser of Markdown gets into `edge`, which depends on `core`.
2. **One page has everything**: `index.html` with all files one below the other, the styles inside, no script and nothing that is loaded. It can be sent alone.
3. **The colours come from a lexer of our own**: one pass over the text and a table for each language (comments, strings, numbers, keywords). It never goes back, so the time grows with the
   length of the text. It knows fewer details than a grammar would. A mistake costs a colour, never a character: a test and the fuzz target compare what the page shows with what was sent.
4. **Markdown is read by `pulldown-cmark` and written by us.** Its own HTML writer is switched off. Ours knows a fixed list of elements, and nothing of the text gets into an attribute but the
   address of a link and the first number of a list.
   - HTML in Markdown is shown as text. There is no sanitiser that would have to recognise bad HTML, because none is ever written.
   - Links lead to `https:`, `http:`, `mailto:` or to another file of the same text. Every other link is only its text.
   - A picture is a link to it. Loading it would tell its server about every visitor.
   - What is nested deeper than 32 levels is flat text.
5. **The raw file of `<name>` is `raw/<name>.txt`.** The table of content types makes it `text/plain; charset=utf-8` with `nosniff` whatever the file is called. No rule for Caddy is needed, and two files never
   get the same one.
6. **Limits**, as constants: 50 files, 1 000 000 bytes a file, 2 000 000 bytes a text, 100 000 coloured pieces and Markdown elements a page. After those a file has no colours, and a Markdown file that would need
   more is shown as it was written. The same happens when its HTML would become larger than 8 times the source, 4 096 bytes and 24 bytes for each element: a short reference can repeat a long address many times. The
   limits of the account and its sites (ADR 0061) count on top.
7. **The language is chosen by the sender.** Without a choice the name of the file decides, or its first line when that starts with `#!`. The content is never guessed at.
8. **The page brings a policy of its own** in a `<meta>` element: nothing but its own styles, by their hash. A browser obeys it together with the headers of the site. It is a second line; the tests make sure that it has
   nothing to refuse.

## Consequences

- One more parser of strangers' input in `app`. It is written in Rust without C code, and brings `bitflags`, `memchr` and `unicase`.
- Measured on one machine (release, thin LTO, stripped, three jobs), against an empty program of 347 072 bytes that builds in 2.8 s:

  | | Size of the program | Build | Crates |
  |---|---|---|---|
  | `pulldown-cmark` 0.13.6 without its HTML writer | 768 520 bytes | 5.0 s | 4 |
  | `syntect` 5.3.0 with `fancy-regex` | 2 692 072 bytes | 20.8 s | about 35 |

  27 hostile inputs of 500 KB took `pulldown-cmark` 45 ms at most.
- A page is not rewritten when the renderer changes. An error in it is repaired for texts that are saved again, so a security fix needs a way to write all pages again.
- A new language is a row in a table. A new element of Markdown has to be added to the writer and to the strict reader of the tests, which knows every element and attribute that a page may have.
- Names and titles refuse characters that turn the direction of a text or are invisible. In the content they stay, because it is shown as it was sent: code can look different from what it does ("Trojan Source").
- The colours are those of this page, not the tokens of the app: a page that is saved must not depend on a design that changes.

## Open points

- Whether the numbers of decision 6 become settings of the instance: the owner.
- Whether a picture may be shown on the page: the owner. The safe answer is built.
- Who may change a text, and links for that: the next parts of #51. Anonymous creation stays closed until #54.

## Alternatives considered

- **`syntect`**: better colours, but its grammars are regular expressions that go back, on lines that a stranger writes. 500 KB in one hostile line took up to 1.7 s and became up to 21 MB of HTML. Two of its
  dependencies are unmaintained (RUSTSEC-2025-0141, RUSTSEC-2024-0320), so `cargo deny` refuses it.
- **`tree-sitter`**: grammars in C.
- **A highlighter in the browser**: needs scripts, which a site without an account does not have.
- **HTML in Markdown behind a sanitiser** (such as `ammonia`): an HTML parser more, and a list of what is allowed that has to stay right for ever. SPEC 8.1 asks for no raw HTML.
- **A page for each file**: could not be sent alone.
- **Raw files under their own names, with a header from Caddy**: a rule that Caddy has to get right for each site, for names such as `index.html`.

## Links

- SPEC 8.1, 8.3, 8.4 and 14; issues #51, [#54](https://github.com/Mozra-the-great/stuffcloud/issues/54), [#58](https://github.com/Mozra-the-great/stuffcloud/issues/58).
- [ADR 0032](0032-account-sites-load-anywhere-send-home.md), [ADR 0048](0048-filesystem-storage.md), [ADR 0049](0049-how-caddy-learns-which-sites-exist.md),
  [ADR 0061](0061-storage-limits-of-one-account.md)
