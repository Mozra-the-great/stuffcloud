# The small crates

## `crates/edge`

The only process that the internet can reach: site passwords (H-19, ADR 0060). Never depends on `app` or `db`; a new
dependency goes into `scripts/ci/check_edge_dependencies.py`. Reviews follow `docs/security/edge-review.md`. What a
visitor sends is parsed in `crates/core`. `app` writes its file (ADR 0063). Operators:
`docs/EDGE.md`.

- `src/answer.rs`: the answers with their header sets; the only place that sets a cookie
- `src/cli.rs`: `serve` and `healthcheck`
- `src/config.rs`: the environment
- `src/limits.rs`: attempts of clients, lines and sites, in memory and without addresses; password checks, a few at
  once and one of each site
- `src/logging.rs`: the log; no site, address, path or cookie is in it
- `src/report_limits.rs`: how often somebody can report a site, in memory and without addresses; ADR 0082
- `src/server.rs`: one listener for each of Caddy's, limits of time, size and connections
- `src/service.rs`: what a request gets; method and path count as they arrive
- `tests/common/`: one side with a real listener
- `tests/log.rs`: what is logged; a program of its own
- `tests/process.rs`: the real program
- `tests/server.rs`: the limits of the listeners

## `crates/edge-db`

The file that `app` writes for `edge` (ADR 0060, ADR 0063): replaced as a whole, never changed. Nothing about accounts, sessions or files belongs in it.
And the files that `edge` leaves for `app`: the marks (ADR 0074) and the reports (ADR 0082).

- `src/lib.rs`: writer and reader; an error means that nobody gets in
- `src/marks.rs`: the empty files that `edge` makes for texts that were read; ADR 0074
- `src/reports.rs`: the files in which `edge` leaves reports about sites, never more than there is place for; ADR 0082
- `src/schema.sql`: the schema; a change raises `FORMAT`

## `crates/mail`

Optional mailer, delivery side (lettre); ADR 0015.

- `src/message.rs`: the message, injection-proof
- `src/smtp.rs`: STARTTLS/TLS with rustls + ring, system roots; ring has no post-quantum key exchange and stays on
  purpose, ADR 0015 addendum 2026-12-09; never call the deprecated `ring::default_provider()`
- `src/transport.rs`: `Transport` seam, errors without server text, `Recording` for tests
- `tests/transport/`: the transport against fake SMTP servers

## `crates/oidc`

Check of what an OpenID provider answers (ADR 0043). `jsonwebtoken` checks the signature only. No connection, clock,
randomness or storage.

- `src/json.rs`: strict JSON: one document, no name twice
- `src/keys.rs`: keys
- `src/provider.rs`: discovery
- `src/request.rs`: the texts of the two requests
- `src/token.rs`: ID token
- `tests/checks.rs`: the checks against the software provider
- `tests/provider/`: software provider

## `crates/passkey`

Check of WebAuthn answers: `webauthn-rs-core` behind one seam, plus a strict reader of our own; ADR 0031, ADR 0034. No
clock, randomness or storage.

- `src/format.rs`: the strict reader; an answer passes only when both readers accept it
- `src/lib.rs`: the seam, the one place that knows the library
- `tests/authenticator/`: software authenticator, shared with app
- `tests/ceremonies.rs`: ceremonies of the software authenticator
- `tests/silence.rs`: what the library logs
- `tests/strict/`: what the library accepts and we do not
- `tests/vectors/`: test vectors of the WebAuthn specification, passkeys as stored before

## `crates/storage`

Files of hosted sites (ADR 0048).

- `src/backend.rs`: the trait `StorageBackend`: drafts, publish, limits
- `src/error.rs`: what can go wrong
- `src/fs/`: the file system
- `src/fs/folder.rs`: the only place that touches the disk, opens names relative to directory handles and never through
  a link
- `src/fs/mod.rs`: drafts, the swap, recovery, trash
- `src/fs/tree.rs`: walks
- `src/fs/upload.rs`: one file on its way in
- `src/fs_tests.rs`: crashes and fails every single step
- `src/index.rs`: name collisions, usage
- `src/key.rs`: the names of trees: sites and drafts
- `src/rehearsal.rs`: what a draft would say to files, without a store
- `src/usage.rs`: what a tree uses and may use
- `tests/contract/`: the suite for every backend
- `tests/filesystem.rs`: runs both suites on the file system
- `tests/hostile/`: planted links, pipes, races

## `crates/text`

The page that shows a hosted text: colours, Markdown, raw files (ADR 0064). No I/O, no clock, no regular expression.

- `src/escape.rs`: text and addresses on their way into HTML; everything of a stranger goes through it
- `src/highlight.rs`: colours, and the budget of elements that a page has
- `src/inline.rs`: emphasis, code and links inside a paragraph
- `src/language.rs`: the languages, by id, file name or the label of a code block
- `src/lexer.rs`: splits a source into pieces, once from start to end
- `src/limits.rs`: how large a text may be, and how large its page
- `src/line.rs`: one line of Markdown: its spaces, and what can start on it
- `src/link.rs`: addresses and definitions of links, `&amp;` and `\*`
- `src/markdown.rs`: Markdown: its blocks, and the HTML that is written for it
- `src/page.rs`: the page, its styles and its content security policy
- `src/rules.rs`: what is a comment, a string or a keyword in each language
- `src/text.rs`: a text that was checked: title, files, languages
- `tests/attack_suite.rs`: every attack in every place; writes `tests/serving/attack_site`
- `tests/attacks/`: the attacks
- `tests/cost.rs`: time and memory of texts that make a parser look back
- `tests/largest.rs`: time and memory of the largest text that an admin can allow, a test binary of its own
- `tests/properties.rs`: whatever is sent, the page is what the strict reader allows
- `tests/strict/`: a reader that knows the few elements a page may have; shared with the fuzz target `text_page`
- `tests/text.rs`: limits, names, the page, contrast of the colours
