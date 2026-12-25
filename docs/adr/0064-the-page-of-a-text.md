# ADR 0064: The page of a text

- Status: Accepted
- Date: 2026-12-25
- Decided in: issue [#51](https://github.com/Mozra-the-great/stuffcloud/issues/51), part 1: the renderer. The size limits and pictures
  become settings in part 2 (Open points)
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
4. **Markdown has a parser of our own too**, for the part of it that a page shows: headings, paragraphs, quotes, lists with tasks, code, tables, emphasis, links and their definitions. It writes the page while it reads, from a
   fixed list of elements. Nothing of the text gets into an attribute but the address of a link and the first number of a list.
   - HTML in Markdown is shown as text. There is no sanitiser that would have to recognise bad HTML, because none is ever written.
   - Links lead to `https:`, `http:`, `mailto:` or to another file of the same text. Every other link is only its text. They send no referrer.
   - A picture is a link to it. Loading it would tell its server about every visitor.
   - It is not all of CommonMark: entries of a list are always paragraphs, a definition and its title are on one line, few characters have a name (`&amp;`), a block of HTML ends with the next empty line. What it does not know is shown as it was written.
   - **The bound.** Time and memory are in proportion to the length of the text (the marks of a paragraph are sorted once), by construction and not by a list of bad patterns. A line is compared with 26 open blocks at most. The text of a block is
     read once: the ends of code are known before it starts, a bracket is forgotten when it is closed, a mark of emphasis that finds no partner is remembered for all of its kind, and the search for the end of a title stops at the next title. An address has at
     most 2 000 bytes and 32 brackets inside each other. Where a definition leads is worked out once and not for each link to it. A table is not filled up: a row has the cells that were written. What is nested deeper than 32 elements is flat text.
5. **The raw file of `<name>` is `raw/<name>.txt`.** The table of content types makes it `text/plain; charset=utf-8` with `nosniff` whatever the file is called. No rule for Caddy is needed, and two files never
   get the same one.
6. **Limits**, constants until part 2: 50 files, 1 000 000 bytes a file, 2 000 000 bytes a text, 100 000 coloured pieces and Markdown elements a page. After those a file has no colours, and a Markdown file that would need
   more is shown as it was written. The same happens when its HTML would become larger than 8 times the source, 4 096 bytes and 24 bytes for each element: a short reference can repeat a long address many times. The
   limits of the account and its sites (ADR 0061) count on top.
7. **The language is chosen by the sender.** Without a choice the name of the file decides, or its first line when that starts with `#!`. The content is never guessed at.
8. **The page brings a policy of its own** in a `<meta>` element: nothing but its own styles, by their hash. A browser obeys it together with the headers of the site. It is a second line; the tests make sure that it has
   nothing to refuse.

## Consequences

- Two parsers of our own for strangers' input in `app`, about 2 100 lines without the tables of the languages. No new dependency. Whoever changes them has to keep the bound; `tests/cost.rs` and the fuzz target `text_repeat` look for mistakes in it.
- **The worst case**, measured on one machine and one core (release build): none of 31 hostile texts of 2 MB took more than 150 ms and 70 MB, and the largest page had 10 MB. The limit for a page is 8 times the text
  and 2.4 MB. 127 000 random texts of 120 KB, which repeat short pieces, some behind a long definition, took 17 ms at most, so about as long for each byte. The tests allow more, because a debug build and a busy machine are slower.
  Several texts at once cost that each. The next part of #51 has to limit how many are rendered at the same time; a time limit around the work would end nothing.
- `syntect` 5.3.0 with `fancy-regex` made an empty program of 347 072 bytes 2 692 072 bytes large and its build 20.8 s long instead of 2.8 s, with about 35 crates (stripped, thin LTO, three jobs).
- Not everything that was written can be seen on the page of a Markdown file: definitions, titles and addresses of links that lead nowhere, the name behind a link (`[text][name]`), what stands behind the language of a block of code, and the numbers of a list after the first one are hidden, as in every Markdown. A property test checks that no other word gets lost. **Moderation (#55) has
  to look at the raw file**, never at the page alone.
- A new language is a row in a table. A new element of Markdown has to be added to the parser and to the strict reader of the tests, which knows every element and attribute that a page may have.
- Names and titles refuse characters that turn the direction of a text or are invisible. In the content the ones that turn the direction are shown as a sign (`⟦U+202E⟧`), so that code cannot look different from what it does ("Trojan Source"). The raw file has them as they were sent.
- The colours are those of this page, not the tokens of the app: a page that is saved must not depend on a design that changes.

## Open points

- **A page that is saved is not written again when the renderer changes**, so a repaired mistake would live on in old pages. This has to be solved in part 2 of #51, before the first page is saved for somebody: the version of the renderer is kept with
  each text, and the regular pass writes the pages with an older one again from their raw files, a few at a time.
- **The size limits become settings of the admin** in part 2 of #51 (decided by the owner on 2026-12-25). The numbers of decision 6 are the defaults, and a fixed upper bound stays in the program, because rendering costs time and memory.
- **Pictures become a setting too**, in part 2 (decided by the owner on 2026-12-25): the admin allows or forbids them for the instance, and each site has a switch of its own that is off at first. Off means a link, as here.
- Who may change a text, and links for that: the next parts of #51. Anonymous creation stays closed until #54.

## Alternatives considered

- **`pulldown-cmark`** (first version of this part): a complete CommonMark, without its HTML writer. The security review found that its time and memory have no linear bound, and our limits only see what it hands out afterwards. Ways to keep it:
  - *A filter before it and a small limit for Markdown*: a filter knows the patterns that somebody has found. What is left could not be stated, only measured for the inputs at hand.
  - *Block by block*: one block, or one quote with everything in it, can be the whole text. It would need the same filter inside.
  - *A process of its own with limits of the operating system*: a true bound, but a second program, its protocol and its rights in every container, to end work after seconds that takes milliseconds here.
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
