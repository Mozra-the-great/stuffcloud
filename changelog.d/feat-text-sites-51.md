### Added
- The page of a hosted text (#51, ADR 0064), not in use yet: `crates/text` makes one page without scripts from one or more files, with
  colours for source code, Markdown without raw HTML, and a raw file for each that is always served as plain text. The parsers are
  our own, and their cost grows with the length of a text only. Limits hold for the number and size of files and for the size of
  the page. A corpus of attacks is tried in every place of the page, against the real Caddy
  and in both browsers.
